"""The environment check (check.py; contracts 15.2; python layout 7.1): exactly one JSON line with exactly the keys the
node reads, on the CPU build this suite runs in, and a failure line with exit 1 when torch can't be imported.
"""

import io
import json
import subprocess
import sys

import pytest
from rastai_plugin.catalog.generated import RRS_J2001
from rastai_worker.arguments import MODE_CHECK, parse_arguments
from rastai_worker.check import (
    EXIT_FAILED,
    EXIT_OK,
    MAX_TEXT_CHARACTERS,
    failure_line,
    run_check,
    torch_backend,
)
from rastai_worker.errors import WorkerError

# The keys the node accepts in a success line, and in a failure line (contracts 15.2), and no others.
SUCCESS_KEYS = {"format_version", "python_version", "torch_version", "backend", "backend_version", "visible_devices"}
FAILURE_KEYS = {"format_version", "error"}


def one_printed_line(output: io.StringIO) -> dict:
    lines = output.getvalue().splitlines()
    assert len(lines) == 1, lines
    return json.loads(lines[0])


def test_the_check_prints_one_line_with_the_torch_version_backend_and_devices_on_cpu() -> None:
    output = io.StringIO()
    exit_code = run_check(output)
    line = one_printed_line(output)
    assert exit_code == EXIT_OK
    assert set(line) == SUCCESS_KEYS
    assert line["format_version"] == 1
    assert line["python_version"].startswith("3.12.")
    assert line["torch_version"].endswith("+cpu")
    assert line["backend"] == "cpu"
    assert line["backend_version"] == ""
    assert line["visible_devices"] == []


def test_a_torch_that_fails_to_import_is_one_failure_line_and_exit_1(monkeypatch: pytest.MonkeyPatch) -> None:
    # None in sys.modules makes `import torch` raise ImportError, as a broken wheel would.
    monkeypatch.setitem(sys.modules, "torch", None)
    output = io.StringIO()
    exit_code = run_check(output)
    line = one_printed_line(output)
    assert exit_code == EXIT_FAILED
    assert set(line) == FAILURE_KEYS
    assert line["error"].startswith("ModuleNotFoundError")


def test_a_failure_reason_is_one_bounded_line() -> None:
    line = failure_line("first line\nsecond\tline " + "x" * 1000)
    assert "\n" not in line["error"]
    assert line["error"].startswith("first line second line")
    assert len(line["error"]) == MAX_TEXT_CHARACTERS


class FakeVersion:
    def __init__(self, cuda: str | None, hip: str | None) -> None:
        self.cuda = cuda
        self.hip = hip


class FakeTorch:
    def __init__(self, cuda: str | None, hip: str | None) -> None:
        self.version = FakeVersion(cuda, hip)


def test_a_rocm_build_reads_as_rocm_even_though_it_answers_cuda_calls() -> None:
    assert torch_backend(FakeTorch(cuda=None, hip="7.14.0")) == ("rocm", "7.14.0")
    assert torch_backend(FakeTorch(cuda="13.0", hip=None)) == ("cuda", "13.0")
    assert torch_backend(FakeTorch(cuda=None, hip=None)) == ("cpu", "")


def test_check_takes_no_options() -> None:
    assert parse_arguments(["check"]).mode == MODE_CHECK
    assert parse_arguments(["check"]).job_file is None
    with pytest.raises(WorkerError) as raised:
        parse_arguments(["check", "--job-file", "job.json"])
    assert raised.value.code == RRS_J2001


@pytest.mark.posix_only
def test_the_process_prints_only_the_check_line_on_stdout() -> None:
    """As the node runs it: `python -I -m rastai_worker check`, stdout read whole."""
    finished = subprocess.run(
        [sys.executable, "-I", "-m", "rastai_worker", "check"], capture_output=True, text=True, check=False
    )
    assert finished.returncode == EXIT_OK, finished.stderr
    lines = finished.stdout.splitlines()
    assert len(lines) == 1, finished.stdout
    assert set(json.loads(lines[0])) == SUCCESS_KEYS
