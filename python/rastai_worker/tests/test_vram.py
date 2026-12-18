"""vram.py: job.json's granted leases applied as allocator caps (contracts 8.4 and 9.4).

There is no GPU here: a fake torch.cuda records the caps. An empty list touches no device; a bad entry is RRS-J2001;
a cap that can't be set is RRS-H3008.
"""

import json
from dataclasses import dataclass
from pathlib import Path

import pytest
from rastai_plugin.catalog.generated import RRS_H3008, RRS_J2001
from rastai_worker.errors import WorkerError
from rastai_worker.job_file import read_job_file
from rastai_worker.vram import VramLease, apply_vram_lease, check_vram_leases

JOB_ID = "job_01JA2B3C4D5E6F7G8H9J0K1M2A"
RUN_ID = "run_01JA2B3C4D5E6F7G8H9J0K1M2B"
GIB = 1024**3


@dataclass
class FakeProperties:
    total_memory: int


class FakeCuda:
    def __init__(self, memories: list[int], failing: bool = False) -> None:
        self.memories = memories
        self.failing = failing
        self.caps: list[tuple[float, int]] = []

    def is_available(self) -> bool:
        return bool(self.memories)

    def device_count(self) -> int:
        return len(self.memories)

    def get_device_properties(self, position: int) -> FakeProperties:
        return FakeProperties(self.memories[position])

    def set_per_process_memory_fraction(self, fraction: float, position: int) -> None:
        if self.failing:
            raise RuntimeError("CUDA error: invalid device ordinal")
        self.caps.append((fraction, position))


class NoCuda:
    """Any call fails the test: a job without a lease must touch no device."""

    def __getattr__(self, name: str):
        raise AssertionError(f"torch.cuda.{name} was used")


def write_launch(folder: Path, gpu_indices: list[int], leases: list):
    fields = {
        "job_id": JOB_ID,
        "run_id": RUN_ID,
        "job_spec": {
            "job_id": JOB_ID,
            "run_id": RUN_ID,
            "kind": "JOB_KIND_TRAIN",
            "resources": {"gpu_indices": gpu_indices},
        },
        "job_socket_path": "unused.sock",
        "worker_host_socket_path": "unused.sock",
        "run_folder": str(folder),
        "granted_leases": leases,
    }
    job_file = folder / "job.json"
    job_file.write_text(json.dumps(fields), encoding="utf-8")
    return read_job_file(job_file)


def lease(gpu_index: object, vram_bytes: object, lease_class: object = "evictable") -> dict:
    return {"gpu_index": gpu_index, "vram_bytes": vram_bytes, "lease_class": lease_class}


def test_no_lease_does_nothing(tmp_path: Path) -> None:
    apply_vram_lease(write_launch(tmp_path, [0], []), NoCuda())
    apply_vram_lease(write_launch(tmp_path, [], []), NoCuda())


def test_each_lease_caps_its_visible_device(tmp_path: Path) -> None:
    """GPU 7 is position 1 of the sorted [7, 2]."""
    cuda = FakeCuda([8 * GIB, 16 * GIB])
    launch = write_launch(tmp_path, [7, 2], [lease(7, 4 * GIB), lease(2, 2 * GIB, "pinned")])
    apply_vram_lease(launch, cuda)
    assert cuda.caps == [(0.25, 1), (0.25, 0)]
    assert check_vram_leases(launch) == [VramLease(7, 1, 4 * GIB), VramLease(2, 0, 2 * GIB)]


def test_a_lease_larger_than_the_device_caps_at_one(tmp_path: Path) -> None:
    cuda = FakeCuda([8 * GIB])
    apply_vram_lease(write_launch(tmp_path, [0], [lease(0, 10 * GIB)]), cuda)
    assert cuda.caps == [(1.0, 0)]


def test_a_cap_that_cannot_be_set_is_h3008(tmp_path: Path) -> None:
    launch = write_launch(tmp_path, [0], [lease(0, GIB)])
    with pytest.raises(WorkerError) as raised:
        apply_vram_lease(launch, FakeCuda([8 * GIB], failing=True))
    assert raised.value.code == RRS_H3008
    assert raised.value.message.startswith("The GPU memory limit for GPU 0 could not be applied: RuntimeError")


def test_a_lease_on_a_device_torch_does_not_see_is_h3008(tmp_path: Path) -> None:
    launch = write_launch(tmp_path, [0, 1], [lease(1, GIB)])
    with pytest.raises(WorkerError) as raised:
        apply_vram_lease(launch, FakeCuda([8 * GIB]))
    assert raised.value.code == RRS_H3008
    with pytest.raises(WorkerError) as raised:
        apply_vram_lease(launch, FakeCuda([]))
    assert raised.value.code == RRS_H3008


@pytest.mark.parametrize(
    "entry",
    [
        lease(3, GIB),
        lease(True, GIB),
        lease(0.0, GIB),
        lease(0, 0),
        lease(0, -1),
        lease(0, 1.5),
        lease(0, GIB, "borrowed"),
        {"gpu_index": 0, "vram_bytes": GIB},
        dict(lease(0, GIB), extra=1),
        [0, GIB, "evictable"],
    ],
)
def test_a_bad_entry_is_j2001(tmp_path: Path, entry: object) -> None:
    launch = write_launch(tmp_path, [0], [entry])
    with pytest.raises(WorkerError) as raised:
        check_vram_leases(launch)
    assert raised.value.code == RRS_J2001


def test_two_leases_on_one_gpu_are_j2001(tmp_path: Path) -> None:
    launch = write_launch(tmp_path, [0], [lease(0, GIB), lease(0, GIB)])
    with pytest.raises(WorkerError) as raised:
        check_vram_leases(launch)
    assert raised.value.code == RRS_J2001
