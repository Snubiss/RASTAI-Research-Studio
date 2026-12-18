"""Loading a model folder (layout python.md sections 2.1 and 2.2; plan M2-05): load_model builds on the meta device
and assigns each tensor once, strictly; io/weight_files.py reads one file or a sharded index, which is untrusted
input; bind_weights converts tensors through a family. The folders are written by our own writer
(write_weight_files), never checked-in binaries.

The decoder is the block_residual fixture with a sliding layer, a tied unembedding and three copies of its layer, so
the loaded model has block paths, a ring-cache layer, RoPE tables and a tied weight to get right.
"""

import json
import math
import os
import random
import subprocess
import sys
import time
from pathlib import Path

import pytest
import torch
from rastai_formats.generated.model import ModelSpec, model_spec_from_json
from rastai_models.compiler import compiled_model
from rastai_models.compiler.compile import META_DEVICE
from rastai_models.compiler.weights import check_dtype_kind
from rastai_models.io.weight_files import INDEX_FILE_NAME, SINGLE_FILE_NAME, is_plain_shard_name
from rastai_models.loading import model_display_name

import rastai_formats
from rastai_models import (
    ModelError,
    SafetensorsFile,
    bind_weights,
    close_weight_files,
    compile_model,
    init_weights,
    load_model,
    open_weight_files,
    write_safetensors,
    write_weight_files,
)

SEED = 5
DTYPE = torch.float32
BATCH_SIZE = 2
LENGTH = 8
VOCABULARY_SIZE = 32
HIDDEN_SIZE = 16
LAYER_COUNT = 3
SLIDING_WINDOW = 4
# Small enough that the tiny decoder's weights fill several shards.
TINY_SHARD_BYTES = 4096
MODEL_FIXTURES = Path("documents") / "rastai.model" / "valid"
MISSING_WEIGHTS_CODE = "RRS-M2001"
MISSING_TENSOR_CODE = "RRS-M2002"
UNUSED_TENSOR_CODE = "RRS-M2003"
SHAPE_CODE = "RRS-M2004"
PICKLE_ONLY_CODE = "RRS-M2005"
INDEX_UNREADABLE_CODE = "RRS-M2006"
INDEX_MISMATCH_CODE = "RRS-M2007"
NO_FAMILY_CODE = "RRS-M1001"
CONFIG_UNREADABLE_CODE = "RRS-M1004"
# The tensor TransposingFamily stores transposed: [hidden, vocabulary] on disk, [vocabulary, hidden] in the model.
TRANSPOSED_NAME = "embed.weight"
# The memory test's model: many equal layers, so the largest tensor is small beside the whole.
MEMORY_HIDDEN_SIZE = 1024
MEMORY_LAYER_COUNT = 8
MEMORY_SHARD_BYTES = 48 * 1024 * 1024
# The measured peak proves the page release: a load that kept each shard's mapped pages resident after copying out of
# them would hold the weights twice (the copies plus the file pages), and one that releases them holds the copies plus
# one tensor's pages. The bound sits between the two, far from both (measured 1.27x against 2.0x of the weights). It
# isn't the proof of the meta build: the structural test test_every_parameter_is_on_the_meta_device_until_it_is_assigned
# is. Neither replaces the other.
PEAK_LIMIT_IN_WEIGHTS = 1.5
# The child's own allocations besides the weights (the token batch, the allocator's slack).
PEAK_SLACK_BYTES = 24 * 1024 * 1024
MEMORY_CHILD_TIMEOUT_SECONDS = 300
INDEX_MUTATIONS = 300
MAX_SECONDS_PER_OPEN = 5.0
MUTATION_SEED_PREFIX = "rastai_models.weight_index_mutations"
MAX_EDITS_PER_MUTATION = 4
INTERESTING_BYTES = [
    b'"',
    b"{",
    b"}",
    b"[",
    b"]",
    b":",
    b",",
    b"\\",
    b"\x00",
    b"\xff",
    b"null",
    b"1e999",
    b"../",
    b"/",
    b"..\\",
    b".safetensors",
    b"model-00001-of-00003.safetensors",
    b"model-00002-of-00003.safetensors",
    b'"weight_map"',
    b"[" * 3000,
    b"NUL",
    b"\t",
    b" ",
    "\u202e".encode(),
]


class TransposingFamily:
    """A family as bind_weights uses one: HF names under `model.`, and the embedding stored transposed (as GPT-2
    stores its Conv1D weights), which changes its shape."""

    def parameter_name(self, hf_name: str) -> str:
        return hf_name.removeprefix("model.")

    def convert_tensor(self, hf_name: str, tensor: torch.Tensor) -> torch.Tensor:
        if hf_name.endswith(TRANSPOSED_NAME):
            return tensor.t()
        return tensor


def decoder_document(fixtures_folder: Path, hidden_size: int = HIDDEN_SIZE, layer_count: int = LAYER_COUNT) -> dict:
    document = json.loads((fixtures_folder / MODEL_FIXTURES / "block_residual.rrsmodel").read_text(encoding="utf-8"))
    head_dim = hidden_size // 4
    nodes = document["graph"]["nodes"]
    nodes[0]["attributes"]["embedding_size"] = hidden_size
    nodes[1]["repeat"] = layer_count
    nodes[2]["attributes"]["size"] = hidden_size
    nodes[3]["attributes"] = {"hidden_size": hidden_size, "vocab_size": VOCABULARY_SIZE, "tied": True}
    body = document["blocks"]["decoder_layer"]["nodes"]
    body[0]["attributes"]["size"] = hidden_size
    body[1]["attributes"] = {
        "variant": "sliding",
        "hidden_size": hidden_size,
        "head_count": 4,
        "kv_head_count": 2,
        "head_dim": head_dim,
        "window": SLIDING_WINDOW,
        "rope": {"base": 10000},
    }
    return document


def validated(document: dict) -> ModelSpec:
    return model_spec_from_json(json.loads(rastai_formats.load_model_spec(json.dumps(document).encode())))


def decoder_spec(fixtures_folder: Path) -> ModelSpec:
    return validated(decoder_document(fixtures_folder))


def source_model(spec: ModelSpec):
    model = compile_model(spec, "cpu", DTYPE)
    init_weights(model, SEED)
    return model.eval()


def model_tensors(model) -> dict[str, torch.Tensor]:
    return {name: parameter.detach() for name, parameter in model.graph_parameters().items()}


def tokens() -> torch.Tensor:
    generator = torch.Generator().manual_seed(SEED)
    return torch.randint(0, VOCABULARY_SIZE, (BATCH_SIZE, LENGTH), generator=generator)


@pytest.fixture
def sharded_folder(tmp_path, fixtures_folder) -> Path:
    """The tiny decoder's weights in several shards and an index, written by write_weight_files."""
    folder = tmp_path / "model"
    folder.mkdir()
    write_weight_files(folder, model_tensors(source_model(decoder_spec(fixtures_folder))), TINY_SHARD_BYTES)
    return folder


def read_index(folder: Path) -> dict:
    return json.loads((folder / INDEX_FILE_NAME).read_text(encoding="utf-8"))


def write_index(folder: Path, index: dict) -> None:
    (folder / INDEX_FILE_NAME).write_text(json.dumps(index), encoding="utf-8")


def load_code(folder: Path, spec: ModelSpec) -> str:
    with pytest.raises(ModelError) as raised:
        load_model(folder, "cpu", DTYPE, spec)
    return raised.value.code


# ---- the acceptance test: a sharded folder written by our writer ----


def test_a_tiny_decoder_loads_from_a_sharded_folder(sharded_folder, fixtures_folder) -> None:
    spec = decoder_spec(fixtures_folder)
    names = sorted(path.name for path in sharded_folder.iterdir())
    assert INDEX_FILE_NAME in names and SINGLE_FILE_NAME not in names
    assert len(names) > 3, names
    model = load_model(sharded_folder, "cpu", DTYPE, spec)
    source = source_model(spec)
    for name, parameter in model.graph_parameters().items():
        assert torch.equal(parameter, source.graph_parameters()[name]), name
    with torch.inference_mode():
        assert torch.equal(model(tokens()), source(tokens()))
    assert not model.training


def test_one_file_loads_as_well(tmp_path, fixtures_folder) -> None:
    spec = decoder_spec(fixtures_folder)
    assert write_weight_files(tmp_path, model_tensors(source_model(spec)), 1 << 30) == [SINGLE_FILE_NAME]
    model = load_model(tmp_path, "cpu", DTYPE, spec)
    with torch.inference_mode():
        assert torch.equal(model(tokens()), source_model(spec)(tokens()))


@pytest.mark.parametrize("existing_name", [SINGLE_FILE_NAME, INDEX_FILE_NAME, "model-00001-of-00002.safetensors"])
def test_weights_are_never_written_into_a_folder_that_holds_some(tmp_path, existing_name) -> None:
    """Writing beside earlier weights would leave a folder the reader reads differently from what was written: a
    stale single file next to a new index, or a shard of an earlier write that no index lists."""
    (tmp_path / existing_name).write_bytes(b"earlier")
    with pytest.raises(ValueError, match=existing_name):
        write_weight_files(tmp_path, {"weight": torch.zeros(2)}, 1 << 30)
    assert (tmp_path / existing_name).read_bytes() == b"earlier"


def test_weights_are_written_beside_other_files(tmp_path) -> None:
    (tmp_path / "config.json").write_text("{}", encoding="utf-8")
    (tmp_path / "model.rrsmodel").write_text("{}", encoding="utf-8")
    assert write_weight_files(tmp_path, {"weight": torch.zeros(2)}, 1 << 30) == [SINGLE_FILE_NAME]


def test_a_loaded_model_has_no_meta_tensor_and_a_bound_tied_weight(sharded_folder, fixtures_folder) -> None:
    """The meta-built modules' buffers (RoPE frequencies, the embedding scale) are rebuilt by prepare, and the tied
    unembedding holds the assigned embedding, not the meta Parameter it was compiled with."""
    model = load_model(sharded_folder, "cpu", DTYPE, decoder_spec(fixtures_folder))
    assert not any(tensor.is_meta for tensor in model.parameters())
    assert not any(tensor.is_meta for tensor in model.buffers())
    assert model.op_modules[-1].bound_weights[0] is model.graph_parameters()["embed.weight"]


def test_a_file_dtype_is_converted_to_the_model_dtype(tmp_path, fixtures_folder) -> None:
    spec = decoder_spec(fixtures_folder)
    tensors = {name: tensor.to(torch.bfloat16) for name, tensor in model_tensors(source_model(spec)).items()}
    write_weight_files(tmp_path, tensors, TINY_SHARD_BYTES)
    model = load_model(tmp_path, "cpu", DTYPE, spec)
    for name, parameter in model.graph_parameters().items():
        assert parameter.dtype == DTYPE
        assert torch.equal(parameter, tensors[name].to(DTYPE)), name


@pytest.mark.parametrize("stored_dtype", [torch.int64, torch.int8, torch.bool])
@pytest.mark.parametrize("device", [META_DEVICE, "cpu"])
def test_an_integer_or_bool_tensor_for_a_float_parameter_is_refused(tmp_path, fixtures_folder, stored_dtype, device):
    """Only floating point converts to floating point: an integer or bool tensor would load as a cast, not as the
    weight it claims to be. Both build paths read the dtype from the header, before any value."""
    spec = decoder_spec(fixtures_folder)
    replacement = torch.ones(HIDDEN_SIZE, dtype=stored_dtype)
    rewrite_without(tmp_path, spec, "final_norm.weight", {"final_norm.weight": replacement})
    weight_files = open_weight_files(tmp_path)
    model = compile_model(spec, device, DTYPE)
    try:
        with pytest.raises(ModelError) as raised:
            bind_weights(model, weight_files, device="cpu" if device == META_DEVICE else None)
    finally:
        close_weight_files(weight_files)
    assert raised.value.code == SHAPE_CODE
    assert str(stored_dtype).removeprefix("torch.") in raised.value.message
    assert str(DTYPE).removeprefix("torch.") in raised.value.message


def test_a_float_tensor_for_an_integer_parameter_is_refused() -> None:
    """The reverse direction. No op has an integer parameter yet, so the check is called directly."""
    counts = torch.nn.Parameter(torch.zeros(2, dtype=torch.int64), requires_grad=False)
    with pytest.raises(ModelError) as raised:
        check_dtype_kind("counts", torch.float16, counts)
    assert raised.value.code == SHAPE_CODE
    assert "float16" in raised.value.message and "int64" in raised.value.message
    check_dtype_kind("counts", torch.int32, counts)


class IntegerStoringFamily(TransposingFamily):
    """Ships the final norm as integers (as a quantized checkpoint ships codes) and converts them to floating point."""

    def convert_tensor(self, hf_name: str, tensor: torch.Tensor) -> torch.Tensor:
        converted = super().convert_tensor(hf_name, tensor)
        if hf_name.endswith("final_norm.weight"):
            return converted.to(DTYPE)
        return converted


class IntegerKeepingFamily(TransposingFamily):
    """Like IntegerStoringFamily, but forgets to convert the integers."""


def integer_family_files(folder: Path, spec: ModelSpec) -> list[SafetensorsFile]:
    tensors = {}
    for name, tensor in model_tensors(source_model(spec)).items():
        stored = tensor.t().contiguous() if name.endswith(TRANSPOSED_NAME) else tensor
        if name == "final_norm.weight":
            stored = torch.full_like(tensor, 2, dtype=torch.int32)
        tensors["model." + name] = stored
    write_weight_files(folder, tensors, TINY_SHARD_BYTES)
    return open_weight_files(folder)


def test_a_family_may_convert_an_integer_tensor_to_floating_point(tmp_path, fixtures_folder) -> None:
    """The kind is checked on what convert_tensor returns, so a family that turns stored integers into weights
    passes."""
    spec = decoder_spec(fixtures_folder)
    weight_files = integer_family_files(tmp_path, spec)
    model = compile_model(spec, META_DEVICE, DTYPE)
    try:
        bind_weights(model, weight_files, IntegerStoringFamily(), device="cpu")
    finally:
        close_weight_files(weight_files)
    assert torch.equal(model.graph_parameters()["final_norm.weight"], torch.full((HIDDEN_SIZE,), 2.0))


def test_a_family_that_leaves_an_integer_tensor_is_refused(tmp_path, fixtures_folder) -> None:
    spec = decoder_spec(fixtures_folder)
    weight_files = integer_family_files(tmp_path, spec)
    model = compile_model(spec, META_DEVICE, DTYPE)
    try:
        with pytest.raises(ModelError) as raised:
            bind_weights(model, weight_files, IntegerKeepingFamily(), device="cpu")
    finally:
        close_weight_files(weight_files)
    assert raised.value.code == SHAPE_CODE
    assert "int32" in raised.value.message and "float32" in raised.value.message


# ---- strict: every parameter needs a tensor and every tensor a parameter ----


def rewrite_without(folder: Path, spec: ModelSpec, left_out: str, extra: dict | None = None) -> None:
    tensors = model_tensors(source_model(spec))
    del tensors[left_out]
    tensors.update(extra or {})
    write_weight_files(folder, tensors, 1 << 30)


def test_a_missing_tensor_is_refused(tmp_path, fixtures_folder) -> None:
    spec = decoder_spec(fixtures_folder)
    rewrite_without(tmp_path, spec, "layers.2.attn.key_weight")
    assert load_code(tmp_path, spec) == MISSING_TENSOR_CODE


def test_an_extra_tensor_is_refused(tmp_path, fixtures_folder) -> None:
    spec = decoder_spec(fixtures_folder)
    tensors = model_tensors(source_model(spec))
    tensors["layers.3.attn.key_weight"] = torch.zeros(2)
    write_weight_files(tmp_path, tensors, 1 << 30)
    assert load_code(tmp_path, spec) == UNUSED_TENSOR_CODE


def test_a_wrong_shape_is_refused(tmp_path, fixtures_folder) -> None:
    spec = decoder_spec(fixtures_folder)
    rewrite_without(tmp_path, spec, "final_norm.weight", {"final_norm.weight": torch.ones(HIDDEN_SIZE + 1)})
    assert load_code(tmp_path, spec) == SHAPE_CODE


def test_a_refused_load_reads_no_tensor(tmp_path, fixtures_folder, monkeypatch) -> None:
    """Names and header shapes are checked before the first byte is read."""
    spec = decoder_spec(fixtures_folder)
    rewrite_without(tmp_path, spec, "final_norm.weight", {"final_norm.weight": torch.ones(HIDDEN_SIZE + 1)})
    loaded = []
    original_load = SafetensorsFile.load
    monkeypatch.setattr(
        SafetensorsFile,
        "load",
        lambda self, *args, **kwargs: loaded.append(args) or original_load(self, *args, **kwargs),
    )
    assert load_code(tmp_path, spec) == SHAPE_CODE
    assert loaded == []


def test_a_folder_without_weights_is_refused(tmp_path, fixtures_folder) -> None:
    assert load_code(tmp_path, decoder_spec(fixtures_folder)) == MISSING_WEIGHTS_CODE


def test_a_missing_weights_message_shows_the_whole_path_with_its_control_characters_escaped(
    tmp_path, fixtures_folder
) -> None:
    long_part = "p" * 200
    folder = tmp_path / ("weights\x1b[31m" + long_part)
    folder.mkdir()
    with pytest.raises(ModelError) as raised:
        load_model(folder, "cpu", DTYPE, decoder_spec(fixtures_folder))
    assert raised.value.code == MISSING_WEIGHTS_CODE
    assert "\x1b" not in raised.value.message
    assert "weights\\x1b[31m" + long_part in raised.value.message
    assert str(tmp_path) in raised.value.message


def test_a_folder_with_only_pickle_weights_is_refused(tmp_path, fixtures_folder) -> None:
    (tmp_path / "pytorch_model.bin").write_bytes(b"not opened")
    assert load_code(tmp_path, decoder_spec(fixtures_folder)) == PICKLE_ONLY_CODE


def test_a_folder_without_a_spec_or_a_config_is_refused(sharded_folder) -> None:
    with pytest.raises(ModelError) as raised:
        load_model(sharded_folder, "cpu", DTYPE)
    assert raised.value.code == CONFIG_UNREADABLE_CODE


def test_a_folder_whose_config_no_family_claims_has_no_family(sharded_folder) -> None:
    (sharded_folder / "config.json").write_text(json.dumps({"model_type": "not_a_family"}), encoding="utf-8")
    with pytest.raises(ModelError) as raised:
        load_model(sharded_folder, "cpu", DTYPE)
    assert raised.value.code == NO_FAMILY_CODE


# ---- the sharded index ----


def test_a_model_is_named_by_its_folder(tmp_path) -> None:
    folder = tmp_path / "my-model"
    folder.mkdir()
    assert model_display_name(folder) == "'my-model'"
    assert model_display_name(folder / "sub" / "..") == "'my-model'"


def test_a_cache_snapshot_is_named_by_its_repository(tmp_path) -> None:
    snapshot = tmp_path / "hub" / "models--google--gemma-3-1b-it" / "snapshots" / "0123abcd"
    snapshot.mkdir(parents=True)
    assert model_display_name(snapshot) == "'google/gemma-3-1b-it'"
    unowned = tmp_path / "hub" / "models--gpt2" / "snapshots" / "4567"
    unowned.mkdir(parents=True)
    assert model_display_name(unowned) == "'gpt2'"


def test_the_current_folder_is_named_never_empty(tmp_path, monkeypatch) -> None:
    folder = tmp_path / "here"
    folder.mkdir()
    monkeypatch.chdir(folder)
    assert model_display_name(".") == "'here'"
    assert model_display_name("") == "'here'"


def test_an_index_naming_a_missing_shard_is_refused(sharded_folder, fixtures_folder) -> None:
    index = read_index(sharded_folder)
    shard_name = sorted(set(index["weight_map"].values()))[1]
    (sharded_folder / shard_name).unlink()
    assert load_code(sharded_folder, decoder_spec(fixtures_folder)) == INDEX_MISMATCH_CODE


def test_a_tensor_in_two_shards_is_refused(sharded_folder, fixtures_folder) -> None:
    """A shard that also holds a tensor the index gives to another shard: which copy is meant can't be told."""
    index = read_index(sharded_folder)
    first_name, first_shard = sorted(index["weight_map"].items())[0]
    other_shard = next(shard for shard in sorted(set(index["weight_map"].values())) if shard != first_shard)
    with SafetensorsFile(sharded_folder / other_shard) as other:
        tensors = {name: other.load(name) for name in other.names()}
    with SafetensorsFile(sharded_folder / first_shard) as first:
        tensors[first_name] = first.load(first_name)
    write_safetensors(sharded_folder / other_shard, tensors)
    assert load_code(sharded_folder, decoder_spec(fixtures_folder)) == INDEX_MISMATCH_CODE


def test_an_index_listing_a_tensor_its_shard_lacks_is_refused(sharded_folder, fixtures_folder) -> None:
    index = read_index(sharded_folder)
    name, shard = sorted(index["weight_map"].items())[0]
    other_shard = next(other for other in sorted(set(index["weight_map"].values())) if other != shard)
    index["weight_map"][name] = other_shard
    write_index(sharded_folder, index)
    assert load_code(sharded_folder, decoder_spec(fixtures_folder)) == INDEX_MISMATCH_CODE


@pytest.mark.parametrize(
    "shard_name",
    [
        "../model-00001-of-00003.safetensors",
        "/etc/passwd.safetensors",
        "sub/x.safetensors",
        "..\\x.safetensors",
        "config.json",
        ".safetensors",
        "C:x.safetensors",
        "CON.safetensors",
        "nul.safetensors",
        "com1.x.safetensors",
        "COM\u00b9.safetensors",
        "com\u00b2.safetensors",
        "LPT\u00b3.x.safetensors",
        "lpt\u00b9 .safetensors",
        "LPT9 .safetensors",
        " model.safetensors",
        "model .safetensors",
        ".model.safetensors",
        "model..safetensors",
        "model\t1.safetensors",
        "model\x7f.safetensors",
        "\u202emodel.safetensors",
        "mo\u200bdel.safetensors",
    ],
)
def test_a_shard_name_that_isnt_a_plain_file_name_is_refused(sharded_folder, fixtures_folder, shard_name) -> None:
    index = read_index(sharded_folder)
    first_name = sorted(index["weight_map"])[0]
    index["weight_map"][first_name] = shard_name
    write_index(sharded_folder, index)
    assert load_code(sharded_folder, decoder_spec(fixtures_folder)) == INDEX_UNREADABLE_CODE


@pytest.mark.parametrize(
    "shard_name",
    [
        "model-00001-of-00003.safetensors",
        "consolidated.safetensors",
        "console.safetensors",
        "com10.safetensors",
        "COM\u2074.safetensors",
        "modèle-1.safetensors",
        "model 1.safetensors",
    ],
)
def test_a_plain_shard_name_is_accepted(shard_name) -> None:
    """Names near the refused ones: a device name only as a prefix, a non-ASCII letter, an inner space."""
    assert is_plain_shard_name(shard_name)


@pytest.mark.parametrize(
    "index_text",
    [
        "not json",
        "[]",
        "{}",
        '{"weight_map": {}}',
        '{"weight_map": []}',
        '{"weight_map": {"a": 1}}',
        '{"weight_map": {"": "model-00001-of-00003.safetensors"}}',
        '{"weight_map": {"a": "model-00001-of-00003.safetensors", "a": "model-00002-of-00003.safetensors"}}',
        "[" * 100_000,
    ],
)
def test_an_unreadable_index_is_refused(sharded_folder, fixtures_folder, index_text) -> None:
    (sharded_folder / INDEX_FILE_NAME).write_text(index_text, encoding="utf-8")
    assert load_code(sharded_folder, decoder_spec(fixtures_folder)) == INDEX_UNREADABLE_CODE


def test_an_index_over_its_cap_is_refused(sharded_folder, fixtures_folder, monkeypatch) -> None:
    monkeypatch.setattr("rastai_models.io.weight_files.MAX_INDEX_BYTES", 16)
    assert load_code(sharded_folder, decoder_spec(fixtures_folder)) == INDEX_UNREADABLE_CODE


def test_an_index_exactly_at_its_cap_is_read(sharded_folder, monkeypatch) -> None:
    index_size = (sharded_folder / INDEX_FILE_NAME).stat().st_size
    monkeypatch.setattr("rastai_models.io.weight_files.MAX_INDEX_BYTES", index_size)
    close_weight_files(open_weight_files(sharded_folder))
    monkeypatch.setattr("rastai_models.io.weight_files.MAX_INDEX_BYTES", index_size - 1)
    with pytest.raises(ModelError) as raised:
        open_weight_files(sharded_folder)
    assert raised.value.code == INDEX_UNREADABLE_CODE


def test_an_index_naming_more_shards_than_the_cap_is_refused(sharded_folder, monkeypatch) -> None:
    shard_count = len(set(read_index(sharded_folder)["weight_map"].values()))
    monkeypatch.setattr("rastai_models.io.weight_files.MAX_SHARD_COUNT", shard_count)
    close_weight_files(open_weight_files(sharded_folder))
    monkeypatch.setattr("rastai_models.io.weight_files.MAX_SHARD_COUNT", shard_count - 1)
    with pytest.raises(ModelError) as raised:
        open_weight_files(sharded_folder)
    assert raised.value.code == INDEX_UNREADABLE_CODE
    assert f"names {shard_count} shards" in raised.value.message


def test_a_shard_the_system_wont_open_is_refused_and_the_others_closed(sharded_folder, monkeypatch) -> None:
    """A permission error (or too many open files) on one shard is RRS-M2007 naming the shard and the system's
    reason, and the shards opened before it are closed."""
    shard_names = sorted(set(read_index(sharded_folder)["weight_map"].values()))
    refused_name = shard_names[1]
    opened: list[SafetensorsFile] = []
    original_init = SafetensorsFile.__init__

    def refusing_init(self, path) -> None:
        if Path(path).name == refused_name:
            raise PermissionError(13, "Permission denied", str(path))
        original_init(self, path)
        opened.append(self)

    monkeypatch.setattr(SafetensorsFile, "__init__", refusing_init)
    with pytest.raises(ModelError) as raised:
        open_weight_files(sharded_folder)
    assert raised.value.code == INDEX_MISMATCH_CODE
    assert refused_name in raised.value.message and "Permission denied" in raised.value.message
    assert opened and all(weight_file._mapping is None for weight_file in opened)


def test_no_shard_stays_open_after_a_refusal(sharded_folder, monkeypatch) -> None:
    opened: list[SafetensorsFile] = []
    original_init = SafetensorsFile.__init__

    def recording_init(self, path) -> None:
        original_init(self, path)
        opened.append(self)

    monkeypatch.setattr(SafetensorsFile, "__init__", recording_init)
    index = read_index(sharded_folder)
    index["weight_map"]["not.in.any.shard"] = sorted(set(index["weight_map"].values()))[-1]
    write_index(sharded_folder, index)
    with pytest.raises(ModelError):
        open_weight_files(sharded_folder)
    assert opened and all(weight_file._mapping is None for weight_file in opened)


# ---- the meta device and peak memory ----


def test_every_parameter_is_on_the_meta_device_until_it_is_assigned(sharded_folder, fixtures_folder, monkeypatch):
    """No full-size parameter exists while the tensors load: each one is read straight into the tensor that becomes
    the parameter."""
    built_models = []
    original_compile = compile_model

    def recording_compile(spec, device, dtype):
        model = original_compile(spec, device, dtype)
        built_models.append(model)
        return model

    monkeypatch.setattr("rastai_models.loading.compile_model", recording_compile)
    meta_at_each_load = []
    original_load = SafetensorsFile.load

    def recording_load(self, name, device="cpu", dtype=None):
        parameters = built_models[0].graph_parameters().values()
        meta_at_each_load.append(all(parameter.is_meta for parameter in parameters))
        return original_load(self, name, device=device, dtype=dtype)

    monkeypatch.setattr(SafetensorsFile, "load", recording_load)
    model = load_model(sharded_folder, "cpu", DTYPE, decoder_spec(fixtures_folder))
    assert built_models[0] is model
    assert len(meta_at_each_load) == len(model.graph_parameters())
    assert all(meta_at_each_load)


MEMORY_CHILD = """
import json, sys
import torch
import rastai_formats
from rastai_formats.generated.model import model_spec_from_json
from rastai_models import load_model

# VmHWM, not getrusage's ru_maxrss: Linux carries ru_maxrss over from the parent across fork and exec, so a child of a
# large test process would report the parent's size. VmHWM belongs to the child's own address space.
def status_bytes(field):
    with open("/proc/self/status", encoding="utf-8") as status:
        for line in status:
            if line.startswith(field + ":"):
                return int(line.split()[1]) * 1024

folder, spec_path = sys.argv[1], sys.argv[2]
spec = model_spec_from_json(json.loads(rastai_formats.load_model_spec(open(spec_path, "rb").read())))
before = status_bytes("VmRSS")
model = load_model(folder, "cpu", torch.float32, spec)
print(json.dumps({"before": before, "peak": status_bytes("VmHWM")}))
"""


@pytest.mark.posix_only
@pytest.mark.skipif(not Path("/proc/self/status").exists(), reason="reads the resident size from /proc")
def test_peak_memory_during_a_load_stays_near_the_weights(tmp_path, fixtures_folder) -> None:
    """A fresh process loads about 130 MB of weights from shards; its peak resident size grows by about that much,
    not twice it, because each tensor's mapped pages are released once copied. The weights are many equal tensors, so
    one tensor's mapped pages are small beside the whole."""
    document = decoder_document(fixtures_folder, MEMORY_HIDDEN_SIZE, MEMORY_LAYER_COUNT)
    spec = validated(document)
    spec_path = tmp_path / "model.rrsmodel"
    spec_path.write_text(json.dumps(document), encoding="utf-8")
    folder = tmp_path / "weights"
    folder.mkdir()
    model = compile_model(spec, "cpu", DTYPE)
    init_weights(model, SEED)
    tensors = model_tensors(model)
    weight_bytes = sum(tensor.numel() * tensor.element_size() for tensor in tensors.values())
    write_weight_files(folder, tensors, MEMORY_SHARD_BYTES)
    del model, tensors

    result = subprocess.run(
        [sys.executable, "-c", MEMORY_CHILD, str(folder), str(spec_path)],
        capture_output=True,
        text=True,
        timeout=MEMORY_CHILD_TIMEOUT_SECONDS,
        env={**os.environ, "OMP_NUM_THREADS": "1"},
    )
    assert result.returncode == 0, result.stderr
    measured = json.loads(result.stdout)
    growth = measured["peak"] - measured["before"]
    assert growth <= PEAK_LIMIT_IN_WEIGHTS * weight_bytes + PEAK_SLACK_BYTES, (growth, weight_bytes)
    assert growth >= weight_bytes * 0.9, (growth, weight_bytes)


def test_prepare_refuses_a_model_whose_weights_were_never_bound(fixtures_folder) -> None:
    model = compile_model(decoder_spec(fixtures_folder), META_DEVICE, DTYPE)
    with pytest.raises(ValueError, match="meta device"):
        model.prepare("cpu")


def test_prepare_refuses_a_model_bound_to_another_device(fixtures_folder, monkeypatch) -> None:
    """A model whose weights sit on the CPU, prepared for CUDA. The ops' own prepare is skipped, so the test needs no
    GPU: only the check that every tensor is on the given device runs."""
    model = compile_model(decoder_spec(fixtures_folder), "cpu", DTYPE)
    for op_module in model.op_modules:
        monkeypatch.setattr(op_module, "prepare", lambda device: None)
    monkeypatch.setattr(compiled_model, "current_cuda_index", lambda: 0)
    with pytest.raises(ValueError, match="aren't on cuda:0"):
        model.prepare("cuda")
    model.prepare("cpu")


def test_an_index_less_cuda_device_is_the_current_one(monkeypatch) -> None:
    """No GPU needed: the current-index lookup is patched, and the comparison takes torch.device values only."""
    monkeypatch.setattr(compiled_model, "current_cuda_index", lambda: 1)
    assert compiled_model.resolve_device("cuda") == torch.device("cuda", 1)
    assert compiled_model.resolve_device("cuda:0") == torch.device("cuda", 0)


def test_cpu_and_meta_resolve_without_calling_into_cuda(monkeypatch) -> None:
    def no_cuda() -> int:
        raise AssertionError("cuda was asked for its current device")

    monkeypatch.setattr(compiled_model, "current_cuda_index", no_cuda)
    assert compiled_model.resolve_device("cpu") == torch.device("cpu")
    assert compiled_model.resolve_device(META_DEVICE) == torch.device(META_DEVICE)


def test_a_model_bound_to_one_gpu_doesnt_pass_for_the_current_one(monkeypatch) -> None:
    """A tensor on cuda:1, prepared for `cuda` while cuda:0 is current, is on another device."""
    monkeypatch.setattr(compiled_model, "current_cuda_index", lambda: 0)
    wanted = compiled_model.resolve_device("cuda")
    assert not compiled_model.is_on_device(torch.device("cuda", 1), wanted)
    assert compiled_model.is_on_device(torch.device("cuda", 0), wanted)
    assert not compiled_model.is_on_device(torch.device("cpu"), wanted)
    assert compiled_model.is_on_device(torch.device("cpu"), compiled_model.resolve_device("cpu"))


def test_bind_weights_needs_a_device_for_a_meta_model_and_none_for_a_real_one(sharded_folder, fixtures_folder):
    spec = decoder_spec(fixtures_folder)
    weight_files = open_weight_files(sharded_folder)
    try:
        with pytest.raises(ValueError, match="meta device"):
            bind_weights(compile_model(spec, META_DEVICE, DTYPE), weight_files)
        with pytest.raises(ValueError, match="already has a device"):
            bind_weights(compile_model(spec, "cpu", DTYPE), weight_files, device="cpu")
    finally:
        close_weight_files(weight_files)


# ---- per-family tensor conversion ----


def family_files(folder: Path, spec: ModelSpec) -> list[SafetensorsFile]:
    """The decoder's weights as a family would ship them: `model.`-prefixed, the embedding transposed."""
    tensors = {}
    for name, tensor in model_tensors(source_model(spec)).items():
        stored = tensor.t().contiguous() if name.endswith(TRANSPOSED_NAME) else tensor
        tensors["model." + name] = stored
    write_weight_files(folder, tensors, TINY_SHARD_BYTES)
    return open_weight_files(folder)


@pytest.mark.parametrize("device", [META_DEVICE, "cpu"])
def test_a_family_renames_and_converts_tensors(tmp_path, fixtures_folder, device) -> None:
    spec = decoder_spec(fixtures_folder)
    weight_files = family_files(tmp_path, spec)
    model = compile_model(spec, device, DTYPE)
    try:
        bind_weights(model, weight_files, TransposingFamily(), device="cpu" if device == META_DEVICE else None)
    finally:
        close_weight_files(weight_files)
    model.prepare("cpu")
    source = source_model(spec)
    for name, parameter in model.graph_parameters().items():
        assert torch.equal(parameter, source.graph_parameters()[name]), name


def test_a_conversion_that_gives_the_wrong_shape_is_refused(tmp_path, fixtures_folder) -> None:
    """With a family each shape is checked after conversion: here the stored transposes aren't undone. Nothing is
    assigned, so the model stays on the meta device."""

    class RenamingOnlyFamily(TransposingFamily):
        def convert_tensor(self, hf_name: str, tensor: torch.Tensor) -> torch.Tensor:
            return tensor

    spec = decoder_spec(fixtures_folder)
    weight_files = family_files(tmp_path, spec)
    model = compile_model(spec, META_DEVICE, DTYPE)
    try:
        with pytest.raises(ModelError) as raised:
            bind_weights(model, weight_files, RenamingOnlyFamily(), device="cpu")
    finally:
        close_weight_files(weight_files)
    assert raised.value.code == SHAPE_CODE
    assert all(parameter.is_meta for parameter in model.parameters())


# ---- the index parser's seeded mutation test (ADR-0037, contracts 12.5) ----


def mutate_bytes(original: bytes, seed: str) -> bytes:
    rng = random.Random(seed)
    data = bytearray(original)
    for _ in range(rng.randint(1, MAX_EDITS_PER_MUTATION)):
        position = rng.randint(0, len(data))
        choice = rng.random()
        if choice < 0.4:
            data[position:position] = rng.choice(INTERESTING_BYTES)
        elif choice < 0.7:
            del data[position : position + rng.randint(1, 16)]
        else:
            data[position : position + 1] = bytes([rng.randint(0, 255)])
    return bytes(data)


@pytest.mark.fuzz
def test_mutated_indexes_give_weight_files_or_an_index_error(sharded_folder) -> None:
    """Every damaged index either opens shards that match it or is refused with RRS-M2006 or RRS-M2007; nothing else
    escapes, nothing hangs, and no file outside the folder is opened."""
    original = (sharded_folder / INDEX_FILE_NAME).read_bytes()
    outcomes = {"opened": 0, INDEX_UNREADABLE_CODE: 0, INDEX_MISMATCH_CODE: 0}
    for mutation_index in range(INDEX_MUTATIONS):
        seed = f"{MUTATION_SEED_PREFIX}:{mutation_index}"
        (sharded_folder / INDEX_FILE_NAME).write_bytes(mutate_bytes(original, seed))
        started = time.monotonic()
        try:
            weight_files = open_weight_files(sharded_folder)
        except ModelError as error:
            assert error.code in (INDEX_UNREADABLE_CODE, INDEX_MISMATCH_CODE), (seed, error)
            outcomes[error.code] += 1
        else:
            assert all(weight_file.path.parent == sharded_folder for weight_file in weight_files), seed
            close_weight_files(weight_files)
            outcomes["opened"] += 1
        elapsed = time.monotonic() - started
        assert elapsed < MAX_SECONDS_PER_OPEN, f"{seed} took {elapsed:.1f} s"
    # Both refusals happen, so the mutations reach past the JSON reading into the check against the shards. Almost
    # every edit breaks a name, so a mutated index that still opens is rare and not required.
    assert outcomes[INDEX_UNREADABLE_CODE] > 0 and outcomes[INDEX_MISMATCH_CODE] > 0, outcomes
    assert math.fsum(outcomes.values()) == INDEX_MUTATIONS
