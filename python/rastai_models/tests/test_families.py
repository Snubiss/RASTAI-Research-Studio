"""The families (families/): the Family base, find_family and the Gemma 3 text family (layout python.md sections 2.7
and 2.8).

The tiny config is fixtures/models/gemma3/config.json: 8 layers in Gemma 3's pattern of 6 (so the last full layer is
followed by two sliding ones, as in the 26 layers of Gemma 3 1B), grouped key and value heads, a head width that
differs from hidden_size / head_count, a query_pre_attn_scalar that differs from head_dim (as in 27B), linear RoPE
scaling on the full layers and a final softcap. Weights are drawn at test time from a seed and written with our
writer under HF names; nothing is downloaded and nothing binary is checked in.

The reference model below is the spike's Gemma 3 math (spike/src/rastai_spike/gemma3.py, which spike experiment 01
found bit-identical to Hugging Face in fp32 with eager attention), ported as plain torch functions over HF-named
tensors. Tests never import spike code.
"""

import json
import math
import random
import time
from dataclasses import dataclass
from pathlib import Path

import pytest
import torch
from rastai_formats.generated.model import model_spec_from_json, model_spec_to_json
from rastai_models.attention_kernel import KERNEL_EAGER
from rastai_models.blocks.basic_ops import gelu_tanh
from rastai_models.caches.ring_cache import RingKeyValueCache
from rastai_models.compiler.compile import META_DEVICE
from rastai_models.families.family import (
    MAX_HEAD_DIM,
    MAX_WEIGHT_ELEMENTS,
    ROPE_PARAMETERS_KEY,
    ROPE_THETA_KEY,
    UNNAMED_MODEL,
    Family,
)
from rastai_models.families.gemma3 import FULL_ATTENTION, SLIDING_ATTENTION, Gemma3Family, gemma3_parameter_name
from rastai_models.families.registry import FAMILIES, find_family
from rastai_models.loading import MAX_CONFIG_BYTES, read_model_config

import rastai_formats
from rastai_formats import FormatsValidationError
from rastai_models import (
    ForwardContext,
    ModelError,
    SafetensorsFile,
    bind_weights,
    build_caches,
    compile_model,
    init_weights,
    load_model,
    write_weight_files,
)

GEMMA3_FIXTURES = Path("models/gemma3")
LLAMA2_FIXTURES = Path("models/llama/llama2")
LLAMA3_2_FIXTURES = Path("models/llama/llama3_2")
CONFIG_FILE = "config.json"
# Beside each tiny config, the same config as transformers 5.17.0's save_pretrained writes it (#343).
ROPE_PARAMETERS_FOLDER = "rope_parameters"
COUNTS_FILE = "expected_counts.json"
SEED = 62
OTHER_SEED = 63
BATCH_SIZE = 2
PROMPT_LENGTH = 11  # crosses the sliding window of 4 more than twice
MAX_LENGTH = 16
TOKENS_SEED = 7
# One shard: the tiny model is a few hundred kilobytes. A second size gives a sharded folder.
ONE_SHARD_BYTES = 1 << 30
SMALL_SHARD_BYTES = 64 * 1024
DECODE_TOLERANCE = 1e-10
# SDPA and eager in float32 sum in different orders; a wrong score scale moves logits by whole units.
KERNEL_TOLERANCE = 1e-4

NO_FAMILY_CODE = "RRS-M1001"
CONFIG_UNREADABLE_CODE = "RRS-M1004"
UNSUPPORTED_CODE = "RRS-M1005"
UNUSED_TENSOR_CODE = "RRS-M2003"

# The HF names of one Gemma 3 text layer's tensors, written out here rather than read from the family, so the
# mapping is checked against an independent list (transformers' Gemma3DecoderLayer).
HF_LAYER_TENSORS = (
    "input_layernorm.weight",
    "self_attn.q_proj.weight",
    "self_attn.k_proj.weight",
    "self_attn.v_proj.weight",
    "self_attn.o_proj.weight",
    "self_attn.q_norm.weight",
    "self_attn.k_norm.weight",
    "post_attention_layernorm.weight",
    "pre_feedforward_layernorm.weight",
    "mlp.gate_proj.weight",
    "mlp.up_proj.weight",
    "mlp.down_proj.weight",
    "post_feedforward_layernorm.weight",
)
HF_TOP_LEVEL_TENSORS = ("model.embed_tokens.weight", "model.norm.weight")

# Mutation testing of config.json (contracts 12.5, ADR-0037).
CONFIG_MUTATIONS = 400
MUTATION_SEED_PREFIX = "rastai_models.gemma3_config_mutations"
LLAMA_MUTATION_SEED_PREFIX = "rastai_models.llama_config_mutations"
MAX_EDITS_PER_MUTATION = 3
# The second pass (#336 B1): two size fields at once set to large values each field accepts alone, so their product,
# not one field, is what a family must bound. Its own seed prefix leaves the first pass's cases as they were.
SIZE_PAIR_MUTATIONS = 200
SIZE_PAIR_SEED_SUFFIX = "size_pairs"
SIZE_FIELDS = (
    "vocab_size",
    "hidden_size",
    "intermediate_size",
    "num_attention_heads",
    "num_key_value_heads",
    "head_dim",
    "num_hidden_layers",
    "max_position_embeddings",
)
LARGE_SIZES = (2**31 - 1, 2**31 - 2, 2**30, 2**20, 4096, 1)
MAX_SECONDS_PER_BUILD = 5.0
# A built spec with at most this many parameters also runs one token on the CPU; a bigger one (a mutated size far
# past the tiny model's) only compiles on meta, so the test stays quick. The tiny model has 102,688.
MAX_RUN_PARAMETERS = 2_000_000
# A repeated key's message stays readable however long the key is.
MAX_MESSAGE_CHARACTERS = 300
INTERESTING_BYTES = (b"{", b"}", b"[", b"]", b'"', b",", b":", b"null", b"-", b"0", b"1e999", b"\xff", b"NaN")
INTERESTING_VALUES = (None, True, False, 0, -1, 1, 2, 1.5, 2**31, 10**400, "", "linear", [], {}, [1], {"factor": 0})
GEMMA3_EXTRA_KEYS = ("layer_types", "tie_word_embeddings")
# Llama's own awkward values: the activation and scaling names it accepts, and llama3 rope_scaling objects with one
# field broken, so the mutations reach the scaling reader and the band check as well as the top-level fields.
LLAMA3_SCALING = {
    "factor": 32.0,
    "high_freq_factor": 4.0,
    "low_freq_factor": 1.0,
    "original_max_position_embeddings": 8192,
    "rope_type": "llama3",
}
LLAMA_INTERESTING_VALUES = INTERESTING_VALUES + (
    "silu",
    "llama3",
    {"rope_type": "default"},
    dict(LLAMA3_SCALING, low_freq_factor=4.0),
    dict(LLAMA3_SCALING, high_freq_factor=1e-12),
    dict(LLAMA3_SCALING, factor=1e-12),
    dict(LLAMA3_SCALING, factor=2**31 - 1),
    dict(LLAMA3_SCALING, original_max_position_embeddings=2**31 - 1),
    dict(LLAMA3_SCALING, low_freq_factor=1e-12, high_freq_factor=2**31 - 1),
    dict(LLAMA3_SCALING, low_freq_factor=1e-6, high_freq_factor=1e6),
    dict(LLAMA3_SCALING, factor=1.0),
    dict(LLAMA3_SCALING, rope_type="yarn"),
)
# The saved configs (#343) are mutated with the same values plus broken rope_parameters objects, and may gain the older
# RoPE fields, so the mutations reach the entry reader, its key check and the check that two layouts agree.
ROPE_PARAMETERS_SEED_PREFIX = "rastai_models.gemma3_rope_parameters_mutations"
LLAMA_ROPE_PARAMETERS_SEED_PREFIX = "rastai_models.llama_rope_parameters_mutations"
OLDER_ROPE_KEYS = (
    "rope_theta",
    "rope_local_base_freq",
    "rope_scaling",
    "partial_rotary_factor",
    "original_max_position_embeddings",
)
ROPE_ENTRY_VALUES = (
    {"rope_type": "default", "rope_theta": 1e4},
    {"rope_type": "linear", "rope_theta": 1e6, "factor": 8.0},
    {"rope_type": "linear", "rope_theta": 1e6},
    {"rope_type": "default", "rope_theta": 1e4, "factor": 8.0},
    {"rope_type": "yarn", "rope_theta": 1e4, "factor": 8.0},
    {"rope_type": "default", "rope_theta": 1e4, "partial_rotary_factor": 0.5},
    {"rope_type": "default", "rope_theta": 1e-12},
    {"type": "default"},
    # A rope_theta or partial_rotary_factor inside an object, and a kind by `type` alone (review round 1 of #362).
    {"rope_type": "linear", "factor": 8.0, "rope_theta": 5.0},
    {"rope_type": "linear", "factor": 8.0, "partial_rotary_factor": 1.0},
    {"type": "linear", "factor": 8.0},
    {"rope_type": "default", "rope_theta": None},
    8192,
)
GEMMA3_ROPE_PARAMETERS_VALUES = (
    INTERESTING_VALUES
    + ROPE_ENTRY_VALUES
    + (
        {"full_attention": {"rope_type": "default", "rope_theta": 1e6}, "sliding_attention": {"rope_type": "default"}},
        {
            "full_attention": {"rope_type": "linear", "factor": 2.0},
            "sliding_attention": {"rope_type": "linear", "factor": 2.0},
        },
        {"full_attention": {"rope_type": "default", "rope_theta": 1e6}, "sliding_attention": None},
        {"full_attention": {"rope_type": "default", "rope_theta": 1e6}, "global": {}},
    )
)
LLAMA_ROPE_PARAMETERS_VALUES = (
    LLAMA_INTERESTING_VALUES
    + ROPE_ENTRY_VALUES
    + (
        dict(LLAMA3_SCALING, rope_theta=5e5),
        dict(LLAMA3_SCALING, rope_theta=5e5, low_freq_factor=8.0),
        dict(LLAMA3_SCALING, rope_theta=5e5, beta_fast=32.0),
        {"full_attention": {"rope_type": "default", "rope_theta": 1e4}},
    )
)
LLAMA_EXTRA_KEYS = (
    "head_dim",
    "num_key_value_heads",
    "tie_word_embeddings",
    "rope_parameters",
    "partial_rotary_factor",
)


# ---- shared helpers ----


def tiny_config(fixtures_folder: Path, fixtures: Path = GEMMA3_FIXTURES) -> dict:
    return json.loads((fixtures_folder / fixtures / CONFIG_FILE).read_text(encoding="utf-8"))


def changed_config(fixtures_folder: Path, **changes) -> dict:
    config = tiny_config(fixtures_folder)
    config.update(changes)
    return config


def hf_tensor_names(config: dict) -> list[str]:
    names = list(HF_TOP_LEVEL_TENSORS)
    for layer_index in range(config["num_hidden_layers"]):
        for tensor in HF_LAYER_TENSORS:
            names.append(f"model.layers.{layer_index}.{tensor}")
    return names


def source_model(config: dict, dtype: torch.dtype = torch.float32, seed: int = SEED):
    """The family's model with seeded weights. init_weights starts every offset norm at zero (a scale of one), so the
    norms' weights are drawn again here: a test of the (1 + weight) order needs weights that aren't zero."""
    model = compile_model(Gemma3Family().build_spec(config), "cpu", dtype)
    init_weights(model, seed)
    generator = torch.Generator().manual_seed(seed)
    with torch.no_grad():
        for parameter in model.graph_parameters().values():
            if parameter.dim() == 1:
                parameter.copy_(torch.randn(parameter.shape, generator=generator) * 0.5)
    return model.eval()


def hf_tensors(model, config: dict) -> dict[str, torch.Tensor]:
    """The model's parameters under their HF names, through the family's own mapping (each name checked by the
    acceptance test against the independent list above)."""
    by_path = model.graph_parameters()
    tensors = {}
    for hf_name in hf_tensor_names(config):
        tensors[hf_name] = by_path[gemma3_parameter_name(hf_name)].detach().clone()
    return tensors


def write_model_folder(folder: Path, config: dict, tensors: dict[str, torch.Tensor], shard_bytes: int) -> Path:
    folder.mkdir(parents=True, exist_ok=True)
    (folder / CONFIG_FILE).write_text(json.dumps(config), encoding="utf-8")
    write_weight_files(folder, tensors, shard_bytes)
    return folder


def prompt_tokens(config: dict, length: int = PROMPT_LENGTH) -> torch.Tensor:
    generator = torch.Generator().manual_seed(TOKENS_SEED)
    return torch.randint(0, config["vocab_size"], (BATCH_SIZE, length), generator=generator)


def eager_logits(model, tokens: torch.Tensor) -> torch.Tensor:
    with torch.inference_mode():
        return model(tokens, context=ForwardContext(attention_kernel=KERNEL_EAGER))


def node_attributes(spec, block_id: str, node_id: str) -> dict:
    for graph_node in spec.blocks[block_id].nodes:
        if graph_node.node_id == node_id:
            return graph_node.attributes
    raise KeyError(node_id)


# ---- the reference: spike gemma3.py's math, ported to plain functions over HF-named tensors ----


def reference_norm(values: torch.Tensor, weight: torch.Tensor, epsilon: float) -> torch.Tensor:
    values_32 = values.float()
    normalized = values_32 * torch.rsqrt(values_32.pow(2).mean(-1, keepdim=True) + epsilon)
    return (normalized * (1.0 + weight.float())).type_as(values)


def reference_rope_tables(config: dict, kind: str, length: int, dtype: torch.dtype):
    head_dim = config["head_dim"]
    if kind == "full_attention":
        base, scale = float(config["rope_theta"]), float(config["rope_scaling"]["factor"])
    else:
        base, scale = float(config["rope_local_base_freq"]), 1.0
    exponents = torch.arange(0, head_dim, 2, dtype=torch.float32) / head_dim
    inverse_frequencies = 1.0 / (base**exponents) / scale
    angles = torch.arange(length)[:, None].float() * inverse_frequencies[None, :]
    angles = torch.cat((angles, angles), dim=-1)
    return angles.cos().to(dtype), angles.sin().to(dtype)


def reference_rotate(values: torch.Tensor, cosine: torch.Tensor, sine: torch.Tensor) -> torch.Tensor:
    first_half, second_half = values.chunk(2, dim=-1)
    return values * cosine + torch.cat((-second_half, first_half), dim=-1) * sine


def reference_attention(config: dict, weights: dict, prefix: str, hidden: torch.Tensor, kind: str) -> torch.Tensor:
    batch_size, length, _ = hidden.shape
    head_dim = config["head_dim"]
    head_count, kv_head_count = config["num_attention_heads"], config["num_key_value_heads"]
    epsilon = config["rms_norm_eps"]

    def heads(name: str, count: int) -> torch.Tensor:
        projected = torch.nn.functional.linear(hidden, weights[f"{prefix}self_attn.{name}.weight"])
        return projected.view(batch_size, length, count, head_dim).transpose(1, 2)

    queries = reference_norm(heads("q_proj", head_count), weights[f"{prefix}self_attn.q_norm.weight"], epsilon)
    keys = reference_norm(heads("k_proj", kv_head_count), weights[f"{prefix}self_attn.k_norm.weight"], epsilon)
    values = heads("v_proj", kv_head_count)
    cosine, sine = reference_rope_tables(config, kind, length, hidden.dtype)
    queries, keys = reference_rotate(queries, cosine, sine), reference_rotate(keys, cosine, sine)
    group_size = head_count // kv_head_count
    keys, values = keys.repeat_interleave(group_size, dim=1), values.repeat_interleave(group_size, dim=1)

    positions = torch.arange(length)
    allowed = positions[None, :] <= positions[:, None]
    if kind == "sliding_attention":
        allowed &= positions[None, :] > positions[:, None] - config["sliding_window"]
    scores = torch.matmul(queries, keys.transpose(2, 3)) * config["query_pre_attn_scalar"] ** -0.5
    scores = scores.masked_fill(~allowed[None, None], float("-inf"))
    pattern = torch.softmax(scores, dim=-1, dtype=torch.float32).to(queries.dtype)
    mixed = torch.matmul(pattern, values).transpose(1, 2).reshape(batch_size, length, head_count * head_dim)
    return torch.nn.functional.linear(mixed, weights[f"{prefix}self_attn.o_proj.weight"])


def reference_feed_forward(weights: dict, prefix: str, hidden: torch.Tensor) -> torch.Tensor:
    linear = torch.nn.functional.linear
    gate = torch.nn.functional.gelu(linear(hidden, weights[f"{prefix}mlp.gate_proj.weight"]), approximate="tanh")
    return linear(
        gate * linear(hidden, weights[f"{prefix}mlp.up_proj.weight"]), weights[f"{prefix}mlp.down_proj.weight"]
    )


def reference_layer_kinds(config: dict) -> list[str]:
    pattern = config["sliding_window_pattern"]
    return [
        "full_attention" if (index + 1) % pattern == 0 else "sliding_attention"
        for index in range(config["num_hidden_layers"])
    ]


def reference_logits(config: dict, weights: dict, tokens: torch.Tensor) -> torch.Tensor:
    epsilon = config["rms_norm_eps"]
    embedding = weights["model.embed_tokens.weight"]
    scale = torch.tensor(config["hidden_size"] ** 0.5, dtype=torch.float32).to(embedding.dtype)
    hidden = torch.nn.functional.embedding(tokens, embedding) * scale
    for layer_index, kind in enumerate(reference_layer_kinds(config)):
        prefix = f"model.layers.{layer_index}."
        attention_in = reference_norm(hidden, weights[f"{prefix}input_layernorm.weight"], epsilon)
        attention_out = reference_attention(config, weights, prefix, attention_in, kind)
        hidden = hidden + reference_norm(attention_out, weights[f"{prefix}post_attention_layernorm.weight"], epsilon)
        feedforward_in = reference_norm(hidden, weights[f"{prefix}pre_feedforward_layernorm.weight"], epsilon)
        feedforward_out = reference_feed_forward(weights, prefix, feedforward_in)
        hidden = hidden + reference_norm(
            feedforward_out, weights[f"{prefix}post_feedforward_layernorm.weight"], epsilon
        )
    hidden = reference_norm(hidden, weights["model.norm.weight"], epsilon)
    logits = torch.nn.functional.linear(hidden, embedding)
    softcap = config["final_logit_softcapping"]
    return torch.tanh(logits / softcap) * softcap


# ---- find_family ----


def test_find_family_picks_gemma3_for_the_tiny_config(fixtures_folder) -> None:
    family = find_family(tiny_config(fixtures_folder))
    assert isinstance(family, Gemma3Family)
    assert isinstance(family, Family)
    assert family.name == "gemma3"


@pytest.mark.parametrize(
    "model_type", ["mistral", "llama4_text", "gemma2", "Llama", "Gemma3_text", "", None, 3, ["gemma3_text"]]
)
def test_no_family_claims_an_unknown_model_type(fixtures_folder, model_type) -> None:
    config = changed_config(fixtures_folder, model_type=model_type)
    assert find_family(config) is None
    assert not any(family.claims(config) for family in FAMILIES)


def test_a_config_without_a_model_type_has_no_family(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    del config["model_type"]
    assert find_family(config) is None


def test_no_two_families_claim_one_model_type() -> None:
    claimed = [model_type for family in FAMILIES for model_type in family.model_types]
    assert len(claimed) == len(set(claimed))


def test_load_model_refuses_a_folder_no_family_claims(tmp_path, fixtures_folder) -> None:
    config = changed_config(fixtures_folder, model_type="mistral")
    write_model_folder(tmp_path, config, {"model.norm.weight": torch.ones(4)}, ONE_SHARD_BYTES)
    with pytest.raises(ModelError) as raised:
        load_model(tmp_path, "cpu", torch.float32)
    assert raised.value.code == NO_FAMILY_CODE


# ---- the acceptance test: names, fills and counts ----


def test_every_hf_tensor_name_maps_and_every_parameter_fills(tmp_path, fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    family = find_family(config)
    model = compile_model(family.build_spec(config), "cpu", torch.float32)
    parameter_names = list(model.graph_parameters())
    mapped = [family.parameter_name(hf_name) for hf_name in hf_tensor_names(config)]
    # Both directions, strictly: every HF name maps, no two to one parameter, and every parameter is reached.
    assert None not in mapped
    assert len(mapped) == len(set(mapped))
    assert sorted(mapped) == sorted(parameter_names)

    source = source_model(config)
    folder = write_model_folder(tmp_path / "model", config, hf_tensors(source, config), ONE_SHARD_BYTES)
    loaded = load_model(folder, "cpu", torch.float32)
    loaded_parameters = loaded.graph_parameters()
    for name, parameter in source.graph_parameters().items():
        assert torch.equal(loaded_parameters[name], parameter), name


def test_parameter_counts_equal_the_fixture_and_the_config(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    expected = json.loads((fixtures_folder / GEMMA3_FIXTURES / COUNTS_FILE).read_text(encoding="utf-8"))
    assert expected["config"] == (Path("fixtures") / GEMMA3_FIXTURES / CONFIG_FILE).as_posix()
    model = compile_model(Gemma3Family().build_spec(config), "cpu", torch.float32)

    assert sum(parameter.numel() for parameter in model.parameters()) == expected["parameter_count"]
    trainable = sum(parameter.numel() for parameter in model.parameters() if parameter.requires_grad)
    assert trainable == expected["trainable_parameter_count"]
    node_counts = {step.node.node_id: 0 for step in model.graph_steps}
    for name, parameter in model.graph_parameters().items():
        node_counts[parameter_node(name)] += parameter.numel()
    assert node_counts == expected["node_parameter_counts"]
    assert expected["parameter_count"] == gemma3_parameter_count(config)


def parameter_node(parameter_name: str) -> str:
    """The node path of a parameter: an attention's query and key norms sit one level deeper than its projections."""
    for nested in (".query_norm.weight", ".key_norm.weight"):
        if parameter_name.endswith(nested):
            return parameter_name.removesuffix(nested)
    return parameter_name.rsplit(".", 1)[0]


def gemma3_parameter_count(config: dict) -> int:
    """Gemma 3's parameter count from its config: a tied embedding, per layer four norms, the attention projections
    with their query and key norms and the gated feed-forward, then the final norm."""
    hidden, intermediate = config["hidden_size"], config["intermediate_size"]
    head_dim = config["head_dim"]
    query_width = config["num_attention_heads"] * head_dim
    key_value_width = config["num_key_value_heads"] * head_dim
    attention = 2 * hidden * query_width + 2 * hidden * key_value_width + 2 * head_dim
    layer = 4 * hidden + attention + 3 * hidden * intermediate
    return config["vocab_size"] * hidden + config["num_hidden_layers"] * layer + hidden


# ---- the spec, compile and forward ----


def test_the_built_spec_validates_again_and_compiles(fixtures_folder) -> None:
    spec = Gemma3Family().build_spec(tiny_config(fixtures_folder))
    again = model_spec_from_json(
        json.loads(rastai_formats.load_model_spec(json.dumps(model_spec_to_json(spec)).encode()))
    )
    assert again == spec
    assert [output.graph_node for output in spec.outputs] == ["unembed"]
    model = compile_model(spec, META_DEVICE, torch.bfloat16)
    assert model.head_path == "unembed"


@pytest.mark.parametrize("dtype", [torch.float32, torch.bfloat16])
def test_a_forward_pass_runs_in_fp32_and_bf16(fixtures_folder, dtype) -> None:
    config = tiny_config(fixtures_folder)
    model = source_model(config, dtype)
    logits = model(prompt_tokens(config))
    assert logits.shape == (BATCH_SIZE, PROMPT_LENGTH, config["vocab_size"])
    assert logits.dtype == dtype
    assert torch.isfinite(logits).all()


def test_loaded_logits_are_deterministic_and_equal_the_directly_bound_ones(tmp_path, fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    source = source_model(config)
    folder = write_model_folder(tmp_path / "model", config, hf_tensors(source, config), SMALL_SHARD_BYTES)
    assert (folder / "model.safetensors.index.json").exists()
    tokens = prompt_tokens(config)
    first = load_model(folder, "cpu", torch.float32)(tokens)
    second = load_model(folder, "cpu", torch.float32)(tokens)
    assert torch.equal(first, second)

    family = Gemma3Family()
    bound = compile_model(family.build_spec(config), "cpu", torch.float32)
    files = [SafetensorsFile(path) for path in sorted(folder.glob("model-*.safetensors"))]
    try:
        bind_weights(bound, files, family=family)
    finally:
        for weight_file in files:
            weight_file.close()
    assert torch.equal(bound.eval()(tokens), first)
    assert torch.equal(source(tokens), first)


@pytest.mark.parametrize("dtype", [torch.float32, torch.bfloat16])
def test_eager_logits_equal_the_ported_reference_bit_for_bit(fixtures_folder, dtype) -> None:
    """The spike's fp32 parity (bit-identical with eager attention) rests on the precision details; the reference is
    that math, so any detail done another way shows up here, in bf16 most of all."""
    config = tiny_config(fixtures_folder)
    model = source_model(config, dtype)
    tokens = prompt_tokens(config)
    expected = reference_logits(config, hf_tensors(model, config), tokens)
    assert torch.equal(eager_logits(model, tokens), expected)


@pytest.mark.parametrize("kernel", ["sdpa", "math"])
def test_the_sdpa_kernels_get_the_score_scale_too(fixtures_folder, kernel) -> None:
    """SDPA scales by 1/sqrt(head_dim) unless told otherwise; with the config's scale it agrees with eager to within
    float32 rounding (eager's softmax is float32 whatever the model's dtype, so float64 wouldn't be tighter)."""
    config = tiny_config(fixtures_folder)
    model = source_model(config)
    tokens = prompt_tokens(config)
    with torch.inference_mode():
        sdpa_logits = model(tokens, context=ForwardContext(attention_kernel=kernel))
    assert torch.allclose(sdpa_logits, eager_logits(model, tokens), atol=KERNEL_TOLERANCE, rtol=0)


# ---- each precision detail, against its other way ----


def test_every_norm_scales_by_one_plus_its_weight(fixtures_folder) -> None:
    spec = Gemma3Family().build_spec(tiny_config(fixtures_folder))
    for block_id in ("sliding_layer", "full_layer"):
        for graph_node in spec.blocks[block_id].nodes:
            if graph_node.op == "rms_norm":
                assert graph_node.attributes["scale_offset"] is True, graph_node.node_id
            if graph_node.op == "attention":
                assert graph_node.attributes["qk_norm"] is True
                assert graph_node.attributes["qk_norm_scale_offset"] is True
    final_norm = next(graph_node for graph_node in spec.graph.nodes if graph_node.node_id == "final_norm_out")
    assert final_norm.attributes["scale_offset"] is True


def test_the_norm_multiplies_in_float32_before_it_casts_down(fixtures_folder) -> None:
    """bf16 norm outputs equal float32 math cast once at the end, and differ from casting before the multiply."""
    config = tiny_config(fixtures_folder)
    model = source_model(config, torch.bfloat16)
    norm = model.op_modules[[step.node.node_id for step in model.graph_steps].index("blocks.0.input_norm")]
    values = torch.randn(BATCH_SIZE, PROMPT_LENGTH, config["hidden_size"], generator=torch.Generator().manual_seed(3))
    values = (values * 3).to(torch.bfloat16)
    output = norm(values)
    values_32 = values.float()
    normalized = values_32 * torch.rsqrt(values_32.pow(2).mean(-1, keepdim=True) + config["rms_norm_eps"])
    assert torch.equal(output, (normalized * (1.0 + norm.weight.float())).to(torch.bfloat16))
    cast_first = normalized.to(torch.bfloat16) * (1.0 + norm.weight)
    assert not torch.equal(output, cast_first)


def test_the_query_and_key_norms_scale_by_one_plus_their_weight(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    model = source_model(config)
    attention = model.op_modules[[step.node.node_id for step in model.graph_steps].index("blocks.0.attention")]
    values = torch.randn(1, 2, 3, config["head_dim"], generator=torch.Generator().manual_seed(4))
    normalized = values * torch.rsqrt(values.pow(2).mean(-1, keepdim=True) + config["rms_norm_eps"])
    assert torch.equal(attention.query_norm(values), normalized * (1.0 + attention.query_norm.weight))
    assert torch.equal(attention.key_norm(values), normalized * (1.0 + attention.key_norm.weight))


class RecordingHook:
    def __init__(self) -> None:
        self.points: dict[str, torch.Tensor] = {}

    def at_point(self, point_name: str, tensor: torch.Tensor) -> torch.Tensor:
        self.points[point_name] = tensor
        return tensor


def test_the_embedding_scale_is_cast_to_the_weight_dtype_before_it_multiplies(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    model = source_model(config, torch.bfloat16)
    tokens = prompt_tokens(config)
    hook = RecordingHook()
    with torch.inference_mode():
        model(tokens, context=ForwardContext(hook=hook))
    looked_up = torch.nn.functional.embedding(tokens, model.graph_parameters()["embedding.weight"])
    # sqrt(32) is 5.65685..., which bf16 holds as 5.65625: the reference multiplies by the rounded value.
    rounded_scale = torch.tensor(math.sqrt(config["hidden_size"]), dtype=torch.float32).to(torch.bfloat16)
    assert torch.equal(hook.points["embedding"], looked_up * rounded_scale)
    scaled_in_float32 = (looked_up.float() * math.sqrt(config["hidden_size"])).to(torch.bfloat16)
    assert not torch.equal(hook.points["embedding"], scaled_in_float32)


def test_the_final_logits_are_softcapped_with_the_config_value(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    model = source_model(config)
    tokens = prompt_tokens(config)
    hook = RecordingHook()
    with torch.inference_mode():
        logits = model(tokens, context=ForwardContext(hook=hook))
        raw = torch.nn.functional.linear(hook.points["final_norm_out"], model.graph_parameters()["embedding.weight"])
    cap = config["final_logit_softcapping"]
    assert torch.equal(logits, torch.tanh(raw / cap) * cap)
    assert logits.abs().max() < cap


def test_a_config_without_a_softcap_builds_none(fixtures_folder) -> None:
    config = changed_config(fixtures_folder, final_logit_softcapping=None)
    spec = Gemma3Family().build_spec(config)
    unembed = next(graph_node for graph_node in spec.graph.nodes if graph_node.node_id == "unembed")
    assert "final_softcap" not in unembed.attributes
    assert unembed.attributes["tied"] is True


def test_scores_are_scaled_by_query_pre_attn_scalar(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    spec = Gemma3Family().build_spec(config)
    for block_id in ("sliding_layer", "full_layer"):
        assert node_attributes(spec, block_id, "attention")["score_scale"] == 24**-0.5
    # 24 ** -0.5 is not 16 ** -0.5: a family that used head_dim would differ, and the reference test would see it.
    assert config["query_pre_attn_scalar"] != config["head_dim"]


def test_the_feed_forward_is_gated_with_the_tanh_gelu(fixtures_folder) -> None:
    spec = Gemma3Family().build_spec(tiny_config(fixtures_folder))
    feed_forward = node_attributes(spec, "sliding_layer", "feedforward")
    assert (feed_forward["variant"], feed_forward["activation"]) == ("gated", "gelu_tanh")
    values = torch.linspace(-3, 3, 13)
    assert torch.equal(gelu_tanh(values), torch.nn.functional.gelu(values, approximate="tanh"))
    assert not torch.equal(gelu_tanh(values), torch.nn.functional.gelu(values))


def layer_blocks(spec) -> list[str]:
    return [graph_node.block_ref for graph_node in spec.graph.nodes if graph_node.op == "block"]


def test_sliding_and_full_layers_follow_the_pattern(fixtures_folder) -> None:
    spec = Gemma3Family().build_spec(tiny_config(fixtures_folder))
    sliding, full = "sliding_layer", "full_layer"
    assert layer_blocks(spec) == [sliding] * 5 + [full] + [sliding] * 2
    instance_ids = [graph_node.node_id for graph_node in spec.graph.nodes if graph_node.op == "block"]
    assert instance_ids == [f"blocks.{index}" for index in range(8)]


def test_layer_types_take_precedence_over_the_pattern(fixtures_folder) -> None:
    layer_types = ["full_attention", "sliding_attention"] * 4
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, layer_types=layer_types))
    assert layer_blocks(spec) == ["full_layer", "sliding_layer"] * 4


def test_the_two_layer_kinds_have_their_window_and_rope(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    spec = Gemma3Family().build_spec(config)
    sliding = node_attributes(spec, "sliding_layer", "attention")
    full = node_attributes(spec, "full_layer", "attention")
    assert (sliding["variant"], sliding["window"]) == ("sliding", config["sliding_window"])
    assert sliding["rope"] == {"base": config["rope_local_base_freq"]}
    assert full["variant"] == "gqa"
    assert "window" not in full
    assert full["rope"] == {"base": config["rope_theta"], "scaling": "linear", "factor": 8.0}


def test_full_layers_without_rope_scaling_use_their_base_alone(fixtures_folder) -> None:
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, rope_scaling=None))
    assert node_attributes(spec, "full_layer", "attention")["rope"] == {"base": 1000000.0}


def test_the_compiled_layers_have_the_kind_of_their_block(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    model = compile_model(Gemma3Family().build_spec(config), META_DEVICE, torch.float32)
    windows = {}
    for step, op_module in zip(model.graph_steps, model.op_modules, strict=True):
        if step.node.op == "attention":
            windows[step.node.node_id] = op_module.window
    expected_windows = {f"blocks.{index}.attention": 4 for index in range(8)}
    expected_windows["blocks.5.attention"] = None
    assert windows == expected_windows


# ---- caches ----


def test_caches_give_one_per_attention_layer_and_rings_exactly_on_the_sliding_ones(fixtures_folder) -> None:
    model = source_model(tiny_config(fixtures_folder))
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    assert sorted(caches.caches) == sorted(f"blocks.{index}.attention" for index in range(8))
    rings = sorted(path for path, cache in caches.caches.items() if isinstance(cache, RingKeyValueCache))
    assert rings == sorted(f"blocks.{index}.attention" for index in (0, 1, 2, 3, 4, 6, 7))


def test_token_by_token_decode_equals_one_full_pass(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    model = source_model(config, torch.float64)
    tokens = prompt_tokens(config)
    with torch.inference_mode():
        expected = model(tokens)
        caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
        pieces = []
        for index in range(PROMPT_LENGTH):
            pieces.append(model(tokens[:, index : index + 1], context=ForwardContext(caches=caches)))
    assert caches.length == PROMPT_LENGTH
    assert torch.allclose(torch.cat(pieces, dim=1), expected, atol=DECODE_TOLERANCE, rtol=0)


# ---- tensor names ----


@pytest.mark.parametrize(
    "hf_name",
    [
        "lm_head.weight",
        "model.layers.01.input_layernorm.weight",
        "model.layers.-1.input_layernorm.weight",
        "model.layers.\u0663.input_layernorm.weight",
        "model.layers.1.input_layernorm.bias",
        "model.layers.1",
        "model.layers..input_layernorm.weight",
        "model.embed_tokens.weight.extra",
        "language_model.model.embed_tokens.weight",
        "",
    ],
)
def test_a_name_the_family_doesnt_know_maps_to_none(hf_name) -> None:
    assert gemma3_parameter_name(hf_name) is None


def test_plain_layer_names_map_to_their_layer() -> None:
    assert gemma3_parameter_name("model.layers.0.self_attn.q_norm.weight") == "blocks.0.attention.query_norm.weight"
    assert gemma3_parameter_name("model.layers.10.mlp.down_proj.weight") == "blocks.10.feedforward.down_weight"
    assert gemma3_parameter_name("model.norm.weight") == "final_norm_out.weight"


def test_a_tensor_the_family_doesnt_know_is_refused_by_name(tmp_path, fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    tensors = hf_tensors(source_model(config), config)
    tensors["lm_head.weight"] = tensors["model.embed_tokens.weight"].clone()
    folder = write_model_folder(tmp_path / "model", config, tensors, ONE_SHARD_BYTES)
    with pytest.raises(ModelError) as raised:
        load_model(folder, "cpu", torch.float32)
    assert raised.value.code == UNUSED_TENSOR_CODE
    assert "lm_head.weight" in raised.value.message


# ---- config errors ----


@pytest.mark.parametrize(
    ("changes", "code"),
    [
        ({"hidden_size": None}, CONFIG_UNREADABLE_CODE),
        ({"hidden_size": "32"}, CONFIG_UNREADABLE_CODE),
        ({"hidden_size": 32.0}, CONFIG_UNREADABLE_CODE),
        ({"hidden_size": True}, CONFIG_UNREADABLE_CODE),
        ({"hidden_size": 0}, CONFIG_UNREADABLE_CODE),
        ({"vocab_size": 2**31}, CONFIG_UNREADABLE_CODE),
        ({"num_hidden_layers": 1025}, CONFIG_UNREADABLE_CODE),
        ({"num_key_value_heads": 3}, CONFIG_UNREADABLE_CODE),
        ({"rope_theta": -1.0}, CONFIG_UNREADABLE_CODE),
        ({"rope_theta": 10**400}, CONFIG_UNREADABLE_CODE),
        # Contracts 5.3's RoPE ranges: a base or a factor below 1e-6 is refused by name, not by the spec's validation.
        ({"rope_theta": 9.99e-7}, CONFIG_UNREADABLE_CODE),
        ({"rope_local_base_freq": 1e-12}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": {"rope_type": "linear", "factor": 9.99e-7}}, CONFIG_UNREADABLE_CODE),
        # A rope_scaling names its kind at most once: a null or two that disagree is unreadable.
        # A kind left out is the default kind, which Gemma 3's rope_scaling may not be (#343 review round 2).
        ({"rope_scaling": {"factor": 8.0}}, UNSUPPORTED_CODE),
        ({"rope_scaling": {"rope_type": None, "factor": 8.0}}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": {"rope_type": "linear", "type": "dynamic", "factor": 8.0}}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": {"rope_type": None, "type": "linear", "factor": 8.0}}, CONFIG_UNREADABLE_CODE),
        # Each size fits alone, but a weight they size together would overflow: B1 of the #336 review.
        (
            {"hidden_size": 2**31 - 1, "num_attention_heads": 2**31 - 2, "num_key_value_heads": 1, "head_dim": 4096},
            CONFIG_UNREADABLE_CODE,
        ),
        ({"vocab_size": 2**31 - 1, "hidden_size": 2**31 - 1}, CONFIG_UNREADABLE_CODE),
        ({"intermediate_size": 2**31 - 1, "hidden_size": 2**20}, CONFIG_UNREADABLE_CODE),
        ({"query_pre_attn_scalar": "24"}, CONFIG_UNREADABLE_CODE),
        ({"query_pre_attn_scalar": 5e-324}, CONFIG_UNREADABLE_CODE),
        ({"query_pre_attn_scalar": 1e300}, CONFIG_UNREADABLE_CODE),
        ({"rms_norm_eps": 5e-324}, CONFIG_UNREADABLE_CODE),
        ({"head_dim": 15}, CONFIG_UNREADABLE_CODE),
        ({"head_dim": 4098}, CONFIG_UNREADABLE_CODE),
        ({"head_dim": 2**30}, CONFIG_UNREADABLE_CODE),
        ({"final_logit_softcapping": 0}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": "linear"}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": {"rope_type": "linear"}}, CONFIG_UNREADABLE_CODE),
        ({"sliding_window_pattern": 0}, CONFIG_UNREADABLE_CODE),
        ({"layer_types": "sliding_attention"}, CONFIG_UNREADABLE_CODE),
        ({"layer_types": ["sliding_attention"] * 7}, CONFIG_UNREADABLE_CODE),
        ({"layer_types": [1] * 8}, CONFIG_UNREADABLE_CODE),
        ({"hidden_activation": None}, CONFIG_UNREADABLE_CODE),
        ({"attention_bias": "no"}, CONFIG_UNREADABLE_CODE),
        ({"model_type": "gemma3"}, UNSUPPORTED_CODE),
        ({"hidden_activation": "gelu"}, UNSUPPORTED_CODE),
        ({"attn_logit_softcapping": 50.0}, UNSUPPORTED_CODE),
        ({"attention_bias": True}, UNSUPPORTED_CODE),
        ({"tie_word_embeddings": False}, UNSUPPORTED_CODE),
        ({"use_bidirectional_attention": True}, UNSUPPORTED_CODE),
        ({"rms_norm_eps": 1e-5}, UNSUPPORTED_CODE),
        ({"rope_scaling": {"rope_type": "yarn", "factor": 8.0}}, UNSUPPORTED_CODE),
        ({"layer_types": ["chunked_attention"] * 8}, UNSUPPORTED_CODE),
    ],
)
def test_a_config_the_family_cant_build_gives_its_code(fixtures_folder, changes, code) -> None:
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(changed_config(fixtures_folder, **changes))
    assert raised.value.code == code


# ---- the transformers 5 rope_parameters layout (#343) ----


def saved_config(fixtures_folder: Path, fixtures: Path = GEMMA3_FIXTURES, **changes) -> dict:
    """A tiny config as transformers 5.17.0's save_pretrained writes it (rope_parameters, layer_types, dtype, none of
    the older RoPE fields): `<fixtures>/rope_parameters/config.json`, which tests/parity checks against the library."""
    config = tiny_config(fixtures_folder, fixtures / ROPE_PARAMETERS_FOLDER)
    config.update(changes)
    return config


def saved_rope_entry(fixtures_folder: Path, layer_type: str, **changes) -> dict:
    """The saved Gemma 3 config's rope_parameters with one layer type's entry changed (a change to None removes the
    key)."""
    rope_parameters = saved_config(fixtures_folder)["rope_parameters"]
    entry = dict(rope_parameters[layer_type])
    for key, value in changes.items():
        if value is None:
            entry.pop(key, None)
        else:
            entry[key] = value
    rope_parameters[layer_type] = entry
    return rope_parameters


@pytest.mark.parametrize("fixtures", [GEMMA3_FIXTURES, LLAMA2_FIXTURES, LLAMA3_2_FIXTURES])
def test_a_config_transformers_5_saved_builds_the_spec_of_the_older_layout(fixtures_folder, fixtures) -> None:
    """Each tiny config and the same config as the pinned transformers writes it build one spec, byte for byte, with
    the family picked from either: the RoPE of every layer, the layer kinds (layer_types in the saved one, the
    pattern in the older) and the dtype default (dtype in the saved one, torch_dtype in the older) included."""
    older = tiny_config(fixtures_folder, fixtures)
    newer = saved_config(fixtures_folder, fixtures)
    assert ROPE_PARAMETERS_KEY in newer and ROPE_THETA_KEY not in newer and "torch_dtype" not in newer
    older_spec = find_family(older).build_spec(older)
    newer_spec = find_family(newer).build_spec(newer)
    assert model_spec_to_json(newer_spec) == model_spec_to_json(older_spec)


@pytest.mark.parametrize(
    ("rope_parameters", "code"),
    [
        ("default", CONFIG_UNREADABLE_CODE),
        ([], CONFIG_UNREADABLE_CODE),
        # Both layer types' entries are required, and each is an object.
        ({"full_attention": {"rope_type": "default", "rope_theta": 1e6}}, CONFIG_UNREADABLE_CODE),
        ({"sliding_attention": {"rope_type": "default", "rope_theta": 1e4}}, CONFIG_UNREADABLE_CODE),
        (
            {"full_attention": None, "sliding_attention": {"rope_type": "default", "rope_theta": 1e4}},
            CONFIG_UNREADABLE_CODE,
        ),
        (
            {"full_attention": [], "sliding_attention": {"rope_type": "default", "rope_theta": 1e4}},
            CONFIG_UNREADABLE_CODE,
        ),
        # One object for every layer is Llama's layout, not Gemma 3's; a layer type the family doesn't build.
        ({"rope_type": "default", "rope_theta": 1e6}, UNSUPPORTED_CODE),
        (
            {
                "full_attention": {"rope_type": "default", "rope_theta": 1e6},
                "sliding_attention": {"rope_type": "default", "rope_theta": 1e4},
                "chunked_attention": {"rope_type": "default", "rope_theta": 1e4},
            },
            UNSUPPORTED_CODE,
        ),
    ],
)
def test_a_rope_parameters_of_another_shape_gives_its_code(fixtures_folder, rope_parameters, code) -> None:
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(saved_config(fixtures_folder, rope_parameters=rope_parameters))
    assert raised.value.code == code


@pytest.mark.parametrize(
    ("layer_type", "changes", "code"),
    [
        # Kind left out: transformers' default, which has no factor; it would drop the full layers' scaling.
        (FULL_ATTENTION, {"rope_type": None}, UNSUPPORTED_CODE),
        (FULL_ATTENTION, {"type": "default"}, CONFIG_UNREADABLE_CODE),
        (FULL_ATTENTION, {"factor": None}, CONFIG_UNREADABLE_CODE),
        (FULL_ATTENTION, {"factor": "8"}, CONFIG_UNREADABLE_CODE),
        (FULL_ATTENTION, {"factor": 9.99e-7}, CONFIG_UNREADABLE_CODE),
        (FULL_ATTENTION, {"rope_theta": 9.99e-7}, CONFIG_UNREADABLE_CODE),
        (FULL_ATTENTION, {"rope_theta": True}, CONFIG_UNREADABLE_CODE),
        (SLIDING_ATTENTION, {"rope_theta": -1.0}, CONFIG_UNREADABLE_CODE),
        (SLIDING_ATTENTION, {"partial_rotary_factor": "1"}, CONFIG_UNREADABLE_CODE),
        # No base in the entry and no older field to fall back on.
        (FULL_ATTENTION, {"rope_theta": None}, CONFIG_UNREADABLE_CODE),
        (SLIDING_ATTENTION, {"rope_theta": None}, CONFIG_UNREADABLE_CODE),
        # A kind Gemma 3 doesn't build on that layer type, a key no kind has, a key of another kind, part of a head.
        (FULL_ATTENTION, {"rope_type": "yarn"}, UNSUPPORTED_CODE),
        (FULL_ATTENTION, {"rope_type": "llama3"}, UNSUPPORTED_CODE),
        (SLIDING_ATTENTION, {"rope_type": "linear", "factor": 2.0}, UNSUPPORTED_CODE),
        (SLIDING_ATTENTION, {"factor": 2.0}, UNSUPPORTED_CODE),
        (FULL_ATTENTION, {"original_max_position_embeddings": 8192}, UNSUPPORTED_CODE),
        (FULL_ATTENTION, {"attention_factor": 1.0}, UNSUPPORTED_CODE),
        (SLIDING_ATTENTION, {"partial_rotary_factor": 0.25}, UNSUPPORTED_CODE),
    ],
)
def test_a_rope_parameters_entry_the_family_cant_read_gives_its_code(fixtures_folder, layer_type, changes, code):
    rope_parameters = saved_rope_entry(fixtures_folder, layer_type, **changes)
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(saved_config(fixtures_folder, rope_parameters=rope_parameters))
    assert raised.value.code == code


def test_a_sliding_layer_scaled_by_rope_parameters_is_named_and_refused(fixtures_folder) -> None:
    rope_parameters = saved_rope_entry(fixtures_folder, SLIDING_ATTENTION, rope_type="linear", factor=2.0)
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(saved_config(fixtures_folder, rope_parameters=rope_parameters), "'tiny'")
    assert raised.value.code == UNSUPPORTED_CODE
    assert raised.value.message == (
        "'tiny' is a gemma3 model with the RoPE type 'linear' in rope_parameters.sliding_attention, "
        "which Rastai's gemma3 family doesn't support."
    )


def test_an_entry_rope_parameters_doesnt_have_is_named_and_refused(fixtures_folder) -> None:
    rope_parameters = dict(saved_config(fixtures_folder)["rope_parameters"], chunked_attention={})
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(saved_config(fixtures_folder, rope_parameters=rope_parameters), "'tiny'")
    assert raised.value.message == (
        "'tiny' is a gemma3 model with the entry 'chunked_attention' in rope_parameters, where it reads only "
        "full_attention and sliding_attention, which Rastai's gemma3 family doesn't support."
    )


def test_an_entry_without_a_base_takes_the_older_field_of_its_layer_type(fixtures_folder) -> None:
    """transformers fills a missing rope_theta from rope_theta (full layers) and rope_local_base_freq (sliding)."""
    rope_parameters = {
        "full_attention": {"rope_type": "linear", "factor": 2.0},
        "sliding_attention": {"rope_type": "default"},
    }
    config = saved_config(fixtures_folder, rope_parameters=rope_parameters, rope_theta=5e5, rope_local_base_freq=5e3)
    spec = Gemma3Family().build_spec(config)
    assert node_attributes(spec, "full_layer", "attention")["rope"] == {"base": 5e5, "scaling": "linear", "factor": 2.0}
    assert node_attributes(spec, "sliding_layer", "attention")["rope"] == {"base": 5e3}


def test_full_layers_without_scaling_in_rope_parameters_use_their_base_alone(fixtures_folder) -> None:
    rope_parameters = saved_rope_entry(fixtures_folder, FULL_ATTENTION, rope_type="default", factor=None)
    spec = Gemma3Family().build_spec(saved_config(fixtures_folder, rope_parameters=rope_parameters))
    assert node_attributes(spec, "full_layer", "attention")["rope"] == {"base": 1e6}


def test_both_layouts_that_agree_build_the_same_spec(fixtures_folder) -> None:
    older = tiny_config(fixtures_folder)
    both = dict(older, rope_parameters=saved_config(fixtures_folder)["rope_parameters"])
    assert model_spec_to_json(Gemma3Family().build_spec(both)) == model_spec_to_json(Gemma3Family().build_spec(older))


def disagreement(written: str, used: str) -> str:
    """The RRS-M1004 message for a RoPE value written where transformers uses another (#343, review round 1)."""
    return (
        f"The model configuration config.json can't be read: {written} but transformers uses {used}: the RoPE fields "
        "disagree, so keep only one of them."
    )


def gemma3_refusal(config: dict, model_name: str = UNNAMED_MODEL) -> ModelError:
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(config, model_name)
    return raised.value


@pytest.mark.parametrize(
    ("older_fields", "written", "used"),
    [
        (
            {"rope_theta": 5e5},
            "rope_theta is 500000.0",
            "rope_parameters.full_attention.rope_theta, which is 1000000.0",
        ),
        (
            {"rope_local_base_freq": 5e3},
            "rope_local_base_freq is 5000.0",
            "rope_parameters.sliding_attention.rope_theta, which is 10000.0",
        ),
        # rope_scaling is merged into full_attention, its keys winning (Gemma3TextConfig.convert_rope_params_to_dict).
        (
            {"rope_scaling": {"rope_type": "linear", "factor": 4.0}},
            "rope_parameters.full_attention.factor is 8.0",
            "rope_scaling.factor, which is 4.0",
        ),
        # Review B2: a rope_theta inside rope_scaling is the full layers' base in transformers.
        (
            {"rope_scaling": {"rope_type": "linear", "factor": 8.0, "rope_theta": 5.0}},
            "rope_parameters.full_attention.rope_theta is 1000000.0",
            "rope_scaling.rope_theta, which is 5.0",
        ),
    ],
)
def test_a_rope_value_transformers_overrides_with_another_is_refused(fixtures_folder, older_fields, written, used):
    refusal = gemma3_refusal(saved_config(fixtures_folder, **older_fields))
    assert refusal.code == CONFIG_UNREADABLE_CODE
    assert refusal.message == disagreement(written, used)


def test_a_scaled_older_layout_beside_an_unscaled_rope_parameters_disagrees(fixtures_folder) -> None:
    rope_parameters = saved_rope_entry(fixtures_folder, FULL_ATTENTION, rope_type="default", factor=None)
    config = saved_config(
        fixtures_folder, rope_parameters=rope_parameters, rope_scaling={"rope_type": "linear", "factor": 8.0}
    )
    refusal = gemma3_refusal(config)
    assert refusal.message == disagreement(
        "rope_parameters.full_attention.rope_type is 'default'", "rope_scaling.rope_type, which is 'linear'"
    )


def test_a_missing_entry_is_refused_even_when_the_older_field_could_fill_it(fixtures_folder) -> None:
    """Review B3: transformers would build the missing sliding entry from rope_local_base_freq; the family requires
    both entries of a rope_parameters it reads."""
    rope_parameters = {"full_attention": saved_config(fixtures_folder)["rope_parameters"]["full_attention"]}
    refusal = gemma3_refusal(saved_config(fixtures_folder, rope_parameters=rope_parameters, rope_local_base_freq=1e4))
    assert refusal.code == CONFIG_UNREADABLE_CODE
    assert refusal.message == (
        "The model configuration config.json can't be read: it has no rope_parameters.sliding_attention."
    )


def test_a_rope_theta_inside_the_older_rope_scaling_is_the_full_layers_base(fixtures_folder) -> None:
    """Review P1: transformers merges rope_scaling into the full layers' object before rope_theta fills a missing
    base, so a rope_theta inside rope_scaling is the one it uses; alone it builds, and beside another rope_theta it is
    refused."""
    rope_scaling = {"rope_type": "linear", "factor": 8.0, "rope_theta": 5.0}
    config = changed_config(fixtures_folder, rope_scaling=rope_scaling)
    del config["rope_theta"]
    spec = Gemma3Family().build_spec(config)
    assert node_attributes(spec, "full_layer", "attention")["rope"] == {"base": 5.0, "scaling": "linear", "factor": 8.0}
    refusal = gemma3_refusal(changed_config(fixtures_folder, rope_scaling=rope_scaling))
    assert refusal.message == disagreement("rope_theta is 1000000.0", "rope_scaling.rope_theta, which is 5.0")


@pytest.mark.parametrize(
    "changes",
    [
        {"partial_rotary_factor": 0.5},
        {"rope_scaling": {"rope_type": "linear", "factor": 8.0, "partial_rotary_factor": 0.5}},
    ],
)
@pytest.mark.parametrize("layout", ["older", "saved"])
def test_a_partial_rotary_factor_anywhere_is_a_variant(fixtures_folder, changes, layout) -> None:
    """Review P1 and P3: transformers rotates only part of each head of the linear full layers by a top-level
    partial_rotary_factor or one inside rope_scaling."""
    if layout == "older":
        config = changed_config(fixtures_folder, **changes)
    else:
        config = saved_config(fixtures_folder, **changes)
    assert gemma3_refusal(config).code == UNSUPPORTED_CODE


def test_a_top_level_partial_rotary_factor_of_one_builds(fixtures_folder) -> None:
    older = tiny_config(fixtures_folder)
    config = changed_config(fixtures_folder, partial_rotary_factor=1.0)
    assert model_spec_to_json(Gemma3Family().build_spec(config)) == model_spec_to_json(Gemma3Family().build_spec(older))


def test_an_older_rope_scaling_that_names_its_kind_by_type_alone_is_refused(fixtures_folder) -> None:
    """transformers merges it into an object whose rope_type is already default, so it runs no scaling at all; the
    family used to build it linear. It is refused: the written kind isn't the one transformers runs."""
    refusal = gemma3_refusal(changed_config(fixtures_folder, rope_scaling={"type": "linear", "factor": 8.0}))
    assert refusal.message == disagreement(
        "rope_scaling.type is 'linear'", "Gemma3TextConfig's default RoPE, which is 'default'"
    )


def test_an_empty_rope_scaling_is_absent(fixtures_folder) -> None:
    """Ruling 2 of #362 round 2: transformers merges nothing from an empty rope_scaling."""
    without = changed_config(fixtures_folder, rope_scaling=None)
    with_empty = changed_config(fixtures_folder, rope_scaling={})
    expected = model_spec_to_json(Gemma3Family().build_spec(without))
    assert model_spec_to_json(Gemma3Family().build_spec(with_empty)) == expected
    saved = saved_config(fixtures_folder)
    saved_with_empty = saved_config(fixtures_folder, rope_scaling={})
    assert model_spec_to_json(Gemma3Family().build_spec(saved_with_empty)) == model_spec_to_json(
        Gemma3Family().build_spec(saved)
    )


@pytest.mark.parametrize("key", ["rope_theta", "rope_local_base_freq"])
@pytest.mark.parametrize("layout", ["older", "saved"])
def test_a_null_top_level_base_is_unreadable(fixtures_folder, key, layout) -> None:
    """Ruling 3 of #362 round 2: refused in both layouts. transformers raises where the null is the base (the older
    config) and ignores it beside an entry's own base (the saved one)."""
    if layout == "older":
        config = changed_config(fixtures_folder, **{key: None})
    else:
        config = saved_config(fixtures_folder, **{key: None})
    refusal = gemma3_refusal(config)
    assert refusal.message == f"The model configuration config.json can't be read: {key} is null."


def test_an_entry_without_a_kind_is_the_default_kind(fixtures_folder) -> None:
    """Ruling 1 of #362 round 2: an entry that names no kind is transformers' default kind."""
    rope_parameters = saved_rope_entry(fixtures_folder, SLIDING_ATTENTION, rope_type=None)
    spec = Gemma3Family().build_spec(saved_config(fixtures_folder, rope_parameters=rope_parameters))
    assert node_attributes(spec, "sliding_layer", "attention")["rope"] == {"base": 10000.0}
    empty = dict(saved_config(fixtures_folder)["rope_parameters"], sliding_attention={})
    refusal = gemma3_refusal(saved_config(fixtures_folder, rope_parameters=empty, rope_local_base_freq=1e4))
    assert refusal.message == (
        "The model configuration config.json can't be read: rope_parameters.sliding_attention is empty."
    )


def test_dtype_wins_over_torch_dtype_as_in_transformers(fixtures_folder) -> None:
    """Review N4: PreTrainedConfig keeps dtype when both are given."""
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, torch_dtype="float32", dtype="float16"))
    assert model_spec_to_json(spec)["defaults"]["dtype"] == "fp16"
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, torch_dtype="float32", dtype=None))
    assert model_spec_to_json(spec)["defaults"]["dtype"] == "fp32"


def test_an_older_rope_scaling_gemma3_doesnt_build_stays_a_variant_beside_rope_parameters(fixtures_folder) -> None:
    config = saved_config(fixtures_folder, rope_scaling={"rope_type": "yarn", "factor": 8.0})
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(config)
    assert raised.value.code == UNSUPPORTED_CODE


def test_the_largest_head_size_allowed_builds(fixtures_folder) -> None:
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, head_dim=4096))
    assert node_attributes(spec, "full_layer", "attention")["head_dim"] == 4096


def test_the_head_size_bound_mirrors_the_contracts_bound(fixtures_folder) -> None:
    # MAX_HEAD_DIM is mirrored from rastai-formats (contracts 5.3): the wheel accepts a spec at the bound and refuses
    # the next even size, so the family's RRS-M1004 and the spec's RRS-E2006 fall at the same place.
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, head_dim=MAX_HEAD_DIM))
    document = model_spec_to_json(spec)
    rastai_formats.load_model_spec(json.dumps(document).encode("utf-8"))
    for block in document["blocks"].values():
        for graph_node in block["nodes"]:
            if graph_node["op"] == "attention":
                graph_node["attributes"]["head_dim"] = MAX_HEAD_DIM + 2
    with pytest.raises(FormatsValidationError) as raised:
        rastai_formats.load_model_spec(json.dumps(document).encode("utf-8"))
    codes = {problem["code"] for problem in json.loads(raised.value.args[0])}
    assert codes == {"RRS-E2006"}


def test_rope_bases_and_factor_at_the_lower_bound_build(fixtures_folder) -> None:
    changes = {"rope_theta": 1e-6, "rope_local_base_freq": 0.5, "rope_scaling": {"rope_type": "linear", "factor": 1e-6}}
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, **changes))
    assert node_attributes(spec, "sliding_layer", "attention")["rope"] == {"base": 0.5}
    assert node_attributes(spec, "full_layer", "attention")["rope"] == {
        "base": 1e-6,
        "scaling": "linear",
        "factor": 1e-6,
    }


def test_a_rope_scaling_whose_two_kinds_agree_builds(fixtures_folder) -> None:
    rope_scaling = {"rope_type": "linear", "type": "linear", "factor": 8.0}
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, rope_scaling=rope_scaling))
    assert node_attributes(spec, "full_layer", "attention")["rope"]["factor"] == 8.0


def test_the_largest_weight_allowed_builds_and_compiles_on_meta(fixtures_folder) -> None:
    # vocab_size x hidden_size exactly MAX_WEIGHT_ELEMENTS: built, and compiled without storage.
    changes = {
        "vocab_size": 2**20,
        "hidden_size": 2**20,
        "intermediate_size": 8,
        "num_attention_heads": 1,
        "num_key_value_heads": 1,
        "head_dim": 8,
        "num_hidden_layers": 1,
        "layer_types": ["full_attention"],
    }
    assert changes["vocab_size"] * changes["hidden_size"] == MAX_WEIGHT_ELEMENTS
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, **changes))
    compile_model(spec, META_DEVICE, torch.bfloat16)
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(changed_config(fixtures_folder, **dict(changes, vocab_size=2**20 + 1)))
    assert raised.value.code == CONFIG_UNREADABLE_CODE
    assert "the embedding (vocab_size × hidden_size)" in raised.value.message


@pytest.mark.parametrize(
    ("changes", "weight_name"),
    [
        (
            {"hidden_size": 2**31 - 1, "num_attention_heads": 2**31 - 2, "num_key_value_heads": 1, "head_dim": 4096},
            "the query and output projections (num_attention_heads × head_dim × hidden_size)",
        ),
        ({"vocab_size": 2**31 - 1, "hidden_size": 2**31 - 1}, "the embedding (vocab_size × hidden_size)"),
        ({"intermediate_size": 2**31 - 1, "hidden_size": 2**20}, "each feed-forward projection"),
        (
            {"num_key_value_heads": 2**20, "num_attention_heads": 2**20, "head_dim": 4096, "hidden_size": 2**20},
            "the query and output projections",
        ),
    ],
)
def test_two_large_sizes_are_refused_before_the_compile(fixtures_folder, changes, weight_name) -> None:
    """The reviewer's case (#336 B1) and its kin: each size passes alone, the weight they size together doesn't."""
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(changed_config(fixtures_folder, **changes))
    assert raised.value.code == CONFIG_UNREADABLE_CODE
    assert weight_name in raised.value.message
    assert f"more than the {MAX_WEIGHT_ELEMENTS} values one weight may hold" in raised.value.message


def test_a_huge_number_is_shown_by_its_length(fixtures_folder) -> None:
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(changed_config(fixtures_folder, vocab_size=10**400))
    assert "vocab_size is a whole number of 401 digits," in raised.value.message
    assert len(raised.value.message) < 200


def test_a_score_scale_at_the_edge_of_its_range_builds(fixtures_folder) -> None:
    # query_pre_attn_scalar 1e-12 gives exactly the largest score_scale the spec allows, 1e6.
    spec = Gemma3Family().build_spec(changed_config(fixtures_folder, query_pre_attn_scalar=1e-12))
    assert node_attributes(spec, "full_layer", "attention")["score_scale"] == 1e6


def test_load_model_names_the_folder_in_an_unsupported_variant(tmp_path, fixtures_folder) -> None:
    folder = tmp_path / "my-gemma"
    write_model_folder(folder, changed_config(fixtures_folder, attention_bias=True), {}, ONE_SHARD_BYTES)
    with pytest.raises(ModelError) as raised:
        load_model(folder, "cpu", torch.float32)
    assert raised.value.code == UNSUPPORTED_CODE
    assert raised.value.message.startswith("'my-gemma' is a gemma3 model with attention biases")
    assert str(tmp_path) not in raised.value.message


def test_a_missing_field_is_named(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder)
    del config["sliding_window"]
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(config)
    assert raised.value.code == CONFIG_UNREADABLE_CODE
    assert "sliding_window" in raised.value.message


def test_an_untrusted_string_in_a_message_is_escaped_and_cut(fixtures_folder) -> None:
    activation = "\x1b[31m" + "x" * 500
    with pytest.raises(ModelError) as raised:
        Gemma3Family().build_spec(changed_config(fixtures_folder, hidden_activation=activation))
    assert raised.value.code == UNSUPPORTED_CODE
    assert "\x1b" not in raised.value.message
    assert "x" * 100 not in raised.value.message


def test_the_multimodal_config_is_claimed_and_refused_as_a_variant(fixtures_folder) -> None:
    config = {"model_type": "gemma3", "text_config": tiny_config(fixtures_folder), "vision_config": {}}
    assert isinstance(find_family(config), Gemma3Family)
    with pytest.raises(ModelError) as raised:
        find_family(config).build_spec(config)
    assert raised.value.code == UNSUPPORTED_CODE
    assert "image encoder" in raised.value.message


@pytest.mark.parametrize(
    "config_bytes",
    [b"", b"{", b"[]", b'"gemma3_text"', b'{"a": NaN}', b'{"a": Infinity}', b'{"a": 1, "a": 2}', b"\xff\xfe{}"],
)
def test_a_config_file_that_isnt_a_json_object_is_refused(tmp_path, config_bytes) -> None:
    (tmp_path / CONFIG_FILE).write_bytes(config_bytes)
    with pytest.raises(ModelError) as raised:
        read_model_config(tmp_path)
    assert raised.value.code == CONFIG_UNREADABLE_CODE


def test_a_repeated_key_is_named_short_and_not_called_bad_json(tmp_path) -> None:
    key = "\x1b[31m" + "k" * 100_000
    (tmp_path / CONFIG_FILE).write_text(json.dumps(key).join(["{", ": 1, ", ": 2}"]), encoding="utf-8")
    with pytest.raises(ModelError) as raised:
        read_model_config(tmp_path)
    assert raised.value.code == CONFIG_UNREADABLE_CODE
    assert "is given twice" in raised.value.message
    assert "isn't JSON" not in raised.value.message
    assert "\x1b" not in raised.value.message
    assert len(raised.value.message) < MAX_MESSAGE_CHARACTERS


def test_a_config_file_over_its_cap_is_refused(tmp_path, monkeypatch) -> None:
    monkeypatch.setattr("rastai_models.loading.MAX_CONFIG_BYTES", 16)
    (tmp_path / CONFIG_FILE).write_bytes(b'{"model_type": "gemma3_text"}')
    with pytest.raises(ModelError) as raised:
        read_model_config(tmp_path)
    assert raised.value.code == CONFIG_UNREADABLE_CODE
    assert MAX_CONFIG_BYTES > 1024 * 1024


def test_a_config_file_exactly_at_its_cap_is_read(tmp_path, monkeypatch) -> None:
    text = b'{"model_type": "gemma3_text"}'
    monkeypatch.setattr("rastai_models.loading.MAX_CONFIG_BYTES", len(text))
    (tmp_path / CONFIG_FILE).write_bytes(text)
    assert read_model_config(tmp_path) == {"model_type": "gemma3_text"}


# ---- mutation testing of config.json (ADR-0037) ----


def mutate_bytes(original: bytes, rng: random.Random) -> bytes:
    data = bytearray(original)
    for _ in range(rng.randint(1, MAX_EDITS_PER_MUTATION)):
        position = rng.randint(0, len(data))
        choice = rng.random()
        if choice < 0.4:
            data[position:position] = rng.choice(INTERESTING_BYTES)
        elif choice < 0.7:
            del data[position : position + rng.randint(1, 8)]
        else:
            data[position : position + 1] = bytes([rng.randint(0, 255)])
    return bytes(data)


@dataclass(frozen=True)
class MutationPlan:
    """What one family's config is mutated with: the seed prefix, the awkward values and the keys a config may lack."""

    seed_prefix: str
    interesting_values: tuple
    extra_keys: tuple[str, ...]


GEMMA3_MUTATIONS = MutationPlan(MUTATION_SEED_PREFIX, INTERESTING_VALUES, GEMMA3_EXTRA_KEYS)
LLAMA_MUTATIONS = MutationPlan(LLAMA_MUTATION_SEED_PREFIX, LLAMA_INTERESTING_VALUES, LLAMA_EXTRA_KEYS)
GEMMA3_ROPE_PARAMETERS_MUTATIONS = MutationPlan(
    ROPE_PARAMETERS_SEED_PREFIX, GEMMA3_ROPE_PARAMETERS_VALUES, GEMMA3_EXTRA_KEYS + OLDER_ROPE_KEYS
)
LLAMA_ROPE_PARAMETERS_MUTATIONS = MutationPlan(
    LLAMA_ROPE_PARAMETERS_SEED_PREFIX, LLAMA_ROPE_PARAMETERS_VALUES, LLAMA_EXTRA_KEYS + OLDER_ROPE_KEYS
)


def mutate_values(config: dict, rng: random.Random, plan: MutationPlan) -> dict:
    """The config with a few fields set to an awkward JSON value or removed: past the JSON reader, into the fields."""
    mutated = dict(config)
    for _ in range(rng.randint(1, MAX_EDITS_PER_MUTATION)):
        key = rng.choice(sorted(mutated) + list(plan.extra_keys))
        if rng.random() < 0.2:
            mutated.pop(key, None)
        else:
            mutated[key] = rng.choice(plan.interesting_values)
    return mutated


def mutated_config_bytes(original: dict, mutation_index: int, plan: MutationPlan) -> bytes:
    rng = random.Random(f"{plan.seed_prefix}:{mutation_index}")
    if rng.random() < 0.5:
        return mutate_bytes(json.dumps(original).encode("utf-8"), rng)
    return json.dumps(mutate_values(original, rng, plan)).encode("utf-8")


def run_one_token(spec) -> bool:
    """Compiles the spec on the CPU in float32 with seeded weights and runs one token through it, when it has at most
    MAX_RUN_PARAMETERS parameters. Returns whether it ran. Its logits must be finite."""
    meta_model = compile_model(spec, META_DEVICE, torch.float32)
    parameter_count = sum(parameter.numel() for parameter in meta_model.graph_parameters().values())
    if parameter_count > MAX_RUN_PARAMETERS:
        return False
    model = compile_model(spec, "cpu", torch.float32)
    init_weights(model, SEED)
    with torch.inference_mode():
        logits = model.eval()(torch.zeros((1, 1), dtype=torch.long))
    assert torch.isfinite(logits).all()
    return True


def size_pair_config_bytes(original: dict, mutation_index: int, plan: MutationPlan) -> bytes:
    """The config with two different size fields set to large values at once."""
    rng = random.Random(f"{plan.seed_prefix}:{SIZE_PAIR_SEED_SUFFIX}:{mutation_index}")
    mutated = dict(original)
    for key in rng.sample(SIZE_FIELDS, 2):
        mutated[key] = rng.choice(LARGE_SIZES)
    return json.dumps(mutated).encode("utf-8")


@dataclass
class MutationOutcomes:
    """How a pass of mutated configs ended: each code (or "built") with its count, the specs that ran a token, and
    the messages of the refusals."""

    counts: dict[str, int]
    run_count: int
    messages: list[str]


def run_mutated_configs(folder: Path, config_texts: list[bytes]) -> MutationOutcomes:
    """Each config.json read, its family picked and its spec built, compiled on meta and, if small, run one token.
    Every refusal must be RRS-M1004 or RRS-M1005 (or no family); nothing else may escape, and nothing may hang."""
    outcomes = MutationOutcomes({"built": 0, NO_FAMILY_CODE: 0, CONFIG_UNREADABLE_CODE: 0, UNSUPPORTED_CODE: 0}, 0, [])
    for mutation_index, config_text in enumerate(config_texts):
        (folder / CONFIG_FILE).write_bytes(config_text)
        started = time.monotonic()
        try:
            config = read_model_config(folder)
            family = find_family(config)
            if family is None:
                outcomes.counts[NO_FAMILY_CODE] += 1
                continue
            spec = family.build_spec(config)
            if run_one_token(spec):
                outcomes.run_count += 1
        except ModelError as error:
            assert error.code in (CONFIG_UNREADABLE_CODE, UNSUPPORTED_CODE), (mutation_index, error)
            outcomes.counts[error.code] += 1
            outcomes.messages.append(error.message)
        else:
            outcomes.counts["built"] += 1
        elapsed = time.monotonic() - started
        assert elapsed < MAX_SECONDS_PER_BUILD, f"mutation {mutation_index} took {elapsed:.1f} s"
    return outcomes


MUTATION_PLANS = [
    (GEMMA3_FIXTURES, GEMMA3_MUTATIONS),
    (LLAMA2_FIXTURES, LLAMA_MUTATIONS),
    (LLAMA3_2_FIXTURES, LLAMA_MUTATIONS),
    (GEMMA3_FIXTURES / ROPE_PARAMETERS_FOLDER, GEMMA3_ROPE_PARAMETERS_MUTATIONS),
    (LLAMA2_FIXTURES / ROPE_PARAMETERS_FOLDER, LLAMA_ROPE_PARAMETERS_MUTATIONS),
    (LLAMA3_2_FIXTURES / ROPE_PARAMETERS_FOLDER, LLAMA_ROPE_PARAMETERS_MUTATIONS),
]


@pytest.mark.fuzz
@pytest.mark.parametrize(("fixtures", "plan"), MUTATION_PLANS)
def test_mutated_configs_give_a_spec_or_a_config_error(tmp_path, fixtures_folder, fixtures, plan) -> None:
    """Every damaged config.json of each tiny config is either refused with RRS-M1001, RRS-M1004 or RRS-M1005, or
    builds a spec that compiles on the meta device and, when it has at most MAX_RUN_PARAMETERS parameters, compiles
    on the CPU and runs one token to finite logits. Nothing else escapes and nothing hangs."""
    original = tiny_config(fixtures_folder, fixtures)
    config_texts = [mutated_config_bytes(original, index, plan) for index in range(CONFIG_MUTATIONS)]
    outcomes = run_mutated_configs(tmp_path, config_texts)
    # Every outcome happens, so the mutations reach the field readers and the variant checks, not only the JSON, and
    # built specs really run.
    assert all(count > 0 for count in outcomes.counts.values()), outcomes.counts
    assert outcomes.run_count > 0, outcomes.counts
    assert sum(outcomes.counts.values()) == CONFIG_MUTATIONS


@pytest.mark.fuzz
@pytest.mark.parametrize(("fixtures", "plan"), MUTATION_PLANS)
def test_configs_with_two_large_sizes_give_a_spec_or_a_config_error(tmp_path, fixtures_folder, fixtures, plan) -> None:
    """The second pass: two size fields large at once. Some build (and compile on meta, holding no storage), some
    are refused, and none crashes the compile. Before the weight bound, a pair such as vocab_size 2^30 and
    hidden_size 4096 overflowed torch's storage size here; the explicit tests above pin the bound's message, since
    only about 1% of the pairs reach it for a config without head_dim."""
    original = tiny_config(fixtures_folder, fixtures)
    config_texts = [size_pair_config_bytes(original, index, plan) for index in range(SIZE_PAIR_MUTATIONS)]
    outcomes = run_mutated_configs(tmp_path, config_texts)
    assert outcomes.counts["built"] > 0, outcomes.counts
    assert outcomes.counts[CONFIG_UNREADABLE_CODE] > 0, outcomes.counts
    assert sum(outcomes.counts.values()) == SIZE_PAIR_MUTATIONS
