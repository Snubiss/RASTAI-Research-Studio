"""load_model: a model folder's weights into a compiled ModelSpec, built on the meta device (layout python.md
sections 2.1 and 2.2; spike gemma3.load_model).

The steps: open the folder's weight files (one file or a sharded index, io/weight_files.py), compile the spec on the
meta device, where no parameter holds memory, let bind_weights load each tensor once on the target device and assign
it in its parameter's place (strict: RRS-M2002, RRS-M2003, RRS-M2004), close the files, then build the per-device
tables (CompiledModel.prepare). Peak memory is the weights once plus the file pages the reader maps, never a zeroed
model beside the loaded tensors.

The spec comes from the caller: a design's `.rrsmodel`, or, from M2-06, the family that matches the folder's
config.json, which also renames and converts the HF tensors. Until then a folder without a spec has no family to read
it (RRS-M1001). A job gets its folder from job.json; the standalone SDK finds one in the HF cache (hf_cache.py).
"""

from pathlib import Path

import torch
from rastai_formats.generated.model import ModelSpec
from rastai_plugin.catalog.generated import RRS_M1001

from rastai_models.compiler.compile import META_DEVICE, compile_model
from rastai_models.compiler.compiled_model import CompiledModel
from rastai_models.compiler.weights import bind_weights
from rastai_models.errors import ModelError
from rastai_models.io.weight_files import close_weight_files, open_weight_files


def load_model(
    model_folder: str | Path, device: str | torch.device, dtype: torch.dtype, spec: ModelSpec | None = None
) -> CompiledModel:
    """The model in `model_folder` on `device`, its parameters in `dtype`, in eval mode. `spec` must be a spec
    rastai_formats validated; its parameter paths are the tensor names the folder's weights must have."""
    if spec is None:
        message = f"No in-house family can build a ModelSpec for {model_folder} yet; pass the model's spec."
        raise ModelError(RRS_M1001, message)
    weight_files = open_weight_files(model_folder)
    try:
        model = compile_model(spec, META_DEVICE, dtype)
        bind_weights(model, weight_files, device=device)
    finally:
        close_weight_files(weight_files)
    model.prepare(device)
    return model.eval()
