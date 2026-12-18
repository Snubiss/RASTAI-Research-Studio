"""The device side of the doctor self-test (contracts 4.4; jobs/doctor_selftest.py).

`SelfTestBackend` is everything the self-test asks of a GPU, so the checks, the budget and the verdicts can be tested
with a fake GPU in a process that has none. Every method takes the GPU's visible position (0 is the first GPU the
job sees) and CPU tensors, and gives back CPU tensors: moving data on and off the device is the backend's business,
and so is timing. The time a method returns is the device time of the work alone, never the copies, the warm-up or
the CPU-side comparison (the budget rule of contracts 4.4).

`TorchBackend` is the one real backend: torch's CUDA API, which also drives ROCm builds. With `device_type` "cpu" it
runs the same code on the CPU and times with the wall clock; the tests use that to run the real code path without a
GPU.
"""

import time
from dataclasses import dataclass

import torch
from rastai_models.attention_kernel import KERNEL_EAGER

from rastai_models import CompiledModel, ForwardContext, compile_model

DEVICE_TYPE_CUDA = "cuda"
DEVICE_TYPE_CPU = "cpu"
# torch's CUDA events measure in milliseconds.
MILLISECONDS_PER_SECOND = 1000.0
BFLOAT16 = "bfloat16"


class SelfTestBackend:
    """What the self-test needs from the GPUs. Each method raises whatever the device raised."""

    def device_count(self) -> int:
        """How many GPUs this process sees."""
        raise NotImplementedError

    def dtype_supported(self, position: int, dtype: torch.dtype) -> bool:
        """torch's own answer, before any work in the dtype: False only when torch says the GPU lacks it."""
        raise NotImplementedError

    def warm_up_matmul(self, position: int, left: torch.Tensor, right: torch.Tensor) -> None:
        """One untimed matmul in the inputs' dtype, its result thrown away."""
        raise NotImplementedError

    def matmul(self, position: int, left: torch.Tensor, right: torch.Tensor) -> tuple[torch.Tensor, float]:
        """left @ right on the GPU in the inputs' dtype: the result read back as float64, and the device seconds."""
        raise NotImplementedError

    def prepare_model(self, position: int, model: CompiledModel) -> None:
        """Copies the CPU model's weights onto the GPU, for forward."""
        raise NotImplementedError

    def warm_up_forward(self, position: int, tokens: torch.Tensor) -> None:
        """One untimed forward of the prepared model, its logits thrown away."""
        raise NotImplementedError

    def forward(self, position: int, tokens: torch.Tensor) -> tuple[torch.Tensor, float]:
        """The prepared model's logits for `tokens`, read back as float64, and the device seconds."""
        raise NotImplementedError

    def synchronize(self, position: int) -> None:
        """Waits for the GPU; raises when its context is faulted."""
        raise NotImplementedError

    def release(self, position: int) -> None:
        """Drops what the backend holds for this GPU (the prepared model)."""
        raise NotImplementedError


@dataclass
class TorchBackend(SelfTestBackend):
    """torch's devices. `device_type` "cpu" runs on the CPU, as `cpu_device_count` GPUs, for the tests."""

    device_type: str = DEVICE_TYPE_CUDA
    cpu_device_count: int = 0

    def __post_init__(self) -> None:
        self.models: dict[int, CompiledModel] = {}

    def device_count(self) -> int:
        if self.device_type == DEVICE_TYPE_CPU:
            return self.cpu_device_count
        if not torch.cuda.is_available():
            return 0
        return torch.cuda.device_count()

    def device(self, position: int) -> torch.device:
        if self.device_type == DEVICE_TYPE_CPU:
            return torch.device(DEVICE_TYPE_CPU)
        return torch.device(self.device_type, position)

    def dtype_supported(self, position: int, dtype: torch.dtype) -> bool:
        if self.device_type == DEVICE_TYPE_CPU or dtype != torch.bfloat16:
            return True
        with torch.cuda.device(position):
            return torch.cuda.is_bf16_supported(including_emulation=False)

    def warm_up_matmul(self, position: int, left: torch.Tensor, right: torch.Tensor) -> None:
        device = self.device(position)
        torch.matmul(left.to(device), right.to(device))
        self.synchronize(position)

    def matmul(self, position: int, left: torch.Tensor, right: torch.Tensor) -> tuple[torch.Tensor, float]:
        device = self.device(position)
        left_on_device = left.to(device)
        right_on_device = right.to(device)
        self.synchronize(position)
        result, seconds = self.timed(position, lambda: torch.matmul(left_on_device, right_on_device))
        return result.to(DEVICE_TYPE_CPU, torch.float64), seconds

    def prepare_model(self, position: int, model: CompiledModel) -> None:
        device_model = compile_model(model.spec, self.device(position), torch.float32)
        cpu_parameters = model.graph_parameters()
        with torch.no_grad():
            for path, parameter in device_model.graph_parameters().items():
                parameter.copy_(cpu_parameters[path])
        self.models[position] = device_model.eval()

    def warm_up_forward(self, position: int, tokens: torch.Tensor) -> None:
        self.run_model(position, tokens.to(self.device(position)))
        self.synchronize(position)

    def forward(self, position: int, tokens: torch.Tensor) -> tuple[torch.Tensor, float]:
        tokens_on_device = tokens.to(self.device(position))
        self.synchronize(position)
        logits, seconds = self.timed(position, lambda: self.run_model(position, tokens_on_device))
        return logits.to(DEVICE_TYPE_CPU, torch.float64), seconds

    def run_model(self, position: int, tokens: torch.Tensor) -> torch.Tensor:
        with torch.inference_mode():
            return self.models[position](tokens, context=ForwardContext(attention_kernel=KERNEL_EAGER))

    def synchronize(self, position: int) -> None:
        if self.device_type != DEVICE_TYPE_CPU:
            torch.cuda.synchronize(position)

    def release(self, position: int) -> None:
        self.models.pop(position, None)

    def timed(self, position: int, work) -> tuple[torch.Tensor, float]:
        """Runs `work` and measures its device time: CUDA (or HIP) events on a GPU, the wall clock on the CPU."""
        if self.device_type == DEVICE_TYPE_CPU:
            start = time.perf_counter()
            result = work()
            return result, time.perf_counter() - start
        with torch.cuda.device(position):
            start_event = torch.cuda.Event(enable_timing=True)
            end_event = torch.cuda.Event(enable_timing=True)
            start_event.record()
            result = work()
            end_event.record()
            end_event.synchronize()
        return result, start_event.elapsed_time(end_event) / MILLISECONDS_PER_SECOND
