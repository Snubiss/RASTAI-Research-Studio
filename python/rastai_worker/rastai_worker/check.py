"""`python -I -m rastai_worker check`: the node's environment check (contracts 15.2; python layout 7.1; node 7.6).

The node runs it right after `uv sync` and writes the environment's `.rastai-ready` marker only if it exits 0. It takes
no job file and opens no socket. It prints exactly one JSON line on stdout and nothing else, which the node reads
strictly:

- success, exit 0: `format_version`, `python_version`, `torch_version`, `backend` (`cpu`, `cuda` or `rocm`, what torch
  was built for), `backend_version` (the CUDA or HIP version, empty on CPU) and `visible_devices` (the names of the
  GPUs torch sees, in index order);
- failure, exit 1: `format_version` and `error`, the reason in one line.

Importing torch is the check: a wheel that doesn't match the machine fails here, not in the user's first job. Whether a
CUDA or ROCm environment sees a GPU is the node's decision, from `backend` and `visible_devices`; the numerical
self-test is the separate `doctor_selftest` job.
"""

import json
import platform
import sys
from typing import TextIO

CHECK_FORMAT_VERSION = 1
EXIT_OK = 0
EXIT_FAILED = 1
BACKEND_CPU = "cpu"
BACKEND_CUDA = "cuda"
BACKEND_ROCM = "rocm"
# The node refuses longer values, so the check never prints one: an exception's text can be long.
MAX_TEXT_CHARACTERS = 200
MAX_DEVICES = 64


def run_check(output: TextIO = sys.stdout) -> int:
    """Imports torch, prints the check line and returns the exit code."""
    try:
        line = check_line()
    except Exception as error:  # noqa: BLE001 - any failure to import or query torch is the check's answer
        reason = f"{type(error).__name__}: {error}"
        print(json.dumps(failure_line(reason)), file=output)
        return EXIT_FAILED
    print(json.dumps(line), file=output)
    return EXIT_OK


def check_line() -> dict:
    """What torch reports about itself and the GPUs it sees."""
    import torch  # noqa: PLC0415 - imported here so that a broken torch is a failure line, not a crash

    backend, backend_version = torch_backend(torch)
    return {
        "format_version": CHECK_FORMAT_VERSION,
        "python_version": platform.python_version(),
        "torch_version": bounded(str(torch.__version__)),
        "backend": backend,
        "backend_version": bounded(backend_version),
        "visible_devices": visible_devices(torch, backend),
    }


def torch_backend(torch) -> tuple[str, str]:
    """The backend torch was built for and its runtime version. A ROCm build also answers torch.cuda calls, so HIP is
    asked first."""
    hip_version = getattr(torch.version, "hip", None)
    if hip_version:
        return BACKEND_ROCM, str(hip_version)
    cuda_version = getattr(torch.version, "cuda", None)
    if cuda_version:
        return BACKEND_CUDA, str(cuda_version)
    return BACKEND_CPU, ""


def visible_devices(torch, backend: str) -> list[str]:
    """The names of the GPUs torch sees, in index order; none for a CPU build or when no GPU is usable."""
    if backend == BACKEND_CPU or not torch.cuda.is_available():
        return []
    count = min(torch.cuda.device_count(), MAX_DEVICES)
    return [bounded(torch.cuda.get_device_name(index)) for index in range(count)]


def failure_line(reason: str) -> dict:
    return {"format_version": CHECK_FORMAT_VERSION, "error": bounded(one_line(reason))}


def one_line(text: str) -> str:
    return " ".join(text.split())


def bounded(text: str) -> str:
    return text[:MAX_TEXT_CHARACTERS]
