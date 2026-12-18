"""The job's VRAM lease, applied in the worker (contracts 8.4 "`granted_leases[]` and how the worker applies them",
9.4; python layout 7.1).

The node writes job.json's `granted_leases`, one `{gpu_index, vram_bytes, lease_class}` per leased GPU, and the
worker caps PyTorch's caching allocator on each leased device to the lease:
`set_per_process_memory_fraction(min(1.0, vram_bytes / total_memory), device)`. The cap doesn't cover the CUDA
context, cuBLAS workspaces or memory another library allocates outside the allocator; the node's over-lease check
(RRS-H3005) watches those.

Two steps, at two points of the start (launch.py):
- `check_vram_leases` before the event log opens: an entry that can't be a lease of this job is a bad launch,
  RRS-J2001, exit 2.
- `apply_vram_lease` under the edge, before the job's entry: a cap that can't be set fails the job closed,
  RRS-H3008, exit 1, before its first GPU allocation. A job that ran without its limit could push another lease's
  holder out of memory.

An empty list does nothing and touches no device: every M2 job and every CPU job has no lease.
"""

from dataclasses import dataclass

from rastai_plugin.catalog.generated import RRS_H3008, RRS_J2001

from rastai_worker.errors import WorkerError
from rastai_worker.job_file import WorkerLaunch

LEASE_CLASSES = ("evictable", "pinned")
GPU_INDEX_FIELD = "gpu_index"
VRAM_BYTES_FIELD = "vram_bytes"
LEASE_CLASS_FIELD = "lease_class"
LEASE_FIELDS = (GPU_INDEX_FIELD, VRAM_BYTES_FIELD, LEASE_CLASS_FIELD)
MAX_FRACTION = 1.0


@dataclass(frozen=True)
class VramLease:
    """One checked lease: the GPU's position among the visible devices, and how much of it the job may hold."""

    gpu_index: int
    visible_position: int
    vram_bytes: int


def check_vram_leases(launch: WorkerLaunch) -> list[VramLease]:
    """The job's leases, each mapped to its visible device. Anything that can't be one is RRS-J2001."""
    physical_indices = sorted(launch.job_spec.resources.gpu_indices)
    leases = []
    seen = set()
    for entry in launch.granted_leases:
        lease = checked_lease(launch, entry, physical_indices)
        if lease.gpu_index in seen:
            raise lease_error(launch, f"GPU {lease.gpu_index} has two leases")
        seen.add(lease.gpu_index)
        leases.append(lease)
    return leases


def checked_lease(launch: WorkerLaunch, entry: object, physical_indices: list[int]) -> VramLease:
    if not isinstance(entry, dict) or sorted(entry) != sorted(LEASE_FIELDS):
        raise lease_error(launch, f"a granted lease isn't {{{', '.join(LEASE_FIELDS)}}}")
    gpu_index = entry[GPU_INDEX_FIELD]
    vram_bytes = entry[VRAM_BYTES_FIELD]
    if not is_whole_number(gpu_index) or gpu_index not in physical_indices:
        raise lease_error(launch, f"a lease names GPU {gpu_index!r}, which isn't one of the job's GPUs")
    if not is_whole_number(vram_bytes) or vram_bytes <= 0:
        raise lease_error(launch, f"the lease on GPU {gpu_index} holds {vram_bytes!r} bytes")
    if entry[LEASE_CLASS_FIELD] not in LEASE_CLASSES:
        raise lease_error(launch, f"the lease on GPU {gpu_index} has the class {entry[LEASE_CLASS_FIELD]!r}")
    return VramLease(gpu_index, physical_indices.index(gpu_index), vram_bytes)


def is_whole_number(value: object) -> bool:
    # A JSON true is a Python int too, and never a GPU index or a size.
    return isinstance(value, int) and not isinstance(value, bool)


def apply_vram_lease(launch: WorkerLaunch, cuda: object = None) -> None:
    """Caps the allocator on each leased device. `cuda` is torch.cuda unless a test stands in for it. A cap that
    can't be set is RRS-H3008."""
    leases = check_vram_leases(launch)
    if not leases:
        return
    if cuda is None:
        import torch  # noqa: PLC0415 - a job with no lease, every M2 job, never pays for importing torch here

        cuda = torch.cuda
    for lease in leases:
        set_memory_fraction(cuda, lease)


def set_memory_fraction(cuda: object, lease: VramLease) -> None:
    if not cuda.is_available() or lease.visible_position >= cuda.device_count():
        raise cap_error(lease, "PyTorch sees no such device")
    try:
        total_memory = cuda.get_device_properties(lease.visible_position).total_memory
        fraction = min(MAX_FRACTION, lease.vram_bytes / total_memory)
        cuda.set_per_process_memory_fraction(fraction, lease.visible_position)
    except Exception as error:  # noqa: BLE001 - whatever stops the cap, the job must not run without it
        raise cap_error(lease, f"{type(error).__name__}: {error}") from error


def cap_error(lease: VramLease, reason: str) -> WorkerError:
    message = f"The GPU memory limit for GPU {lease.gpu_index} could not be applied: {reason}."
    return WorkerError(RRS_H3008, message)


def lease_error(launch: WorkerLaunch, reason: str) -> WorkerError:
    return WorkerError(RRS_J2001, f"job {launch.job_id} can't run in this worker: {reason}")
