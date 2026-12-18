"""hardware_fingerprint.py: every HardwareFingerprint field from its source (contracts 4.1, "Where
`HardwareFingerprint` comes from").

The CPU test is exact, as the contract asks: a job.json with an environment_lock_hash, a quantization and a seed must
give each field its value in the table's last column. The GPU fields come from a fake torch.cuda, since there is no
GPU here; the CUDA and ROCm architecture names are checked with torch.version patched.
"""

import json
from dataclasses import dataclass
from pathlib import Path

import pytest
import torch
from rastai_worker.hardware_fingerprint import ComputeSettings, hardware_fingerprint
from rastai_worker.job_file import read_job_file

LOCK_HASH = "blake3:" + "5a" * 32
DRIVER_VERSION = "560.35.03"
JOB_ID = "job_01JA2B3C4D5E6F7G8H9J0K1M2A"
RUN_ID = "run_01JA2B3C4D5E6F7G8H9J0K1M2B"
SETTINGS = ComputeSettings(dtype=torch.bfloat16, quantization="int8", attention_kernel="eager", seed=20)
GIB = 1024**3


@pytest.fixture(autouse=True)
def keep_deterministic_mode():
    deterministic = torch.are_deterministic_algorithms_enabled()
    yield
    torch.use_deterministic_algorithms(deterministic)


@dataclass
class FakeProperties:
    name: str
    major: int
    minor: int
    total_memory: int
    gcnArchName: str = ""  # noqa: N815 - torch's attribute name


class FakeCuda:
    def __init__(self, devices: list[FakeProperties]) -> None:
        self.devices = devices

    def is_available(self) -> bool:
        return bool(self.devices)

    def device_count(self) -> int:
        return len(self.devices)

    def get_device_properties(self, position: int) -> FakeProperties:
        return self.devices[position]


def write_launch(folder: Path, gpu_indices: list[int], hardware_profile: dict):
    fields = {
        "job_id": JOB_ID,
        "run_id": RUN_ID,
        "job_spec": {
            "job_id": JOB_ID,
            "run_id": RUN_ID,
            "kind": "JOB_KIND_DOCTOR_SELFTEST",
            "resources": {"gpu_indices": gpu_indices},
        },
        "job_socket_path": "unused.sock",
        "worker_host_socket_path": "unused.sock",
        "run_folder": str(folder),
        "environment_lock_hash": LOCK_HASH,
        "hardware_profile": hardware_profile,
    }
    job_file = folder / "job.json"
    job_file.write_text(json.dumps(fields), encoding="utf-8")
    return read_job_file(job_file)


def test_every_field_on_a_cpu_worker(tmp_path: Path) -> None:
    torch.use_deterministic_algorithms(True)
    launch = write_launch(tmp_path, [], {})
    fingerprint = hardware_fingerprint(launch, SETTINGS, FakeCuda([]))
    assert fingerprint == {
        "environment_hash": LOCK_HASH,
        "gpus": [],
        "driver_version": "",
        "backend_version": "",
        "torch_version": torch.__version__,
        "dtype": "bfloat16",
        "quantization": "int8",
        "attention_kernel": "eager",
        "seed": 20,
        "deterministic": True,
    }
    assert torch.__version__


def test_the_real_torch_on_this_cpu_build(tmp_path: Path) -> None:
    """This environment's torch is a CPU build: no GPU, no CUDA or HIP version."""
    if torch.cuda.is_available():
        pytest.skip("this machine has a GPU")
    fingerprint = hardware_fingerprint(write_launch(tmp_path, [], {}), SETTINGS)
    assert fingerprint["gpus"] == []
    assert fingerprint["backend_version"] == (torch.version.cuda or torch.version.hip or "")


def test_deterministic_follows_torch(tmp_path: Path) -> None:
    torch.use_deterministic_algorithms(False)
    fingerprint = hardware_fingerprint(write_launch(tmp_path, [], {}), SETTINGS, FakeCuda([]))
    assert fingerprint["deterministic"] is False


def test_cuda_gpus_in_visible_order(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(torch.version, "cuda", "12.8")
    monkeypatch.setattr(torch.version, "hip", None)
    devices = [FakeProperties("RTX 3090", 8, 6, 24 * GIB), FakeProperties("RTX 5090", 12, 0, 32 * GIB)]
    launch = write_launch(tmp_path, [6, 3], {"driver_version": DRIVER_VERSION, "gpus": []})
    fingerprint = hardware_fingerprint(launch, SETTINGS, FakeCuda(devices))
    assert fingerprint["gpus"] == [
        {
            "index": 3,
            "name": "RTX 3090",
            "architecture": "sm_86",
            "vram_bytes": 24 * GIB,
            "vendor": "nvidia",
            "driver_version": DRIVER_VERSION,
        },
        {
            "index": 6,
            "name": "RTX 5090",
            "architecture": "sm_120",
            "vram_bytes": 32 * GIB,
            "vendor": "nvidia",
            "driver_version": DRIVER_VERSION,
        },
    ]
    assert fingerprint["driver_version"] == DRIVER_VERSION
    assert fingerprint["backend_version"] == "12.8"


def test_rocm_architecture_drops_the_feature_flags(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(torch.version, "cuda", None)
    monkeypatch.setattr(torch.version, "hip", "6.4.43482")
    devices = [FakeProperties("AMD Instinct MI210", 9, 0, 64 * GIB, "gfx90a:sramecc+:xnack-")]
    launch = write_launch(tmp_path, [0], {"driver_version": "6.10.5"})
    fingerprint = hardware_fingerprint(launch, SETTINGS, FakeCuda(devices))
    assert fingerprint["gpus"][0]["architecture"] == "gfx90a"
    assert fingerprint["gpus"][0]["vendor"] == "amd"
    assert fingerprint["backend_version"] == "6.4.43482"


def test_a_driver_version_that_is_not_text_is_empty(tmp_path: Path) -> None:
    fingerprint = hardware_fingerprint(write_launch(tmp_path, [], {"driver_version": 560}), SETTINGS, FakeCuda([]))
    assert fingerprint["driver_version"] == ""
