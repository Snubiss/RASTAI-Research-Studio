"""The Llama family (families/llama.py): Llama 2 and Llama 3.x, layout python.md sections 2.1 and 2.8.

Two tiny configs, both run through every test that takes `config_name`:
- fixtures/models/llama/llama2/config.json: Llama 2 style. Untied lm_head, rope_theta 10000 and no scaling, as many
  key and value heads as query heads, no head_dim (so heads are hidden_size / num_attention_heads = 8 wide, and
  head_dim ** -0.5 is not a power of two), rms_norm_eps 1e-5.
- fixtures/models/llama/llama3_2/config.json: Llama 3.2 style. Tied embeddings, rope_theta 500000 with llama3 scaling
  (Llama 3.2's own factors and trained length), 2 key and value heads for 4 query heads, a head_dim of 16 that differs
  from hidden_size / num_attention_heads.
Weights are drawn at test time from a seed and written with our writer under HF names; nothing is downloaded and
nothing binary is checked in. The family-wide tests (find_family, no two families claiming one model_type, the
mutation test of config.json) are in test_families.py.

The reference model below is written by hand from transformers' LlamaForCausalLM as it is remembered, not ported
from any code in this repository and not checked against transformers here (it can't be installed or downloaded):
LlamaRMSNorm (float32, then cast down, then times the weight), LlamaRotaryEmbedding (float32 inverse frequencies,
angles by a matmul, cos and sin cast to the model dtype), the llama3 rule of `_compute_llama3_parameters`,
LlamaAttention with repeat_kv, scores times head_dim ** -0.5, an additive mask of the dtype's minimum and a float32
softmax cast back, and LlamaMLP, down(silu(gate(x)) * up(x)). Tests never import spike code.

For the parity harness (M2-08): the eager kernel stacks the query heads that share a key and value head
(`group_query_heads`) instead of repeating the key and value heads as transformers' repeat_kv does, so its matmuls
have other shapes than the reference's. They are bit-equal here, but BLAS promises no summation order across shapes,
sizes or devices, and transformers' default path is SDPA, not eager (#336 N2).
"""

import json
import math
from pathlib import Path

import pytest
import torch
from rastai_formats.generated.model import RopeSettings, model_spec_from_json, model_spec_to_json
from rastai_models.attention_kernel import KERNEL_EAGER
from rastai_models.blocks.rope import rope_frequencies
from rastai_models.compiler.compile import META_DEVICE
from rastai_models.families.family import (
    MAX_ROPE_BAND_FACTOR,
    MIN_ROPE_BAND_FACTOR,
    MIN_ROPE_BASE,
    MIN_ROPE_FACTOR,
    Family,
)
from rastai_models.families.llama import LlamaFamily, llama_parameter_name
from rastai_models.families.registry import find_family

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

LLAMA_FIXTURES = Path("models/llama")
CONFIG_NAMES = ("llama2", "llama3_2")
LLAMA2 = "llama2"
LLAMA3_2 = "llama3_2"
CONFIG_FILE = "config.json"
# Beside each tiny config, the same config as transformers 5.17.0's save_pretrained writes it (#343).
ROPE_PARAMETERS_FOLDER = "rope_parameters"
COUNTS_FILE = "expected_counts.json"
SEED = 63
BATCH_SIZE = 2
PROMPT_LENGTH = 11
MAX_LENGTH = 16
TOKENS_SEED = 7
# One shard: the tiny models are a few hundred kilobytes. A second size gives a sharded folder.
ONE_SHARD_BYTES = 1 << 30
SMALL_SHARD_BYTES = 32 * 1024
DECODE_TOLERANCE = 1e-10
# SDPA and eager in float32 sum in different orders; a wrong score scale moves logits by far more.
KERNEL_TOLERANCE = 1e-4
# The hand-computed llama3 frequencies are float64; the family's are float32, so they agree to float32's precision.
FREQUENCY_RELATIVE_TOLERANCE = 1e-6

CONFIG_UNREADABLE_CODE = "RRS-M1004"
UNSUPPORTED_CODE = "RRS-M1005"
MISSING_TENSOR_CODE = "RRS-M2002"
UNUSED_TENSOR_CODE = "RRS-M2003"

# The HF names of one Llama layer's tensors, written out here rather than read from the family, so the mapping is
# checked against an independent list (transformers' LlamaDecoderLayer, as remembered).
HF_LAYER_TENSORS = (
    "input_layernorm.weight",
    "self_attn.q_proj.weight",
    "self_attn.k_proj.weight",
    "self_attn.v_proj.weight",
    "self_attn.o_proj.weight",
    "post_attention_layernorm.weight",
    "mlp.gate_proj.weight",
    "mlp.up_proj.weight",
    "mlp.down_proj.weight",
)
HF_TOP_LEVEL_TENSORS = ("model.embed_tokens.weight", "model.norm.weight")
HF_UNTIED_HEAD = "lm_head.weight"


# ---- shared helpers ----


def tiny_config(fixtures_folder: Path, config_name: str) -> dict:
    path = fixtures_folder / LLAMA_FIXTURES / config_name / CONFIG_FILE
    return json.loads(path.read_text(encoding="utf-8"))


def changed_config(fixtures_folder: Path, config_name: str, **changes) -> dict:
    config = tiny_config(fixtures_folder, config_name)
    config.update(changes)
    return config


def is_tied(config: dict) -> bool:
    return config.get("tie_word_embeddings", False)


def head_dim_of(config: dict) -> int:
    if config.get("head_dim") is not None:
        return config["head_dim"]
    return config["hidden_size"] // config["num_attention_heads"]


def kv_head_count_of(config: dict) -> int:
    if config.get("num_key_value_heads") is not None:
        return config["num_key_value_heads"]
    return config["num_attention_heads"]


def hf_tensor_names(config: dict) -> list[str]:
    names = list(HF_TOP_LEVEL_TENSORS)
    if not is_tied(config):
        names.append(HF_UNTIED_HEAD)
    for layer_index in range(config["num_hidden_layers"]):
        for tensor in HF_LAYER_TENSORS:
            names.append(f"model.layers.{layer_index}.{tensor}")
    return names


def source_model(config: dict, dtype: torch.dtype = torch.float32, seed: int = SEED):
    """The family's model with seeded weights. init_weights starts every norm at a scale of one, so the norms' weights
    are drawn again here: a test of the norm's order needs scales that aren't one."""
    model = compile_model(LlamaFamily().build_spec(config), "cpu", dtype)
    init_weights(model, seed)
    generator = torch.Generator().manual_seed(seed)
    with torch.no_grad():
        for parameter in model.graph_parameters().values():
            if parameter.dim() == 1:
                parameter.copy_(1.0 + torch.randn(parameter.shape, generator=generator) * 0.5)
    return model.eval()


def hf_tensors(model, config: dict) -> dict[str, torch.Tensor]:
    """The model's parameters under their HF names, through the family's own mapping (each name checked by the
    acceptance test against the independent list above)."""
    by_path = model.graph_parameters()
    tensors = {}
    for hf_name in hf_tensor_names(config):
        tensors[hf_name] = by_path[llama_parameter_name(hf_name)].detach().clone()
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


def body_attributes(spec, node_id: str) -> dict:
    for graph_node in spec.blocks["decoder_layer"].nodes:
        if graph_node.node_id == node_id:
            return graph_node.attributes
    raise KeyError(node_id)


def top_level_attributes(spec, node_id: str) -> dict:
    for graph_node in spec.graph.nodes:
        if graph_node.node_id == node_id:
            return graph_node.attributes
    raise KeyError(node_id)


# ---- the reference: transformers' LlamaForCausalLM, written by hand from memory over HF-named tensors ----


def reference_norm(values: torch.Tensor, weight: torch.Tensor, epsilon: float) -> torch.Tensor:
    """LlamaRMSNorm: float32, normalized, cast back to the input dtype, then times the weight."""
    input_dtype = values.dtype
    values_32 = values.to(torch.float32)
    variance = values_32.pow(2).mean(-1, keepdim=True)
    normalized = values_32 * torch.rsqrt(variance + epsilon)
    return weight * normalized.to(input_dtype)


def reference_default_frequencies(config: dict) -> torch.Tensor:
    """_compute_default_rope_parameters: 1 / base ** (2i / head_dim), from an int64 arange made float."""
    head_dim = head_dim_of(config)
    base = config.get("rope_theta", 10000.0)
    exponents = torch.arange(0, head_dim, 2, dtype=torch.int64).to(dtype=torch.float) / head_dim
    return 1.0 / (base**exponents)


def reference_llama3_frequencies(config: dict) -> torch.Tensor:
    """_compute_llama3_parameters, line for line as remembered."""
    inv_freq = reference_default_frequencies(config)
    rope_scaling = config["rope_scaling"]
    factor = rope_scaling["factor"]
    low_freq_factor = rope_scaling["low_freq_factor"]
    high_freq_factor = rope_scaling["high_freq_factor"]
    old_context_len = rope_scaling["original_max_position_embeddings"]
    low_freq_wavelen = old_context_len / low_freq_factor
    high_freq_wavelen = old_context_len / high_freq_factor
    wavelen = 2 * math.pi / inv_freq
    inv_freq_llama = torch.where(wavelen > low_freq_wavelen, inv_freq / factor, inv_freq)
    smooth_factor = (old_context_len / wavelen - low_freq_factor) / (high_freq_factor - low_freq_factor)
    smoothed_inv_freq = (1 - smooth_factor) * inv_freq_llama / factor + smooth_factor * inv_freq_llama
    is_medium_freq = ~(wavelen < high_freq_wavelen) * ~(wavelen > low_freq_wavelen)
    return torch.where(is_medium_freq, smoothed_inv_freq, inv_freq_llama)


def reference_frequencies(config: dict) -> torch.Tensor:
    rope_scaling = config.get("rope_scaling")
    if rope_scaling is None:
        return reference_default_frequencies(config)
    if rope_scaling["rope_type"] == "linear":
        return reference_default_frequencies(config) / rope_scaling["factor"]
    return reference_llama3_frequencies(config)


def reference_rope_tables(config: dict, length: int, dtype: torch.dtype):
    """LlamaRotaryEmbedding.forward: the angles by a float32 matmul of frequencies and positions, cos and sin times
    an attention scaling of 1, cast to the model's dtype."""
    inverse = reference_frequencies(config)
    inverse_expanded = inverse[None, :, None].float()
    positions_expanded = torch.arange(length)[None, None, :].float()
    angles = (inverse_expanded @ positions_expanded).transpose(1, 2)
    angles = torch.cat((angles, angles), dim=-1)
    return (angles.cos() * 1.0).to(dtype), (angles.sin() * 1.0).to(dtype)


def reference_rotate(values: torch.Tensor, cosine: torch.Tensor, sine: torch.Tensor) -> torch.Tensor:
    first_half = values[..., : values.shape[-1] // 2]
    second_half = values[..., values.shape[-1] // 2 :]
    return (values * cosine) + (torch.cat((-second_half, first_half), dim=-1) * sine)


def reference_repeat_kv(values: torch.Tensor, repeat_count: int) -> torch.Tensor:
    batch_size, kv_head_count, length, head_dim = values.shape
    expanded = values[:, :, None, :, :].expand(batch_size, kv_head_count, repeat_count, length, head_dim)
    return expanded.reshape(batch_size, kv_head_count * repeat_count, length, head_dim)


def reference_attention(config: dict, weights: dict, prefix: str, hidden: torch.Tensor) -> torch.Tensor:
    batch_size, length, _ = hidden.shape
    head_dim = head_dim_of(config)
    head_count, kv_head_count = config["num_attention_heads"], kv_head_count_of(config)

    def heads(name: str) -> torch.Tensor:
        projected = torch.nn.functional.linear(hidden, weights[f"{prefix}self_attn.{name}.weight"])
        return projected.view(batch_size, length, -1, head_dim).transpose(1, 2)

    queries, keys, values = heads("q_proj"), heads("k_proj"), heads("v_proj")
    cosine, sine = reference_rope_tables(config, length, hidden.dtype)
    cosine, sine = cosine.unsqueeze(1), sine.unsqueeze(1)
    queries, keys = reference_rotate(queries, cosine, sine), reference_rotate(keys, cosine, sine)
    keys = reference_repeat_kv(keys, head_count // kv_head_count)
    values = reference_repeat_kv(values, head_count // kv_head_count)

    positions = torch.arange(length)
    masked = positions[None, :] > positions[:, None]
    mask = torch.zeros(length, length, dtype=hidden.dtype).masked_fill(masked, torch.finfo(hidden.dtype).min)
    scores = torch.matmul(queries, keys.transpose(2, 3)) * head_dim**-0.5
    scores = scores + mask[None, None]
    pattern = torch.nn.functional.softmax(scores, dim=-1, dtype=torch.float32).to(queries.dtype)
    mixed = torch.matmul(pattern, values).transpose(1, 2).reshape(batch_size, length, -1).contiguous()
    return torch.nn.functional.linear(mixed, weights[f"{prefix}self_attn.o_proj.weight"])


def reference_feed_forward(weights: dict, prefix: str, hidden: torch.Tensor) -> torch.Tensor:
    linear = torch.nn.functional.linear
    gate = torch.nn.functional.silu(linear(hidden, weights[f"{prefix}mlp.gate_proj.weight"]))
    up = linear(hidden, weights[f"{prefix}mlp.up_proj.weight"])
    return linear(gate * up, weights[f"{prefix}mlp.down_proj.weight"])


def reference_logits(config: dict, weights: dict, tokens: torch.Tensor) -> torch.Tensor:
    epsilon = config["rms_norm_eps"]
    hidden = torch.nn.functional.embedding(tokens, weights["model.embed_tokens.weight"])
    for layer_index in range(config["num_hidden_layers"]):
        prefix = f"model.layers.{layer_index}."
        residual = hidden
        hidden = reference_norm(hidden, weights[f"{prefix}input_layernorm.weight"], epsilon)
        hidden = residual + reference_attention(config, weights, prefix, hidden)
        residual = hidden
        hidden = reference_norm(hidden, weights[f"{prefix}post_attention_layernorm.weight"], epsilon)
        hidden = residual + reference_feed_forward(weights, prefix, hidden)
    hidden = reference_norm(hidden, weights["model.norm.weight"], epsilon)
    head = weights["model.embed_tokens.weight"] if is_tied(config) else weights[HF_UNTIED_HEAD]
    return torch.nn.functional.linear(hidden, head)


# ---- find_family ----


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_find_family_picks_llama_for_both_tiny_configs(fixtures_folder, config_name) -> None:
    family = find_family(tiny_config(fixtures_folder, config_name))
    assert isinstance(family, LlamaFamily)
    assert isinstance(family, Family)
    assert family.name == "llama"


# ---- the acceptance test: names, fills and counts ----


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_every_hf_tensor_name_maps_and_every_parameter_fills(tmp_path, fixtures_folder, config_name) -> None:
    config = tiny_config(fixtures_folder, config_name)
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


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_parameter_counts_equal_the_fixture_and_the_config(fixtures_folder, config_name) -> None:
    config = tiny_config(fixtures_folder, config_name)
    counts_path = LLAMA_FIXTURES / config_name / COUNTS_FILE
    expected = json.loads((fixtures_folder / counts_path).read_text(encoding="utf-8"))
    assert expected["config"] == (Path("fixtures") / LLAMA_FIXTURES / config_name / CONFIG_FILE).as_posix()
    model = compile_model(LlamaFamily().build_spec(config), "cpu", torch.float32)

    assert sum(parameter.numel() for parameter in model.parameters()) == expected["parameter_count"]
    trainable = sum(parameter.numel() for parameter in model.parameters() if parameter.requires_grad)
    assert trainable == expected["trainable_parameter_count"]
    node_counts = {step.node.node_id: 0 for step in model.graph_steps}
    for name, parameter in model.graph_parameters().items():
        node_counts[name.rsplit(".", 1)[0]] += parameter.numel()
    assert node_counts == expected["node_parameter_counts"]
    assert expected["parameter_count"] == llama_parameter_count(config)


def llama_parameter_count(config: dict) -> int:
    """Llama's parameter count from its config: the embedding, per layer two norms, the four attention projections
    and the gated feed-forward, the final norm, and an lm_head unless it is tied."""
    hidden, intermediate = config["hidden_size"], config["intermediate_size"]
    query_width = config["num_attention_heads"] * head_dim_of(config)
    key_value_width = kv_head_count_of(config) * head_dim_of(config)
    attention = 2 * hidden * query_width + 2 * hidden * key_value_width
    layer = 2 * hidden + attention + 3 * hidden * intermediate
    head = 0 if is_tied(config) else config["vocab_size"] * hidden
    return config["vocab_size"] * hidden + config["num_hidden_layers"] * layer + hidden + head


# ---- the spec, compile and forward ----


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_the_built_spec_validates_again_and_compiles(fixtures_folder, config_name) -> None:
    spec = LlamaFamily().build_spec(tiny_config(fixtures_folder, config_name))
    again = model_spec_from_json(
        json.loads(rastai_formats.load_model_spec(json.dumps(model_spec_to_json(spec)).encode()))
    )
    assert again == spec
    assert [output.graph_node for output in spec.outputs] == ["unembed"]
    model = compile_model(spec, META_DEVICE, torch.bfloat16)
    assert model.head_path == "unembed"


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
@pytest.mark.parametrize("dtype", [torch.float32, torch.bfloat16])
def test_a_forward_pass_runs_in_fp32_and_bf16(fixtures_folder, config_name, dtype) -> None:
    config = tiny_config(fixtures_folder, config_name)
    model = source_model(config, dtype)
    logits = model(prompt_tokens(config))
    assert logits.shape == (BATCH_SIZE, PROMPT_LENGTH, config["vocab_size"])
    assert logits.dtype == dtype
    assert torch.isfinite(logits).all()


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_loaded_logits_are_deterministic_and_equal_the_directly_bound_ones(
    tmp_path, fixtures_folder, config_name
) -> None:
    config = tiny_config(fixtures_folder, config_name)
    source = source_model(config)
    folder = write_model_folder(tmp_path / "model", config, hf_tensors(source, config), SMALL_SHARD_BYTES)
    assert (folder / "model.safetensors.index.json").exists()
    tokens = prompt_tokens(config)
    first = load_model(folder, "cpu", torch.float32)(tokens)
    second = load_model(folder, "cpu", torch.float32)(tokens)
    assert torch.equal(first, second)

    family = LlamaFamily()
    bound = compile_model(family.build_spec(config), "cpu", torch.float32)
    files = [SafetensorsFile(path) for path in sorted(folder.glob("model-*.safetensors"))]
    try:
        bind_weights(bound, files, family=family)
    finally:
        for weight_file in files:
            weight_file.close()
    assert torch.equal(bound.eval()(tokens), first)
    assert torch.equal(source(tokens), first)


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_eager_logits_equal_the_reference_bit_for_bit_in_fp32(fixtures_folder, config_name) -> None:
    """Every precision detail of the reference done another way shows up here: the score scale, the RoPE tables,
    the llama3 frequencies, the norm epsilon, the gate order, the untied head."""
    config = tiny_config(fixtures_folder, config_name)
    model = source_model(config)
    tokens = prompt_tokens(config)
    expected = reference_logits(config, hf_tensors(model, config), tokens)
    assert torch.equal(eager_logits(model, tokens), expected)


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_eager_bf16_logits_equal_the_reference_bit_for_bit(fixtures_folder, config_name) -> None:
    """bf16 adds the norm's order to the fp32 test: the reference casts down before it multiplies by the scale, the
    rms_norm op's `scale_after_cast`. With the default order the logits are a bf16 rounding apart."""
    config = tiny_config(fixtures_folder, config_name)
    model = source_model(config, torch.bfloat16)
    tokens = prompt_tokens(config)
    expected = reference_logits(config, hf_tensors(model, config), tokens)
    assert torch.equal(eager_logits(model, tokens), expected)


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
@pytest.mark.parametrize("kernel", ["sdpa", "math"])
def test_the_sdpa_kernels_agree_with_eager(fixtures_folder, config_name, kernel) -> None:
    """SDPA gets the explicit score scale too; it agrees with eager to within float32 rounding."""
    config = tiny_config(fixtures_folder, config_name)
    model = source_model(config)
    tokens = prompt_tokens(config)
    with torch.inference_mode():
        sdpa_logits = model(tokens, context=ForwardContext(attention_kernel=kernel))
    assert torch.allclose(sdpa_logits, eager_logits(model, tokens), atol=KERNEL_TOLERANCE, rtol=0)


# ---- each detail of the spec ----


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_every_norm_is_plain_with_the_config_epsilon(fixtures_folder, config_name) -> None:
    config = tiny_config(fixtures_folder, config_name)
    spec = LlamaFamily().build_spec(config)
    norms = [graph_node for graph_node in spec.blocks["decoder_layer"].nodes if graph_node.op == "rms_norm"]
    norms.append(next(graph_node for graph_node in spec.graph.nodes if graph_node.node_id == "final_norm_out"))
    assert len(norms) == 3
    for norm in norms:
        assert norm.attributes["scale_offset"] is False, norm.node_id
        assert norm.attributes["scale_after_cast"] is True, norm.node_id
        assert norm.attributes["epsilon"] == 1e-5, norm.node_id
    # 1e-5 is not the rms_norm default (1e-6): a family that left the epsilon out would fail the reference test.
    assert config["rms_norm_eps"] == 1e-5


@pytest.mark.parametrize(("config_name", "variant", "kv_heads"), [(LLAMA2, "mha", 4), (LLAMA3_2, "gqa", 2)])
def test_attention_has_its_heads_scale_and_nothing_else(fixtures_folder, config_name, variant, kv_heads) -> None:
    config = tiny_config(fixtures_folder, config_name)
    attention = body_attributes(LlamaFamily().build_spec(config), "attention")
    assert (attention["variant"], attention["head_count"], attention["kv_head_count"]) == (variant, 4, kv_heads)
    assert attention["head_dim"] == head_dim_of(config)
    assert attention["score_scale"] == head_dim_of(config) ** -0.5
    for absent in ("window", "qk_norm", "qk_norm_scale_offset"):
        assert absent not in attention


def test_the_llama2_head_size_comes_from_hidden_size_and_scales_by_a_non_power_of_two(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder, LLAMA2)
    assert "head_dim" not in config
    assert body_attributes(LlamaFamily().build_spec(config), "attention")["head_dim"] == 8
    # 8 ** -0.5 is not a power of two, so multiplying by it and dividing by sqrt(8) round differently: the fp32
    # reference test tells the explicit scale from the op's default.
    assert math.log2(8**-0.5) != round(math.log2(8**-0.5))


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_the_feed_forward_is_gated_with_silu(fixtures_folder, config_name) -> None:
    spec = LlamaFamily().build_spec(tiny_config(fixtures_folder, config_name))
    feed_forward = body_attributes(spec, "feedforward")
    assert (feed_forward["variant"], feed_forward["activation"]) == ("gated", "silu")


@pytest.mark.parametrize(("config_name", "tied"), [(LLAMA2, False), (LLAMA3_2, True)])
def test_no_embedding_scale_no_softcap_and_the_head_tied_as_the_config_says(fixtures_folder, config_name, tied):
    spec = LlamaFamily().build_spec(tiny_config(fixtures_folder, config_name))
    assert "scale" not in top_level_attributes(spec, "embedding")
    unembed = top_level_attributes(spec, "unembed")
    assert unembed["tied"] is tied
    assert "final_softcap" not in unembed
    model = compile_model(spec, META_DEVICE, torch.float32)
    assert ("unembed.weight" in model.graph_parameters()) is not tied


def test_every_layer_is_an_instance_of_the_one_body(fixtures_folder) -> None:
    spec = LlamaFamily().build_spec(tiny_config(fixtures_folder, LLAMA3_2))
    instances = [graph_node for graph_node in spec.graph.nodes if graph_node.op == "block"]
    assert [instance.node_id for instance in instances] == [f"blocks.{index}" for index in range(4)]
    assert {instance.block_ref for instance in instances} == {"decoder_layer"}
    assert list(spec.blocks) == ["decoder_layer"]


class RecordingHook:
    def __init__(self) -> None:
        self.points: dict[str, torch.Tensor] = {}

    def at_point(self, point_name: str, tensor: torch.Tensor) -> torch.Tensor:
        self.points[point_name] = tensor
        return tensor


def test_the_standard_points_a_llama_layer_has_fall_out(fixtures_folder) -> None:
    """A Llama layer has no norm after its sub-layers, so its points are the attention and feed-forward nodes' own
    outputs; `attention_out` and `feedforward_out` (contracts 5.3, "after its norm") have no node: see the report."""
    config = tiny_config(fixtures_folder, LLAMA3_2)
    model = source_model(config)
    hook = RecordingHook()
    with torch.inference_mode():
        model(prompt_tokens(config), context=ForwardContext(hook=hook))
    for point in ("embedding", "final_norm_out", "unembed"):
        assert point in hook.points
    for layer_index in range(4):
        for name in ("attention", "attention.head_outputs", "feedforward", "residual_out"):
            assert f"blocks.{layer_index}.{name}" in hook.points


# ---- RoPE ----


def test_the_llama3_spec_rope_carries_every_scaling_field(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder, LLAMA3_2)
    rope = body_attributes(LlamaFamily().build_spec(config), "attention")["rope"]
    assert rope == {
        "base": 500000.0,
        "scaling": "llama3",
        "factor": 32.0,
        "original_max_position": 8192,
        "low_freq_factor": 1.0,
        "high_freq_factor": 4.0,
    }


def test_the_llama2_spec_rope_is_its_base_alone(fixtures_folder) -> None:
    rope = body_attributes(LlamaFamily().build_spec(tiny_config(fixtures_folder, LLAMA2)), "attention")["rope"]
    assert rope == {"base": 10000.0}


def spec_rope_frequencies(config: dict) -> torch.Tensor:
    rope = body_attributes(LlamaFamily().build_spec(config), "attention")["rope"]
    return rope_frequencies(RopeSettings(**rope), head_dim_of(config))[0]


def hand_computed_llama3_frequencies(config: dict) -> list[float]:
    """The llama3 rule in float64, one frequency at a time, from its definition: a wavelength longer than the trained
    length over the low factor is divided by the factor, one shorter than the trained length over the high factor is
    kept, and between them the frequency is (1 - s) * f / factor + s * f, with
    s = (L / wavelength - low) / (high - low)."""
    head_dim = config["head_dim"]
    scaling = config["rope_scaling"]
    factor, low, high = scaling["factor"], scaling["low_freq_factor"], scaling["high_freq_factor"]
    trained_length = scaling["original_max_position_embeddings"]
    frequencies = []
    for pair in range(head_dim // 2):
        frequency = 1.0 / config["rope_theta"] ** (2 * pair / head_dim)
        wavelength = 2 * math.pi / frequency
        if wavelength < trained_length / high:
            frequencies.append(frequency)
        elif wavelength > trained_length / low:
            frequencies.append(frequency / factor)
        else:
            share = (trained_length / wavelength - low) / (high - low)
            frequencies.append((1 - share) * frequency / factor + share * frequency)
    return frequencies


def test_llama3_frequencies_equal_the_hand_computed_ones_in_every_band(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder, LLAMA3_2)
    frequencies = spec_rope_frequencies(config)
    expected = torch.tensor(hand_computed_llama3_frequencies(config), dtype=torch.float64)
    assert torch.allclose(frequencies.double(), expected, rtol=FREQUENCY_RELATIVE_TOLERANCE, atol=0)
    # The tiny config reaches all three bands: kept (high frequencies), blended and divided (low frequencies).
    unscaled = reference_default_frequencies(config).double()
    kept = torch.isclose(frequencies.double(), unscaled, rtol=FREQUENCY_RELATIVE_TOLERANCE, atol=0)
    divided = torch.isclose(frequencies.double(), unscaled / 32.0, rtol=FREQUENCY_RELATIVE_TOLERANCE, atol=0)
    blended = ~kept & ~divided
    assert (kept.sum().item(), blended.sum().item(), divided.sum().item()) == (4, 1, 3)


def test_llama3_frequencies_equal_the_reference_rule_bit_for_bit(fixtures_folder) -> None:
    config = tiny_config(fixtures_folder, LLAMA3_2)
    assert torch.equal(spec_rope_frequencies(config), reference_llama3_frequencies(config))


def test_linear_scaling_divides_every_frequency(fixtures_folder) -> None:
    config = changed_config(fixtures_folder, LLAMA2, rope_scaling={"type": "linear", "factor": 4.0})
    rope = body_attributes(LlamaFamily().build_spec(config), "attention")["rope"]
    assert rope == {"base": 10000.0, "scaling": "linear", "factor": 4.0}
    assert torch.equal(spec_rope_frequencies(config), reference_default_frequencies(config) / 4.0)


@pytest.mark.parametrize("rope_scaling", [None, {"rope_type": "default"}, {"type": "default"}])
def test_no_scaling_and_the_default_kind_build_the_base_alone(fixtures_folder, rope_scaling) -> None:
    config = changed_config(fixtures_folder, LLAMA3_2, rope_scaling=rope_scaling)
    assert body_attributes(LlamaFamily().build_spec(config), "attention")["rope"] == {"base": 500000.0}


# ---- what a config may leave out ----


def test_left_out_fields_take_llama_configs_defaults(fixtures_folder) -> None:
    """No num_key_value_heads: one per query head. No head_dim: hidden_size / num_attention_heads. No rope_theta:
    10000. No tie_word_embeddings: an untied head. No attention_bias, mlp_bias, pretraining_tp: none, none, 1."""
    config = tiny_config(fixtures_folder, LLAMA3_2)
    for key in ("num_key_value_heads", "head_dim", "rope_theta", "tie_word_embeddings", "rope_scaling"):
        del config[key]
    for key in ("attention_bias", "mlp_bias", "pretraining_tp", "attention_dropout"):
        del config[key]
    spec = LlamaFamily().build_spec(config)
    attention = body_attributes(spec, "attention")
    assert (attention["variant"], attention["kv_head_count"], attention["head_dim"]) == ("mha", 4, 8)
    assert attention["rope"] == {"base": 10000.0}
    assert top_level_attributes(spec, "unembed")["tied"] is False


# ---- caches ----


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_token_by_token_decode_equals_one_full_pass(fixtures_folder, config_name) -> None:
    config = tiny_config(fixtures_folder, config_name)
    model = source_model(config, torch.float64)
    tokens = prompt_tokens(config)
    with torch.inference_mode():
        expected = model(tokens)
        caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
        pieces = []
        for index in range(PROMPT_LENGTH):
            pieces.append(model(tokens[:, index : index + 1], context=ForwardContext(caches=caches)))
    assert sorted(caches.caches) == sorted(f"blocks.{index}.attention" for index in range(config["num_hidden_layers"]))
    assert caches.length == PROMPT_LENGTH
    assert torch.allclose(torch.cat(pieces, dim=1), expected, atol=DECODE_TOLERANCE, rtol=0)


# ---- tensor names ----


@pytest.mark.parametrize(
    "hf_name",
    [
        "model.lm_head.weight",
        "lm_head.bias",
        "model.layers.01.input_layernorm.weight",
        "model.layers.-1.input_layernorm.weight",
        "model.layers.\u0663.input_layernorm.weight",
        "model.layers.1.self_attn.q_proj.bias",
        "model.layers.1.self_attn.rotary_emb.inv_freq",
        "model.layers.1.pre_feedforward_layernorm.weight",
        "model.layers.1",
        "model.embed_tokens.weight.extra",
        "",
    ],
)
def test_a_name_the_family_doesnt_know_maps_to_none(hf_name) -> None:
    assert llama_parameter_name(hf_name) is None


def test_plain_layer_names_map_to_their_layer() -> None:
    assert llama_parameter_name("model.layers.0.self_attn.k_proj.weight") == "blocks.0.attention.key_weight"
    assert (
        llama_parameter_name("model.layers.12.post_attention_layernorm.weight") == "blocks.12.feedforward_norm.weight"
    )
    assert llama_parameter_name("model.layers.3.mlp.gate_proj.weight") == "blocks.3.feedforward.gate_weight"
    assert llama_parameter_name("lm_head.weight") == "unembed.weight"
    assert llama_parameter_name("model.norm.weight") == "final_norm_out.weight"


def test_a_tied_folder_with_an_lm_head_is_refused(tmp_path, fixtures_folder) -> None:
    config = tiny_config(fixtures_folder, LLAMA3_2)
    tensors = hf_tensors(source_model(config), config)
    tensors[HF_UNTIED_HEAD] = tensors["model.embed_tokens.weight"].clone()
    folder = write_model_folder(tmp_path / "model", config, tensors, ONE_SHARD_BYTES)
    with pytest.raises(ModelError) as raised:
        load_model(folder, "cpu", torch.float32)
    assert raised.value.code == UNUSED_TENSOR_CODE


def test_an_untied_folder_without_its_lm_head_is_refused(tmp_path, fixtures_folder) -> None:
    config = tiny_config(fixtures_folder, LLAMA2)
    tensors = hf_tensors(source_model(config), config)
    del tensors[HF_UNTIED_HEAD]
    folder = write_model_folder(tmp_path / "model", config, tensors, ONE_SHARD_BYTES)
    with pytest.raises(ModelError) as raised:
        load_model(folder, "cpu", torch.float32)
    assert raised.value.code == MISSING_TENSOR_CODE
    assert "unembed.weight" in raised.value.message


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_a_missing_layer_tensor_and_an_extra_one_are_refused(tmp_path, fixtures_folder, config_name) -> None:
    config = tiny_config(fixtures_folder, config_name)
    tensors = hf_tensors(source_model(config), config)
    missing = dict(tensors)
    del missing["model.layers.1.mlp.up_proj.weight"]
    with pytest.raises(ModelError) as raised:
        load_model(write_model_folder(tmp_path / "missing", config, missing, ONE_SHARD_BYTES), "cpu", torch.float32)
    assert raised.value.code == MISSING_TENSOR_CODE
    extra = dict(tensors)
    extra["model.layers.1.self_attn.q_proj.bias"] = torch.zeros(config["hidden_size"])
    with pytest.raises(ModelError) as raised:
        load_model(write_model_folder(tmp_path / "extra", config, extra, ONE_SHARD_BYTES), "cpu", torch.float32)
    assert raised.value.code == UNUSED_TENSOR_CODE
    assert "model.layers.1.self_attn.q_proj.bias" in raised.value.message


# ---- config errors ----


LLAMA3_SCALING = {
    "factor": 32.0,
    "high_freq_factor": 4.0,
    "low_freq_factor": 1.0,
    "original_max_position_embeddings": 8192,
    "rope_type": "llama3",
}


def llama3_scaling_with(**changes) -> dict:
    scaling = dict(LLAMA3_SCALING)
    scaling.update(changes)
    return scaling


def llama3_scaling_without(key: str) -> dict:
    scaling = dict(LLAMA3_SCALING)
    del scaling[key]
    return scaling


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
@pytest.mark.parametrize(
    ("changes", "code"),
    [
        ({"hidden_size": None}, CONFIG_UNREADABLE_CODE),
        ({"hidden_size": "32"}, CONFIG_UNREADABLE_CODE),
        ({"hidden_size": 32.0}, CONFIG_UNREADABLE_CODE),
        ({"hidden_size": True}, CONFIG_UNREADABLE_CODE),
        ({"intermediate_size": 0}, CONFIG_UNREADABLE_CODE),
        ({"vocab_size": 2**31}, CONFIG_UNREADABLE_CODE),
        ({"num_hidden_layers": 1025}, CONFIG_UNREADABLE_CODE),
        ({"num_attention_heads": 0}, CONFIG_UNREADABLE_CODE),
        ({"num_key_value_heads": 3}, CONFIG_UNREADABLE_CODE),
        ({"num_key_value_heads": "2"}, CONFIG_UNREADABLE_CODE),
        ({"head_dim": 15}, CONFIG_UNREADABLE_CODE),
        ({"head_dim": 0}, CONFIG_UNREADABLE_CODE),
        ({"head_dim": 2**30}, CONFIG_UNREADABLE_CODE),
        ({"head_dim": None, "hidden_size": 2**20, "num_attention_heads": 1}, CONFIG_UNREADABLE_CODE),
        ({"rope_theta": -1.0}, CONFIG_UNREADABLE_CODE),
        ({"rope_theta": 10**400}, CONFIG_UNREADABLE_CODE),
        ({"rope_theta": "500000"}, CONFIG_UNREADABLE_CODE),
        ({"rms_norm_eps": None}, CONFIG_UNREADABLE_CODE),
        ({"rms_norm_eps": 5e-324}, CONFIG_UNREADABLE_CODE),
        ({"max_position_embeddings": 0}, CONFIG_UNREADABLE_CODE),
        ({"tie_word_embeddings": "yes"}, CONFIG_UNREADABLE_CODE),
        ({"hidden_act": None}, CONFIG_UNREADABLE_CODE),
        ({"attention_bias": "no"}, CONFIG_UNREADABLE_CODE),
        ({"mlp_bias": 0}, CONFIG_UNREADABLE_CODE),
        ({"pretraining_tp": "1"}, CONFIG_UNREADABLE_CODE),
        ({"pretraining_tp": -2}, CONFIG_UNREADABLE_CODE),
        ({"attention_dropout": True}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": "llama3"}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": {"rope_type": "linear"}}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": {"rope_type": "linear", "factor": 0}}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_without("factor")}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_without("low_freq_factor")}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_without("high_freq_factor")}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(original_max_position_embeddings=8192.0)}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(original_max_position_embeddings=0)}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(factor=-32.0)}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(low_freq_factor=4.0)}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(low_freq_factor=8.0)}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(high_freq_factor=0)}, CONFIG_UNREADABLE_CODE),
        # Contracts 5.3's RoPE ranges, mirrored by the family so the field is named.
        ({"rope_theta": 9.99e-7}, CONFIG_UNREADABLE_CODE),
        ({"rope_theta": 1e-12}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": {"rope_type": "linear", "factor": 9.99e-7}}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(factor=9.99e-7)}, CONFIG_UNREADABLE_CODE),
        # A rope_scaling names its kind at most once: a null or two that disagree is unreadable.
        # A kind left out is transformers' default kind, which has no factor (#343 review round 2).
        ({"rope_scaling": {"factor": 8.0}}, UNSUPPORTED_CODE),
        ({"rope_scaling": {"rope_type": None, "type": "linear", "factor": 2.0}}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": {"type": "linear", "rope_type": "default", "factor": 2.0}}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": dict(LLAMA3_SCALING, type="linear")}, CONFIG_UNREADABLE_CODE),
        # Each size fits alone, but a weight they size together would overflow: B1 of the #336 review.
        (
            {"hidden_size": 2**31 - 1, "num_attention_heads": 2**31 - 2, "num_key_value_heads": 1, "head_dim": 4096},
            CONFIG_UNREADABLE_CODE,
        ),
        ({"vocab_size": 2**31 - 1, "hidden_size": 2**31 - 1, "head_dim": 8}, CONFIG_UNREADABLE_CODE),
        ({"intermediate_size": 2**31 - 1, "hidden_size": 2**20, "head_dim": 8}, CONFIG_UNREADABLE_CODE),
        ({"pretraining_tp": 10**400}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(factor=1e-12)}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(low_freq_factor=9e-7)}, CONFIG_UNREADABLE_CODE),
        ({"rope_scaling": llama3_scaling_with(high_freq_factor=1.000001e6)}, CONFIG_UNREADABLE_CODE),
        (
            {"rope_scaling": llama3_scaling_with(low_freq_factor=1e-12, high_freq_factor=2**31 - 1)},
            CONFIG_UNREADABLE_CODE,
        ),
        ({"hidden_act": "gelu"}, UNSUPPORTED_CODE),
        ({"hidden_act": "swish"}, UNSUPPORTED_CODE),
        ({"attention_bias": True}, UNSUPPORTED_CODE),
        ({"mlp_bias": True}, UNSUPPORTED_CODE),
        ({"pretraining_tp": 2}, UNSUPPORTED_CODE),
        ({"partial_rotary_factor": 0.5}, UNSUPPORTED_CODE),
        ({"attention_dropout": 0.1}, UNSUPPORTED_CODE),
        ({"rope_scaling": {"rope_type": "dynamic", "factor": 2.0}}, UNSUPPORTED_CODE),
        ({"rope_scaling": {"rope_type": "yarn", "factor": 8.0}}, UNSUPPORTED_CODE),
        ({"rope_scaling": {"rope_type": "longrope", "factor": 8.0}}, UNSUPPORTED_CODE),
        ({"rope_scaling": {"rope_type": 3}}, UNSUPPORTED_CODE),
    ],
)
def test_a_config_the_family_cant_build_gives_its_code(fixtures_folder, config_name, changes, code) -> None:
    with pytest.raises(ModelError) as raised:
        LlamaFamily().build_spec(changed_config(fixtures_folder, config_name, **changes))
    assert raised.value.code == code


def rope_documents_with(spec, rope_key: str, value: float) -> bytes:
    """The spec's document with every attention op's `rope.<rope_key>` set to `value`, as the wheel reads it."""
    document = model_spec_to_json(spec)
    for block in document["blocks"].values():
        for graph_node in block["nodes"]:
            if graph_node["op"] == "attention":
                graph_node["attributes"]["rope"][rope_key] = value
    return json.dumps(document).encode("utf-8")


def linear_scaling(factor: float) -> dict:
    return {"rope_scaling": {"rope_type": "linear", "factor": factor}}


def llama3_changes(**scaling_changes) -> dict:
    return {"rope_scaling": llama3_scaling_with(**scaling_changes)}


# Each RoPE bound the family mirrors: the config at the edge, the config just outside it, and the rope setting and
# its value at the edge and just outside it as the spec holds them.
ROPE_BOUND_CASES = [
    (
        {"rope_theta": MIN_ROPE_BASE},
        {"rope_theta": MIN_ROPE_BASE * 0.999},
        "base",
        MIN_ROPE_BASE,
        MIN_ROPE_BASE * 0.999,
    ),
    (
        linear_scaling(MIN_ROPE_FACTOR),
        linear_scaling(MIN_ROPE_FACTOR * 0.999),
        "factor",
        MIN_ROPE_FACTOR,
        MIN_ROPE_FACTOR * 0.999,
    ),
    (
        llama3_changes(factor=MIN_ROPE_FACTOR),
        llama3_changes(factor=MIN_ROPE_FACTOR * 0.999),
        "factor",
        MIN_ROPE_FACTOR,
        MIN_ROPE_FACTOR * 0.999,
    ),
    (
        llama3_changes(low_freq_factor=MIN_ROPE_BAND_FACTOR),
        llama3_changes(low_freq_factor=MIN_ROPE_BAND_FACTOR * 0.999),
        "low_freq_factor",
        MIN_ROPE_BAND_FACTOR,
        MIN_ROPE_BAND_FACTOR * 0.999,
    ),
    (
        llama3_changes(high_freq_factor=MAX_ROPE_BAND_FACTOR),
        llama3_changes(high_freq_factor=MAX_ROPE_BAND_FACTOR * 1.001),
        "high_freq_factor",
        MAX_ROPE_BAND_FACTOR,
        MAX_ROPE_BAND_FACTOR * 1.001,
    ),
]


@pytest.mark.parametrize(
    ("edge_changes", "outside_changes", "rope_key", "edge", "outside"),
    ROPE_BOUND_CASES,
    ids=["base", "linear_factor", "llama3_factor", "low_band_factor", "high_band_factor"],
)
def test_the_rope_bounds_mirror_the_contracts_bounds(
    fixtures_folder, edge_changes, outside_changes, rope_key, edge, outside
) -> None:
    """family.py mirrors contracts 5.3's RoPE ranges (#336 N3): at each edge both the family and the wheel accept,
    and just outside it both refuse, the family by the config field (RRS-M1004), the wheel at `rope` (RRS-E2006)."""
    spec = LlamaFamily().build_spec(changed_config(fixtures_folder, LLAMA3_2, **edge_changes))
    rastai_formats.load_model_spec(rope_documents_with(spec, rope_key, edge))
    with pytest.raises(ModelError) as raised:
        LlamaFamily().build_spec(changed_config(fixtures_folder, LLAMA3_2, **outside_changes))
    assert raised.value.code == CONFIG_UNREADABLE_CODE
    with pytest.raises(FormatsValidationError) as refused:
        rastai_formats.load_model_spec(rope_documents_with(spec, rope_key, outside))
    assert {problem["code"] for problem in json.loads(refused.value.args[0])} == {"RRS-E2006"}


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_the_reviewers_overflowing_config_is_refused_before_the_compile(fixtures_folder, config_name) -> None:
    """#336 B1: every size passes its own bound, but the query projection would hold about 2^73 values, which
    overflowed torch's storage size in the meta compile. The family refuses it by name instead."""
    changes = {"hidden_size": 2**31 - 1, "num_attention_heads": 2**31 - 2, "num_key_value_heads": 1, "head_dim": 4096}
    with pytest.raises(ModelError) as raised:
        LlamaFamily().build_spec(changed_config(fixtures_folder, config_name, **changes))
    assert raised.value.code == CONFIG_UNREADABLE_CODE
    assert "the query and output projections" in raised.value.message


@pytest.mark.parametrize(
    "changes",
    [
        {"rope_scaling": llama3_scaling_with(factor=1.0)},
        {"rope_scaling": llama3_scaling_with(factor=1e-6), "rope_theta": 1e-6},
        {"rope_scaling": {"rope_type": "linear", "factor": 1e-6}, "rope_theta": 1e-6},
        {"rope_scaling": dict(LLAMA3_SCALING, type="llama3")},
        {"rope_scaling": llama3_scaling_with(factor=2**31 - 1)},
        {"rope_scaling": llama3_scaling_with(original_max_position_embeddings=1)},
        {"rope_scaling": llama3_scaling_with(original_max_position_embeddings=2**31 - 1)},
        {"rope_scaling": llama3_scaling_with(low_freq_factor=1e-6, high_freq_factor=1e6)},
        {"rope_scaling": llama3_scaling_with(low_freq_factor=1.0, high_freq_factor=1.0 + 1e-12)},
        {"rope_theta": 1.0},
        {"rope_theta": 2**31 - 1},
        {"rms_norm_eps": 2**31 - 1},
        {"head_dim": 4096},
    ],
)
def test_extreme_readable_values_build_and_run_to_finite_logits(fixtures_folder, changes) -> None:
    """Values at the edges of what the readers accept compile and run two tokens without NaN or a crash."""
    spec = LlamaFamily().build_spec(changed_config(fixtures_folder, LLAMA3_2, **changes))
    model = compile_model(spec, "cpu", torch.float32)
    init_weights(model, SEED)
    with torch.inference_mode():
        logits = model.eval()(torch.zeros((1, 2), dtype=torch.long))
    assert torch.isfinite(logits).all()


def test_heads_that_dont_split_the_hidden_size_without_a_head_dim_are_a_variant(fixtures_folder) -> None:
    config = changed_config(fixtures_folder, LLAMA2, num_attention_heads=5, num_key_value_heads=5)
    with pytest.raises(ModelError) as raised:
        LlamaFamily().build_spec(config)
    assert raised.value.code == UNSUPPORTED_CODE
    assert "head_dim" in raised.value.message


# ---- the transformers 5 rope_parameters layout (#343) ----


# Changes that make either saved rope_parameters a linear one: the llama3 keys removed (a change to None removes it).
LINEAR_ONLY = {
    "rope_type": "linear",
    "factor": 4.0,
    "low_freq_factor": None,
    "high_freq_factor": None,
    "original_max_position_embeddings": None,
}


def saved_config(fixtures_folder: Path, config_name: str, **changes) -> dict:
    """The tiny config as transformers 5.17.0's save_pretrained writes it (rope_parameters, dtype, no rope_theta or
    rope_scaling): fixtures/models/llama/<name>/rope_parameters/config.json, which tests/parity checks against the
    library itself."""
    path = fixtures_folder / LLAMA_FIXTURES / config_name / ROPE_PARAMETERS_FOLDER / CONFIG_FILE
    config = json.loads(path.read_text(encoding="utf-8"))
    config.update(changes)
    return config


def saved_rope_parameters(fixtures_folder: Path, config_name: str, **changes) -> dict:
    """The saved config's rope_parameters with `changes` applied; a change to None removes the key."""
    rope_parameters = dict(saved_config(fixtures_folder, config_name)["rope_parameters"])
    for key, value in changes.items():
        if value is None:
            rope_parameters.pop(key, None)
        else:
            rope_parameters[key] = value
    return rope_parameters


def spec_rope(spec) -> dict:
    return body_attributes(spec, "attention")["rope"]


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_the_saved_config_builds_the_spec_of_the_older_layout(fixtures_folder, config_name) -> None:
    """The same model from either layout: the whole spec, its dtype default (the saved config's dtype, Llama 2's
    float16, where the older one wrote torch_dtype) and its RoPE settings included."""
    older = LlamaFamily().build_spec(tiny_config(fixtures_folder, config_name))
    newer = LlamaFamily().build_spec(saved_config(fixtures_folder, config_name))
    assert model_spec_to_json(newer) == model_spec_to_json(older)


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
@pytest.mark.parametrize(
    ("rope_changes", "code"),
    [
        # Not an object, or one that names no kind or two kinds that disagree: unreadable.
        ("default", CONFIG_UNREADABLE_CODE),
        ({"type": "linear", "rope_type": "default"}, CONFIG_UNREADABLE_CODE),
        # A base or factor of the wrong kind or out of contracts 5.3's range, or a linear one without its factor.
        ({"rope_theta": "500000"}, CONFIG_UNREADABLE_CODE),
        ({"rope_theta": 9.99e-7}, CONFIG_UNREADABLE_CODE),
        (dict(LINEAR_ONLY, factor=0), CONFIG_UNREADABLE_CODE),
        (dict(LINEAR_ONLY, factor=None), CONFIG_UNREADABLE_CODE),
        ({"partial_rotary_factor": "1"}, CONFIG_UNREADABLE_CODE),
        ({"partial_rotary_factor": 0}, CONFIG_UNREADABLE_CODE),
        # A kind the family doesn't build, a key no kind has, a key of another kind, a part of each head rotated.
        ({"rope_type": "yarn"}, UNSUPPORTED_CODE),
        ({"rope_type": "dynamic", "factor": 2.0}, UNSUPPORTED_CODE),
        ({"rope_type": 3}, UNSUPPORTED_CODE),
        ({"beta_fast": 32.0}, UNSUPPORTED_CODE),
        ({"mrope_section": [8, 8]}, UNSUPPORTED_CODE),
        ({"partial_rotary_factor": 0.5}, UNSUPPORTED_CODE),
        # One entry per layer type is Gemma 3's layout, not Llama's.
        ({"full_attention": {"rope_type": "default", "rope_theta": 10000.0}}, UNSUPPORTED_CODE),
    ],
)
def test_a_rope_parameters_the_family_cant_read_gives_its_code(fixtures_folder, config_name, rope_changes, code):
    if isinstance(rope_changes, dict):
        rope_parameters = saved_rope_parameters(fixtures_folder, config_name, **rope_changes)
    else:
        rope_parameters = rope_changes
    with pytest.raises(ModelError) as raised:
        LlamaFamily().build_spec(saved_config(fixtures_folder, config_name, rope_parameters=rope_parameters))
    assert raised.value.code == code


@pytest.mark.parametrize(
    ("rope_changes", "code"),
    [
        ({"factor": "32"}, CONFIG_UNREADABLE_CODE),
        ({"low_freq_factor": None}, CONFIG_UNREADABLE_CODE),
        ({"high_freq_factor": None}, CONFIG_UNREADABLE_CODE),
        ({"original_max_position_embeddings": 8192.0}, CONFIG_UNREADABLE_CODE),
        ({"low_freq_factor": 4.0}, CONFIG_UNREADABLE_CODE),
        ({"high_freq_factor": 1.000001e6}, CONFIG_UNREADABLE_CODE),
        ({"rope_type": "default"}, UNSUPPORTED_CODE),  # a default RoPE has no factor
        ({"attention_factor": 1.0}, UNSUPPORTED_CODE),
    ],
)
def test_a_llama3_rope_parameters_is_read_as_strictly_as_rope_scaling(fixtures_folder, rope_changes, code) -> None:
    rope_parameters = saved_rope_parameters(fixtures_folder, LLAMA3_2, **rope_changes)
    with pytest.raises(ModelError) as raised:
        LlamaFamily().build_spec(saved_config(fixtures_folder, LLAMA3_2, rope_parameters=rope_parameters))
    assert raised.value.code == code


def test_an_unknown_rope_parameters_key_is_named_and_refused_as_a_variant(fixtures_folder) -> None:
    rope_parameters = saved_rope_parameters(fixtures_folder, LLAMA3_2, beta_fast=32.0)
    with pytest.raises(ModelError) as raised:
        LlamaFamily().build_spec(saved_config(fixtures_folder, LLAMA3_2, rope_parameters=rope_parameters), "'tiny'")
    assert raised.value.code == UNSUPPORTED_CODE
    assert raised.value.message == (
        "'tiny' is a llama model with the key 'beta_fast' in rope_parameters, a key a llama3 RoPE doesn't have, "
        "which Rastai's llama family doesn't support."
    )


@pytest.mark.parametrize(
    ("rope_parameters", "expected_rope"),
    [
        ({"rope_type": "default", "rope_theta": 20000.0}, {"base": 20000.0}),
        (
            {"type": "linear", "rope_theta": 20000.0, "factor": 4.0},
            {"base": 20000.0, "scaling": "linear", "factor": 4.0},
        ),
        ({"rope_type": "default", "rope_theta": 20000.0, "partial_rotary_factor": 1.0}, {"base": 20000.0}),
        # Without a rope_theta of its own, LlamaConfig's default base, as transformers fills it.
        ({"rope_type": "default"}, {"base": 10000.0}),
    ],
)
def test_each_kind_of_rope_parameters_builds_its_settings(fixtures_folder, rope_parameters, expected_rope) -> None:
    spec = LlamaFamily().build_spec(saved_config(fixtures_folder, LLAMA2, rope_parameters=rope_parameters))
    assert spec_rope(spec) == expected_rope


def test_a_rope_parameters_without_a_base_takes_the_older_rope_theta(fixtures_folder) -> None:
    config = saved_config(fixtures_folder, LLAMA2, rope_theta=20000.0, rope_parameters={"rope_type": "default"})
    assert spec_rope(LlamaFamily().build_spec(config)) == {"base": 20000.0}


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_both_layouts_that_agree_build_the_same_spec(fixtures_folder, config_name) -> None:
    """A config that gives the older fields beside rope_parameters, with the same values, builds; transformers 4's
    configs written by hand or by an older tool look like this."""
    older = tiny_config(fixtures_folder, config_name)
    both = dict(older, rope_parameters=saved_config(fixtures_folder, config_name)["rope_parameters"])
    assert model_spec_to_json(LlamaFamily().build_spec(both)) == model_spec_to_json(LlamaFamily().build_spec(older))


def disagreement(written: str, used: str) -> str:
    """The RRS-M1004 message for a RoPE value written where transformers uses another (#343, review round 1)."""
    return (
        f"The model configuration config.json can't be read: {written} but transformers uses {used}: the RoPE fields "
        "disagree, so keep only one of them."
    )


def llama_refusal(config: dict, model_name: str = "This model") -> ModelError:
    with pytest.raises(ModelError) as raised:
        LlamaFamily().build_spec(config, model_name)
    return raised.value


# transformers 5.17.0 resolves a Llama config's RoPE as: a rope_scaling replaces rope_parameters whole, the top-level
# rope_theta (else 10000) fills a missing base, and a top-level original_max_position_embeddings overrides llama3's.
# Each case writes a value that resolution overrides or drops with another: refused, naming both.
@pytest.mark.parametrize(
    ("config_name", "changes", "written", "used"),
    [
        (LLAMA2, {"rope_theta": 20000.0}, "rope_theta is 20000.0", "rope_parameters.rope_theta, which is 10000.0"),
        (
            LLAMA2,
            {"rope_scaling": {"rope_type": "linear", "factor": 4.0}},
            "rope_parameters.rope_type is 'default'",
            "rope_scaling.rope_type, which is 'linear'",
        ),
        (
            LLAMA3_2,
            {"rope_scaling": dict(LLAMA3_SCALING, factor=8.0)},
            "rope_parameters.factor is 32.0",
            "rope_scaling.factor, which is 8.0",
        ),
        (
            LLAMA3_2,
            {"rope_scaling": dict(LLAMA3_SCALING, original_max_position_embeddings=4096)},
            "rope_parameters.original_max_position_embeddings is 8192",
            "rope_scaling.original_max_position_embeddings, which is 4096",
        ),
        (
            LLAMA3_2,
            {"rope_scaling": {"rope_type": "default"}},
            "rope_parameters.factor is 32.0",
            None,
        ),
        # Review B1: rope_scaling replaces rope_parameters whole, so its rope_theta is lost and the base is
        # LlamaConfig's default.
        (
            LLAMA3_2,
            {"rope_scaling": dict(LLAMA3_SCALING)},
            "rope_parameters.rope_theta is 500000.0",
            "LlamaConfig's default rope_theta, which is 10000.0",
        ),
        (
            LLAMA2,
            {
                "rope_parameters": {"rope_type": "default", "rope_theta": 500000.0},
                "rope_scaling": {"rope_type": "default"},
            },
            "rope_parameters.rope_theta is 500000.0",
            "LlamaConfig's default rope_theta, which is 10000.0",
        ),
        # Review B2: a rope_theta inside rope_scaling is the base transformers uses.
        (
            LLAMA3_2,
            {"rope_scaling": dict(LLAMA3_SCALING, rope_theta=10.0)},
            "rope_parameters.rope_theta is 500000.0",
            "rope_scaling.rope_theta, which is 10.0",
        ),
        # Review P2: a top-level original_max_position_embeddings overrides llama3's own.
        (
            LLAMA3_2,
            {"original_max_position_embeddings": 4096},
            "rope_parameters.original_max_position_embeddings is 8192",
            "original_max_position_embeddings, which is 4096",
        ),
    ],
)
def test_a_rope_value_transformers_overrides_with_another_is_refused(
    fixtures_folder, config_name, changes, written, used
):
    refusal = llama_refusal(saved_config(fixtures_folder, config_name, **changes))
    assert refusal.code == CONFIG_UNREADABLE_CODE
    if used is None:
        assert refusal.message == (
            f"The model configuration config.json can't be read: {written} but transformers drops it, as it uses "
            "rope_scaling: the RoPE fields disagree, so keep only one of them."
        )
    else:
        assert refusal.message == disagreement(written, used)


@pytest.mark.parametrize(
    ("changes", "written", "used"),
    [
        # Review P1: in the older layout too, a rope_theta inside rope_scaling is the one transformers uses.
        (
            {"rope_scaling": dict(LLAMA3_SCALING, rope_theta=10.0)},
            "rope_theta is 500000.0",
            "rope_scaling.rope_theta, which is 10.0",
        ),
        # Review P2, older layout.
        (
            {"original_max_position_embeddings": 4096},
            "rope_scaling.original_max_position_embeddings is 8192",
            "original_max_position_embeddings, which is 4096",
        ),
    ],
)
def test_an_older_rope_value_transformers_overrides_with_another_is_refused(fixtures_folder, changes, written, used):
    refusal = llama_refusal(changed_config(fixtures_folder, LLAMA3_2, **changes))
    assert refusal.message == disagreement(written, used)


def test_values_given_twice_alike_and_values_only_transformers_reads_build_its_rope(fixtures_folder) -> None:
    """What transformers would build from them: a rope_theta inside rope_scaling alone (review P1), a top-level
    trained length equal to llama3's or the only one given (review P2)."""
    without_base = changed_config(fixtures_folder, LLAMA3_2, rope_scaling=dict(LLAMA3_SCALING, rope_theta=10.0))
    del without_base["rope_theta"]
    assert spec_rope(LlamaFamily().build_spec(without_base))["base"] == 10.0
    same_length = changed_config(fixtures_folder, LLAMA3_2, original_max_position_embeddings=8192)
    older = LlamaFamily().build_spec(tiny_config(fixtures_folder, LLAMA3_2))
    assert model_spec_to_json(LlamaFamily().build_spec(same_length)) == model_spec_to_json(older)
    rope_parameters = saved_rope_parameters(fixtures_folder, LLAMA3_2, original_max_position_embeddings=None)
    length_on_top = saved_config(
        fixtures_folder, LLAMA3_2, rope_parameters=rope_parameters, original_max_position_embeddings=4096
    )
    assert spec_rope(LlamaFamily().build_spec(length_on_top))["original_max_position"] == 4096


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_a_partial_rotary_factor_inside_rope_scaling_is_a_variant(fixtures_folder, config_name) -> None:
    """Review P1: transformers rotates only part of each head by it."""
    rope_scaling = tiny_config(fixtures_folder, config_name)["rope_scaling"] or {"rope_type": "default"}
    config = changed_config(fixtures_folder, config_name, rope_scaling=dict(rope_scaling, partial_rotary_factor=0.5))
    assert llama_refusal(config).code == UNSUPPORTED_CODE


def test_a_null_rope_theta_inside_rope_parameters_is_unreadable(fixtures_folder) -> None:
    """Review N1: transformers raises on it; the family used to fall back on another base."""
    rope_parameters = {"rope_type": "default", "rope_theta": None}
    refusal = llama_refusal(saved_config(fixtures_folder, LLAMA2, rope_parameters=rope_parameters, rope_theta=1e4))
    assert refusal.message == "The model configuration config.json can't be read: it has no rope_parameters.rope_theta."


def test_gemma3s_layout_given_to_llama_is_named(fixtures_folder) -> None:
    """Review N2: one object per layer type, without a kind of its own."""
    rope_parameters = {"full_attention": {"rope_type": "default", "rope_theta": 10000.0}}
    refusal = llama_refusal(saved_config(fixtures_folder, LLAMA2, rope_parameters=rope_parameters), "'tiny'")
    assert refusal.code == UNSUPPORTED_CODE
    assert refusal.message == (
        "'tiny' is a llama model with one RoPE object per layer type in rope_parameters, which Rastai's llama family "
        "doesn't support."
    )


# ---- review round 2 of #362: the four rulings on #366's precision notes ----


def test_a_kind_left_out_is_the_default_kind(fixtures_folder) -> None:
    """Ruling 1: transformers runs an object without rope_type or type as `default`; a kind written as null it can't
    run, and an empty object says nothing (both RRS-M1004)."""
    config = saved_config(fixtures_folder, LLAMA2, rope_parameters={"rope_theta": 20000.0})
    assert spec_rope(LlamaFamily().build_spec(config)) == {"base": 20000.0}
    null_kind = llama_refusal(saved_config(fixtures_folder, LLAMA2, rope_parameters={"rope_type": None}))
    assert null_kind.message == (
        "The model configuration config.json can't be read: rope_parameters names no kind: its rope_type is null."
    )
    empty = llama_refusal(saved_config(fixtures_folder, LLAMA2, rope_parameters={}))
    assert empty.message == "The model configuration config.json can't be read: rope_parameters is empty."


def test_a_llama3_rope_without_a_trained_length_takes_max_position_embeddings(fixtures_folder) -> None:
    """Ruling 1: transformers fills it from max_position_embeddings (standardize_rope_params), in either layout."""
    rope_parameters = saved_rope_parameters(fixtures_folder, LLAMA3_2, original_max_position_embeddings=None)
    newer = saved_config(fixtures_folder, LLAMA3_2, rope_parameters=rope_parameters)
    assert spec_rope(LlamaFamily().build_spec(newer))["original_max_position"] == 131072
    older = changed_config(
        fixtures_folder, LLAMA3_2, rope_scaling=llama3_scaling_without("original_max_position_embeddings")
    )
    assert spec_rope(LlamaFamily().build_spec(older))["original_max_position"] == 131072


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_an_empty_rope_scaling_is_absent(fixtures_folder, config_name) -> None:
    """Ruling 2: transformers skips an empty rope_scaling (`rope_scaling or rope_parameters`)."""
    saved = saved_config(fixtures_folder, config_name)
    with_empty = saved_config(fixtures_folder, config_name, rope_scaling={})
    assert model_spec_to_json(LlamaFamily().build_spec(with_empty)) == model_spec_to_json(
        LlamaFamily().build_spec(saved)
    )


@pytest.mark.parametrize("config_name", CONFIG_NAMES)
def test_a_null_top_level_rope_theta_is_unreadable(fixtures_folder, config_name) -> None:
    """Ruling 3: refused in both layouts. transformers raises on the older config, where the null is the base, and
    ignores it beside rope_parameters' own base; the family used to build 10000 for the older one."""
    for config in (
        changed_config(fixtures_folder, config_name, rope_theta=None),
        saved_config(fixtures_folder, config_name, rope_theta=None),
    ):
        refusal = llama_refusal(config)
        assert refusal.message == "The model configuration config.json can't be read: rope_theta is null."


def test_gemma3s_layout_beside_a_rope_scaling_is_unreadable(fixtures_folder) -> None:
    """Ruling 4: transformers runs the rope_scaling in its place, so the two layouts disagree."""
    rope_parameters = {"full_attention": {"rope_type": "default", "rope_theta": 10000.0}}
    config = saved_config(
        fixtures_folder, LLAMA2, rope_parameters=rope_parameters, rope_scaling={"rope_type": "default"}
    )
    refusal = llama_refusal(config)
    assert refusal.code == CONFIG_UNREADABLE_CODE
    assert refusal.message == (
        "The model configuration config.json can't be read: rope_parameters holds one RoPE object per layer type but "
        "transformers uses rope_scaling in its place: the RoPE fields disagree, so keep only one of them."
    )


def test_a_null_rope_parameters_reads_the_older_layout(fixtures_folder) -> None:
    config = changed_config(fixtures_folder, LLAMA3_2, rope_parameters=None)
    older = LlamaFamily().build_spec(tiny_config(fixtures_folder, LLAMA3_2))
    assert model_spec_to_json(LlamaFamily().build_spec(config)) == model_spec_to_json(older)


def test_load_model_names_the_folder_in_an_unsupported_variant(tmp_path, fixtures_folder) -> None:
    folder = tmp_path / "my-llama"
    write_model_folder(folder, changed_config(fixtures_folder, LLAMA2, mlp_bias=True), {}, ONE_SHARD_BYTES)
    with pytest.raises(ModelError) as raised:
        load_model(folder, "cpu", torch.float32)
    assert raised.value.code == UNSUPPORTED_CODE
    assert raised.value.message.startswith("'my-llama' is a llama model with feed-forward biases")
    assert str(tmp_path) not in raised.value.message


def test_an_untrusted_string_in_a_message_is_escaped_and_cut(fixtures_folder) -> None:
    activation = "\x1b[31m" + "x" * 500
    with pytest.raises(ModelError) as raised:
        LlamaFamily().build_spec(changed_config(fixtures_folder, LLAMA2, hidden_act=activation))
    assert raised.value.code == UNSUPPORTED_CODE
    assert "\x1b" not in raised.value.message
    assert "x" * 100 not in raised.value.message
