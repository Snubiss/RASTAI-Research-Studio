"""The doctor self-test job (rastai_worker/jobs/doctor_selftest.py; contracts 4.4, 7.3, 15.7 and 15.10; platform
flow 1.6; plan M2-20).

There is no GPU here. FakeBackend stands in for the GPUs: it computes every matmul and forward on the CPU in float64,
so an honest fake GPU matches the references exactly, and each test breaks one thing (a wrong result, a repeat that
differs, a crash, slow device time, a dtype the GPU lacks). The real TorchBackend runs once on the CPU, as two GPUs,
so the device code path is exercised too. The node's side of the launch (gpu_indices, the watchdog, follow-up
launches, the verdicts it applies) is Rust and isn't tested here.
"""

import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

import pytest
import torch
from rastai_plugin.catalog.generated import RRS_H1001, RRS_H1002, RRS_H1003, RRS_J1005, RRS_J2001
from rastai_proto.common.v1.states_pb2 import RunState
from rastai_worker.diagnostics import run_entry_with_diagnostics
from rastai_worker.errors import WorkerError
from rastai_worker.event_log import EventLogWriter, read_log_records
from rastai_worker.event_payloads import encode_message
from rastai_worker.exit_codes import EXIT_BAD_LAUNCH, EXIT_OK, EXIT_PREEMPTED
from rastai_worker.job_events import WorkerJobEvents
from rastai_worker.job_file import read_job_file
from rastai_worker.jobs import doctor_selftest
from rastai_worker.jobs.doctor_selftest import (
    CUBLAS_WORKSPACE_VARIABLE,
    HSA_OVERRIDE_VARIABLE,
    MATRIX_SIZES,
    SELF_TEST_BUDGET_SECONDS,
    SELF_TEST_MODEL_CONFIG,
    SELF_TEST_PROMPT_TOKEN_IDS,
    SELF_TEST_SEED,
    TOLERANCE_BY_DTYPE,
    UNSUPPORTED_DTYPE_ERRORS,
    SelfTestPlan,
    check_launch,
    run_cpu_forward,
    run_self_test,
)
from rastai_worker.jobs.self_test_backend import SelfTestBackend, TorchBackend
from rastai_worker.live_stream import LiveStream

from rastai_plugin import JobControl, JobEvents

JOB_ID = "job_01JA2B3C4D5E6F7G8H9J0K1M2A"
RUN_ID = "run_01JA2B3C4D5E6F7G8H9J0K1M2B"
LOCK_HASH = "blake3:" + "5a" * 32
JOB_KIND = "JOB_KIND_DOCTOR_SELFTEST"
RUN_FOLDER_NAME = "run"
JOB_FILE_NAME = "job.json"
UNUSED_SOCKET = "unused.sock"
# Small matrices keep the fake runs fast; the real sizes are checked against contracts 15.10 below.
SMALL_PLAN = SelfTestPlan(matrix_sizes=(8, 16), budget_seconds=SELF_TEST_BUDGET_SECONDS)
# Each fake check reports this much device time unless a test says otherwise.
FAST_SECONDS = 0.001
# What a crash message might hold that must never reach a record: a path and a secret.
SECRET = "rastai-secret-token-0123456789abcdef"
SELF_TEST_STARTED = "hardware.self_test_started"
GPU_SELF_TEST_BEGUN = "hardware.gpu_self_test_begun"
GPU_SELF_TESTED = "hardware.gpu_self_tested"
RUN_METRICS = "run.metrics"
RUN_STATE_CHANGED = "run.state_changed"
FIXTURE_CONFIG = Path("models/gemma3/config.json")
CONTRACTS_FILE = Path("docs/architecture/contracts.md")
# A torch error that isn't about a missing dtype.
OTHER_DEVICE_ERROR = "CUDA error: an illegal memory access was encountered"
# Another job of the same run, for the follow-up and final-state rules, which read only this job's records.
OTHER_JOB_ID = "job_01JA2B3C4D5E6F7G8H9J0K1M2C"
# Contracts 6.7 text rule 6: the frame lines the support bundle keeps from stderr.log.
FRAME_LINE = re.compile(r'^  File "[^"]*", line [0-9]+, in ([A-Za-z_][A-Za-z0-9_]*|<module>|<lambda>)$')
TRACEBACK_HEADER = "Traceback (most recent call last):"
# Guards against a hang, not a slow machine.
PROCESS_TIMEOUT_SECONDS = 600.0


@pytest.fixture(autouse=True)
def keep_torch_global_state():
    """The job turns deterministic mode on and changes torch's backend flags and CUBLAS_WORKSPACE_CONFIG; the other
    tests in this process must find them as they were."""
    deterministic = torch.are_deterministic_algorithms_enabled()
    matmul_flags = torch.backends.cuda.matmul
    saved_flags = (
        matmul_flags.allow_tf32,
        torch.backends.cudnn.allow_tf32,
        matmul_flags.allow_fp16_reduced_precision_reduction,
        matmul_flags.allow_bf16_reduced_precision_reduction,
    )
    saved_workspace = os.environ.get(CUBLAS_WORKSPACE_VARIABLE)
    yield
    torch.use_deterministic_algorithms(deterministic)
    matmul_flags.allow_tf32 = saved_flags[0]
    torch.backends.cudnn.allow_tf32 = saved_flags[1]
    matmul_flags.allow_fp16_reduced_precision_reduction = saved_flags[2]
    matmul_flags.allow_bf16_reduced_precision_reduction = saved_flags[3]
    if saved_workspace is None:
        os.environ.pop(CUBLAS_WORKSPACE_VARIABLE, None)
    else:
        os.environ[CUBLAS_WORKSPACE_VARIABLE] = saved_workspace


class FakeGpu:
    """One fake GPU. Every field off means an honest, fast GPU."""

    def __init__(self) -> None:
        # dtype name -> added to every element of that dtype's results (a wrong matmul).
        self.matmul_offset: dict[str, float] = {}
        # dtype name whose second run of each matmul differs in the last bits.
        self.repeat_differs: str | None = None
        # (dtype name, size) whose timed matmul raises.
        self.crash_at: tuple[str, int] | None = None
        # dtype name -> the exception its warm-up matmul raises.
        self.warm_up_errors: dict[str, Exception] = {}
        # dtype names torch's query says the GPU lacks.
        self.unsupported: set[str] = set()
        self.synchronize_fails = False
        self.matmul_seconds = FAST_SECONDS
        self.forward_seconds = FAST_SECONDS
        # Wall time each timed matmul takes, which isn't device time.
        self.matmul_wall_seconds = 0.0
        # dtype name -> every result of that dtype is multiplied by this.
        self.matmul_scale: dict[str, float] = {}
        self.forward_offset = 0.0
        self.forward_crash: Exception | None = None
        self.matmul_result: torch.Tensor | None = None
        self.calls: list[str] = []


class FakeBackend(SelfTestBackend):
    """The GPUs as a list of FakeGpu; position i is the i-th."""

    def __init__(self, gpus: list[FakeGpu], on_matmul=None, events: "RecordingEvents | None" = None) -> None:
        self.gpus = gpus
        self.models: dict[int, object] = {}
        self.released: list[int] = []
        self.on_matmul = on_matmul
        # With events: how many begun records they held at each position's first device call.
        self.events = events
        self.begun_at_first_call: dict[int, int] = {}

    def note_device_call(self, position: int) -> None:
        if self.events is not None and position not in self.begun_at_first_call:
            self.begun_at_first_call[position] = len(self.events.payloads(GPU_SELF_TEST_BEGUN))

    def device_count(self) -> int:
        return len(self.gpus)

    def dtype_supported(self, position: int, dtype: torch.dtype) -> bool:
        self.note_device_call(position)
        return dtype_label(dtype) not in self.gpus[position].unsupported

    def warm_up_matmul(self, position: int, left: torch.Tensor, right: torch.Tensor) -> None:
        self.note_device_call(position)
        gpu = self.gpus[position]
        gpu.calls.append(f"warm_up {dtype_label(left.dtype)} {left.shape[0]}")
        error = gpu.warm_up_errors.get(dtype_label(left.dtype))
        if error is not None:
            raise error

    def matmul(self, position: int, left: torch.Tensor, right: torch.Tensor) -> tuple[torch.Tensor, float]:
        gpu = self.gpus[position]
        name = dtype_label(left.dtype)
        size = left.shape[0]
        gpu.calls.append(f"matmul {name} {size}")
        if self.on_matmul is not None:
            self.on_matmul(position, name, size)
        if gpu.crash_at == (name, size):
            raise RuntimeError(f"kernel died reading {SECRET} under /home/someone/private/{size}")
        if gpu.matmul_wall_seconds:
            time.sleep(gpu.matmul_wall_seconds)
        result = left.double() @ right.double()
        result = result * gpu.matmul_scale.get(name, 1.0) + gpu.matmul_offset.get(name, 0.0)
        if gpu.repeat_differs == name and gpu.calls.count(f"matmul {name} {size}") % 2 == 0:
            result = torch.nextafter(result, result + 1)
        if gpu.matmul_result is not None:
            result = gpu.matmul_result
        return result, gpu.matmul_seconds

    def prepare_model(self, position: int, model) -> None:
        self.models[position] = model

    def warm_up_forward(self, position: int, tokens: torch.Tensor) -> None:
        self.gpus[position].calls.append("warm_up forward")

    def forward(self, position: int, tokens: torch.Tensor) -> tuple[torch.Tensor, float]:
        gpu = self.gpus[position]
        gpu.calls.append("forward")
        if gpu.forward_crash is not None:
            raise gpu.forward_crash
        logits = run_cpu_forward(self.models[position], tokens).double() + gpu.forward_offset
        return logits, gpu.forward_seconds

    def synchronize(self, position: int) -> None:
        if self.gpus[position].synchronize_fails:
            raise RuntimeError("CUDA error: unspecified launch failure")

    def release(self, position: int) -> None:
        self.models.pop(position, None)
        self.released.append(position)


class RecordingEvents(JobEvents):
    def __init__(self) -> None:
        self.durable: list[tuple[str, dict]] = []

    def emit_durable(self, event_type: str, payload: dict, blob_hashes: list[str] | None = None) -> None:
        self.durable.append((event_type, payload))

    def emit_ephemeral(self, event_type: str, payload: dict) -> None:
        pass

    def types(self) -> list[str]:
        return [event_type for event_type, _payload in self.durable]

    def payloads(self, event_type: str) -> list[dict]:
        return [payload for kind, payload in self.durable if kind == event_type]

    def verdicts(self) -> dict[int, dict]:
        return {payload["gpu_index"]: payload for payload in self.payloads(GPU_SELF_TESTED)}


def dtype_label(dtype: torch.dtype) -> str:
    return str(dtype).removeprefix("torch.")


def write_launch(folder: Path, gpu_indices: list[int], arguments_json: str = "", granted_leases: list | None = None):
    """job.json for a doctor_selftest job on `gpu_indices`, and the launch read from it."""
    run_folder = folder / RUN_FOLDER_NAME
    run_folder.mkdir(parents=True, exist_ok=True)
    fields = {
        "job_id": JOB_ID,
        "run_id": RUN_ID,
        "job_spec": {
            "job_id": JOB_ID,
            "run_id": RUN_ID,
            "kind": JOB_KIND,
            "arguments_json": arguments_json,
            "resources": {"gpu_indices": gpu_indices},
        },
        "job_socket_path": str(folder / UNUSED_SOCKET),
        "worker_host_socket_path": str(folder / UNUSED_SOCKET),
        "run_folder": str(run_folder),
        "environment_lock_hash": LOCK_HASH,
        "hardware_profile": {"driver_version": "560.35.03"},
        "granted_leases": granted_leases or [],
    }
    job_file = run_folder / JOB_FILE_NAME
    job_file.write_text(json.dumps(fields), encoding="utf-8")
    return read_job_file(job_file)


def run_fake(tmp_path: Path, gpus: list[FakeGpu], gpu_indices: list[int], plan: SelfTestPlan = SMALL_PLAN):
    launch = write_launch(tmp_path, gpu_indices)
    events = RecordingEvents()
    backend = FakeBackend(gpus)
    run_self_test(launch, events, JobControl(), backend, plan)
    return events, backend


def verdict_code(verdict: dict) -> str:
    return verdict["diagnostic"]["code"]


def open_events(launch, control: JobControl) -> WorkerJobEvents:
    log = EventLogWriter(launch.event_log_path, RUN_ID, JOB_ID)
    return WorkerJobEvents(log, LiveStream(), control, JOB_ID)


def run_under_edge(launch, backend: SelfTestBackend, control: JobControl | None = None) -> tuple[int, list]:
    """One launch as the worker runs it: the entry under the edge, writing the run's real event log."""
    control = JobControl() if control is None else control
    events = open_events(launch, control)

    def entry(job_spec, host, job_events, job_control) -> None:
        run_self_test(launch, job_events, job_control, backend, SMALL_PLAN)

    try:
        exit_code = run_entry_with_diagnostics(entry, launch, None, events, control)
    finally:
        events.log.close()
    return exit_code, read_log_records(launch.event_log_path)


def record_types(records: list) -> list[str]:
    return [record.event_type for record in records]


def run_states(records: list) -> list[str]:
    names = []
    for record in records:
        if record.event_type == RUN_STATE_CHANGED:
            state = record.payload.run_state_changed.run_state
            names.append(RunState.Name(state))
    return names


# ---- The checks and their verdicts (acceptance criteria of #76) ----


def test_honest_gpus_pass_with_their_metrics(tmp_path: Path) -> None:
    events, backend = run_fake(tmp_path, [FakeGpu(), FakeGpu()], [0, 1])
    verdicts = events.verdicts()
    assert verdicts == {0: {"gpu_index": 0, "usable": True}, 1: {"gpu_index": 1, "usable": True}}
    metrics = events.payloads(RUN_METRICS)
    assert [payload["step"] for payload in metrics] == [0, 1]
    expected_names = {
        f"self_test.matmul_relative_error.{name}.{size}"
        for name in TOLERANCE_BY_DTYPE
        for size in SMALL_PLAN.matrix_sizes
    }
    expected_names |= {"self_test.forward_relative_error", "self_test.gpu_seconds"}
    assert set(metrics[0]["values"]) == expected_names
    # Each matmul twice and the forward once, at FAST_SECONDS each.
    assert metrics[0]["values"]["self_test.gpu_seconds"] == pytest.approx(13 * FAST_SECONDS)
    assert backend.released == [0, 1]


def test_a_wrong_matmul_fails_that_gpu_with_h1001(tmp_path: Path) -> None:
    wrong = FakeGpu()
    wrong.matmul_offset["float32"] = 1.0
    events, _backend = run_fake(tmp_path, [FakeGpu(), wrong], [0, 1])
    verdicts = events.verdicts()
    assert verdicts[0]["usable"]
    assert not verdicts[1]["usable"]
    assert verdict_code(verdicts[1]) == RRS_H1001
    assert "float32 8 × 8, relative error" in verdicts[1]["diagnostic"]["message"]
    # A wrong result isn't a crash: the other checks still ran.
    assert "forward" in wrong.calls


def test_an_error_just_over_the_tolerance_fails_and_just_under_passes(tmp_path: Path) -> None:
    """The bf16 tolerance (2e-2) against max|C - ref| / max|ref|: an offset of a fraction of max|ref|."""
    launch_folder = tmp_path / "under"
    reference_max = (doctor_selftest.make_matmul_cases((8,))[1].reference.abs().max()).item()
    under = FakeGpu()
    under.matmul_offset["bfloat16"] = 0.019 * reference_max
    events, _backend = run_fake(launch_folder, [under], [0], SelfTestPlan(matrix_sizes=(8,)))
    assert events.verdicts()[0]["usable"]
    over = FakeGpu()
    over.matmul_offset["bfloat16"] = 0.021 * reference_max
    events, _backend = run_fake(tmp_path / "over", [over], [0], SelfTestPlan(matrix_sizes=(8,)))
    assert verdict_code(events.verdicts()[0]) == RRS_H1001


def test_a_forward_error_just_over_its_tolerance_fails_and_just_under_passes(tmp_path: Path) -> None:
    """The forward's tolerance is float32's (1e-4), not bf16's: offsets of 1e-3 and 1e-5 of max|ref logits|."""
    plan = SelfTestPlan(matrix_sizes=(8,))
    logits_max = doctor_selftest.make_inputs(plan).reference_logits.abs().max().item()
    under = FakeGpu()
    under.forward_offset = 1e-5 * logits_max
    events, _backend = run_fake(tmp_path / "under", [under], [0], plan)
    assert events.verdicts()[0]["usable"]
    over = FakeGpu()
    over.forward_offset = 1e-3 * logits_max
    events, _backend = run_fake(tmp_path / "over", [over], [0], plan)
    verdict = events.verdicts()[0]
    assert verdict_code(verdict) == RRS_H1001
    assert "(forward)" in verdict["diagnostic"]["message"]


def test_the_relative_error_is_over_max_abs_reference(tmp_path: Path) -> None:
    """C = 2 x ref: max|C - ref| / max|ref| is exactly 1 (over max|C| it would be 0.5)."""
    doubled = FakeGpu()
    doubled.matmul_scale["float32"] = 2.0
    events, _backend = run_fake(tmp_path, [doubled], [0], SelfTestPlan(matrix_sizes=(8,)))
    values = events.payloads(RUN_METRICS)[0]["values"]
    assert values["self_test.matmul_relative_error.float32.8"] == 1.0
    assert values["self_test.matmul_relative_error.float16.8"] == 0.0


def test_each_reference_is_the_float64_product_of_the_cast_inputs() -> None:
    """The reference is computed in float64 from the inputs as cast to the dtype; a float32 product differs in the
    last bits, which the exact equality sees."""
    cases = doctor_selftest.make_matmul_cases((8, 16))
    assert [(case.dtype_name, case.size) for case in cases] == [
        (name, size) for name in TOLERANCE_BY_DTYPE for size in (8, 16)
    ]
    for case in cases:
        assert case.left.dtype == getattr(torch, case.dtype_name)
        assert case.reference.dtype == torch.float64
        assert torch.equal(case.reference, case.left.double() @ case.right.double())


def test_a_repeat_that_differs_fails_with_h1001(tmp_path: Path) -> None:
    flaky = FakeGpu()
    flaky.repeat_differs = "float16"
    events, _backend = run_fake(tmp_path, [flaky], [0])
    verdict = events.verdicts()[0]
    assert verdict_code(verdict) == RRS_H1001
    assert "float16 8 × 8, repeat differs" in verdict["diagnostic"]["message"]


def test_a_nan_result_fails_and_leaves_its_metric_out(tmp_path: Path) -> None:
    broken = FakeGpu()
    broken.matmul_result = torch.full((8, 8), float("nan"), dtype=torch.float64)
    events, _backend = run_fake(tmp_path, [broken], [0], SelfTestPlan(matrix_sizes=(8,)))
    assert verdict_code(events.verdicts()[0]) == RRS_H1001
    values = events.payloads(RUN_METRICS)[0]["values"]
    assert not any(name.startswith("self_test.matmul_relative_error") for name in values)


def test_a_wrong_forward_fails_with_detail_forward(tmp_path: Path) -> None:
    wrong = FakeGpu()
    wrong.forward_offset = 1.0
    events, _backend = run_fake(tmp_path, [wrong], [0])
    verdict = events.verdicts()[0]
    assert verdict_code(verdict) == RRS_H1001
    assert "(forward)" in verdict["diagnostic"]["message"]


def test_a_crash_in_a_check_fails_with_h1002_and_skips_the_rest(tmp_path: Path) -> None:
    crashing = FakeGpu()
    crashing.crash_at = ("bfloat16", 8)
    events, backend = run_fake(tmp_path, [crashing], [0])
    verdict = events.verdicts()[0]
    assert verdict_code(verdict) == RRS_H1002
    assert "a bfloat16 8 × 8 matmul" in verdict["diagnostic"]["message"]
    assert "matmul bfloat16 16" not in crashing.calls
    assert "forward" not in crashing.calls
    assert backend.released == [0]


def test_a_forward_crash_fails_with_h1002(tmp_path: Path) -> None:
    crashing = FakeGpu()
    crashing.forward_crash = RuntimeError(OTHER_DEVICE_ERROR)
    events, _backend = run_fake(tmp_path, [crashing], [0])
    verdict = events.verdicts()[0]
    assert verdict_code(verdict) == RRS_H1002
    assert "the model forward pass" in verdict["diagnostic"]["message"]


def test_a_gpu_the_process_does_not_see_fails_with_h1002(tmp_path: Path) -> None:
    events, _backend = run_fake(tmp_path, [FakeGpu()], [0, 1])
    verdicts = events.verdicts()
    assert verdicts[0]["usable"]
    assert verdict_code(verdicts[1]) == RRS_H1002
    assert "PyTorch doesn't see this GPU" in verdicts[1]["diagnostic"]["message"]


def test_exceeding_the_budget_fails_with_h1003_and_stops(tmp_path: Path) -> None:
    """Two GPUs share 20 s: 10 s each. Each matmul takes 3 s of device time, so the second matmul check (12 s) is
    the last."""
    slow = FakeGpu()
    slow.matmul_seconds = 3.0
    events, _backend = run_fake(tmp_path, [FakeGpu(), slow], [0, 1])
    verdicts = events.verdicts()
    assert verdicts[0]["usable"]
    assert verdict_code(verdicts[1]) == RRS_H1003
    assert verdicts[1]["diagnostic"]["message"] == "The self-test on GPU 1 took longer than 10.0 seconds."
    assert slow.calls.count("matmul float32 16") == 2
    assert "matmul bfloat16 8" not in slow.calls
    assert events.payloads(RUN_METRICS)[1]["values"]["self_test.gpu_seconds"] == pytest.approx(12.0)


def test_the_budget_counts_device_time_only(tmp_path: Path) -> None:
    """Wall time that isn't device time (the copies, the CPU-side compare) never counts: a budget of 0.05 s with
    0.02 s of wall time per matmul but no device time passes."""
    slow_host = FakeGpu()
    slow_host.matmul_seconds = 0.0
    slow_host.forward_seconds = 0.0
    slow_host.matmul_wall_seconds = 0.02
    plan = SelfTestPlan(matrix_sizes=(8, 16), budget_seconds=0.05)
    events, _backend = run_fake(tmp_path, [slow_host], [0], plan)
    assert events.verdicts()[0] == {"gpu_index": 0, "usable": True}


def test_the_warm_up_is_not_timed(tmp_path: Path) -> None:
    """The warm-up runs first, once per dtype at the largest size, and adds nothing to gpu_seconds."""
    gpu = FakeGpu()
    events, _backend = run_fake(tmp_path, [gpu], [0])
    assert gpu.calls[:4] == ["warm_up float32 16", "warm_up bfloat16 16", "warm_up float16 16", "warm_up forward"]
    assert events.payloads(RUN_METRICS)[0]["values"]["self_test.gpu_seconds"] == pytest.approx(13 * FAST_SECONDS)


def test_a_crash_wins_over_a_wrong_result(tmp_path: Path) -> None:
    gpu = FakeGpu()
    gpu.matmul_offset["float32"] = 1.0
    gpu.crash_at = ("float16", 8)
    events, _backend = run_fake(tmp_path, [gpu], [0])
    assert verdict_code(events.verdicts()[0]) == RRS_H1002


def test_over_budget_wins_over_a_wrong_result(tmp_path: Path) -> None:
    gpu = FakeGpu()
    gpu.matmul_offset["float32"] = 1.0
    gpu.matmul_seconds = 6.0
    events, _backend = run_fake(tmp_path, [gpu], [0])
    # The first check is wrong (H1001) and already past the 20 s share (H1003): H1003 decides.
    assert verdict_code(events.verdicts()[0]) == RRS_H1003


def test_a_forward_that_takes_the_gpu_over_its_share_fails_with_h1003(tmp_path: Path) -> None:
    """The matmuls fit the 20 s share; the forward alone takes 25 s."""
    slow_forward = FakeGpu()
    slow_forward.forward_seconds = 25.0
    events, _backend = run_fake(tmp_path, [slow_forward], [0])
    verdict = events.verdicts()[0]
    assert verdict_code(verdict) == RRS_H1003
    assert verdict["diagnostic"]["message"] == "The self-test on GPU 0 took longer than 20.0 seconds."


# ---- A dtype the GPU can't run ----


@pytest.mark.parametrize("marker", UNSUPPORTED_DTYPE_ERRORS)
@pytest.mark.parametrize("dtype_name", ["bfloat16", "float16"])
def test_each_unsupported_dtype_error_leaves_the_dtype_out(
    tmp_path: Path, capsys: pytest.CaptureFixture, marker: str, dtype_name: str
) -> None:
    gpu = FakeGpu()
    gpu.warm_up_errors[dtype_name] = RuntimeError(f'"addmm_cuda" {marker}')
    events, _backend = run_fake(tmp_path, [gpu], [0])
    assert events.verdicts()[0] == {"gpu_index": 0, "usable": True}
    values = events.payloads(RUN_METRICS)[0]["values"]
    assert not any(f".{dtype_name}." in name for name in values)
    assert f"matmul {dtype_name} 8" not in gpu.calls
    assert f"{dtype_name} is not available" in capsys.readouterr().err


def test_a_dtype_torch_says_is_missing_is_left_out_before_any_work(tmp_path: Path) -> None:
    gpu = FakeGpu()
    gpu.unsupported.add("bfloat16")
    events, _backend = run_fake(tmp_path, [gpu], [0])
    assert events.verdicts()[0]["usable"]
    assert not any("bfloat16" in call for call in gpu.calls)


def test_an_unsupported_error_on_a_faulted_device_fails_with_h1002(tmp_path: Path) -> None:
    gpu = FakeGpu()
    gpu.warm_up_errors["bfloat16"] = RuntimeError(f"{UNSUPPORTED_DTYPE_ERRORS[0]}")
    gpu.synchronize_fails = True
    events, _backend = run_fake(tmp_path, [gpu], [0])
    assert verdict_code(events.verdicts()[0]) == RRS_H1002


def test_another_warm_up_error_fails_with_h1002(tmp_path: Path) -> None:
    gpu = FakeGpu()
    gpu.warm_up_errors["float16"] = RuntimeError(OTHER_DEVICE_ERROR)
    events, _backend = run_fake(tmp_path, [gpu], [0])
    verdict = events.verdicts()[0]
    assert verdict_code(verdict) == RRS_H1002
    assert "a float16 16 × 16 matmul" in verdict["diagnostic"]["message"]
    assert not any(call.startswith("matmul") for call in gpu.calls)


def test_an_unsupported_message_in_another_exception_type_fails_with_h1002(tmp_path: Path) -> None:
    gpu = FakeGpu()
    gpu.warm_up_errors["float16"] = ValueError(UNSUPPORTED_DTYPE_ERRORS[1])
    events, _backend = run_fake(tmp_path, [gpu], [0])
    assert verdict_code(events.verdicts()[0]) == RRS_H1002


def test_float32_is_never_left_out(tmp_path: Path) -> None:
    gpu = FakeGpu()
    gpu.warm_up_errors["float32"] = RuntimeError(UNSUPPORTED_DTYPE_ERRORS[2])
    events, _backend = run_fake(tmp_path, [gpu], [0])
    assert verdict_code(events.verdicts()[0]) == RRS_H1002


# ---- Launches, the event order and the run states ----


def test_the_event_order_of_a_first_launch(tmp_path: Path) -> None:
    launch = write_launch(tmp_path, [0, 1])
    exit_code, records = run_under_edge(launch, FakeBackend([FakeGpu(), FakeGpu()]))
    assert exit_code == EXIT_OK
    assert record_types(records) == [
        RUN_STATE_CHANGED,
        SELF_TEST_STARTED,
        RUN_STATE_CHANGED,
        GPU_SELF_TEST_BEGUN,
        RUN_METRICS,
        GPU_SELF_TESTED,
        GPU_SELF_TEST_BEGUN,
        RUN_METRICS,
        GPU_SELF_TESTED,
        RUN_STATE_CHANGED,
    ]
    assert run_states(records) == ["RUN_STATE_PREPARING", "RUN_STATE_RUNNING", "RUN_STATE_COMPLETED"]
    started = records[1].payload.hardware_self_test_started
    assert list(started.gpu_indices) == [0, 1]
    assert started.fingerprint.deterministic
    assert started.fingerprint.seed == SELF_TEST_SEED


def test_each_gpus_begun_record_comes_before_its_first_device_call(tmp_path: Path) -> None:
    """The node's 60 s watchdog for a GPU starts at its begun record, so the record must be written before the
    warm-up touches the device: a hang there then blames that GPU."""
    events = RecordingEvents()
    backend = FakeBackend([FakeGpu(), FakeGpu()], events=events)
    run_self_test(write_launch(tmp_path, [0, 1]), events, JobControl(), backend, SMALL_PLAN)
    assert backend.begun_at_first_call == {0: 1, 1: 2}


def test_another_jobs_started_record_does_not_make_a_follow_up(tmp_path: Path) -> None:
    """Only this job's records count: another job's started record and final state in the same log change nothing,
    so this launch is a first launch with the whole share."""
    launch = write_launch(tmp_path, [0])
    write_other_jobs_records(launch)
    check_launch(launch)
    slow = FakeGpu()
    slow.matmul_seconds = 3.5
    events = RecordingEvents()
    run_self_test(launch, events, JobControl(), FakeBackend([slow]), SMALL_PLAN)
    assert events.types()[:3] == [RUN_STATE_CHANGED, SELF_TEST_STARTED, RUN_STATE_CHANGED]
    # The share is 20 s for this launch's one GPU, not 20 / 3 s from the other job's three.
    message = events.verdicts()[0]["diagnostic"]["message"]
    assert message == "The self-test on GPU 0 took longer than 20.0 seconds."


def write_other_jobs_records(launch) -> None:
    log = EventLogWriter(launch.event_log_path, RUN_ID, OTHER_JOB_ID)
    events = WorkerJobEvents(log, LiveStream(), JobControl(), OTHER_JOB_ID)
    events.emit_durable(SELF_TEST_STARTED, {"gpu_indices": [0, 1, 2]})
    events.emit_durable(RUN_STATE_CHANGED, {"run_state": "RUN_STATE_COMPLETED"})
    log.close()


@pytest.mark.parametrize("final_state", ["RUN_STATE_COMPLETED", "RUN_STATE_CANCELLED", "RUN_STATE_FAILED"])
def test_a_launch_after_a_final_state_is_refused_with_j2001(tmp_path: Path, final_state: str) -> None:
    launch = write_launch(tmp_path, [0])
    log = EventLogWriter(launch.event_log_path, RUN_ID, JOB_ID)
    events = WorkerJobEvents(log, LiveStream(), JobControl(), JOB_ID)
    events.emit_durable(RUN_STATE_CHANGED, {"run_state": "RUN_STATE_PREPARING"})
    events.emit_durable(RUN_STATE_CHANGED, {"run_state": final_state})
    log.close()
    with pytest.raises(WorkerError) as raised:
        check_launch(launch)
    assert raised.value.code == RRS_J2001
    assert final_state in raised.value.message


def test_a_follow_up_without_a_final_state_is_not_refused(tmp_path: Path) -> None:
    """A killed launch leaves the started record and some verdicts but no final state: the next launch goes on."""
    first = write_launch(tmp_path, [0, 1])
    log = EventLogWriter(first.event_log_path, RUN_ID, JOB_ID)
    events = WorkerJobEvents(log, LiveStream(), JobControl(), JOB_ID)
    run_self_test(first, events, JobControl(), FakeBackend([FakeGpu()]), SMALL_PLAN)
    log.close()
    check_launch(write_launch(tmp_path, [1]))


def test_a_failed_gpu_is_a_verdict_not_a_failed_job(tmp_path: Path) -> None:
    gpu = FakeGpu()
    gpu.crash_at = ("float32", 8)
    exit_code, records = run_under_edge(write_launch(tmp_path, [0]), FakeBackend([gpu]))
    assert exit_code == EXIT_OK
    assert run_states(records)[-1] == "RUN_STATE_COMPLETED"


def test_a_follow_up_launch_tests_its_subset_with_the_first_launchs_share(tmp_path: Path) -> None:
    """The first launch on [0, 1, 2] is killed after GPU 1 (here: it stops by itself); the node launches again for
    [2]. The follow-up writes no run state and no second started record, and its share is 20 / 3 s."""
    first = write_launch(tmp_path, [0, 1, 2])
    log = EventLogWriter(first.event_log_path, RUN_ID, JOB_ID)
    events = WorkerJobEvents(log, LiveStream(), JobControl(), JOB_ID)
    run_self_test(first, events, JobControl(), FakeBackend([FakeGpu(), FakeGpu()]), SMALL_PLAN)
    log.close()
    first_count = len(read_log_records(first.event_log_path))

    follow_up = write_launch(tmp_path, [2])
    slow = FakeGpu()
    slow.matmul_seconds = 3.5
    exit_code, records = run_under_edge(follow_up, FakeBackend([slow]))
    assert exit_code == EXIT_OK
    new_records = records[first_count:]
    assert record_types(new_records) == [GPU_SELF_TEST_BEGUN, RUN_METRICS, GPU_SELF_TESTED, RUN_STATE_CHANGED]
    tested = new_records[2].payload.hardware_gpu_self_tested
    assert tested.gpu_index == 2
    assert tested.diagnostic.code == RRS_H1003
    assert "longer than 6.7 seconds" in tested.diagnostic.message
    # 7 s after the first check: over 20 / 3 s (but not over the 20 s a one-GPU launch would have), so it was the
    # last.
    assert [call for call in slow.calls if call.startswith("matmul")] == ["matmul float32 8", "matmul float32 8"]
    assert record_types(records).count(SELF_TEST_STARTED) == 1


def test_an_empty_follow_up_writes_only_completed(tmp_path: Path) -> None:
    first = write_launch(tmp_path, [0])
    log = EventLogWriter(first.event_log_path, RUN_ID, JOB_ID)
    events = WorkerJobEvents(log, LiveStream(), JobControl(), JOB_ID)
    run_self_test(first, events, JobControl(), FakeBackend([FakeGpu()]), SMALL_PLAN)
    log.close()
    first_count = len(read_log_records(first.event_log_path))

    exit_code, records = run_under_edge(write_launch(tmp_path, []), FakeBackend([]))
    assert exit_code == EXIT_OK
    assert record_types(records[first_count:]) == [RUN_STATE_CHANGED]
    assert run_states(records[first_count:]) == ["RUN_STATE_COMPLETED"]


def test_sigterm_records_cancelled_and_exits_75(tmp_path: Path) -> None:
    """A self-test is never resumed: SIGTERM ends the run cancelled, with exit 75 still (contracts 4.4)."""
    control = JobControl()

    def preempt_at_gpu_0(position: int, dtype_name: str, size: int) -> None:
        control.preempt_requested = True

    backend = FakeBackend([FakeGpu(), FakeGpu()], on_matmul=preempt_at_gpu_0)
    exit_code, records = run_under_edge(write_launch(tmp_path, [0, 1]), backend, control)
    assert exit_code == EXIT_PREEMPTED
    assert run_states(records)[-1] == "RUN_STATE_CANCELLED"
    # GPU 0 finishes its checks; GPU 1 is never begun.
    assert record_types(records).count(GPU_SELF_TEST_BEGUN) == 1
    assert record_types(records).count(GPU_SELF_TESTED) == 1


def test_a_cancel_stops_before_the_next_gpu(tmp_path: Path) -> None:
    launch = write_launch(tmp_path, [0, 1])
    control = JobControl()
    events = RecordingEvents()

    def cancel_at_first_matmul(position: int, dtype_name: str, size: int) -> None:
        control.cancel_requested = True

    run_self_test(launch, events, control, FakeBackend([FakeGpu(), FakeGpu()], cancel_at_first_matmul), SMALL_PLAN)
    assert [payload["gpu_index"] for payload in events.payloads(GPU_SELF_TEST_BEGUN)] == [0]


def test_gpus_are_tested_in_the_launchs_order_at_their_visible_position(tmp_path: Path) -> None:
    """The node made the job's GPUs visible in ascending physical order: GPU 5 is position 1 of [2, 5]."""
    gpus = [FakeGpu(), FakeGpu()]
    gpus[1].matmul_offset["float32"] = 1.0
    events, _backend = run_fake(tmp_path, gpus, [5, 2])
    assert [payload["gpu_index"] for payload in events.payloads(GPU_SELF_TEST_BEGUN)] == [5, 2]
    verdicts = events.verdicts()
    assert verdict_code(verdicts[5]) == RRS_H1001
    assert verdicts[2]["usable"]
    assert events.payloads(SELF_TEST_STARTED)[0]["gpu_indices"] == [2, 5]


def test_no_secret_or_path_reaches_a_record(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    """Records only: the crash text goes to stderr.log (the next test), which the node keeps and the support bundle
    reduces to frame lines and exception types."""
    monkeypatch.setenv("RASTAI_JOB_TOKEN", SECRET)
    crashing = FakeGpu()
    crashing.crash_at = ("float32", 16)
    unsupported = FakeGpu()
    unsupported.warm_up_errors["bfloat16"] = RuntimeError(f"{UNSUPPORTED_DTYPE_ERRORS[0]} in {tmp_path}")
    _exit_code, records = run_under_edge(write_launch(tmp_path, [0, 1]), FakeBackend([crashing, unsupported]))
    everything = b"".join(encode_message(record) for record in records)
    assert SECRET.encode() not in everything
    assert b"/home/someone" not in everything
    assert str(tmp_path).encode() not in everything


@pytest.mark.parametrize("where", ["warm_up", "matmul", "forward"])
def test_a_device_error_goes_to_stderr_with_its_traceback(
    tmp_path: Path, capsys: pytest.CaptureFixture, where: str
) -> None:
    """The verdict names only the work; stderr.log gets which GPU and work, then the traceback. What the bundle keeps
    of it (contracts 6.7 rule 6) still says something: the header, frame lines and the exception's type."""
    gpu = FakeGpu()
    if where == "warm_up":
        gpu.warm_up_errors["float16"] = RuntimeError(OTHER_DEVICE_ERROR)
        work = "a float16 16 × 16 matmul"
    elif where == "matmul":
        gpu.crash_at = ("float32", 16)
        work = "a float32 16 × 16 matmul"
    else:
        gpu.forward_crash = RuntimeError(OTHER_DEVICE_ERROR)
        work = "the model forward pass"
    events, _backend = run_fake(tmp_path, [gpu], [0])
    assert verdict_code(events.verdicts()[0]) == RRS_H1002
    lines = capsys.readouterr().err.splitlines()
    start = lines.index(f"GPU 0: {work} raised:")
    assert lines[start + 1] == TRACEBACK_HEADER
    assert any(FRAME_LINE.match(line) for line in lines[start + 2 :])
    exception_lines = [line for line in lines[start + 2 :] if line.startswith("RuntimeError: ")]
    assert len(exception_lines) == 1


# ---- The CPU path, the real backend and the launch checks ----


def test_a_cpu_only_node_writes_started_with_no_gpus_and_completes(tmp_path: Path) -> None:
    exit_code, records = run_under_edge(write_launch(tmp_path, []), FakeBackend([]))
    assert exit_code == EXIT_OK
    assert record_types(records) == [RUN_STATE_CHANGED, SELF_TEST_STARTED, RUN_STATE_CHANGED, RUN_STATE_CHANGED]
    started = records[1].payload.hardware_self_test_started
    assert list(started.gpu_indices) == []
    fingerprint = started.fingerprint
    assert fingerprint.environment_hash == LOCK_HASH
    assert list(fingerprint.gpus) == []
    assert fingerprint.torch_version == torch.__version__
    assert (fingerprint.dtype, fingerprint.attention_kernel, fingerprint.seed) == ("float32", "eager", 20)
    assert fingerprint.deterministic


def test_a_cpu_forward_that_fails_is_j1005(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    def broken_forward(model, tokens):
        raise RuntimeError("no kernel")

    monkeypatch.setattr(doctor_selftest, "run_cpu_forward", broken_forward)
    with pytest.raises(WorkerError) as raised:
        run_self_test(write_launch(tmp_path, []), RecordingEvents(), JobControl(), FakeBackend([]), SMALL_PLAN)
    assert raised.value.code == RRS_J1005


def test_the_real_backend_on_the_cpu_passes(tmp_path: Path) -> None:
    """TorchBackend's code path with the CPU as two GPUs, at the real tolerances."""
    launch = write_launch(tmp_path, [0, 1])
    events = RecordingEvents()
    run_self_test(launch, events, JobControl(), TorchBackend("cpu", 2), SelfTestPlan(matrix_sizes=(64, 256)))
    assert events.verdicts() == {0: {"gpu_index": 0, "usable": True}, 1: {"gpu_index": 1, "usable": True}}
    values = events.payloads(RUN_METRICS)[0]["values"]
    for name, tolerance in TOLERANCE_BY_DTYPE.items():
        assert values[f"self_test.matmul_relative_error.{name}.256"] <= tolerance
    assert values["self_test.forward_relative_error"] == 0.0


def test_arguments_are_refused_with_j2001(tmp_path: Path) -> None:
    launch = write_launch(tmp_path, [0], arguments_json='{"sizes": [64]}')
    with pytest.raises(WorkerError) as raised:
        check_launch(launch)
    assert raised.value.code == RRS_J2001


def test_hsa_override_is_refused_with_j2001(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv(HSA_OVERRIDE_VARIABLE, "10.3.0")
    launch = write_launch(tmp_path, [0])
    with pytest.raises(WorkerError) as raised:
        check_launch(launch)
    assert raised.value.code == RRS_J2001
    monkeypatch.delenv(HSA_OVERRIDE_VARIABLE)
    check_launch(launch)


def test_the_determinism_settings_are_applied(tmp_path: Path) -> None:
    torch.backends.cuda.matmul.allow_tf32 = True
    run_fake(tmp_path, [FakeGpu()], [0])
    assert torch.are_deterministic_algorithms_enabled()
    assert not torch.backends.cuda.matmul.allow_tf32
    assert not torch.backends.cuda.matmul.allow_fp16_reduced_precision_reduction
    assert os.environ[CUBLAS_WORKSPACE_VARIABLE] == ":4096:8"


# ---- The constants against the fixture and contracts 15.10 ----


def test_the_model_config_is_the_fixtures(fixtures_folder: Path) -> None:
    fixture = json.loads((fixtures_folder / FIXTURE_CONFIG).read_text(encoding="utf-8"))
    assert SELF_TEST_MODEL_CONFIG == fixture


def test_the_constants_are_contracts_15_10(repo_root: Path) -> None:
    text = (repo_root / CONTRACTS_FILE).read_text(encoding="utf-8")
    assert MATRIX_SIZES == (64, 1024, 4096)
    assert SELF_TEST_BUDGET_SECONDS == 20
    assert SELF_TEST_SEED == 20
    assert TOLERANCE_BY_DTYPE == {"float32": 1e-4, "bfloat16": 2e-2, "float16": 2e-3}
    assert SELF_TEST_PROMPT_TOKEN_IDS == tuple(range(2, 18))
    for marker in UNSUPPORTED_DTYPE_ERRORS:
        assert marker in text
    for name in ("SELF_TEST_BUDGET_SECONDS", "MATRIX_SIZES", "TOLERANCE_BY_DTYPE", "UNSUPPORTED_DTYPE_ERRORS"):
        assert f"`{name}`" in text


def test_the_inputs_do_not_depend_on_the_run() -> None:
    first = doctor_selftest.make_matmul_cases((8,))
    second = doctor_selftest.make_matmul_cases((8,))
    for first_case, second_case in zip(first, second, strict=True):
        assert torch.equal(first_case.left, second_case.left)
        assert torch.equal(first_case.right, second_case.right)


# ---- The worker process: refusals before the log (exit 2) ----


def run_worker_process(launch, extra_environment: dict[str, str]) -> subprocess.CompletedProcess:
    """`python -m rastai_worker run --job-file <job.json>` as the node spawns it. A refused launch exits before it
    registers, so no node is needed."""
    environment = dict(os.environ, RASTAI_JOB_TOKEN="ab" * 32, **extra_environment)
    if HSA_OVERRIDE_VARIABLE not in extra_environment:
        environment.pop(HSA_OVERRIDE_VARIABLE, None)
    return subprocess.run(
        [sys.executable, "-m", "rastai_worker", "run", "--job-file", str(launch.job_file)],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        env=environment,
        timeout=PROCESS_TIMEOUT_SECONDS,
        check=False,
    )


@pytest.mark.posix_only
@pytest.mark.parametrize(
    ("arguments_json", "extra_environment", "granted_leases"),
    [
        ('{"sizes": [64]}', {}, []),
        ("", {HSA_OVERRIDE_VARIABLE: "10.3.0"}, []),
        ("", {}, [{"gpu_index": 4, "vram_bytes": 1024, "lease_class": "evictable"}]),
    ],
    ids=["arguments", "hsa_override", "bad_lease"],
)
def test_a_refused_launch_exits_2_before_the_log(
    tmp_path: Path, arguments_json: str, extra_environment: dict, granted_leases: list
) -> None:
    launch = write_launch(tmp_path, [0], arguments_json=arguments_json, granted_leases=granted_leases)
    finished = run_worker_process(launch, extra_environment)
    assert finished.returncode == EXIT_BAD_LAUNCH, finished.stderr
    assert finished.stderr.strip().splitlines()[-1].startswith(f"{RRS_J2001}: ")
    assert not launch.event_log_path.exists()


@pytest.mark.posix_only
def test_a_launch_after_the_jobs_end_exits_2_and_writes_nothing(tmp_path: Path) -> None:
    """A last launch that completed, then one more launch (contracts 4.4: never after a final state): the worker
    refuses it before the log opens, and the log keeps its bytes."""
    launch = write_launch(tmp_path, [0])
    exit_code, _records = run_under_edge(launch, FakeBackend([FakeGpu()]))
    assert exit_code == EXIT_OK
    log_bytes = launch.event_log_path.read_bytes()
    finished = run_worker_process(write_launch(tmp_path, []), {})
    assert finished.returncode == EXIT_BAD_LAUNCH, finished.stderr
    assert finished.stderr.strip().splitlines()[-1].startswith(f"{RRS_J2001}: ")
    assert launch.event_log_path.read_bytes() == log_bytes
