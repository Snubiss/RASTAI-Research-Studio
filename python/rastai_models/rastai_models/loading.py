"""load_model: a model folder's weights into a compiled ModelSpec, built on the meta device (layout python.md
sections 2.1 and 2.2; spike gemma3.load_model).

The steps: find the spec (the caller's, or the one the folder's family builds from its config.json), open the folder's
weight files (one file or a sharded index, io/weight_files.py), compile the spec on the meta device, where no
parameter holds memory, let bind_weights load each tensor once on the target device and assign it in its parameter's
place (strict: RRS-M2002, RRS-M2003, RRS-M2004), close the files, then build the per-device tables
(CompiledModel.prepare). Peak memory is the weights once plus the file pages the reader maps, never a zeroed model
beside the loaded tensors.

Without a spec, the folder's config.json picks the family (families/registry.py): no family claims its model_type
(RRS-M1001), the file can't be read (RRS-M1004), or the family refuses the variant (RRS-M1005). The family's spec
names parameters by graph path, so the family also renames (and converts) the HF tensors as they bind. A spec the
caller gives names its own tensors; no family is used. A job gets its folder from job.json; the standalone SDK finds
one in the HF cache (hf_cache.py).

config.json is untrusted input from a download (ADR-0037): it is read with a size cap, as UTF-8 JSON with no repeated
key and no NaN or infinity, and must be an object; the family reads each field it needs strictly (families/family.py).
tests/test_families.py holds its seeded mutation test.
"""

import json
from pathlib import Path

import torch
from rastai_formats.generated.model import ModelSpec
from rastai_plugin.catalog.generated import RRS_M1001

from rastai_models.compiler.compile import META_DEVICE, compile_model
from rastai_models.compiler.compiled_model import CompiledModel
from rastai_models.compiler.weights import bind_weights
from rastai_models.errors import ModelError, shown_text
from rastai_models.families.family import CONFIG_FILE_NAME, MODEL_TYPE_KEY, UNNAMED_MODEL, Family, config_unreadable
from rastai_models.families.registry import find_family
from rastai_models.hf_cache import repo_id_of_snapshot
from rastai_models.io.weight_files import close_weight_files, open_weight_files, refuse_repeated_keys

# Real configs are a few kilobytes; a classifier's label map can reach hundreds. Anything past this is not a config.
MAX_CONFIG_BYTES = 4 * 1024 * 1024


def load_model(
    model_folder: str | Path, device: str | torch.device, dtype: torch.dtype, spec: ModelSpec | None = None
) -> CompiledModel:
    """The model in `model_folder` on `device`, its parameters in `dtype`, in eval mode. `spec`, when given, must be a
    spec rastai_formats validated; its parameter paths are the tensor names the folder's weights must have. Without
    it, the family of the folder's config.json builds the spec and maps the HF tensor names."""
    family = None
    if spec is None:
        config = read_model_config(Path(model_folder))
        model_name = model_display_name(model_folder)
        family = family_for(config, model_name)
        spec = family.build_spec(config, model_name)
    weight_files = open_weight_files(model_folder)
    try:
        model = compile_model(spec, META_DEVICE, dtype)
        bind_weights(model, weight_files, family=family, device=device)
    finally:
        close_weight_files(weight_files)
    model.prepare(device)
    return model.eval()


def model_display_name(model_folder: str | Path) -> str:
    """How an RRS-M1001 or RRS-M1005 message names the model, escaped and cut, never its full path, as the catalog's
    {model_name} asks: the repository (`<org>/<name>`) for a Hugging Face cache snapshot, else the folder's own name
    once the path is resolved (so `.` is the current folder's name, never an empty one)."""
    folder = Path(model_folder).resolve()
    repo_id = repo_id_of_snapshot(folder)
    name = folder.name if repo_id is None else repo_id
    if not name:
        # Only a file system root has no name.
        return UNNAMED_MODEL
    return shown_text(name)


def family_for(config: dict, model_name: str) -> Family:
    family = find_family(config)
    if family is None:
        model_type = config.get(MODEL_TYPE_KEY)
        shown_type = f"model_type {shown_text(model_type)}" if isinstance(model_type, str) else "no model_type"
        message = f"{model_name} ({shown_type}) has no in-house family; the compat runtime can run it."
        raise ModelError(RRS_M1001, message)
    return family


def read_model_config(model_folder: Path) -> dict:
    """The folder's config.json as a dict, or RRS-M1004. The size is decided from what is read, not from a stat
    before it, so at most one byte past the cap is ever read (as io/weight_files.py reads an index)."""
    config_file = model_folder / CONFIG_FILE_NAME
    try:
        with open(config_file, "rb") as file:
            config_bytes = file.read(MAX_CONFIG_BYTES + 1)
    except OSError as error:
        raise config_unreadable(f"it can't be opened ({error.strerror or error})") from None
    if len(config_bytes) > MAX_CONFIG_BYTES:
        raise config_unreadable(f"it is larger than the {MAX_CONFIG_BYTES} bytes a configuration may be")
    try:
        config = json.loads(
            config_bytes.decode("utf-8"), object_pairs_hook=refuse_repeated_keys, parse_constant=refuse_constant
        )
    except (UnicodeDecodeError, json.JSONDecodeError, RecursionError) as error:
        raise config_unreadable(f"it isn't JSON ({error})") from None
    except ValueError as error:
        # The hooks' own refusals: a key given twice, or NaN or Infinity. The JSON is well formed; the reason says what.
        raise config_unreadable(str(error)) from None
    if not isinstance(config, dict):
        raise config_unreadable("it isn't a JSON object")
    return config


def refuse_constant(name: str) -> object:
    """json's hook for NaN, Infinity and -Infinity, which aren't JSON: refused instead of read as floats."""
    raise ValueError(f"{name} isn't a JSON number")
