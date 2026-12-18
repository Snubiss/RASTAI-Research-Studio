"""The two models a parity test compares, from one folder: a tiny config with seeded random weights written by our
own safetensors writer, loaded by Rastai's runtime (load_model, which picks the family from config.json) and by
transformers (hf_reference.py).

A family takes part with nothing but its config.json: the tensor names and shapes come from transformers' class for
that config, not from the family, so the family's name mapping is checked rather than trusted. No weight is ever
downloaded or committed, and no pickle is read or written.
"""

import json
import shutil
from pathlib import Path

import torch
from hf_reference import reference_tensor_shapes
from rastai_models import (
    ForwardContext,
    build_caches,
    close_weight_files,
    load_model,
    open_weight_files,
    write_weight_files,
)
from rastai_models.attention_kernel import KERNEL_EAGER, KERNEL_MATH, KERNEL_SDPA

CONFIG_FILE_NAME = "config.json"
# The tiny models are a few hundred kilobytes: one file.
ONE_SHARD_BYTES = 1 << 30
# (M2-08, issue #64) the seed every parity test draws its weights from, unless it names another.
DEFAULT_WEIGHT_SEED = 64
# A norm's weight (one dimension) is drawn around zero with this spread, so a family that applies it as (1 + weight)
# and one that applies it as weight give different numbers; a matrix is drawn with a spread of 1 / sqrt(its inputs),
# so activations keep a size near one through the layers.
VECTOR_WEIGHT_SCALE = 0.5
# Rastai's attention kernels (attention_kernel.py): eager and math are exact replays, sdpa the default.
RASTAI_KERNELS = (KERNEL_EAGER, KERNEL_SDPA, KERNEL_MATH)
# The weights are drawn in float32, whatever dtype each side then loads them in.
DRAW_DTYPE = torch.float32


def read_config(config_file: Path) -> dict:
    return json.loads(config_file.read_text(encoding="utf-8"))


def random_weight(shape: tuple[int, ...], generator: torch.Generator) -> torch.Tensor:
    values = torch.randn(shape, generator=generator, dtype=DRAW_DTYPE)
    if len(shape) == 1:
        return values * VECTOR_WEIGHT_SCALE
    return values * shape[-1] ** -0.5


def write_random_weight_folder(config_file: Path, folder: Path, seed: int = DEFAULT_WEIGHT_SEED) -> Path:
    """A model folder: `config_file` copied as config.json, and one random value per weight of transformers' class
    for it, drawn from one CPU generator seeded with `seed`, in name order, written by our writer under HF names."""
    folder.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(config_file, folder / CONFIG_FILE_NAME)
    generator = torch.Generator().manual_seed(seed)
    shapes = reference_tensor_shapes(folder)
    tensors = {name: random_weight(shapes[name], generator) for name in sorted(shapes)}
    write_weight_files(folder, tensors, ONE_SHARD_BYTES)
    return folder


def read_weights(folder: Path) -> dict[str, torch.Tensor]:
    """Every tensor in the folder, read by our reader (the wheel checks each header first)."""
    weight_files = open_weight_files(folder)
    try:
        return {name: weight_file.load(name) for weight_file in weight_files for name in weight_file.names()}
    finally:
        close_weight_files(weight_files)


def write_perturbed_folder(
    source_folder: Path, folder: Path, tensor_name: str, index: tuple[int, ...], delta: float
) -> Path:
    """A copy of `source_folder` with one value of one tensor moved by `delta`, for testing that the criteria catch
    a model that isn't the reference's."""
    tensors = read_weights(source_folder)
    if tensor_name not in tensors:
        raise ValueError(f"{source_folder} holds no tensor {tensor_name!r}")
    tensors[tensor_name] = tensors[tensor_name].clone()
    tensors[tensor_name][index] += delta
    folder.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source_folder / CONFIG_FILE_NAME, folder / CONFIG_FILE_NAME)
    write_weight_files(folder, tensors, ONE_SHARD_BYTES)
    return folder


def load_rastai_model(folder: Path, dtype: torch.dtype):
    """Rastai's model for the folder on the CPU: load_model reads config.json and picks the family itself."""
    return load_model(folder, "cpu", dtype)


@torch.inference_mode()
def rastai_logits(model, token_ids: list[int], kernel: str) -> torch.Tensor:
    """[positions, vocabulary] logits of one full pass with the given attention kernel, in the model's dtype."""
    if kernel not in RASTAI_KERNELS:
        raise ValueError(f"kernel must be one of {RASTAI_KERNELS}, not {kernel!r}")
    return model(torch.tensor([token_ids]), context=ForwardContext(attention_kernel=kernel))[0]


@torch.inference_mode()
def rastai_decoded_logits(model, token_ids: list[int], decoded_count: int) -> torch.Tensor:
    """[positions, vocabulary] logits through the KV caches: the prompt but its last `decoded_count` tokens in one
    prefill, then those tokens one at a time (spike 01's cache check). Rows before the decoded ones are the
    prefill's; the criteria compare the decoded ones."""
    decoded_count = min(decoded_count, len(token_ids) - 1)
    split = len(token_ids) - decoded_count
    caches = build_caches(model, 1, len(token_ids))
    rows = [model(torch.tensor([token_ids[:split]]), context=ForwardContext(caches=caches))[0]]
    for token_id in token_ids[split:]:
        rows.append(model(torch.tensor([[token_id]]), context=ForwardContext(caches=caches))[0])
    return torch.cat(rows, dim=0)


def decoded_positions(token_ids: list[int], decoded_count: int) -> list[int]:
    """The positions rastai_decoded_logits computed one token at a time."""
    decoded_count = min(decoded_count, len(token_ids) - 1)
    return list(range(len(token_ids) - decoded_count, len(token_ids)))
