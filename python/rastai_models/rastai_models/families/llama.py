"""The Llama family: Llama 2 and Llama 3.x (layout python.md sections 2.1 and 2.8).

`build_spec` turns a `llama` config.json into a ModelSpec of the contracts 5.3 ops. Every layer is the same pre-norm
decoder layer, so each is a block instance `blocks.<i>` of the one body `decoder_layer`:
    hidden = hidden + attention(input_norm(hidden))
    hidden = hidden + feedforward(feedforward_norm(hidden))
Hugging Face's `LlamaDecoderLayer` calls the second norm `post_attention_layernorm`; it is the norm before the
feed-forward, and is mapped to `feedforward_norm` here.

No norm follows a Llama sub-layer, so the decoder standard points `blocks.<i>.attention_out` and
`blocks.<i>.feedforward_out` (contracts 5.3, "the sub-layer after its norm") have no node in a Llama spec: a Llama
model doesn't report them. Whether Llama gets them, and how, is the owner's decision in issue #337; the attention and
feed-forward nodes' own outputs are points as `blocks.<i>.attention` and `blocks.<i>.feedforward`.

Fields: `num_key_value_heads`, `head_dim`, `rope_theta` and `tie_word_embeddings` take LlamaConfig's defaults when
left out, because published configs (Llama 2's) leave them out. Every other field the spec needs is required, even
where LlamaConfig has a default (`vocab_size`, `hidden_size`, `intermediate_size`, `num_hidden_layers`,
`num_attention_heads`, `max_position_embeddings`, `rms_norm_eps`, `hidden_act`): a real config carries them, and a
missing size is not guessed from a default that may be another model's (RRS-M1004).

How each detail of the Hugging Face reference (`LlamaForCausalLM`) is kept, and where:
- RMS norms with a plain learned scale (no offset from one) and the config's `rms_norm_eps`: `rms_norm` `epsilon`,
  `scale_offset` false. The reference casts the normalized values down before it multiplies by the scale, which is
  `scale_after_cast` true (blocks/norms.py); the default order, Gemma 3's, is a bf16 rounding apart.
- Grouped-query attention from `num_key_value_heads` (the `gqa` variant; `mha` when it equals the head count), no
  biases, scores multiplied by head_dim ** -0.5 as the reference's `scaling` (an explicit `score_scale`: left out,
  the op divides by √head_dim, which differs in the last bit for a head_dim such as 128 or 8).
- RoPE on every layer with `rope_theta` (10000 for Llama 2, 500000 for 3.x) and, for 3.1 and 3.2, `llama3` scaling
  (`factor`, `low_freq_factor`, `high_freq_factor`, `original_max_position_embeddings` → the RopeSettings
  `original_max_position`); Llama 2's `linear` scaling divides every frequency by its factor (blocks/rope.py). The
  settings come from transformers 5's `rope_parameters` (one object: the kind, `rope_theta` and the scaling numbers)
  when the config has it, else from the older `rope_theta` and `rope_scaling` (`read_rope`, #343).
- The feed-forward gated with SiLU: down(silu(gate(x)) * up(x)) (blocks/feed_forward.py).
- No embedding scale, no final softcap, no sliding window; the unembedding tied to the embedding when
  `tie_word_embeddings` is true (Llama 3.2 1B and 3B) and its own `lm_head.weight` otherwise (Llama 2, Llama 3.1 8B).
"""

from dataclasses import dataclass

from rastai_formats.generated.model import ModelSpec

from rastai_models.errors import ModelError, shown_text
from rastai_models.families import family
from rastai_models.families.family import (
    DEFAULT_ROPE_KIND,
    EMBEDDING_NODE,
    FINAL_NORM_NODE,
    FULL_ROTARY_FACTOR,
    LINEAR_ROPE_KIND,
    LLAMA3_ROPE_KIND,
    ORIGINAL_MAX_POSITION_KEY,
    RESIDUAL_BRANCH_INPUT,
    ROPE_PARAMETERS_KEY,
    ROPE_SCALING_KEY,
    ROPE_THETA_KEY,
    ROPE_TYPE_KEYS,
    UNEMBED_NODE,
    UNNAMED_MODEL,
    Family,
    ResolvedRope,
    check_decoder_weight_sizes,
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
    model_spec_document,
    node,
    override_rope_value,
    positive_number,
    read_integer,
    read_layer_count,
    read_optional_bool,
    read_positive_number,
    read_resolved_rope,
    read_rope_scaling,
    read_spec_dtype,
    read_string,
    resolved_kind,
    shown_number,
    start_resolved_rope,
    validated_spec,
    written_rope_values,
)
from rastai_models.observation import ATTENTION_NODE_NAME, RESIDUAL_OUT_NAME

FAMILY_NAME = "llama"
LLAMA_MODEL_TYPE = "llama"
SUPPORTED_ACTIVATION = "silu"
# The RoPE base and the tying a Llama config leaves out mean transformers' LlamaConfig defaults: Llama 2's original
# configs have no rope_theta, and an untied lm_head is LlamaConfig's default.
DEFAULT_ROPE_THETA = 10000.0
# How a message names the RoPE and the base transformers uses when the config gives none.
DEFAULT_ROPE_FIELD = "LlamaConfig's default RoPE"
DEFAULT_ROPE_THETA_FIELD = "LlamaConfig's default rope_theta"
# The field transformers fills a llama3 object's missing trained length from (standardize_rope_params).
MAX_POSITIONS_KEY = "max_position_embeddings"
DEFAULT_TIE_WORD_EMBEDDINGS = False
# The RoPE kinds the RopeSettings express exactly, in either layout. `default` is transformers' name for no scaling.
LLAMA_ROPE_KINDS = (DEFAULT_ROPE_KIND, LINEAR_ROPE_KIND, LLAMA3_ROPE_KIND)
# Fields the reference reads that only one value of is supported: anything else changes the computation in a way no
# op attribute expresses (pretraining_tp splits each projection into slices summed in another order, a partial rotary
# factor rotates only part of each head, attention dropout changes training).
SUPPORTED_PRETRAINING_TP = 1
SUPPORTED_PARTIAL_ROTARY_FACTOR = FULL_ROTARY_FACTOR
SUPPORTED_ATTENTION_DROPOUT = 0.0
SPEC_ID = "family_llama"

# The block body's node ids, chosen so the decoder standard points that a Llama layer has fall out (contracts 5.3);
# the top-level ones are family.py's.
LAYER_BLOCK = "decoder_layer"
INPUT_NORM_NODE = "input_norm"
ATTENTION_NODE = ATTENTION_NODE_NAME
ATTENTION_RESIDUAL_NODE = "attention_residual"
FEEDFORWARD_NORM_NODE = "feedforward_norm"
FEEDFORWARD_NODE = "feedforward"
RESIDUAL_NODE = RESIDUAL_OUT_NAME

# HF tensor names (transformers' LlamaForCausalLM) → graph parameter paths. `lm_head.weight` fills the untied
# unembedding; a tied model has no such parameter, so a tied folder that holds one is refused (RRS-M2003).
HF_TOP_LEVEL_NAMES = {
    "model.embed_tokens.weight": f"{EMBEDDING_NODE}.weight",
    "model.norm.weight": f"{FINAL_NORM_NODE}.weight",
    "lm_head.weight": f"{UNEMBED_NODE}.weight",
}
HF_LAYER_NAMES = {
    "input_layernorm.weight": f"{INPUT_NORM_NODE}.weight",
    "self_attn.q_proj.weight": f"{ATTENTION_NODE}.query_weight",
    "self_attn.k_proj.weight": f"{ATTENTION_NODE}.key_weight",
    "self_attn.v_proj.weight": f"{ATTENTION_NODE}.value_weight",
    "self_attn.o_proj.weight": f"{ATTENTION_NODE}.output_weight",
    "post_attention_layernorm.weight": f"{FEEDFORWARD_NORM_NODE}.weight",
    "mlp.gate_proj.weight": f"{FEEDFORWARD_NODE}.gate_weight",
    "mlp.up_proj.weight": f"{FEEDFORWARD_NODE}.up_weight",
    "mlp.down_proj.weight": f"{FEEDFORWARD_NODE}.down_weight",
}


@dataclass(frozen=True)
class LlamaConfig:
    """The fields of a llama config.json the spec is built from."""

    vocab_size: int
    hidden_size: int
    intermediate_size: int
    layer_count: int
    head_count: int
    kv_head_count: int
    head_dim: int
    rope: dict  # the attention op's RopeSettings, as the spec writes them
    norm_epsilon: float
    tied: bool
    max_positions: int
    spec_dtype: str


class LlamaFamily(Family):
    name = FAMILY_NAME
    model_types = (LLAMA_MODEL_TYPE,)

    def build_spec(self, config: dict, model_name: str = UNNAMED_MODEL) -> ModelSpec:
        return validated_spec(spec_document(read_llama_config(config, model_name)))

    def parameter_name(self, hf_name: str) -> str | None:
        return llama_parameter_name(hf_name)


# ---- the config ----


def read_llama_config(config: dict, model_name: str = UNNAMED_MODEL) -> LlamaConfig:
    """Every field the spec needs, read strictly (RRS-M1004), after the variant checks (RRS-M1005), which name the
    model `model_name`."""
    check_supported(config, model_name)
    hidden_size = read_integer(config, "hidden_size")
    head_count = read_integer(config, "num_attention_heads")
    kv_head_count = read_kv_head_count(config, head_count)
    llama_config = LlamaConfig(
        vocab_size=read_integer(config, "vocab_size"),
        hidden_size=hidden_size,
        intermediate_size=read_integer(config, "intermediate_size"),
        layer_count=read_layer_count(config),
        head_count=head_count,
        kv_head_count=kv_head_count,
        head_dim=read_head_dim(config, hidden_size, head_count, model_name),
        rope=read_rope(config, model_name),
        norm_epsilon=read_positive_number(config, "rms_norm_eps"),
        tied=read_optional_bool(config, "tie_word_embeddings", DEFAULT_TIE_WORD_EMBEDDINGS),
        max_positions=read_integer(config, "max_position_embeddings"),
        spec_dtype=read_spec_dtype(config),
    )
    check_decoder_weight_sizes(llama_config)
    return llama_config


def check_supported(config: dict, model_name: str) -> None:
    """Refuses the variants this family can't build exactly (RRS-M1005): another activation, biases, and a
    pretraining_tp, partial rotary factor or attention dropout the ops don't express. RoPE variants are refused where
    the RoPE is read (read_rope)."""
    activation = read_string(config, "hidden_act")
    if activation != SUPPORTED_ACTIVATION:
        raise unsupported(f"the activation {shown_text(activation)}", model_name)
    if read_optional_bool(config, "attention_bias", False):
        raise unsupported("attention biases", model_name)
    if read_optional_bool(config, "mlp_bias", False):
        raise unsupported("feed-forward biases", model_name)
    check_only_value(config, "pretraining_tp", SUPPORTED_PRETRAINING_TP, model_name)
    check_only_value(config, "partial_rotary_factor", SUPPORTED_PARTIAL_ROTARY_FACTOR, model_name)
    check_only_value(config, "attention_dropout", SUPPORTED_ATTENTION_DROPOUT, model_name)


def check_only_value(config: dict, key: str, supported_value: float, model_name: str) -> None:
    """A field that may be missing or null, or hold `supported_value`; any other number is RRS-M1005 and anything
    that isn't a number RRS-M1004."""
    value = config.get(key)
    if value is None:
        return
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise config_unreadable(f"{key} is {kind_name(value)}, not a number")
    if value != supported_value:
        # positive_number refuses a negative or huge value as unreadable; a readable one is a variant.
        positive_number(key, value)
        raise unsupported(f"{key} {shown_number(value)}, not {supported_value}", model_name)


def unsupported(feature: str, model_name: str) -> ModelError:
    """RRS-M1005 naming the llama family (family.unsupported)."""
    return family.unsupported(FAMILY_NAME, feature, model_name)


def read_kv_head_count(config: dict, head_count: int) -> int:
    """num_key_value_heads, or the head count when the config leaves it out (LlamaConfig's default, plain multi-head
    attention, as Llama 2 7B and 13B). It must divide the head count."""
    if config.get("num_key_value_heads") is None:
        return head_count
    kv_head_count = read_integer(config, "num_key_value_heads")
    if head_count % kv_head_count != 0:
        raise config_unreadable(
            f"num_key_value_heads ({kv_head_count}) doesn't divide num_attention_heads ({head_count})"
        )
    return kv_head_count


def read_head_dim(config: dict, hidden_size: int, head_count: int, model_name: str) -> int:
    """head_dim, or hidden_size / num_attention_heads when the config leaves it out (Llama 2's configs do), checked
    by family.checked_head_dim (even, bounded: RRS-M1004). The reference would round a division that doesn't come out
    whole down, giving heads narrower than the hidden size they split; that isn't guessed at, it is refused
    (RRS-M1005)."""
    if config.get("head_dim") is not None:
        head_dim = read_integer(config, "head_dim")
    elif hidden_size % head_count == 0:
        head_dim = hidden_size // head_count
    else:
        raise unsupported(
            f"no head_dim and a hidden_size ({hidden_size}) that num_attention_heads ({head_count}) doesn't divide",
            model_name,
        )
    return checked_head_dim(head_dim)


def read_rope(config: dict, model_name: str) -> dict:
    """The attention op's RopeSettings: every RoPE object the config writes checked on its own (check_rope_object),
    the one transformers 5.17.0 runs resolved from them (resolve_llama_rope) and read strictly, and every RoPE value
    written where the resolution overrides or drops it compared with the value it uses (RRS-M1004)."""
    check_no_null_base(config, ROPE_THETA_KEY)
    rope_scaling = read_rope_scaling(config)
    rope_parameters = config.get(ROPE_PARAMETERS_KEY)
    if rope_scaling is not None:
        check_rope_object(rope_scaling, ROPE_SCALING_KEY, LLAMA_ROPE_KINDS, FAMILY_NAME, model_name)
    if rope_parameters is not None:
        check_one_rope_object(rope_parameters, rope_scaling is not None, model_name)
        check_rope_object(rope_parameters, ROPE_PARAMETERS_KEY, LLAMA_ROPE_KINDS, FAMILY_NAME, model_name)
    resolved = resolve_llama_rope(config, rope_scaling, rope_parameters)
    written = written_rope_values(rope_scaling, ROPE_SCALING_KEY) + written_rope_values(
        rope_parameters, ROPE_PARAMETERS_KEY
    )
    written.append((ROPE_THETA_KEY, ROPE_THETA_KEY, config.get(ROPE_THETA_KEY)))
    if resolved_kind(resolved) == LLAMA3_ROPE_KIND:
        trained_length = config.get(ORIGINAL_MAX_POSITION_KEY)
        written.append((ORIGINAL_MAX_POSITION_KEY, ORIGINAL_MAX_POSITION_KEY, trained_length))
    check_written_rope_values(resolved, written)
    return read_resolved_rope(resolved, LLAMA_ROPE_KINDS, ROPE_THETA_KEY, FAMILY_NAME, model_name)


def resolve_llama_rope(config: dict, rope_scaling: dict | None, rope_parameters: dict | None) -> ResolvedRope:
    """The RoPE object transformers 5.17.0 runs (convert_rope_params_to_dict, then standardize_rope_params, which
    runs again when the frequencies are built): rope_scaling, which replaces rope_parameters whole when the config has
    both, else rope_parameters, else no scaling; the top-level rope_theta fills a missing base, else LlamaConfig's
    default; and for llama3 a top-level original_max_position_embeddings overrides the object's own, and
    max_position_embeddings fills it when neither gives one."""
    if rope_scaling is not None:
        resolved = start_resolved_rope(rope_scaling, ROPE_SCALING_KEY)
    elif rope_parameters is not None:
        resolved = start_resolved_rope(rope_parameters, ROPE_PARAMETERS_KEY)
    else:
        resolved = default_resolved_rope(DEFAULT_ROPE_FIELD)
    older_base = config.get(ROPE_THETA_KEY)
    if older_base is None:
        fill_rope_value(resolved, ROPE_THETA_KEY, DEFAULT_ROPE_THETA, DEFAULT_ROPE_THETA_FIELD)
    else:
        fill_rope_value(resolved, ROPE_THETA_KEY, older_base, ROPE_THETA_KEY)
    trained_length = config.get(ORIGINAL_MAX_POSITION_KEY)
    if resolved_kind(resolved) == LLAMA3_ROPE_KIND and trained_length is not None:
        override_rope_value(resolved, ORIGINAL_MAX_POSITION_KEY, trained_length, ORIGINAL_MAX_POSITION_KEY)
    elif resolved_kind(resolved) == LLAMA3_ROPE_KIND and config.get(MAX_POSITIONS_KEY) is not None:
        fill_rope_value(resolved, ORIGINAL_MAX_POSITION_KEY, config[MAX_POSITIONS_KEY], MAX_POSITIONS_KEY)
    return resolved


def check_one_rope_object(rope_parameters: object, has_rope_scaling: bool, model_name: str) -> None:
    """A rope_parameters that holds one RoPE object per layer type (Gemma 3's layout) instead of naming a kind: every
    Llama layer has the same RoPE, so it is a model this family doesn't build (RRS-M1005); beside a rope_scaling,
    which transformers runs in its place, the config gives two RoPE layouts that disagree (RRS-M1004)."""
    if not isinstance(rope_parameters, dict) or any(key in rope_parameters for key in ROPE_TYPE_KEYS):
        return
    if not any(isinstance(value, dict) for value in rope_parameters.values()):
        return
    if has_rope_scaling:
        raise config_unreadable(
            f"{ROPE_PARAMETERS_KEY} holds one RoPE object per layer type but transformers uses {ROPE_SCALING_KEY} "
            "in its place: the RoPE fields disagree, so keep only one of them"
        )
    raise unsupported(f"one RoPE object per layer type in {ROPE_PARAMETERS_KEY}", model_name)


# ---- the ModelSpec ----


def spec_document(config: LlamaConfig) -> dict:
    blocks = {LAYER_BLOCK: layer_body(config)}
    return model_spec_document(SPEC_ID, top_level_graph(config), blocks, config.max_positions, config.spec_dtype)


def top_level_graph(config: LlamaConfig) -> dict:
    """The decoder chain (family.decoder_graph): every layer an instance of the one body."""
    layer_blocks = [LAYER_BLOCK] * config.layer_count
    embedding = {"vocab_size": config.vocab_size, "embedding_size": config.hidden_size}
    return decoder_graph(embedding, layer_blocks, norm_attributes(config), unembed_attributes(config))


def layer_body(config: LlamaConfig) -> dict:
    """One decoder layer (LlamaDecoderLayer): a norm before each sub-layer and none after.
    The layer's input reaches input_norm and the first residual add's input 0 because no body edge feeds them."""
    nodes = [
        node(INPUT_NORM_NODE, "rms_norm", norm_attributes(config)),
        node(ATTENTION_NODE, "attention", attention_attributes(config)),
        node(ATTENTION_RESIDUAL_NODE, "residual_add", {}),
        node(FEEDFORWARD_NORM_NODE, "rms_norm", norm_attributes(config)),
        node(FEEDFORWARD_NODE, "feed_forward", feed_forward_attributes(config)),
        node(RESIDUAL_NODE, "residual_add", {}),
    ]
    edges = [
        edge(INPUT_NORM_NODE, ATTENTION_NODE),
        edge(ATTENTION_NODE, ATTENTION_RESIDUAL_NODE, RESIDUAL_BRANCH_INPUT),
        edge(ATTENTION_RESIDUAL_NODE, FEEDFORWARD_NORM_NODE),
        edge(FEEDFORWARD_NORM_NODE, FEEDFORWARD_NODE),
        edge(ATTENTION_RESIDUAL_NODE, RESIDUAL_NODE),
        edge(FEEDFORWARD_NODE, RESIDUAL_NODE, RESIDUAL_BRANCH_INPUT),
    ]
    return {"nodes": nodes, "edges": edges}


def norm_attributes(config: LlamaConfig) -> dict:
    return {"size": config.hidden_size, "scale_offset": False, "scale_after_cast": True, "epsilon": config.norm_epsilon}


def attention_attributes(config: LlamaConfig) -> dict:
    variant = "gqa" if config.kv_head_count < config.head_count else "mha"
    return {
        "variant": variant,
        "hidden_size": config.hidden_size,
        "head_count": config.head_count,
        "kv_head_count": config.kv_head_count,
        "head_dim": config.head_dim,
        # The reference's own expression (LlamaAttention.scaling), so the scale is the same double.
        "score_scale": config.head_dim**-0.5,
        "rope": config.rope,
    }


def feed_forward_attributes(config: LlamaConfig) -> dict:
    return {
        "variant": "gated",
        "hidden_size": config.hidden_size,
        "intermediate_size": config.intermediate_size,
        "activation": "silu",
    }


def unembed_attributes(config: LlamaConfig) -> dict:
    return {"hidden_size": config.hidden_size, "vocab_size": config.vocab_size, "tied": config.tied}


# ---- tensor names ----


def llama_parameter_name(hf_name: str) -> str | None:
    """The graph parameter path of a Llama tensor, or None for a name the family doesn't know
    (family.hf_parameter_name: the layer number must be written plainly)."""
    return hf_parameter_name(hf_name, HF_TOP_LEVEL_NAMES, HF_LAYER_NAMES)
