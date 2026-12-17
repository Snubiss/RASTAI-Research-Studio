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
  scaling (`read_layer_kinds`, `sliding_rope`, `full_rope` here).
- The feed-forward is gated with GELU's tanh approximation, `gelu_tanh` (blocks/basic_ops.py).
"""

import json
from dataclasses import dataclass

from rastai_formats.generated.model import ModelSpec, model_spec_from_json
from rastai_plugin.catalog.generated import RRS_M1005

import rastai_formats
from rastai_models.errors import ModelError
from rastai_models.families.family import (
    MODEL_TYPE_KEY,
    UNNAMED_MODEL,
    Family,
    config_unreadable,
    kind_name,
    read_integer,
    read_optional_bool,
    read_optional_object,
    read_optional_positive_number,
    read_positive_number,
    read_string,
    shown_text,
)
from rastai_models.observation import (
    ATTENTION_NODE_NAME,
    ATTENTION_OUT_NAME,
    EMBEDDING_POINT,
    FEEDFORWARD_OUT_NAME,
    FINAL_NORM_POINT,
    RESIDUAL_OUT_NAME,
)

FAMILY_NAME = "gemma3"
TEXT_MODEL_TYPE = "gemma3_text"
# The multimodal config (an image encoder beside a text_config): claimed so it gets RRS-M1005, not "no family".
MULTIMODAL_MODEL_TYPE = "gemma3"
SUPPORTED_ACTIVATION = "gelu_pytorch_tanh"
SLIDING_ATTENTION = "sliding_attention"
FULL_ATTENTION = "full_attention"
LINEAR_ROPE_SCALING = "linear"
# The query and key norms of the attention op have no epsilon attribute, so they use the rms_norm default, Gemma 3's
# 1e-6 (contracts 5.3). A config with another epsilon would normalize them differently from its other norms.
SUPPORTED_NORM_EPSILON = 1e-6
# Gemma 3 has at most 62 layers (27B). A config asking for thousands would build a spec of thousands of nodes before any
# weight is read, so the count is capped well above every real model.
MAX_LAYER_COUNT = 1024
# A Hugging Face config names its weights' dtype under torch_dtype (or dtype, transformers 5); the spec's defaults
# keep it as a number format. Anything else is bf16, Gemma 3's own.
CONFIG_DTYPE_KEYS = ("torch_dtype", "dtype")
SPEC_DTYPES = {"bfloat16": "bf16", "float16": "fp16", "float32": "fp32"}
DEFAULT_SPEC_DTYPE = "bf16"
SPEC_BATCH_SIZE = 1
# The range of the attention op's score_scale (contracts 5.3, check_attention); query_pre_attn_scalar ** -0.5 must
# land in it, or the scores overflow and the logits are NaN.
MIN_SCORE_SCALE = 1e-6
MAX_SCORE_SCALE = 1e6
# transformers 5 writes RoPE settings per layer type under this key in place of rope_theta, rope_local_base_freq and
# rope_scaling. Its exact layout can't be checked from here, so it is refused as a variant rather than guessed at.
ROPE_PARAMETERS_KEY = "rope_parameters"

# The ModelSpec document (contracts 5.2).
MODEL_SCHEMA_URL = "https://schemas.rastai.dev/rastai.model/1.json"
MODEL_DOCUMENT_TYPE = "rastai.model"
MODEL_SCHEMA_VERSION = 1
SPEC_ID = "family_gemma3_text"
TOKENS_INPUT = "tokens"
LOGITS_OUTPUT = "logits"
NEXT_TOKEN_OBJECTIVE = "next_token"

# Node ids. The top-level ones and the body ones are chosen so the decoder standard points fall out (contracts 5.3).
EMBEDDING_NODE = EMBEDDING_POINT
FINAL_NORM_NODE = FINAL_NORM_POINT
UNEMBED_NODE = "unembed"
LAYER_INSTANCE_PREFIX = "blocks."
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
# The residual add's second input: its first is the layer's input, which a block body leaves unfed (contracts 5.2).
RESIDUAL_BRANCH_INPUT = 1

# HF tensor names (spike gemma3.HF_TOP_LEVEL_NAMES and HF_BLOCK_NAMES) → graph parameter paths.
HF_TOP_LEVEL_NAMES = {
    "model.embed_tokens.weight": f"{EMBEDDING_NODE}.weight",
    "model.norm.weight": f"{FINAL_NORM_NODE}.weight",
}
HF_LAYER_PREFIX = "model.layers."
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
    layer_count = read_integer(config, "num_hidden_layers")
    if layer_count > MAX_LAYER_COUNT:
        raise config_unreadable(f"num_hidden_layers is {layer_count}, more than the {MAX_LAYER_COUNT} layers allowed")
    head_count = read_integer(config, "num_attention_heads")
    kv_head_count = read_integer(config, "num_key_value_heads")
    if head_count % kv_head_count != 0:
        raise config_unreadable(
            f"num_key_value_heads ({kv_head_count}) doesn't divide num_attention_heads ({head_count})"
        )
    head_dim = read_integer(config, "head_dim")
    # RoPE turns pairs of values, so an odd head size can't be rotated (contracts 5.3 refuses it in the spec too).
    if head_dim % 2 != 0:
        raise config_unreadable(f"head_dim is {head_dim}, not an even number: RoPE rotates pairs of values")
    return Gemma3Config(
        vocab_size=read_integer(config, "vocab_size"),
        hidden_size=read_integer(config, "hidden_size"),
        intermediate_size=read_integer(config, "intermediate_size"),
        layer_count=layer_count,
        head_count=head_count,
        kv_head_count=kv_head_count,
        head_dim=head_dim,
        layer_kinds=read_layer_kinds(config, layer_count, model_name),
        sliding_window=read_integer(config, "sliding_window"),
        full_rope_base=read_positive_number(config, "rope_theta"),
        sliding_rope_base=read_positive_number(config, "rope_local_base_freq"),
        full_rope_linear_factor=read_linear_rope_factor(config, model_name),
        score_scale=read_score_scale(config),
        norm_epsilon=read_positive_number(config, "rms_norm_eps"),
        final_softcap=read_optional_positive_number(config, "final_logit_softcapping"),
        max_positions=read_integer(config, "max_position_embeddings"),
        spec_dtype=read_spec_dtype(config),
    )


def read_score_scale(config: dict) -> float:
    """query_pre_attn_scalar ** -0.5, the reference's own expression, so the scale is the same double before it
    reaches the kernel; refused (RRS-M1004) outside the range the spec allows."""
    scale = read_positive_number(config, "query_pre_attn_scalar") ** -0.5
    if not MIN_SCORE_SCALE <= scale <= MAX_SCORE_SCALE:
        raise config_unreadable(
            f"query_pre_attn_scalar gives the score scale {scale}, outside {MIN_SCORE_SCALE} to {MAX_SCORE_SCALE}"
        )
    return scale


def check_supported(config: dict, model_name: str) -> None:
    """Refuses the variants this family can't build (RRS-M1005): the spike's check_supported, plus the multimodal
    config, untied embeddings, another norm epsilon, bidirectional attention (EmbeddingGemma) and the transformers 5
    rope_parameters layout."""
    model_type = config.get(MODEL_TYPE_KEY)
    if model_type == MULTIMODAL_MODEL_TYPE:
        raise unsupported(
            "an image encoder (model_type gemma3); only the text model, gemma3_text, is built", model_name
        )
    # A config with rope_parameters and no rope_theta is valid, just newer: "no rope_theta" would call it damaged.
    if config.get("rope_theta") is None and ROPE_PARAMETERS_KEY in config:
        raise unsupported(
            f"its RoPE settings in the newer {ROPE_PARAMETERS_KEY} layout (transformers 5), which isn't supported yet",
            model_name,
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
    """RRS-M1005. `model_name` is the caller's (load_model gives the folder's name), never the config's own
    _name_or_path, which is untrusted."""
    message = (
        f"{model_name} is a {FAMILY_NAME} model with {feature}, which Rastai's {FAMILY_NAME} family doesn't support."
    )
    return ModelError(RRS_M1005, message)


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


def read_linear_rope_factor(config: dict, model_name: str) -> float | None:
    """The full layers' linear RoPE factor, or None without rope_scaling. Only linear scaling is Gemma 3's."""
    rope_scaling = read_optional_object(config, "rope_scaling")
    if rope_scaling is None:
        return None
    rope_type = rope_scaling.get("rope_type", rope_scaling.get("type"))
    if rope_type != LINEAR_ROPE_SCALING:
        shown_type = shown_text(rope_type) if isinstance(rope_type, str) else kind_name(rope_type)
        raise unsupported(f"the RoPE scaling {shown_type}", model_name)
    return read_positive_number(rope_scaling, "factor")


def read_spec_dtype(config: dict) -> str:
    for key in CONFIG_DTYPE_KEYS:
        value = config.get(key)
        if isinstance(value, str) and value in SPEC_DTYPES:
            return SPEC_DTYPES[value]
    return DEFAULT_SPEC_DTYPE


# ---- the ModelSpec ----


def validated_spec(document: dict) -> ModelSpec:
    """The document through rastai_formats, the one validation (contracts 2.4). A refusal here is a bug in this
    family, not in the config: every value was checked on the way in."""
    validated_json = rastai_formats.load_model_spec(json.dumps(document).encode("utf-8"))
    return model_spec_from_json(json.loads(validated_json))


def spec_document(config: Gemma3Config) -> dict:
    return {
        "$schema": MODEL_SCHEMA_URL,
        "type": MODEL_DOCUMENT_TYPE,
        "schema_version": MODEL_SCHEMA_VERSION,
        "id": SPEC_ID,
        "graph": top_level_graph(config),
        "blocks": {
            SLIDING_BLOCK: layer_body(config, sliding_attention_attributes(config)),
            FULL_BLOCK: layer_body(config, full_attention_attributes(config)),
        },
        "inputs": [
            {
                "name": TOKENS_INPUT,
                "range": {"start": 0, "end": config.max_positions},
                "encoder_node": EMBEDDING_NODE,
            }
        ],
        "outputs": [{"name": LOGITS_OUTPUT, "graph_node": UNEMBED_NODE}],
        "objective": {"kind": NEXT_TOKEN_OBJECTIVE},
        "defaults": {
            "dtype": config.spec_dtype,
            "sequence_length": config.max_positions,
            "batch_size": SPEC_BATCH_SIZE,
        },
    }


def top_level_graph(config: Gemma3Config) -> dict:
    """The embedding, one block instance per layer in order, the final norm and the tied unembedding, in a chain."""
    nodes = [node(EMBEDDING_NODE, "embedding", embedding_attributes(config))]
    for layer_index, kind in enumerate(config.layer_kinds):
        block = FULL_BLOCK if kind == FULL_ATTENTION else SLIDING_BLOCK
        nodes.append({"node_id": layer_path(layer_index), "op": "block", "block_ref": block})
    nodes.append(node(FINAL_NORM_NODE, "rms_norm", norm_attributes(config, config.hidden_size)))
    nodes.append(node(UNEMBED_NODE, "unembed", unembed_attributes(config)))
    edges = []
    for earlier, later in zip(nodes, nodes[1:], strict=False):
        edges.append({"from_node": earlier["node_id"], "to_node": later["node_id"]})
    return {"nodes": nodes, "edges": edges}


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


def node(node_id: str, op: str, attributes: dict) -> dict:
    return {"node_id": node_id, "op": op, "attributes": attributes}


def edge(from_node: str, to_node: str, to_input: int = 0) -> dict:
    return {"from_node": from_node, "to_node": to_node, "to_input": to_input}


def layer_path(layer_index: int) -> str:
    return f"{LAYER_INSTANCE_PREFIX}{layer_index}"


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
    """The graph parameter path of a Gemma 3 text tensor, or None for a name the family doesn't know. The layer
    number must be written plainly (`3`, not `03`), so two HF names never map to one path."""
    if hf_name in HF_TOP_LEVEL_NAMES:
        return HF_TOP_LEVEL_NAMES[hf_name]
    if not hf_name.startswith(HF_LAYER_PREFIX):
        return None
    layer_number, separator, rest = hf_name[len(HF_LAYER_PREFIX) :].partition(".")
    if not separator or not is_plain_layer_number(layer_number) or rest not in HF_LAYER_NAMES:
        return None
    return f"{LAYER_INSTANCE_PREFIX}{layer_number}.{HF_LAYER_NAMES[rest]}"


def is_plain_layer_number(text: str) -> bool:
    """Decimal digits with no leading zero (0 itself is plain). str.isdigit would also take other scripts' digits."""
    if not text or not all("0" <= character <= "9" for character in text):
        return False
    return text == "0" or not text.startswith("0")
