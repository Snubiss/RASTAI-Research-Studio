"""A model folder's weight files: one `model.safetensors`, or the shards a `model.safetensors.index.json` names
(layout python.md sections 2.1 and 2.2), the layout Hugging Face repositories use.

The index comes from a download, so it is untrusted input, and this module is its parser: Python's json reads the
text, and everything after that is checked here before any path is opened. The index must be a JSON object, at most
MAX_INDEX_BYTES, whose `weight_map` maps each tensor name to a shard: a plain file name ending in `.safetensors`, never
a path, so no index can reach a file outside its folder (is_plain_shard_name also refuses names that differ across
platforms or read as something else), naming at most MAX_SHARD_COUNT shards. A repeated key is refused, because json
would keep only the last one and a tensor could quietly move to another shard. All of that is RRS-M2006. Then the
index must agree with the shards, each opened through SafetensorsFile, whose header the wheel checks: every shard it
names exists and opens, every tensor it lists is in its shard, and every tensor of a shard is listed for that shard,
so a tensor in two shards is refused too (RRS-M2007). A shard whose header the wheel refuses keeps its RRS-E60xx code.
A shard may be a symbolic link, as every file of a Hugging Face snapshot is (into `../../blobs/`); where a link may
point is the owner's open question (docs/security/threat-model.md). tests/test_loading.py holds the seeded mutation
test of this parser (ADR-0037, contracts 12.5).

A folder with neither file is RRS-M2005 when it holds pickle weights (`.bin`, `.pt`, ...), which are never loaded
(ADR-0024), and RRS-M2001 otherwise.

`write_weight_files` writes the same layout: one file when the weights fit in one shard, else numbered shards and the
index, which is written last and atomically, so a reader never finds an index whose shards aren't all there.
"""

import json
import os
import unicodedata
from pathlib import Path

import torch
from rastai_plugin.catalog.generated import RRS_M2001, RRS_M2005, RRS_M2006, RRS_M2007

from rastai_models.errors import ModelError, shown_path, shown_text
from rastai_models.io.safetensors_reader import SafetensorsFile
from rastai_models.io.safetensors_writer import PARTIAL_SUFFIX, sync_folder, write_safetensors

SINGLE_FILE_NAME = "model.safetensors"
INDEX_FILE_NAME = "model.safetensors.index.json"
WEIGHT_MAP_KEY = "weight_map"
INDEX_METADATA_KEY = "metadata"
TOTAL_SIZE_KEY = "total_size"
SHARD_SUFFIX = ".safetensors"
# The largest index read. The biggest public indexes (DeepSeek-V3, about 90,000 tensors) are under 10 MiB.
MAX_INDEX_BYTES = 64 * 1024 * 1024
# Weight files in pickle formats: refused, never opened (ADR-0024).
PICKLE_SUFFIXES = (".bin", ".pt", ".pth", ".ckpt", ".pkl", ".pickle")
# Hugging Face's shard names: model-00001-of-00003.safetensors.
SHARD_NAME_FORMAT = "model-{number:05d}-of-{count:05d}.safetensors"
# The separators a shard name may not hold: on any platform, a name with one is a path.
PATH_SEPARATORS = ("/", "\\")
NOT_PLAIN_NAMES = ("", ".", "..")
INDEX_INDENT = 2
# The longest file name Linux, macOS and Windows file systems take; a longer one can't be a shard on disk.
MAX_SHARD_NAME_BYTES = 255
# The most shards an index may name. Every shard stays open (memory-mapped) while the model binds, so each costs a
# file handle: 512 is under Linux's default soft limit of 1024 with room for the process's own, and above the largest
# public checkpoints (Llama 3.1 405B has 191 shards, DeepSeek-V3 163). macOS's default soft limit is 256, so there a
# checkpoint with more shards than that fails to open a shard, which is RRS-M2007 with the operating system's reason.
MAX_SHARD_COUNT = 512
# Unicode categories a shard name may not hold: control characters (Cc), format characters (Cf: the bidi overrides
# that make a name read backwards, zero-width characters) and lone surrogates (Cs), which no file system stores.
REFUSED_CHARACTER_CATEGORIES = ("Cc", "Cf", "Cs")
# Names Windows keeps for devices, whatever their extension and case: `nul.safetensors` opens the null device.
# Windows also reserves COM and LPT with a superscript 1, 2 or 3.
SUPERSCRIPT_DIGITS = ("\u00b9", "\u00b2", "\u00b3")
WINDOWS_DEVICE_NAMES = (
    {"CON", "PRN", "AUX", "NUL"}
    | {f"COM{number}" for number in range(1, 10)}
    | {f"LPT{number}" for number in range(1, 10)}
    | {f"COM{digit}" for digit in SUPERSCRIPT_DIGITS}
    | {f"LPT{digit}" for digit in SUPERSCRIPT_DIGITS}
)
# Windows drops trailing spaces and dots from a name, and leading ones hide or disguise it.
TRIMMED_EDGE_CHARACTERS = (" ", ".")
# The prefix of the shard names write_weight_files writes, used to refuse a folder that already holds some.
SHARD_NAME_PREFIX = "model-"


def open_weight_files(model_folder: str | Path) -> list[SafetensorsFile]:
    """The weight files of `model_folder`, opened and checked: `model.safetensors`, or the shards of
    `model.safetensors.index.json` in name order. The caller closes them (close_weight_files)."""
    folder = Path(model_folder)
    single_file = folder / SINGLE_FILE_NAME
    if single_file.is_file():
        return [SafetensorsFile(single_file)]
    index_file = folder / INDEX_FILE_NAME
    if index_file.is_file():
        return open_sharded_weights(folder, index_file)
    raise missing_weights_error(folder)


def close_weight_files(weight_files: list[SafetensorsFile]) -> None:
    for weight_file in weight_files:
        weight_file.close()


def missing_weights_error(folder: Path) -> ModelError:
    """RRS-M2005 for a folder whose only weights are pickle files, RRS-M2001 for one with none."""
    pickle_names = []
    if folder.is_dir():
        pickle_names = sorted(path.name for path in folder.iterdir() if path.suffix in PICKLE_SUFFIXES)
    if pickle_names:
        shown_names = ", ".join(shown_path(name) for name in pickle_names)
        message = f"The weights of {shown_path(folder)} exist only in pickle format ({shown_names}); they are refused."
        return ModelError(RRS_M2005, message)
    shown_folder = shown_path(folder)
    message = f"The weights of {shown_folder} are not there: it has neither {SINGLE_FILE_NAME} nor {INDEX_FILE_NAME}."
    return ModelError(RRS_M2001, message)


def open_sharded_weights(folder: Path, index_file: Path) -> list[SafetensorsFile]:
    """Every shard the index names, opened, once the index and the shards agree. Nothing stays open on a refusal."""
    weight_map = read_weight_index(index_file)
    shard_names = sorted(set(weight_map.values()))
    if len(shard_names) > MAX_SHARD_COUNT:
        reason = f"it names {len(shard_names)} shards, more than the {MAX_SHARD_COUNT} the reader opens at once"
        raise index_unreadable(index_file, reason)
    shards: dict[str, SafetensorsFile] = {}
    try:
        for shard_name in shard_names:
            shards[shard_name] = open_shard(folder, index_file, shard_name)
        check_index_matches_shards(index_file, weight_map, shards)
    except BaseException:
        close_weight_files(list(shards.values()))
        raise
    return [shards[shard_name] for shard_name in shard_names]


def open_shard(folder: Path, index_file: Path, shard_name: str) -> SafetensorsFile:
    """One shard, opened through the reader. A missing shard, or one the operating system won't open (permission, too
    many open files), is RRS-M2007; a shard whose header the wheel refuses keeps the wheel's RRS-E60xx code."""
    shard_path = folder / shard_name
    if not shard_path.is_file():
        raise index_mismatch(index_file, f"the shard {shard_name} it names is missing")
    try:
        return SafetensorsFile(shard_path)
    except OSError as error:
        raise index_mismatch(
            index_file, f"the shard {shard_name} can't be opened ({error.strerror or error})"
        ) from None


def read_weight_index(index_file: Path) -> dict[str, str]:
    """The index's tensor name → shard name map, after every rule of the module docstring (RRS-M2006)."""
    # The size is decided from what is read, not from a stat before it, so a file that grows in between can't slip
    # past the cap: at most one byte more than the cap is ever read.
    with open(index_file, "rb") as file:
        index_bytes = file.read(MAX_INDEX_BYTES + 1)
    if len(index_bytes) > MAX_INDEX_BYTES:
        raise index_unreadable(index_file, f"it is larger than the {MAX_INDEX_BYTES} bytes an index may be")
    try:
        text = index_bytes.decode("utf-8")
        index = json.loads(text, object_pairs_hook=refuse_repeated_keys)
    except (UnicodeDecodeError, ValueError, RecursionError) as error:
        raise index_unreadable(index_file, f"it isn't JSON ({error})") from None
    if not isinstance(index, dict):
        raise index_unreadable(index_file, "it isn't a JSON object")
    weight_map = index.get(WEIGHT_MAP_KEY)
    if not isinstance(weight_map, dict) or not weight_map:
        raise index_unreadable(index_file, f"it has no {WEIGHT_MAP_KEY} of tensor names to shard files")
    for tensor_name, shard_name in weight_map.items():
        check_weight_map_entry(index_file, tensor_name, shard_name)
    return weight_map


def refuse_repeated_keys(pairs: list[tuple[str, object]]) -> dict:
    """json's object hook: a key given twice is refused instead of the last one winning."""
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"the key {shown_text(key)} is given twice")
        result[key] = value
    return result


def check_weight_map_entry(index_file: Path, tensor_name: object, shard_name: object) -> None:
    if not isinstance(tensor_name, str) or not tensor_name:
        raise index_unreadable(index_file, f"a tensor name in {WEIGHT_MAP_KEY} is empty")
    if not isinstance(shard_name, str) or not is_plain_shard_name(shard_name):
        shown = shard_name if isinstance(shard_name, str) else type(shard_name).__name__
        reason = f"the tensor {tensor_name} is given the shard {shown!r}, which isn't a {SHARD_SUFFIX} file name"
        raise index_unreadable(index_file, reason)


def is_plain_shard_name(shard_name: str) -> bool:
    """A file name directly in the folder, ending in SHARD_SUFFIX, that names the same file on every platform and reads
    as what it is: no separator, no `..`, no drive, no control, bidi or invisible character, no Windows device name,
    no leading or trailing space or dot, and no longer than a file system allows (the operating system would refuse it
    with an error of its own)."""
    if shard_name in NOT_PLAIN_NAMES or ":" in shard_name:
        return False
    if len(shard_name.encode("utf-8", errors="replace")) > MAX_SHARD_NAME_BYTES:
        return False
    if any(separator in shard_name for separator in PATH_SEPARATORS):
        return False
    if any(unicodedata.category(character) in REFUSED_CHARACTER_CATEGORIES for character in shard_name):
        return False
    if not shard_name.endswith(SHARD_SUFFIX) or len(shard_name) == len(SHARD_SUFFIX):
        return False
    stem = shard_name[: -len(SHARD_SUFFIX)]
    if stem.startswith(TRIMMED_EDGE_CHARACTERS) or stem.endswith(TRIMMED_EDGE_CHARACTERS):
        return False
    return not is_windows_device_name(shard_name)


def is_windows_device_name(file_name: str) -> bool:
    """Whether Windows reads `file_name` as a device: its part before the first dot, without trailing spaces, is a
    reserved name in any case."""
    device_part = file_name.split(".")[0].rstrip(" ")
    return device_part.upper() in WINDOWS_DEVICE_NAMES


def check_index_matches_shards(
    index_file: Path, weight_map: dict[str, str], shards: dict[str, SafetensorsFile]
) -> None:
    """Every listed tensor is in its shard, and every tensor of a shard is listed for that shard (RRS-M2007)."""
    shard_tensor_names = {shard_name: set(shard.names()) for shard_name, shard in shards.items()}
    for tensor_name, shard_name in weight_map.items():
        if tensor_name not in shard_tensor_names[shard_name]:
            raise index_mismatch(index_file, f"the tensor {tensor_name} isn't in {shard_name}, the shard it names")
    for shard_name in sorted(shard_tensor_names):
        for tensor_name in sorted(shard_tensor_names[shard_name]):
            listed_shard = weight_map.get(tensor_name)
            if listed_shard != shard_name:
                where = "doesn't list it" if listed_shard is None else f"gives it to {listed_shard}"
                raise index_mismatch(index_file, f"{shard_name} holds the tensor {tensor_name}, but the index {where}")


def index_unreadable(index_file: Path, reason: str) -> ModelError:
    return ModelError(RRS_M2006, f"The weight index {shown_path(index_file)} can't be read: {reason}.")


def index_mismatch(index_file: Path, reason: str) -> ModelError:
    message = f"The weight index {shown_path(index_file)} doesn't match the shard files beside it: {reason}."
    return ModelError(RRS_M2007, message)


def write_weight_files(model_folder: str | Path, tensors: dict[str, torch.Tensor], max_shard_bytes: int) -> list[str]:
    """Writes `tensors` into `model_folder` in the layout open_weight_files reads, and returns the names written.
    Tensors go into shards in name order, each shard closed before it would pass `max_shard_bytes` (a tensor larger
    than that gets a shard of its own). One shard is written as `model.safetensors`; more are numbered, with the
    index written after them. A folder that already holds weight files is refused (refuse_folder_with_weights)."""
    folder = Path(model_folder)
    refuse_folder_with_weights(folder)
    groups = group_into_shards(tensors, max_shard_bytes)
    if len(groups) == 1:
        write_safetensors(folder / SINGLE_FILE_NAME, groups[0])
        return [SINGLE_FILE_NAME]
    weight_map = {}
    written_names = []
    for number, group in enumerate(groups, start=1):
        shard_name = SHARD_NAME_FORMAT.format(number=number, count=len(groups))
        write_safetensors(folder / shard_name, group)
        written_names.append(shard_name)
        for tensor_name in group:
            weight_map[tensor_name] = shard_name
    total_size = sum(tensor_bytes(tensor) for tensor in tensors.values())
    write_index(folder / INDEX_FILE_NAME, weight_map, total_size)
    written_names.append(INDEX_FILE_NAME)
    return written_names


def refuse_folder_with_weights(folder: Path) -> None:
    """A folder that already holds weights is refused (ValueError, a bug in the caller): an old `model.safetensors`
    would hide new shards, an old index would name old shards, and old shards beside a new single file or index would
    be left for a later reader. Refusing any of them means the reader always reads exactly what was written."""
    if not folder.is_dir():
        return
    held = sorted(path.name for path in folder.iterdir() if is_written_weight_name(path.name))
    if held:
        raise ValueError(
            f"{folder} already holds weight files ({', '.join(held)}); write the weights into a new folder"
        )


def is_written_weight_name(file_name: str) -> bool:
    if file_name in (SINGLE_FILE_NAME, INDEX_FILE_NAME):
        return True
    return file_name.startswith(SHARD_NAME_PREFIX) and file_name.endswith(SHARD_SUFFIX)


def group_into_shards(tensors: dict[str, torch.Tensor], max_shard_bytes: int) -> list[dict[str, torch.Tensor]]:
    groups: list[dict[str, torch.Tensor]] = [{}]
    group_bytes = 0
    for name in sorted(tensors):
        size = tensor_bytes(tensors[name])
        if groups[-1] and group_bytes + size > max_shard_bytes:
            groups.append({})
            group_bytes = 0
        groups[-1][name] = tensors[name]
        group_bytes += size
    return groups


def tensor_bytes(tensor: torch.Tensor) -> int:
    return tensor.numel() * tensor.element_size()


def write_index(index_path: Path, weight_map: dict[str, str], total_size: int) -> None:
    """The index, written as the safetensors writer writes a file: `.partial`, synced, renamed, folder synced."""
    index = {INDEX_METADATA_KEY: {TOTAL_SIZE_KEY: total_size}, WEIGHT_MAP_KEY: dict(sorted(weight_map.items()))}
    partial_path = index_path.with_name(index_path.name + PARTIAL_SUFFIX)
    try:
        with open(partial_path, "w", encoding="utf-8") as file:
            file.write(json.dumps(index, indent=INDEX_INDENT) + "\n")
            file.flush()
            os.fsync(file.fileno())
        os.replace(partial_path, index_path)
    finally:
        partial_path.unlink(missing_ok=True)
    sync_folder(index_path.parent)
