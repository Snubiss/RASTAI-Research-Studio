"""The Gemma 3 text family (layout python.md sections 2.1 and 2.8; spike gemma3.py, ported, not imported).

`build_spec` turns a `gemma3_text` config.json into a ModelSpec of the contracts 5.3 ops. Each decoder layer is a block
instance `blocks.<i>` of one of two block bodies, `sliding_layer` or `full_layer`, so the stamped paths are the
standard points (`blocks.<i>.attention_out`, contracts 5.3) and every layer can be either kind: Gemma 3 1B has 26
layers in a pattern of 6, which no single repeated body could follow (fixtures/documents/README.md says the same).

The precision details that made the spike's fp32 bit-identical to the Hugging Face reference, and where each lives:
- RMS norms in float32, the scale stored as an offset from one, `normalized * (1 + weight)` before the cast down:
  `rms_norm` `scale_offset` (blocks/norms.py) on every layer norm and the final norm, and attention's
  `qk_norm_scale_offset` on the query and key norms (blocks/attention.py).
- The embedding scale, hidden_size ** 0.5 as the reference writes it, cast float32 → weight dtype before it
  multiplies: `embedding` `scale` (blocks/embedding.py).
- The final logit softcap, cap × tanh(logit / cap), with the config's value: `unembed` `final_softcap`
  (blocks/unembed.py). Gemma 3's own configs leave it null; Gemma 2's held 30.
- Scores multiplied by query_pre_attn_scalar ** -0.5, not divided by √head_dim: attention `score_scale`
  (attention_kernel.py). The two agree for head_dim 256 and differ for Gemma 3 27B.
- The softmax in float32, cast back (attention_kernel.py); RoPE inverse frequencies on the CPU in float32 and float32
  angles (blocks/rope.py); queries and keys normalized before they are rotated (blocks/attention.py).
- Sliding layers rotate with rope_local_base_freq and no scaling; full layers with rope_theta and the config's linear
  scaling (`read_layer_kinds`, `sliding_rope`, `full_rope` here). transformers 5 writes the same settings as
  rope_parameters, one object per layer type (`full_attention`, `sliding_attention`), read by `read_gemma3_rope`
  (#343).
- The feed-forward is gated with GELU's tanh approximation, `gelu_tanh` (blocks/basic_ops.py).
"""

from dataclasses import dataclass

from rastai_formats.generated.model import ModelSpec

from rastai_models.errors import ModelError, shown_text
from rastai_models.families import family
from rastai_models.families.family import (
    DEFAULT_ROPE_KIND,
    EMBEDDING_NODE,
    FINAL_NORM_NODE,
    LINEAR_ROPE_KIND,
    MODEL_TYPE_KEY,
    PARTIAL_ROTARY_FACTOR_KEY,
    RESIDUAL_BRANCH_INPUT,
    ROPE_PARAMETERS_KEY,
    ROPE_SCALING_KEY,
    ROPE_THETA_KEY,
    UNNAMED_MODEL,
    Family,
    ResolvedRope,
    check_decoder_weight_sizes,
    check_full_rotation,
    check_no_null_base,
    check_rope_object,
    check_written_rope_values,
    checked_head_dim,
    config_unreadable,
    decoder_graph,
    default_resolved_rope,
    edge,
    fill_rope_value,
    hf_parameter_name,
    kind_name,
    merge_rope_object,
    model_spec_document,
    node,
    read_integer,
    read_layer_count,
    read_optional_bool,
    read_optional_positive_number,
    read_positive_number,
    read_resolved_rope,
    read_rope_scaling,
    read_spec_dtype,
    read_string,
    start_resolved_rope,
    validated_spec,
    written_rope_values,
)
from rastai_models.observation import ATTENTION_NODE_NAME, ATTENTION_OUT_NAME, FEEDFORWARD_OUT_NAME, RESIDUAL_OUT_NAME

FAMILY_NAME = "gemma3"
TEXT_MODEL_TYPE = "gemma3_text"
# The multimodal config (an image encoder beside a text_config): claimed so it gets RRS-M1005, not "no family".
MULTIMODAL_MODEL_TYPE = "gemma3"
SUPPORTED_ACTIVATION = "gelu_pytorch_tanh"
SLIDING_ATTENTION = "sliding_attention"
FULL_ATTENTION = "full_attention"
# The older layout's base of the sliding layers; rope_theta is the full layers'.
SLIDING_ROPE_BASE_KEY = "rope_local_base_freq"
# The RoPE kinds each layer type may have: Gemma 3 scales its full layers linearly (or not at all) and never its
# sliding ones. The older rope_scaling applies to the full layers and may only be linear.
FULL_ROPE_KINDS = (DEFAULT_ROPE_KIND, LINEAR_ROPE_KIND)
SLIDING_ROPE_KINDS = (DEFAULT_ROPE_KIND,)
ROPE_SCALING_KINDS = (LINEAR_ROPE_KIND,)
# How a message names the unscaled object transformers starts each layer type from when the config has no
# rope_parameters.
DEFAULT_ROPE_FIELD = "Gemma3TextConfig's default RoPE"
# The query and key norms of the attention op have no epsilon attribute, so they use the rms_norm default, Gemma 3's
# 1e-6 (contracts 5.3). A config with another epsilon would normalize them differently from its other norms.
SUPPORTED_NORM_EPSILON = 1e-6
# The range of the attention op's score_scale (contracts 5.3, check_attention); query_pre_attn_scalar ** -0.5 must
# land in it, or the scores overflow and the logits are NaN.
MIN_SCORE_SCALE = 1e-6
MAX_SCORE_SCALE = 1e6
SPEC_ID = "family_gemma3_text"

# The block bodies' node ids, chosen so the decoder standard points fall out (contracts 5.3); the top-level ones are
# family.py's.
SLIDING_BLOCK = "sliding_layer"
FULL_BLOCK = "full_layer"
INPUT_NORM_NODE = "input_norm"
ATTENTION_NODE = ATTENTION_NODE_NAME
POST_ATTENTION_NORM_NODE = ATTENTION_OUT_NAME
ATTENTION_RESIDUAL_NODE = "attention_residual"
FEEDFORWARD_NORM_NODE = "feedforward_norm"
FEEDFORWARD_NODE = "feedforward"
POST_FEEDFORWARD_NORM_NODE = FEEDFORWARD_OUT_NAME
RESIDUAL_NODE = RESIDUAL_OUT_NAME

# HF tensor names (spike gemma3.HF_TOP_LEVEL_NAMES and HF_BLOCK_NAMES) → graph parameter paths.
HF_TOP_LEVEL_NAMES = {
    "model.embed_tokens.weight": f"{EMBEDDING_NODE}.weight",
    "model.norm.weight": f"{FINAL_NORM_NODE}.weight",
}
HF_LAYER_NAMES = {
    "input_layernorm.weight": f"{INPUT_NORM_NODE}.weight",
    "self_attn.q_proj.weight": f"{ATTENTION_NODE}.query_weight",
    "self_attn.k_proj.weight": f"{ATTENTION_NODE}.key_weight",
    "self_attn.v_proj.weight": f"{ATTENTION_NODE}.value_weight",
    "self_attn.o_proj.weight": f"{ATTENTION_NODE}.output_weight",
    "self_attn.q_norm.weight": f"{ATTENTION_NODE}.query_norm.weight",
    "self_attn.k_norm.weight": f"{ATTENTION_NODE}.key_norm.weight",
    "post_attention_layernorm.weight": f"{POST_ATTENTION_NORM_NODE}.weight",
    "pre_feedforward_layernorm.weight": f"{FEEDFORWARD_NORM_NODE}.weight",
    "mlp.gate_proj.weight": f"{FEEDFORWARD_NODE}.gate_weight",
    "mlp.up_proj.weight": f"{FEEDFORWARD_NODE}.up_weight",
    "mlp.down_proj.weight": f"{FEEDFORWARD_NODE}.down_weight",
    "post_feedforward_layernorm.weight": f"{POST_FEEDFORWARD_NORM_NODE}.weight",
}


@dataclass(frozen=True)
class Gemma3Config:
    """The fields of a gemma3_text config.json the spec is built from (spike gemma3.Gemma3Config)."""

    vocab_size: int
    hidden_size: int
    intermediate_size: int
    layer_count: int
    head_count: int
    kv_head_count: int
    head_dim: int
    layer_kinds: tuple[str, ...]  # SLIDING_ATTENTION or FULL_ATTENTION per layer
    sliding_window: int
    full_rope_base: float
    sliding_rope_base: float
    full_rope_linear_factor: float | None  # linear RoPE scaling on full layers; None: none
    score_scale: float
    norm_epsilon: float
    final_softcap: float | None
    max_positions: int
    spec_dtype: str


class Gemma3Family(Family):
    name = FAMILY_NAME
    model_types = (TEXT_MODEL_TYPE, MULTIMODAL_MODEL_TYPE)

    def build_spec(self, config: dict, model_name: str = UNNAMED_MODEL) -> ModelSpec:
        return validated_spec(spec_document(read_gemma3_config(config, model_name)))

    def parameter_name(self, hf_name: str) -> str | None:
        return gemma3_parameter_name(hf_name)


# ---- the config ----


def read_gemma3_config(config: dict, model_name: str = UNNAMED_MODEL) -> Gemma3Config:
    """Every field the spec needs, read strictly (RRS-M1004), after the variant checks (RRS-M1005), which name the
    model `model_name`."""
    check_supported(config, model_name)
    layer_count = read_layer_count(config)
    head_count = read_integer(config, "num_attention_heads")
    kv_head_count = read_integer(config, "num_key_value_heads")
    if head_count % kv_head_count != 0:
        raise config_unreadable(
            f"num_key_value_heads ({kv_head_count}) doesn't divide num_attention_heads ({head_count})"
        )
    head_dim = checked_head_dim(read_integer(config, "head_dim"))
    rope = read_gemma3_rope(config, model_name)
    gemma3_config = Gemma3Config(
        vocab_size=read_integer(config, "vocab_size"),
        hidden_size=read_integer(config, "hidden_size"),
        intermediate_size=read_integer(config, "intermediate_size"),
        layer_count=layer_count,
        head_count=head_count,
        kv_head_count=kv_head_count,
        head_dim=head_dim,
        layer_kinds=read_layer_kinds(config, layer_count, model_name),
        sliding_window=read_integer(config, "sliding_window"),
        full_rope_base=rope.full["base"],
        sliding_rope_base=rope.sliding["base"],
        full_rope_linear_factor=rope.full.get("factor"),
        score_scale=read_score_scale(config),
        norm_epsilon=read_positive_number(config, "rms_norm_eps"),
        final_softcap=read_optional_positive_number(config, "final_logit_softcapping"),
        max_positions=read_integer(config, "max_position_embeddings"),
        spec_dtype=read_spec_dtype(config),
    )
    check_decoder_weight_sizes(gemma3_config)
    return gemma3_config


def read_score_scale(config: dict) -> float:
    """query_pre_attn_scalar ** -0.5, the reference's own expression, so the scale is the same double before it
    reaches the kernel; refused (RRS-M1004) outside the range the spec allows."""
    scale = read_positive_number(config, "query_pre_attn_scalar") ** -0.5
    # The config number bounds (MIN_CONFIG_NUMBER to MAX_CONFIG_NUMBER) keep the scale inside this range today, so
    # this check can't fail now. It stays as the guard: contracts 5.3's score_scale range is the rule, and the number
    # bounds only imply it while they keep their present values.
    if not MIN_SCORE_SCALE <= scale <= MAX_SCORE_SCALE:
        raise config_unreadable(
            f"query_pre_attn_scalar gives the score scale {scale}, outside {MIN_SCORE_SCALE} to {MAX_SCORE_SCALE}"
        )
    return scale


def check_supported(config: dict, model_name: str) -> None:
    """Refuses the variants this family can't build (RRS-M1005): the spike's check_supported, plus the multimodal
    config, untied embeddings, another norm epsilon and bidirectional attention (EmbeddingGemma). RoPE variants are
    refused where the RoPE is read (read_gemma3_rope)."""
    model_type = config.get(MODEL_TYPE_KEY)
    if model_type == MULTIMODAL_MODEL_TYPE:
        raise unsupported(
            "an image encoder (model_type gemma3); only the text model, gemma3_text, is built", model_name
        )
    activation = read_string(config, "hidden_activation")
    if activation != SUPPORTED_ACTIVATION:
        raise unsupported(f"the activation {shown_text(activation)}", model_name)
    if read_optional_positive_number(config, "attn_logit_softcapping") is not None:
        raise unsupported("attention logit softcapping", model_name)
    if read_optional_bool(config, "attention_bias", False):
        raise unsupported("attention biases", model_name)
    if not read_optional_bool(config, "tie_word_embeddings", True):
        raise unsupported("an output layer not tied to the embedding", model_name)
    if read_optional_bool(config, "use_bidirectional_attention", False):
        raise unsupported("bidirectional attention", model_name)
    epsilon = read_positive_number(config, "rms_norm_eps")
    if epsilon != SUPPORTED_NORM_EPSILON:
        raise unsupported(f"the norm epsilon {epsilon}, not {SUPPORTED_NORM_EPSILON}", model_name)


def unsupported(feature: str, model_name: str) -> ModelError:
    """RRS-M1005 naming the gemma3 family (family.unsupported)."""
    return family.unsupported(FAMILY_NAME, feature, model_name)


def read_layer_kinds(config: dict, layer_count: int, model_name: str) -> tuple[str, ...]:
    """Each layer's kind. Newer configs list them in layer_types; older ones give sliding_window_pattern, where every
    pattern-th layer is full (spike gemma3.read_layer_kinds; transformers' Gemma3TextConfig does the same)."""
    layer_types = config.get("layer_types")
    if layer_types is not None:
        return listed_layer_kinds(layer_types, layer_count, model_name)
    pattern = read_integer(config, "sliding_window_pattern")
    kinds = []
    for layer_index in range(layer_count):
        is_full = (layer_index + 1) % pattern == 0
        kinds.append(FULL_ATTENTION if is_full else SLIDING_ATTENTION)
    return tuple(kinds)


def listed_layer_kinds(layer_types: object, layer_count: int, model_name: str) -> tuple[str, ...]:
    if not isinstance(layer_types, list):
        raise config_unreadable(f"layer_types is {kind_name(layer_types)}, not a list")
    if len(layer_types) != layer_count:
        raise config_unreadable(f"layer_types lists {len(layer_types)} layers, but num_hidden_layers is {layer_count}")
    for layer_type in layer_types:
        if not isinstance(layer_type, str):
            raise config_unreadable(f"layer_types holds {kind_name(layer_type)}, not a string")
        if layer_type not in (SLIDING_ATTENTION, FULL_ATTENTION):
            raise unsupported(f"the layer type {shown_text(layer_type)}", model_name)
    return tuple(layer_types)


@dataclass(frozen=True)
class Gemma3Rope:
    """The RopeSettings of each layer type (contracts 5.3), whichever layout they were read from."""

    full: dict
    sliding: dict


def read_gemma3_rope(config: dict, model_name: str) -> Gemma3Rope:
    """Each layer type's RopeSettings: every RoPE object the config writes checked on its own (check_rope_object), the
    two objects transformers 5.17.0 runs resolved from them (resolve_gemma3_rope) and read strictly, and every RoPE
    value written where the resolution overrides it compared with the value it uses (RRS-M1004). A partial rotary
    factor other than one is refused wherever it is written: transformers copies the top-level one into both objects,
    and its linear full layers rotate only part of each head by it."""
    check_full_rotation(config.get(PARTIAL_ROTARY_FACTOR_KEY), PARTIAL_ROTARY_FACTOR_KEY, FAMILY_NAME, model_name)
    check_no_null_base(config, ROPE_THETA_KEY)
    check_no_null_base(config, SLIDING_ROPE_BASE_KEY)
    rope_parameters = config.get(ROPE_PARAMETERS_KEY)
    rope_scaling = read_rope_scaling(config)
    entries = read_rope_parameters_entries(rope_parameters, model_name)
    if rope_scaling is not None:
        check_rope_object(rope_scaling, ROPE_SCALING_KEY, ROPE_SCALING_KINDS, FAMILY_NAME, model_name)
    full, sliding = resolve_gemma3_rope(config, entries, rope_scaling)
    full_written = written_rope_values(entries.get(FULL_ATTENTION), entry_where(FULL_ATTENTION))
    full_written += written_rope_values(rope_scaling, ROPE_SCALING_KEY)
    full_written.append((ROPE_THETA_KEY, ROPE_THETA_KEY, config.get(ROPE_THETA_KEY)))
    sliding_written = written_rope_values(entries.get(SLIDING_ATTENTION), entry_where(SLIDING_ATTENTION))
    sliding_written.append((SLIDING_ROPE_BASE_KEY, ROPE_THETA_KEY, config.get(SLIDING_ROPE_BASE_KEY)))
    check_written_rope_values(full, full_written)
    check_written_rope_values(sliding, sliding_written)
    full_base, sliding_base = ROPE_THETA_KEY, SLIDING_ROPE_BASE_KEY
    if rope_parameters is not None:
        full_base = f"{entry_where(FULL_ATTENTION)}.{ROPE_THETA_KEY}"
        sliding_base = f"{entry_where(SLIDING_ATTENTION)}.{ROPE_THETA_KEY}"
    return Gemma3Rope(
        full=read_resolved_rope(full, FULL_ROPE_KINDS, full_base, FAMILY_NAME, model_name),
        sliding=read_resolved_rope(sliding, SLIDING_ROPE_KINDS, sliding_base, FAMILY_NAME, model_name),
    )


def read_rope_parameters_entries(rope_parameters: object, model_name: str) -> dict:
    """rope_parameters as transformers 5 writes it for Gemma 3, each entry checked (check_rope_object), or {} when the
    config has none. Both `full_attention` and `sliding_attention` are required (RRS-M1004; transformers would fill a
    missing one with a default the config never wrote), and an entry under another name is RRS-M1005 (a layer type
    this family doesn't build, or a single object for every layer, which isn't Gemma 3's)."""
    if rope_parameters is None:
        return {}
    if not isinstance(rope_parameters, dict):
        raise config_unreadable(f"{ROPE_PARAMETERS_KEY} is {kind_name(rope_parameters)}, not an object")
    for key in sorted(rope_parameters):
        if key not in (FULL_ATTENTION, SLIDING_ATTENTION):
            feature = (
                f"the entry {shown_text(key)} in {ROPE_PARAMETERS_KEY}, where it reads only {FULL_ATTENTION} and "
                f"{SLIDING_ATTENTION}"
            )
            raise unsupported(feature, model_name)
    entries = {}
    for layer_type, kinds in ((FULL_ATTENTION, FULL_ROPE_KINDS), (SLIDING_ATTENTION, SLIDING_ROPE_KINDS)):
        if rope_parameters.get(layer_type) is None:
            raise config_unreadable(f"it has no {entry_where(layer_type)}")
        check_rope_object(rope_parameters[layer_type], entry_where(layer_type), kinds, FAMILY_NAME, model_name)
        entries[layer_type] = rope_parameters[layer_type]
    return entries


def resolve_gemma3_rope(config: dict, entries: dict, rope_scaling: dict | None) -> tuple[ResolvedRope, ResolvedRope]:
    """The full and sliding RoPE objects transformers 5.17.0 runs (Gemma3TextConfig.convert_rope_params_to_dict):
    the rope_parameters entries, else an unscaled default each; rope_scaling merged into the full one key by key (its
    keys win, and a `type` it names doesn't replace the `rope_type` already there); then the top-level rope_theta
    fills the full one's missing base and rope_local_base_freq the sliding one's. transformers' own defaults for a
    base the config never gives (1e6 and 1e4) are not taken: read_resolved_rope refuses a missing base."""
    if entries:
        full = start_resolved_rope(entries[FULL_ATTENTION], entry_where(FULL_ATTENTION))
        sliding = start_resolved_rope(entries[SLIDING_ATTENTION], entry_where(SLIDING_ATTENTION))
    else:
        full = default_resolved_rope(DEFAULT_ROPE_FIELD)
        sliding = default_resolved_rope(DEFAULT_ROPE_FIELD)
    if rope_scaling is not None:
        merge_rope_object(full, rope_scaling, ROPE_SCALING_KEY)
    if config.get(ROPE_THETA_KEY) is not None:
        fill_rope_value(full, ROPE_THETA_KEY, config[ROPE_THETA_KEY], ROPE_THETA_KEY)
    if config.get(SLIDING_ROPE_BASE_KEY) is not None:
        fill_rope_value(sliding, ROPE_THETA_KEY, config[SLIDING_ROPE_BASE_KEY], SLIDING_ROPE_BASE_KEY)
    return full, sliding


def entry_where(layer_type: str) -> str:
    return f"{ROPE_PARAMETERS_KEY}.{layer_type}"


# ---- the ModelSpec ----


def spec_document(config: Gemma3Config) -> dict:
    blocks = {
        SLIDING_BLOCK: layer_body(config, sliding_attention_attributes(config)),
        FULL_BLOCK: layer_body(config, full_attention_attributes(config)),
    }
    return model_spec_document(SPEC_ID, top_level_graph(config), blocks, config.max_positions, config.spec_dtype)


def top_level_graph(config: Gemma3Config) -> dict:
    """The decoder chain (family.decoder_graph) with each layer's body picked by its kind and the tied unembedding."""
    layer_blocks = []
    for kind in config.layer_kinds:
        layer_blocks.append(FULL_BLOCK if kind == FULL_ATTENTION else SLIDING_BLOCK)
    final_norm = norm_attributes(config, config.hidden_size)
    return decoder_graph(embedding_attributes(config), layer_blocks, final_norm, unembed_attributes(config))


def layer_body(config: Gemma3Config, attention_attributes: dict) -> dict:
    """One decoder layer (spike gemma3.DecoderBlock): Gemma 3 normalizes both before and after each sub-layer.
        hidden = hidden + post_attention_norm(attention(input_norm(hidden)))
        hidden = hidden + post_feedforward_norm(feedforward(pre_feedforward_norm(hidden)))
    The layer's input reaches input_norm and the first residual add's input 0 because no body edge feeds them."""
    hidden_norm = norm_attributes(config, config.hidden_size)
    nodes = [
        node(INPUT_NORM_NODE, "rms_norm", hidden_norm),
        node(ATTENTION_NODE, "attention", attention_attributes),
        node(POST_ATTENTION_NORM_NODE, "rms_norm", hidden_norm),
        node(ATTENTION_RESIDUAL_NODE, "residual_add", {}),
        node(FEEDFORWARD_NORM_NODE, "rms_norm", hidden_norm),
        node(FEEDFORWARD_NODE, "feed_forward", feed_forward_attributes(config)),
        node(POST_FEEDFORWARD_NORM_NODE, "rms_norm", hidden_norm),
        node(RESIDUAL_NODE, "residual_add", {}),
    ]
    edges = [
        edge(INPUT_NORM_NODE, ATTENTION_NODE),
        edge(ATTENTION_NODE, POST_ATTENTION_NORM_NODE),
        edge(POST_ATTENTION_NORM_NODE, ATTENTION_RESIDUAL_NODE, RESIDUAL_BRANCH_INPUT),
        edge(ATTENTION_RESIDUAL_NODE, FEEDFORWARD_NORM_NODE),
        edge(FEEDFORWARD_NORM_NODE, FEEDFORWARD_NODE),
        edge(FEEDFORWARD_NODE, POST_FEEDFORWARD_NORM_NODE),
        edge(ATTENTION_RESIDUAL_NODE, RESIDUAL_NODE),
        edge(POST_FEEDFORWARD_NORM_NODE, RESIDUAL_NODE, RESIDUAL_BRANCH_INPUT),
    ]
    return {"nodes": nodes, "edges": edges}


def embedding_attributes(config: Gemma3Config) -> dict:
    # hidden_size ** 0.5 is the reference's expression (Gemma3TextScaledWordEmbedding's embed_scale); the op casts it
    # to float32 and then to the weight's dtype before it multiplies, so bf16 sees the rounded value, as there.
    return {"vocab_size": config.vocab_size, "embedding_size": config.hidden_size, "scale": config.hidden_size**0.5}


def norm_attributes(config: Gemma3Config, size: int) -> dict:
    return {"size": size, "scale_offset": True, "epsilon": config.norm_epsilon}


def sliding_attention_attributes(config: Gemma3Config) -> dict:
    attributes = shared_attention_attributes(config, "sliding")
    attributes["window"] = config.sliding_window
    attributes["rope"] = sliding_rope(config)
    return attributes


def full_attention_attributes(config: Gemma3Config) -> dict:
    variant = "gqa" if config.kv_head_count < config.head_count else "mha"
    attributes = shared_attention_attributes(config, variant)
    attributes["rope"] = full_rope(config)
    return attributes


def shared_attention_attributes(config: Gemma3Config, variant: str) -> dict:
    return {
        "variant": variant,
        "hidden_size": config.hidden_size,
        "head_count": config.head_count,
        "kv_head_count": config.kv_head_count,
        "head_dim": config.head_dim,
        "qk_norm": True,
        "qk_norm_scale_offset": True,
        "score_scale": config.score_scale,
    }


def sliding_rope(config: Gemma3Config) -> dict:
    """Sliding (local) layers: their own base and never scaled (spike gemma3.Gemma3Model.rope_frequencies)."""
    return {"base": config.sliding_rope_base}


def full_rope(config: Gemma3Config) -> dict:
    if config.full_rope_linear_factor is None:
        return {"base": config.full_rope_base}
    return {"base": config.full_rope_base, "scaling": "linear", "factor": config.full_rope_linear_factor}


def feed_forward_attributes(config: Gemma3Config) -> dict:
    return {
        "variant": "gated",
        "hidden_size": config.hidden_size,
        "intermediate_size": config.intermediate_size,
        "activation": "gelu_tanh",
    }


def unembed_attributes(config: Gemma3Config) -> dict:
    attributes = {"hidden_size": config.hidden_size, "vocab_size": config.vocab_size, "tied": True}
    if config.final_softcap is not None:
        attributes["final_softcap"] = config.final_softcap
    return attributes


# ---- tensor names ----


def gemma3_parameter_name(hf_name: str) -> str | None:
    """The graph parameter path of a Gemma 3 text tensor, or None for a name the family doesn't know
    (family.hf_parameter_name: the layer number must be written plainly)."""
    return hf_parameter_name(hf_name, HF_TOP_LEVEL_NAMES, HF_LAYER_NAMES)
