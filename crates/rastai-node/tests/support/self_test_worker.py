"""A stand-in GPU for the node's doctor_selftest tests (contracts 4.4; crates/rastai-node/tests/self_test.rs).

It runs the real worker, `rastai_worker run --job-file <job.json>`, with two things changed so a box with no GPU
can test the node's launches, watchdog and verdicts:

- The backend is torch's CPU backend standing in for as many GPUs as the node made visible (CUDA_VISIBLE_DEVICES),
  with the GPUs its script names hanging or crashing the process at their warm-up, after their begun record.
- The matrices are small, so a launch takes about a second instead of minutes of 4096 x 4096 matmuls on a CPU.

Everything else is the real worker: job.json, the event log, Register and Hello, the started, begun and verdict
records, the run states, the exit codes and the refusal after a final state.

The test writes a JSON script and starts this file through a stand-in environment whose `bin/python` runs
`python -I self_test_worker.py --script <script.json> -m rastai_worker run --job-file <job.json>`. Script keys, all
optional:

- "hang_gpus": physical GPU indices whose warm-up never returns (a hung kernel or driver).
- "crash_gpus": physical GPU indices whose warm-up kills the process with SIGSEGV (a crash in a driver).
- "hang_at_start": true to hang before the worker starts, as torch hanging while it enumerates the devices.
- "hang_at_start_once": the same, for the first launch only (a marker file in the run folder remembers it).
- "slow_gpus": physical GPU indices whose warm-up takes "slow_seconds" (default 3) longer, once per GPU: a slow but
  healthy GPU.

The launch record is written first, before `rastai_worker` and torch are imported (seconds on a loaded machine), so a
test's short start clock can never kill a launch before it is counted.

Each launch appends one JSON line to `self-test-worker-record.jsonl` in the run folder: its pid and the GPUs its
job.json names, so the test can see how many launches ran and with which GPUs.
"""

import json
import os
import signal
import sys
import time
from pathlib import Path

RECORD_FILE = "self-test-worker-record.jsonl"
STARTED_ONCE_FILE = "self-test-worker-started-once"
VISIBLE_DEVICES_VARIABLE = "CUDA_VISIBLE_DEVICES"
# Long enough that only the node's watchdog ends it.
HANG_SECONDS = 3600
DEFAULT_SLOW_SECONDS = 3
TEST_MATRIX_SIZES = (8,)
SCRIPT_FLAG = "--script"
JOB_FILE_FLAG = "--job-file"


def parse_arguments(argv: list[str]) -> tuple[Path, list[str]]:
    """The script's path, and the worker's own arguments after it."""
    if len(argv) < 3 or argv[1] != SCRIPT_FLAG:
        raise SystemExit("usage: self_test_worker.py --script <script.json> -m rastai_worker run --job-file <job.json>")
    worker_arguments = [argument for argument in argv[3:] if argument not in ("-m", "rastai_worker")]
    return Path(argv[2]), worker_arguments


def job_file_path(worker_arguments: list[str]) -> Path:
    return Path(worker_arguments[worker_arguments.index(JOB_FILE_FLAG) + 1])


def visible_physical_indices() -> list[int]:
    text = os.environ.get(VISIBLE_DEVICES_VARIABLE, "")
    return sorted(int(part) for part in text.split(",") if part.strip())


def record_launch(run_folder: Path, gpu_indices: list[int]) -> None:
    entry = {"pid": os.getpid(), "gpu_indices": gpu_indices}
    with (run_folder / RECORD_FILE).open("a", encoding="utf-8") as record:
        record.write(json.dumps(entry) + "\n")


def should_hang_at_start(script: dict, run_folder: Path) -> bool:
    if script.get("hang_at_start", False):
        return True
    if not script.get("hang_at_start_once", False):
        return False
    marker = run_folder / STARTED_ONCE_FILE
    if marker.exists():
        return False
    marker.write_text("1", encoding="utf-8")
    return True


def scripted_backend_class():
    """The CPU as the visible GPUs, with the scripted GPUs hanging, crashing or slow at their warm-up. Made here, after
    the launch record, because its base class imports torch."""
    from rastai_worker.jobs.self_test_backend import DEVICE_TYPE_CPU, TorchBackend

    class ScriptedBackend(TorchBackend):
        def __init__(self, script: dict, physical_indices: list[int]) -> None:
            super().__init__(device_type=DEVICE_TYPE_CPU, cpu_device_count=len(physical_indices))
            self.script = script
            self.physical_indices = physical_indices
            self.slowed = set()

        def warm_up_matmul(self, position: int, left, right) -> None:
            physical_index = self.physical_indices[position]
            if physical_index in self.script.get("hang_gpus", []):
                time.sleep(HANG_SECONDS)
            if physical_index in self.script.get("crash_gpus", []):
                os.kill(os.getpid(), signal.SIGSEGV)
            # Once per GPU: its warm-up runs one matmul per dtype.
            if physical_index in self.script.get("slow_gpus", []) and physical_index not in self.slowed:
                self.slowed.add(physical_index)
                time.sleep(self.script.get("slow_seconds", DEFAULT_SLOW_SECONDS))
            super().warm_up_matmul(position, left, right)

    return ScriptedBackend


def install_stand_ins(script: dict, doctor_selftest) -> None:
    physical_indices = visible_physical_indices()
    backend_class = scripted_backend_class()
    plan = doctor_selftest.SelfTestPlan(matrix_sizes=TEST_MATRIX_SIZES)
    doctor_selftest.TorchBackend = lambda: backend_class(script, physical_indices)
    doctor_selftest.SelfTestPlan = lambda: plan


def main(argv: list[str]) -> int:
    script_path, worker_arguments = parse_arguments(argv)
    script = json.loads(script_path.read_text(encoding="utf-8"))
    launch = json.loads(job_file_path(worker_arguments).read_text(encoding="utf-8"))
    run_folder = Path(launch["run_folder"])
    gpu_indices = list(launch["job_spec"].get("resources", {}).get("gpu_indices", []))
    record_launch(run_folder, gpu_indices)
    if should_hang_at_start(script, run_folder):
        time.sleep(HANG_SECONDS)
    # The worker and torch only now, after the launch record (see the top).
    from rastai_worker import __main__ as worker_main
    from rastai_worker.jobs import doctor_selftest

    install_stand_ins(script, doctor_selftest)
    return worker_main.main(worker_arguments)


if __name__ == "__main__":
    sys.exit(main(sys.argv))
