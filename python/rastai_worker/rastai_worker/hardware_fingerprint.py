"""HardwareFingerprint: what a run's numbers were computed with (contracts 4.1, "Where `HardwareFingerprint` comes
from"; python layout 7.1; the spike's reporting.py `environment_fingerprint`, ported).

Every field comes from torch in this process or from the job's job.json; no detection tool runs (the node detected the
hardware, and its answer is job.json's `hardware_profile`). A field whose source has nothing keeps the proto's "empty
means none": a CPU job has no GPUs, no driver and no CUDA or HIP version. A field is never left unset because its
source wasn't read.

The result is the message as the dict `payload_from_dict` takes (proto field names), so a job puts it straight into
`hardware.self_test_started`.
"""

from dataclasses import dataclass

import torch

from rastai_worker.job_file import WorkerLaunch

VENDOR_NVIDIA = "nvidia"
VENDOR_AMD = "amd"
# CUDA's architecture name: sm_<major><minor> (sm_86, sm_120).
CUDA_ARCHITECTURE_PREFIX = "sm_"
# ROCm's gcnArchName carries feature flags after the name ("gfx90a:sramecc+:xnack-"); the name is what comes first.
ROCM_ARCHITECTURE_SEPARATOR = ":"
# torch's dtype names start with this ("torch.float32"); the fingerprint keeps what follows.
TORCH_DTYPE_PREFIX = "torch."
# job.json's hardware_profile is the node's HardwareProfile in the protobuf JSON mapping with proto field names.
DRIVER_VERSION_FIELD = "driver_version"


@dataclass(frozen=True)
class ComputeSettings:
    """What the job computes with: the four fingerprint fields the job decides itself (contracts 4.1)."""

    dtype: torch.dtype
    # The weights' quantization; empty when they aren't quantized.
    quantization: str
    # The attention kernel the job resolved (ADR-0027); "eager" when nothing faster is used.
    attention_kernel: str
    # The job's seed; 0 when it uses none.
    seed: int


def hardware_fingerprint(launch: WorkerLaunch, settings: ComputeSettings, cuda: object = None) -> dict:
    """The HardwareFingerprint of this job, as a dict of proto field names. `cuda` is torch.cuda unless a test
    stands in for it."""
    cuda = torch.cuda if cuda is None else cuda
    driver_version = profile_driver_version(launch.hardware_profile)
    return {
        "environment_hash": launch.environment_lock_hash,
        "gpus": gpu_infos(launch, driver_version, cuda),
        "driver_version": driver_version,
        "backend_version": backend_version(),
        "torch_version": torch.__version__,
        "dtype": dtype_name(settings.dtype),
        "quantization": settings.quantization,
        "attention_kernel": settings.attention_kernel,
        "seed": settings.seed,
        "deterministic": torch.are_deterministic_algorithms_enabled(),
    }


def profile_driver_version(hardware_profile: dict) -> str:
    """The node's detected driver version; empty when the node found no GPU."""
    value = hardware_profile.get(DRIVER_VERSION_FIELD, "")
    if not isinstance(value, str):
        return ""
    return value


def gpu_infos(launch: WorkerLaunch, driver_version: str, cuda: object) -> list[dict]:
    """One GpuInfo per GPU the job sees, in visible order. The node made the job's GPUs the only visible ones, in
    ascending physical order (node layout 7.4), so visible position i is the i-th of the sorted gpu_indices."""
    if not cuda.is_available():
        return []
    physical_indices = sorted(launch.job_spec.resources.gpu_indices)
    visible_count = min(cuda.device_count(), len(physical_indices))
    return [gpu_info(cuda, position, physical_indices[position], driver_version) for position in range(visible_count)]


def gpu_info(cuda: object, position: int, physical_index: int, driver_version: str) -> dict:
    properties = cuda.get_device_properties(position)
    return {
        "index": physical_index,
        "name": properties.name,
        "architecture": gpu_architecture(properties),
        "vram_bytes": properties.total_memory,
        "vendor": gpu_vendor(),
        "driver_version": driver_version,
    }


def gpu_architecture(properties: object) -> str:
    """sm_<major><minor> on CUDA; gcnArchName up to its first ':' on ROCm."""
    if torch.version.hip:
        return properties.gcnArchName.split(ROCM_ARCHITECTURE_SEPARATOR)[0]
    return f"{CUDA_ARCHITECTURE_PREFIX}{properties.major}{properties.minor}"


def gpu_vendor() -> str:
    if torch.version.hip:
        return VENDOR_AMD
    if torch.version.cuda:
        return VENDOR_NVIDIA
    return ""


def backend_version() -> str:
    """torch.version.cuda, else torch.version.hip; empty for a CPU build."""
    return torch.version.cuda or torch.version.hip or ""


def dtype_name(dtype: torch.dtype) -> str:
    return str(dtype).removeprefix(TORCH_DTYPE_PREFIX)
