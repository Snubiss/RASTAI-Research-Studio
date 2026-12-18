"""The doctor_selftest job: the numerical self-test of a node's GPUs (contracts 4.4 "The `doctor_selftest` job";
platform flow 1.6; plan M2-20).

One launch, in order:
1. Run state `preparing` (not on a follow-up). The determinism settings, before any device call. Every input is made
   on the CPU from generators seeded with SELF_TEST_SEED, and every CPU reference is computed: for each size of
   MATRIX_SIZES, A and B are standard-normal float32 matrices, cast to each dtype of TOLERANCE_BY_DTYPE, and the
   reference is their product in float64; the tiny Gemma 3 model (SELF_TEST_MODEL_CONFIG, weights standard normal
   times 0.5 in the parameters' order) gives the reference logits of SELF_TEST_PROMPT_TOKEN_IDS in float32.
2. `hardware.self_test_started` with the GPUs and the HardwareFingerprint, then run state `running` (not on a
   follow-up).
3. Each GPU of the launch's list, in order: `hardware.gpu_self_test_begun`, an untimed warm-up, the timed checks,
   `run.metrics` (step = the GPU's physical index) and `hardware.gpu_self_tested` with its verdict.
4. The entry returns; the worker's edge writes run state `completed` (exit 0). A GPU that fails is a verdict, not a
   failed job.

A launch whose run log already holds this job's `hardware.self_test_started` is a follow-up: the node started it for
the GPUs a killed or crashed launch left without a verdict. It writes no run state and no second started record, and
takes its budget share from the started record's list. An empty follow-up only lets the edge write `completed`. A
launch whose run log already holds a final run state of this job is refused before the log opens (RRS-J2001, exit 2),
so no state can follow a final one.

The checks, and the verdict each failure gives:
- Matmul: each available dtype, each size, computed twice on the GPU. RRS-H1001 when max|C - ref| / max|ref| is over
  the dtype's tolerance, or when the two results aren't bitwise equal.
- Forward: the model's logits on the GPU against the CPU's, at the float32 tolerance. RRS-H1001, detail `forward`.
- Any exception while a check runs on the GPU: RRS-H1002, and that GPU's remaining checks are skipped.
- The budget: SELF_TEST_BUDGET_SECONDS shared equally by the first launch's GPUs, counted in device time only (the
  backend's events; never the warm-up or the CPU-side comparison). A GPU past its share stops after the check in
  progress: RRS-H1003.
- One verdict per GPU, by precedence: H1002, then H1003, then H1001, then H1004.
- A dtype the GPU can't run (bfloat16 or float16 only): torch's query says no before any work, or its warm-up
  matmul raises one of UNSUPPORTED_DTYPE_ERRORS and the device then synchronizes cleanly. Its checks don't run, its
  metrics are absent, one line goes to stderr.log, and it isn't a failure. Any other warm-up exception is H1002.
- Decode capture isn't in M2 (it needs M3's StaticDecoder): no GPU gets RRS-H1004.

A CPU-only node (the first launch's list is empty) runs the float32 forward once on the CPU as a smoke check of the
environment; an exception there is RRS-J1005 (exit 1). Every device call goes through a SelfTestBackend
(self_test_backend.py), so the tests run all of this with a fake GPU.
"""

import os
import sys
from dataclasses import dataclass, field

import torch
from rastai_models.attention_kernel import KERNEL_EAGER
from rastai_models.families.gemma3 import Gemma3Family
from rastai_plugin.catalog import find_catalog_entry
from rastai_plugin.catalog.generated import RRS_H1001, RRS_H1002, RRS_H1003, RRS_H1004, RRS_J1005, RRS_J2001
from rastai_proto.common.v1.states_pb2 import RunState
from rastai_proto.node.v1.jobs_pb2 import JobSpec

from rastai_models import CompiledModel, ForwardContext, compile_model
from rastai_plugin import JobControl, JobEvents, WorkerHost
from rastai_worker.diagnostics import coded_diagnostic, print_traceback
from rastai_worker.errors import WorkerError
from rastai_worker.event_log import read_log_records
from rastai_worker.hardware_fingerprint import ComputeSettings, hardware_fingerprint
from rastai_worker.job_file import WorkerLaunch, read_job_file
from rastai_worker.jobs.self_test_backend import SelfTestBackend, TorchBackend

# The budget all GPUs share, in device seconds (spec §22; platform flow 1.6; contracts 15.10).
SELF_TEST_BUDGET_SECONDS = 20
MATRIX_SIZES = (64, 1024, 4096)
# max |C - ref| / max |ref| against float64 on the CPU (platform flow 1.6; contracts 15.10). The order is the order
# the checks run in.
TOLERANCE_BY_DTYPE = {"float32": 1e-4, "bfloat16": 2e-2, "float16": 2e-3}
SELF_TEST_SEED = 20
# fixtures/models/gemma3/config.json, kept here so the job reads no file (tests/test_doctor_selftest.py checks that
# the two are equal).
SELF_TEST_MODEL_CONFIG = {
    "architectures": ["Gemma3ForCausalLM"],
    "model_type": "gemma3_text",
    "attention_bias": False,
    "attention_dropout": 0.0,
    "attn_logit_softcapping": None,
    "bos_token_id": 2,
    "eos_token_id": [1, 106],
    "final_logit_softcapping": 30.0,
    "head_dim": 16,
    "hidden_activation": "gelu_pytorch_tanh",
    "hidden_size": 32,
    "initializer_range": 0.02,
    "intermediate_size": 64,
    "max_position_embeddings": 128,
    "num_attention_heads": 4,
    "num_hidden_layers": 8,
    "num_key_value_heads": 2,
    "pad_token_id": 0,
    "query_pre_attn_scalar": 24,
    "rms_norm_eps": 1e-6,
    "rope_local_base_freq": 10000.0,
    "rope_scaling": {"factor": 8.0, "rope_type": "linear"},
    "rope_theta": 1000000.0,
    "sliding_window": 4,
    "sliding_window_pattern": 6,
    "torch_dtype": "bfloat16",
    "use_cache": True,
    "vocab_size": 96,
}
# The ids 2 to 17, in order (contracts 15.10).
SELF_TEST_PROMPT_TOKEN_IDS = tuple(range(2, 18))
# torch's unsupported-type errors: the only warm-up errors that leave a dtype out (contracts 4.4 and 15.10).
UNSUPPORTED_DTYPE_ERRORS = (
    "not implemented for 'BFloat16'",
    "not implemented for 'Half'",
    "CUBLAS_STATUS_NOT_SUPPORTED",
    "HIPBLAS_STATUS_NOT_SUPPORTED",
)
# The weights are standard normal times this (contracts 4.4).
MODEL_WEIGHT_SCALE = 0.5
# A dtype that may be left out; float32 and the forward never are.
SKIPPABLE_DTYPES = ("bfloat16", "float16")
FORWARD_TOLERANCE = TOLERANCE_BY_DTYPE["float32"]
# One verdict per GPU: the code highest in this list decides (contracts 4.4; the order of flow 1.6's chart).
VERDICT_PRECEDENCE = (RRS_H1002, RRS_H1003, RRS_H1001, RRS_H1004)
# Codes after which the GPU stays usable: H1004 is a warning (decode runs eagerly there).
USABLE_CODES = (RRS_H1004,)
# What the self-test computes with, for its fingerprint (contracts 4.4 step 2).
SELF_TEST_SETTINGS = ComputeSettings(
    dtype=torch.float32, quantization="", attention_kernel=KERNEL_EAGER, seed=SELF_TEST_SEED
)
# cuBLAS gives deterministic results only with this in the environment before CUDA starts.
CUBLAS_WORKSPACE_VARIABLE = "CUBLAS_WORKSPACE_CONFIG"
CUBLAS_WORKSPACE_SETTING = ":4096:8"
# An AMD GPU forced with this variable runs wrong math (spike 05): the worker refuses to test with it.
HSA_OVERRIDE_VARIABLE = "HSA_OVERRIDE_GFX_VERSION"
# The work each failure names, in RRS-H1002's {kernel}.
FORWARD_KERNEL = "the model forward pass"
MISSING_DEVICE_KERNEL = "any check: PyTorch doesn't see this GPU"
FORWARD_DETAIL = "forward"
# Metric names (contracts 15.7).
MATMUL_METRIC_PREFIX = "self_test.matmul_relative_error"
FORWARD_METRIC = "self_test.forward_relative_error"
GPU_SECONDS_METRIC = "self_test.gpu_seconds"
# Event types and run states.
SELF_TEST_STARTED = "hardware.self_test_started"
GPU_SELF_TEST_BEGUN = "hardware.gpu_self_test_begun"
GPU_SELF_TESTED = "hardware.gpu_self_tested"
RUN_METRICS = "run.metrics"
RUN_STATE_CHANGED = "run.state_changed"
RUN_STATE_PREPARING = "RUN_STATE_PREPARING"
RUN_STATE_RUNNING = "RUN_STATE_RUNNING"
# A run state after which no launch of the job may write anything (contracts 9.5).
FINAL_RUN_STATES = (RunState.RUN_STATE_COMPLETED, RunState.RUN_STATE_FAILED, RunState.RUN_STATE_CANCELLED)


@dataclass(frozen=True)
class SelfTestPlan:
    """The sizes and the budget. The job uses the constants; a test may shrink both."""

    matrix_sizes: tuple[int, ...] = MATRIX_SIZES
    budget_seconds: float = SELF_TEST_BUDGET_SECONDS


@dataclass(frozen=True)
class MatmulCase:
    """One matmul check: inputs cast to the dtype, and their product in float64 on the CPU."""

    dtype_name: str
    size: int
    left: torch.Tensor
    right: torch.Tensor
    reference: torch.Tensor


@dataclass(frozen=True)
class SelfTestInputs:
    cases: list[MatmulCase]
    model: CompiledModel
    tokens: torch.Tensor
    reference_logits: torch.Tensor


@dataclass
class GpuResult:
    """What one GPU's checks found: failures in the order they happened, the metrics, and the dtypes left out."""

    failures: list[dict] = field(default_factory=list)
    metrics: dict[str, float] = field(default_factory=dict)
    gpu_seconds: float = 0.0
    unavailable_dtypes: list[str] = field(default_factory=list)


# ---- The entry ----


def run_job(job_spec: JobSpec, host: WorkerHost, events: JobEvents, control: JobControl) -> None:
    """The doctor_selftest kind's entry (contracts 12.3)."""
    # The log is open now: only the checks that don't read it (check_launch ran them all before it opened).
    check_job_spec(job_spec)
    launch = read_job_file(host.job_file_path)
    run_self_test(launch, events, control, TorchBackend(), SelfTestPlan())


def check_launch(launch: WorkerLaunch) -> None:
    """Refusals before the event log opens (dispatch.run_launch_check): RRS-J2001, exit 2, nothing written."""
    check_job_spec(launch.job_spec)
    ended_state = final_run_state(launch)
    if ended_state is not None:
        state_name = RunState.Name(ended_state)
        reason = f"its run log already holds its final state {state_name}, after which nothing is written"
        raise launch_error(launch.job_spec, reason)


def check_job_spec(job_spec: JobSpec) -> None:
    if job_spec.arguments_json:
        raise launch_error(job_spec, "its arguments_json isn't empty; this kind takes no arguments")
    if HSA_OVERRIDE_VARIABLE in os.environ:
        raise launch_error(job_spec, f"{HSA_OVERRIDE_VARIABLE} is set, which makes an AMD GPU run wrong math")


def launch_error(job_spec: JobSpec, reason: str) -> WorkerError:
    return WorkerError(RRS_J2001, f"job {job_spec.job_id} can't run in this worker: {reason}")


def run_self_test(
    launch: WorkerLaunch, events: JobEvents, control: JobControl, backend: SelfTestBackend, plan: SelfTestPlan
) -> None:
    """Steps 1 to 3 of one launch (see the top of this file)."""
    gpu_indices = list(launch.job_spec.resources.gpu_indices)
    started_indices = started_gpu_indices(launch)
    follow_up = started_indices is not None
    if not follow_up:
        emit_run_state(events, RUN_STATE_PREPARING)
    apply_determinism_settings()
    inputs = make_inputs(plan) if gpu_indices else None
    if not follow_up:
        started_indices = sorted(gpu_indices)
        fingerprint = hardware_fingerprint(launch, SELF_TEST_SETTINGS)
        events.emit_durable(SELF_TEST_STARTED, {"gpu_indices": started_indices, "fingerprint": fingerprint})
        emit_run_state(events, RUN_STATE_RUNNING)
    if not gpu_indices:
        if not follow_up:
            run_cpu_smoke_check()
        return
    share_seconds = plan.budget_seconds / len(started_indices)
    check_gpus(gpu_indices, inputs, events, control, backend, share_seconds)


def started_gpu_indices(launch: WorkerLaunch) -> list[int] | None:
    """The GPU list of this job's started record when the run log holds one (this launch is a follow-up), else
    None."""
    for record in read_log_records(launch.event_log_path):
        if record.job_id == launch.job_id and record.event_type == SELF_TEST_STARTED:
            return list(record.payload.hardware_self_test_started.gpu_indices)
    return None


def final_run_state(launch: WorkerLaunch) -> int | None:
    """A final run state among this job's records in the run log, or None. Read before the log opens, so a torn tail
    isn't cut yet: reading stops at it."""
    for record in read_log_records(launch.event_log_path):
        if record.job_id != launch.job_id or record.event_type != RUN_STATE_CHANGED:
            continue
        run_state = record.payload.run_state_changed.run_state
        if run_state in FINAL_RUN_STATES:
            return run_state
    return None


def emit_run_state(events: JobEvents, run_state: str) -> None:
    events.emit_durable(RUN_STATE_CHANGED, {"run_state": run_state})


def apply_determinism_settings() -> None:
    """No TF32, no reduced-precision reductions, deterministic kernels (which also keeps rocBLAS from split-K
    atomics, so an honest AMD GPU passes the repeat check). Set before any device call."""
    os.environ[CUBLAS_WORKSPACE_VARIABLE] = CUBLAS_WORKSPACE_SETTING
    torch.backends.cuda.matmul.allow_tf32 = False
    torch.backends.cudnn.allow_tf32 = False
    torch.backends.cuda.matmul.allow_fp16_reduced_precision_reduction = False
    torch.backends.cuda.matmul.allow_bf16_reduced_precision_reduction = False
    torch.use_deterministic_algorithms(True)


# ---- Step 1: inputs and CPU references ----


def make_inputs(plan: SelfTestPlan) -> SelfTestInputs:
    model = build_self_test_model()
    tokens = torch.tensor([SELF_TEST_PROMPT_TOKEN_IDS], dtype=torch.long)
    reference_logits = run_cpu_forward(model, tokens).double()
    return SelfTestInputs(make_matmul_cases(plan.matrix_sizes), model, tokens, reference_logits)


def make_matmul_cases(sizes: tuple[int, ...]) -> list[MatmulCase]:
    """Every matmul check in the order it runs: each dtype, then each size. One pair of float32 matrices per size,
    drawn in size order from one generator, so the inputs don't depend on which dtypes a GPU can run."""
    generator = torch.Generator().manual_seed(SELF_TEST_SEED)
    pairs = {}
    for size in sizes:
        left = torch.randn((size, size), generator=generator, dtype=torch.float32)
        right = torch.randn((size, size), generator=generator, dtype=torch.float32)
        pairs[size] = (left, right)
    cases = []
    for dtype_name in TOLERANCE_BY_DTYPE:
        dtype = getattr(torch, dtype_name)
        for size in sizes:
            left = pairs[size][0].to(dtype)
            right = pairs[size][1].to(dtype)
            reference = left.double() @ right.double()
            cases.append(MatmulCase(dtype_name, size, left, right, reference))
    return cases


def build_self_test_model() -> CompiledModel:
    """The tiny Gemma 3 in float32 on the CPU, its weights standard normal times MODEL_WEIGHT_SCALE in the
    parameters' order from a generator seeded with SELF_TEST_SEED."""
    model = compile_model(Gemma3Family().build_spec(SELF_TEST_MODEL_CONFIG), "cpu", torch.float32)
    generator = torch.Generator().manual_seed(SELF_TEST_SEED)
    with torch.no_grad():
        for parameter in model.graph_parameters().values():
            parameter.copy_(torch.randn(parameter.shape, generator=generator) * MODEL_WEIGHT_SCALE)
    return model.eval()


def run_cpu_forward(model: CompiledModel, tokens: torch.Tensor) -> torch.Tensor:
    with torch.inference_mode():
        return model(tokens, context=ForwardContext(attention_kernel=KERNEL_EAGER))


def run_cpu_smoke_check() -> None:
    """A CPU-only node: the float32 forward once on the CPU, a smoke check of the environment. An exception is
    RRS-J1005."""
    try:
        run_cpu_forward(build_self_test_model(), torch.tensor([SELF_TEST_PROMPT_TOKEN_IDS], dtype=torch.long))
    except Exception as error:  # noqa: BLE001 - any failure of the environment's torch is the job's failure
        message = f"The self-test's forward pass on the CPU failed: {type(error).__name__}: {first_line(str(error))}"
        raise WorkerError(RRS_J1005, message) from error


# ---- Step 3: each GPU ----


def check_gpus(
    gpu_indices: list[int],
    inputs: SelfTestInputs,
    events: JobEvents,
    control: JobControl,
    backend: SelfTestBackend,
    share_seconds: float,
) -> None:
    """Each GPU of the list in its order. The node made the job's GPUs the only visible ones in ascending physical
    order, so a GPU's visible position is its place in the sorted list."""
    visible_order = sorted(gpu_indices)
    device_count = backend.device_count()
    for gpu_index in gpu_indices:
        if control.cancel_requested or control.preempt_requested:
            return
        events.emit_durable(GPU_SELF_TEST_BEGUN, {"gpu_index": gpu_index})
        position = visible_order.index(gpu_index)
        if position >= device_count:
            result = GpuResult(failures=[kernel_failure(gpu_index, MISSING_DEVICE_KERNEL)])
        else:
            result = check_one_gpu(backend, position, gpu_index, inputs, share_seconds)
        emit_gpu_result(events, gpu_index, result)


def check_one_gpu(
    backend: SelfTestBackend, position: int, gpu_index: int, inputs: SelfTestInputs, share_seconds: float
) -> GpuResult:
    result = GpuResult()
    try:
        warm_up(backend, position, gpu_index, inputs, result)
        if not result.failures:
            run_timed_checks(backend, position, gpu_index, inputs, share_seconds, result)
    finally:
        backend.release(position)
    result.metrics[GPU_SECONDS_METRIC] = result.gpu_seconds
    return result


def warm_up(backend: SelfTestBackend, position: int, gpu_index: int, inputs: SelfTestInputs, result: GpuResult) -> None:
    """Untimed: the context, one matmul per dtype at the largest size and one forward, results thrown away. Finds
    the dtypes the GPU can't run; any other exception is the GPU's H1002."""
    for case in largest_case_per_dtype(inputs.cases):
        kernel = matmul_kernel(case)
        if case.dtype_name in SKIPPABLE_DTYPES and not backend.dtype_supported(
            position, getattr(torch, case.dtype_name)
        ):
            leave_dtype_out(result, gpu_index, case.dtype_name, "PyTorch says this GPU lacks it")
            continue
        try:
            backend.warm_up_matmul(position, case.left, case.right)
        except Exception as error:  # noqa: BLE001 - every device failure is a verdict, never a crash of the job
            if case.dtype_name in SKIPPABLE_DTYPES and is_unsupported_dtype(error, backend, position):
                leave_dtype_out(result, gpu_index, case.dtype_name, first_line(str(error)))
                continue
            fail_with_device_error(result, gpu_index, kernel, error)
            return
    try:
        backend.prepare_model(position, inputs.model)
        backend.warm_up_forward(position, inputs.tokens)
    except Exception as error:  # noqa: BLE001 - as above
        fail_with_device_error(result, gpu_index, FORWARD_KERNEL, error)


def largest_case_per_dtype(cases: list[MatmulCase]) -> list[MatmulCase]:
    largest = {}
    for case in cases:
        if case.dtype_name not in largest or case.size > largest[case.dtype_name].size:
            largest[case.dtype_name] = case
    return list(largest.values())


def is_unsupported_dtype(error: Exception, backend: SelfTestBackend, position: int) -> bool:
    """torch's unsupported-type error, and only when the device is still healthy afterwards: a fault that poisoned
    the context is a failed GPU, not a missing dtype."""
    if not isinstance(error, RuntimeError):
        return False
    if not any(marker in str(error) for marker in UNSUPPORTED_DTYPE_ERRORS):
        return False
    try:
        backend.synchronize(position)
    except Exception:  # noqa: BLE001 - a faulted context answers here with any exception
        return False
    return True


def leave_dtype_out(result: GpuResult, gpu_index: int, dtype_name: str, reason: str) -> None:
    result.unavailable_dtypes.append(dtype_name)
    print(f"GPU {gpu_index}: {dtype_name} is not available ({reason}); its checks are left out", file=sys.stderr)


def run_timed_checks(
    backend: SelfTestBackend,
    position: int,
    gpu_index: int,
    inputs: SelfTestInputs,
    share_seconds: float,
    result: GpuResult,
) -> None:
    """The matmuls, then the forward. Stops at the first exception (H1002) and after the check that passes the
    share (H1003)."""
    for case in inputs.cases:
        if case.dtype_name in result.unavailable_dtypes:
            continue
        if not run_matmul_check(backend, position, gpu_index, case, result):
            return
        if over_share(result, gpu_index, share_seconds):
            return
    if run_forward_check(backend, position, gpu_index, inputs, result):
        over_share(result, gpu_index, share_seconds)


def run_matmul_check(
    backend: SelfTestBackend, position: int, gpu_index: int, case: MatmulCase, result: GpuResult
) -> bool:
    """One matmul, twice. False when the GPU raised (the remaining checks are skipped)."""
    try:
        first, first_seconds = backend.matmul(position, case.left, case.right)
        second, second_seconds = backend.matmul(position, case.left, case.right)
    except Exception as error:  # noqa: BLE001 - every device failure is a verdict
        fail_with_device_error(result, gpu_index, matmul_kernel(case), error)
        return False
    result.gpu_seconds += first_seconds + second_seconds
    error = relative_error(first, case.reference)
    record_metric(result, f"{MATMUL_METRIC_PREFIX}.{case.dtype_name}.{case.size}", error)
    label = f"{case.dtype_name} {case.size} × {case.size}"
    if not within_tolerance(error, TOLERANCE_BY_DTYPE[case.dtype_name]):
        result.failures.append(wrong_result_failure(gpu_index, f"{label}, relative error {error:.3g}"))
    elif not torch.equal(first, second):
        result.failures.append(wrong_result_failure(gpu_index, f"{label}, repeat differs"))
    return True


def run_forward_check(
    backend: SelfTestBackend, position: int, gpu_index: int, inputs: SelfTestInputs, result: GpuResult
) -> bool:
    try:
        logits, seconds = backend.forward(position, inputs.tokens)
    except Exception as error:  # noqa: BLE001 - every device failure is a verdict
        fail_with_device_error(result, gpu_index, FORWARD_KERNEL, error)
        return False
    result.gpu_seconds += seconds
    error = relative_error(logits, inputs.reference_logits)
    record_metric(result, FORWARD_METRIC, error)
    if not within_tolerance(error, FORWARD_TOLERANCE):
        result.failures.append(wrong_result_failure(gpu_index, FORWARD_DETAIL))
    return True


def over_share(result: GpuResult, gpu_index: int, share_seconds: float) -> bool:
    """True, with the H1003 failure added, once the GPU's device time has passed its share."""
    if result.gpu_seconds <= share_seconds:
        return False
    message = catalog_message(RRS_H1003, gpu_index=gpu_index, budget_seconds=f"{share_seconds:.1f}")
    result.failures.append(coded_diagnostic(RRS_H1003, message))
    return True


def relative_error(computed: torch.Tensor, reference: torch.Tensor) -> float:
    """max |C - ref| / max |ref|, both in float64."""
    difference = (computed.double() - reference).abs().max()
    return float(difference / reference.abs().max())


def within_tolerance(error: float, tolerance: float) -> bool:
    # Written so a NaN error (NaN or infinite results) fails: every comparison with NaN is False.
    return error <= tolerance


def record_metric(result: GpuResult, name: str, value: float) -> None:
    """A metric must be a finite number on the wire; a NaN error shows in the verdict's detail instead."""
    if value == value and value not in (float("inf"), float("-inf")):
        result.metrics[name] = value


def matmul_kernel(case: MatmulCase) -> str:
    return f"a {case.dtype_name} {case.size} × {case.size} matmul"


# ---- Verdicts ----


def fail_with_device_error(result: GpuResult, gpu_index: int, kernel: str, error: Exception) -> None:
    """The GPU's RRS-H1002, which names only the work; the exception goes to stderr.log, whole. Its text can hold
    paths, so it never reaches a record. The support bundle keeps the traceback's frame lines and the exception's
    type from it (contracts 6.7 text rule 6)."""
    print(f"GPU {gpu_index}: {kernel} raised:", file=sys.stderr)
    print_traceback(error)
    result.failures.append(kernel_failure(gpu_index, kernel))


def kernel_failure(gpu_index: int, kernel: str) -> dict:
    return coded_diagnostic(RRS_H1002, catalog_message(RRS_H1002, gpu_index=gpu_index, kernel=kernel))


def wrong_result_failure(gpu_index: int, detail: str) -> dict:
    return coded_diagnostic(RRS_H1001, catalog_message(RRS_H1001, gpu_index=gpu_index, detail=detail))


def catalog_message(code: str, **values: object) -> str:
    """The code's catalog message with its placeholders filled."""
    return find_catalog_entry(code).message.format(**values)


def gpu_verdict(gpu_index: int, result: GpuResult) -> dict:
    """The SelfTestVerdict, as payload_from_dict takes it. The first failure with the highest code decides."""
    for code in VERDICT_PRECEDENCE:
        for failure in result.failures:
            if failure["code"] == code:
                return {"gpu_index": gpu_index, "usable": code in USABLE_CODES, "diagnostic": failure}
    return {"gpu_index": gpu_index, "usable": True}


def emit_gpu_result(events: JobEvents, gpu_index: int, result: GpuResult) -> None:
    if result.metrics:
        events.emit_durable(RUN_METRICS, {"step": gpu_index, "values": result.metrics})
    events.emit_durable(GPU_SELF_TESTED, gpu_verdict(gpu_index, result))


def first_line(text: str) -> str:
    lines = text.strip().splitlines()
    return lines[0] if lines else ""
