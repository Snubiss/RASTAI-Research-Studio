"""The Family base class and the readers of a config.json field (layout python.md sections 2.1, 2.2 and 2.8).

A family maps one Hugging Face architecture to the runtime: `build_spec` turns its config.json into a ModelSpec of the
contracts 5.3 ops, `parameter_name` turns each HF tensor name into the graph parameter path that tensor fills, and
`convert_tensor` changes a tensor that is stored differently from the op's parameter (a transposed weight, a
quantized one). bind_weights calls the last two for every tensor of the folder's weight files (compiler/weights.py).

A config.json comes from a downloaded folder, so it is untrusted input (ADR-0037): every field a family reads goes
through one of the readers below, which accept only the JSON kind and range the family needs and raise RRS-M1004
for anything else, before any spec is built. A field that is present and readable but asks for something the family
can't run is the family's own RRS-M1005 (`unsupported`).

The decoder families build the same outside of a spec: the embedding, one block instance `blocks.<i>` per layer, the
final norm and the unembedding in a chain, with the document fields around it. Those parts are below the readers, so
each family file holds only what is its own: its config fields, its layer body and its tensor names.
"""

import json
import math
from dataclasses import dataclass

import torch
from rastai_formats.generated.model import ModelSpec, model_spec_from_json
from rastai_plugin.catalog.generated import RRS_M1004, RRS_M1005

import rastai_formats
from rastai_models.errors import ModelError, shown_text
from rastai_models.observation import EMBEDDING_POINT, FINAL_NORM_POINT

# The file a family's fields come from, named in every RRS-M1004 message.
CONFIG_FILE_NAME = "config.json"
# The key every Hugging Face config names its architecture with; families are picked by it (registry.py).
MODEL_TYPE_KEY = "model_type"
# The largest whole number a config field may hold. Sizes, head counts and lengths of real models are far below it,
# and a bigger one (or one Python would happily hold with a thousand digits) is refused before it sizes anything.
MAX_CONFIG_INTEGER = 2**31 - 1
# The range of a number a config field may hold. The upper end matches the integers'; the lower end keeps a tiny or
# subnormal value from reaching a reciprocal or a power and coming back infinite. Every real field (epsilons near
# 1e-6, RoPE bases near 1e6, scalars near 256) is well inside it.
MIN_CONFIG_NUMBER = 1e-12
MAX_CONFIG_NUMBER = float(MAX_CONFIG_INTEGER)
# How an RRS-M1005 message names the model when the caller gives no name (load_model gives the folder's).
UNNAMED_MODEL = "This model"
# The largest real decoders have about a hundred layers (Gemma 3 27B 62, Llama 3.1 405B 126). A config asking for
# thousands would build a spec of thousands of nodes before any weight is read, so the count is capped well above them.
MAX_LAYER_COUNT = 1024
# Real heads are 64 to 256 values wide. Compiling an attention op builds its RoPE frequencies, head_dim / 2 values, on
# the CPU even for a model compiled on the meta device, so an unbounded head_dim from a hostile config would allocate
# gigabytes before any weight is read; the size is capped far above every real model instead. Contracts 5.3 caps the
# attention op's head_dim at the same number (MAX_HEAD_DIM in crates/rastai-formats/src/documents/model_ops.rs); no
# constant reaches Python from there, so it is mirrored here to refuse the config field by name (RRS-M1004) before a
# spec is built. tests/test_families.py checks the two agree.
MAX_HEAD_DIM = 4096
# Contracts 5.3's RoPE ranges, mirrored from crates/rastai-formats/src/documents/model_ops.rs (MIN_ROPE_BASE,
# MIN_ROPE_FACTOR, MIN_ROPE_BAND_NUMBER, MAX_ROPE_BAND_NUMBER) so a config field outside them is refused by name
# (RRS-M1004) before a spec is built; tests/test_families.py checks the wheel agrees at each edge. The lower ends keep
# every frequency and float32 angle finite; a band factor is a divisor of the llama3 blend.
MIN_ROPE_BASE = 1e-6
MIN_ROPE_FACTOR = 1e-6
MIN_ROPE_BAND_FACTOR = 1e-6
MAX_ROPE_BAND_FACTOR = 1e6
# The most values one weight may hold. Each size is capped alone, but their products aren't: a config with a huge
# hidden_size and head count passed every field check and then overflowed torch's storage size (2^63 bytes) in the
# meta compile, with no catalog code. 2^40 values (8 TiB at 8 bytes each, far from the overflow) is about 500 times the
# largest real weight (Llama 3.1 405B's embedding, 128256 x 16384, about 2^31), and a meta compile holds no storage,
# so nothing is allocated by it; load_model only ever reads tensors of these shapes from files.
MAX_WEIGHT_ELEMENTS = 2**40
# A whole number with more digits than this is shown in a message by its length, not in full.
MAX_SHOWN_DIGITS = 20
# A Hugging Face config names its weights' dtype under dtype (transformers 5) or torch_dtype (older); the spec's
# defaults keep it as a number format. As in transformers 5.17.0 (PreTrainedConfig.__post_init__), dtype wins when it
# isn't null. Anything else is bf16, the dtype the decoder families publish their weights in.
CONFIG_DTYPE_KEYS = ("dtype", "torch_dtype")
SPEC_DTYPES = {"bfloat16": "bf16", "float16": "fp16", "float32": "fp32"}
DEFAULT_SPEC_DTYPE = "bf16"
SPEC_BATCH_SIZE = 1
# The older RoPE layout: the base in rope_theta (and, for Gemma 3's sliding layers, rope_local_base_freq) and the
# scaling in a rope_scaling object.
ROPE_THETA_KEY = "rope_theta"
ROPE_SCALING_KEY = "rope_scaling"
# The newer layout, which transformers 5's save_pretrained writes in place of the older fields (5.17.0 drops them):
# one object holding the kind, the base and the scaling numbers for a model whose layers share one RoPE (Llama), or
# one such object per layer type for a model whose layers don't (Gemma 3). Each family resolves the config into one
# RoPE object per layer type as transformers 5.17.0 does (ResolvedRope), reads that object strictly, and refuses a
# value written anywhere that the resolution overrides or drops with another value (check_written_rope_values).
ROPE_PARAMETERS_KEY = "rope_parameters"
# The other top-level fields transformers' resolution reads: a partial rotary factor it copies into every object
# without one, and a trained length it copies over a llama3 object's own (standardize_rope_params, Llama only).
PARTIAL_ROTARY_FACTOR_KEY = "partial_rotary_factor"
ORIGINAL_MAX_POSITION_KEY = "original_max_position_embeddings"
# The key a RoPE object names its kind with; older configs wrote `type` (transformers reads both, in this order).
ROPE_TYPE_KEYS = ("rope_type", "type")
# The RoPE kinds a family may build: transformers' names for no scaling, linear scaling and Llama 3.1's scaling. Each
# is a RopeSettings scaling of contracts 5.3 (none for default).
DEFAULT_ROPE_KIND = "default"
LINEAR_ROPE_KIND = "linear"
LLAMA3_ROPE_KIND = "llama3"
# The keys a rope_parameters object may hold besides its kind's own, whatever its kind: transformers 5.17.0's
# _check_received_keys accepts these with every kind.
ROPE_PARAMETERS_SHARED_KEYS = ROPE_TYPE_KEYS + (ROPE_THETA_KEY, PARTIAL_ROTARY_FACTOR_KEY)
# Each kind's own keys, as transformers 5.17.0's validators name them (modeling_rope_utils, _validate_<kind>_rope_
# parameters). A key no list holds is refused (RRS-M1005), never ignored: it would change the RoPE in transformers and
# not here.
ROPE_KIND_KEYS = {
    DEFAULT_ROPE_KIND: (),
    LINEAR_ROPE_KIND: ("factor",),
    LLAMA3_ROPE_KIND: ("factor", ORIGINAL_MAX_POSITION_KEY, "low_freq_factor", "high_freq_factor"),
}
# A partial rotary factor below one rotates only part of each head, which no RopeSettings expresses: only rotating it
# whole is supported.
FULL_ROTARY_FACTOR = 1.0
# Each weight a decoder family's spec holds, by the config fields whose product is its size (check_weight_sizes).
DECODER_WEIGHTS = {
    "the embedding": ("vocab_size", "hidden_size"),
    "the query and output projections": ("num_attention_heads", "head_dim", "hidden_size"),
    "the key and value projections": ("num_key_value_heads", "head_dim", "hidden_size"),
    "each feed-forward projection": ("intermediate_size", "hidden_size"),
}

# The ModelSpec document (contracts 5.2).
MODEL_SCHEMA_URL = "https://schemas.rastai.dev/rastai.model/1.json"
MODEL_DOCUMENT_TYPE = "rastai.model"
MODEL_SCHEMA_VERSION = 1
TOKENS_INPUT = "tokens"
LOGITS_OUTPUT = "logits"
NEXT_TOKEN_OBJECTIVE = "next_token"

# The top-level node ids of a decoder family's graph, chosen so the decoder standard points fall out (contracts 5.3).
EMBEDDING_NODE = EMBEDDING_POINT
FINAL_NORM_NODE = FINAL_NORM_POINT
UNEMBED_NODE = "unembed"
LAYER_INSTANCE_PREFIX = "blocks."
# The residual add's second input: its first is the layer's input, which a block body leaves unfed (contracts 5.2).
RESIDUAL_BRANCH_INPUT = 1
# Every Hugging Face decoder names its layers' tensors `model.layers.<i>.<name>`.
HF_LAYER_PREFIX = "model.layers."


class Family:
    """Maps one HF architecture to ModelSpec blocks and weight names. One file per family; registry.py lists them.

    `name` is the family's id (the ModelSpec `weights[].family` value) and `model_types` the config.json
    `model_type` values it claims. A subclass overrides `build_spec` and `parameter_name`; `convert_tensor` keeps a
    tensor as it is unless the family stores one differently."""

    name: str = ""
    model_types: tuple[str, ...] = ()

    def build_spec(self, config: dict, model_name: str = UNNAMED_MODEL) -> ModelSpec:
        """The validated ModelSpec of the model `config` describes. RRS-M1004 for a field it can't read, RRS-M1005 for
        a variant the family doesn't support, naming the model `model_name`."""
        raise NotImplementedError(f"{type(self).__name__} doesn't build a spec")

    def parameter_name(self, hf_name: str) -> str | None:
        """The graph parameter path the HF tensor `hf_name` fills, or None for a name the family doesn't know.
        bind_weights refuses a None as a tensor the spec doesn't use (RRS-M2003): a family never drops a tensor."""
        raise NotImplementedError(f"{type(self).__name__} doesn't map tensor names")

    def convert_tensor(self, hf_name: str, tensor: torch.Tensor) -> torch.Tensor:
        """The tensor as its parameter holds it. Kept as it is unless a family stores it otherwise."""
        return tensor

    def claims(self, config: dict) -> bool:
        """Whether the config's `model_type` is one of this family's. Anything but a string claims nothing."""
        model_type = config.get(MODEL_TYPE_KEY)
        return isinstance(model_type, str) and model_type in self.model_types


def config_unreadable(reason: str) -> ModelError:
    return ModelError(RRS_M1004, f"The model configuration {CONFIG_FILE_NAME} can't be read: {reason}.")


def read_integer(config: dict, key: str, minimum: int = 1) -> int:
    """A whole number from `minimum` to MAX_CONFIG_INTEGER. A bool or a float (even 2.0) is the wrong kind: JSON
    writes counts without a point, and true is not 1."""
    value = read_present(config, key)
    if isinstance(value, bool) or not isinstance(value, int):
        raise config_unreadable(f"{key} is {kind_name(value)}, not a whole number")
    if value < minimum or value > MAX_CONFIG_INTEGER:
        raise config_unreadable(f"{key} is {shown_number(value)}, outside {minimum} to {MAX_CONFIG_INTEGER}")
    return value


def read_positive_number(config: dict, key: str) -> float:
    """A number from MIN_CONFIG_NUMBER to MAX_CONFIG_NUMBER, written with or without a point."""
    value = read_present(config, key)
    return positive_number(key, value)


def read_optional_positive_number(config: dict, key: str) -> float | None:
    """A number from MIN_CONFIG_NUMBER to MAX_CONFIG_NUMBER, or None when the key is missing or null."""
    value = config.get(key)
    if value is None:
        return None
    return positive_number(key, value)


def read_string(config: dict, key: str) -> str:
    value = read_present(config, key)
    if not isinstance(value, str):
        raise config_unreadable(f"{key} is {kind_name(value)}, not a string")
    return value


def read_optional_bool(config: dict, key: str, default: bool) -> bool:
    """A JSON true or false, or `default` when the key is missing or null."""
    value = config.get(key)
    if value is None:
        return default
    if not isinstance(value, bool):
        raise config_unreadable(f"{key} is {kind_name(value)}, not true or false")
    return value


def read_optional_object(config: dict, key: str) -> dict | None:
    value = config.get(key)
    if value is None:
        return None
    if not isinstance(value, dict):
        raise config_unreadable(f"{key} is {kind_name(value)}, not an object")
    return value


def read_present(config: dict, key: str) -> object:
    """The value of a field the family needs. A missing key and a null are both missing."""
    value = config.get(key)
    if value is None:
        raise config_unreadable(f"it has no {key}")
    return value


def positive_number(key: str, value: object) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise config_unreadable(f"{key} is {kind_name(value)}, not a number")
    # An int with hundreds of digits overflows float(); it is out of range like any other huge value.
    if isinstance(value, int) and value > MAX_CONFIG_INTEGER:
        raise config_unreadable(f"{key} is {shown_number(value)}, larger than {MAX_CONFIG_INTEGER}")
    number = float(value)
    if not math.isfinite(number) or number <= 0:
        raise config_unreadable(f"{key} is {shown_number(value)}, not a number above 0")
    if number < MIN_CONFIG_NUMBER or number > MAX_CONFIG_NUMBER:
        raise config_unreadable(f"{key} is {value}, outside {MIN_CONFIG_NUMBER} to {MAX_CONFIG_NUMBER}")
    return number


def kind_name(value: object) -> str:
    """The JSON kind of a value, as a message names it."""
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "true or false"
    if isinstance(value, (int, float)):
        return "a number"
    if isinstance(value, str):
        return "a string"
    if isinstance(value, list):
        return "a list"
    return "an object"


def unsupported(family_name: str, feature: str, model_name: str) -> ModelError:
    """RRS-M1005. `model_name` is the caller's (load_model gives the folder's name), never the config's own
    _name_or_path, which is untrusted."""
    message = (
        f"{model_name} is a {family_name} model with {feature}, which Rastai's {family_name} family doesn't support."
    )
    return ModelError(RRS_M1005, message)


def shown_number(value: int | float) -> str:
    """A number from the config as a message shows it: in full, unless it is a whole number of more than
    MAX_SHOWN_DIGITS digits, which is shown by its length (a config may hold one of thousands of digits)."""
    if isinstance(value, int) and abs(value) >= 10**MAX_SHOWN_DIGITS:
        # log10 of an int this size is exact enough for a count of digits, and never builds its text.
        digit_count = math.floor(math.log10(abs(value))) + 1
        return f"a whole number of {digit_count} digits"
    return str(value)


def shown_value(value: object) -> str:
    """An untrusted value as a message shows it: a string escaped and cut, anything else by its JSON kind."""
    if isinstance(value, str):
        return shown_text(value)
    return kind_name(value)


# ---- the parts every decoder family's spec shares ----


def read_layer_count(config: dict) -> int:
    layer_count = read_integer(config, "num_hidden_layers")
    if layer_count > MAX_LAYER_COUNT:
        raise config_unreadable(f"num_hidden_layers is {layer_count}, more than the {MAX_LAYER_COUNT} layers allowed")
    return layer_count


def read_rope_base(config: dict, key: str) -> float:
    """A RoPE base: a number of at least MIN_ROPE_BASE (contracts 5.3). RRS-M1004 otherwise."""
    return at_least(key, read_positive_number(config, key), MIN_ROPE_BASE)


def read_rope_factor(config: dict, key: str) -> float:
    """A RoPE scaling factor: a number of at least MIN_ROPE_FACTOR (contracts 5.3). RRS-M1004 otherwise."""
    return at_least(key, read_positive_number(config, key), MIN_ROPE_FACTOR)


def read_rope_band_factor(config: dict, key: str) -> float:
    """A llama3 band factor: from MIN_ROPE_BAND_FACTOR to MAX_ROPE_BAND_FACTOR (contracts 5.3). RRS-M1004 otherwise."""
    value = read_positive_number(config, key)
    if value < MIN_ROPE_BAND_FACTOR or value > MAX_ROPE_BAND_FACTOR:
        raise config_unreadable(f"{key} is {value}, outside {MIN_ROPE_BAND_FACTOR} to {MAX_ROPE_BAND_FACTOR}")
    return value


def at_least(key: str, value: float, minimum: float) -> float:
    if value < minimum:
        raise config_unreadable(f"{key} is {value}, below {minimum}")
    return value


def check_weight_sizes(sizes: dict[str, int], weights: dict[str, tuple[str, ...]]) -> None:
    """RRS-M1004 when a weight would hold more than MAX_WEIGHT_ELEMENTS values. `weights` names each weight by the
    config fields whose product is its size; `sizes` holds those fields' values."""
    for weight_name, fields in weights.items():
        element_count = math.prod(sizes[field] for field in fields)
        if element_count > MAX_WEIGHT_ELEMENTS:
            product = " × ".join(fields)
            raise config_unreadable(
                f"{weight_name} ({product}) would hold more than the {MAX_WEIGHT_ELEMENTS} values one weight may hold"
            )


def check_decoder_weight_sizes(config: object) -> None:
    """The weights every decoder family's layers and ends hold, checked from a family's read config (its
    vocab_size, hidden_size, intermediate_size, head_count, kv_head_count and head_dim). The norms are one size wide
    and need no check."""
    sizes = {
        "vocab_size": config.vocab_size,
        "hidden_size": config.hidden_size,
        "intermediate_size": config.intermediate_size,
        "num_attention_heads": config.head_count,
        "num_key_value_heads": config.kv_head_count,
        "head_dim": config.head_dim,
    }
    check_weight_sizes(sizes, DECODER_WEIGHTS)


def checked_head_dim(head_dim: int) -> int:
    """A head size the attention op can rotate and the compiler can build cheaply: even (RoPE turns pairs of values,
    and contracts 5.3 refuses an odd one in the spec too) and at most MAX_HEAD_DIM. RRS-M1004 otherwise."""
    if head_dim % 2 != 0:
        raise config_unreadable(f"the head size (head_dim) is {head_dim}, not an even number: RoPE rotates pairs")
    if head_dim > MAX_HEAD_DIM:
        raise config_unreadable(f"the head size (head_dim) is {head_dim}, more than the {MAX_HEAD_DIM} allowed")
    return head_dim


# ---- RoPE settings, in either layout, resolved as transformers resolves them ----


@dataclass
class ResolvedRope:
    """One layer type's RoPE object as transformers 5.17.0 resolves a config: each key's value (`values`), the config
    field it came from (`fields`, which a message names), and `where`, the object the kind came from. A family builds
    it from the objects the config writes (start_resolved_rope, merge_rope_object) and the top-level fields that fill
    or override keys (fill_rope_value, override_rope_value), in transformers' order."""

    values: dict
    fields: dict
    where: str


def start_resolved_rope(rope_object: dict, where: str) -> ResolvedRope:
    """A resolved object holding a copy of one RoPE object the config writes at `where`."""
    resolved = ResolvedRope(values={}, fields={}, where=where)
    merge_rope_object(resolved, rope_object, where)
    return resolved


def default_resolved_rope(where: str) -> ResolvedRope:
    """The object transformers starts from when the config writes none: no scaling. `where` names the default."""
    return ResolvedRope(values={ROPE_TYPE_KEYS[0]: DEFAULT_ROPE_KIND}, fields={ROPE_TYPE_KEYS[0]: where}, where=where)


def merge_rope_object(resolved: ResolvedRope, rope_object: dict, where: str) -> None:
    """Every key of `rope_object` over the resolved one's, as dict.update does (Gemma 3's rope_scaling)."""
    for key, value in rope_object.items():
        resolved.values[key] = value
        resolved.fields[key] = f"{where}.{key}"
    if any(key in rope_object for key in ROPE_TYPE_KEYS):
        resolved.where = where


def fill_rope_value(resolved: ResolvedRope, key: str, value: object, field: str) -> None:
    """`value` under `key` when the resolved object has no such key, as dict.setdefault does: a key written as null
    keeps its null."""
    if key not in resolved.values:
        resolved.values[key] = value
        resolved.fields[key] = field


def override_rope_value(resolved: ResolvedRope, key: str, value: object, field: str) -> None:
    resolved.values[key] = value
    resolved.fields[key] = field


def resolved_kind(resolved: ResolvedRope) -> object:
    """The kind transformers runs: rope_type, else type, else default (standardize_rope_params)."""
    for key in ROPE_TYPE_KEYS:
        if key in resolved.values:
            return resolved.values[key]
    return DEFAULT_ROPE_KIND


def check_rope_object(
    rope_object: object, where: str, kinds: tuple[str, ...], family_name: str, model_name: str
) -> None:
    """One RoPE object the config writes (rope_scaling, rope_parameters or one of its entries), checked before it is
    resolved with any other: an object (RRS-M1004) that names its kind (read_rope_type, RRS-M1004), a kind of `kinds`
    (RRS-M1005), only keys that kind has (ROPE_PARAMETERS_SHARED_KEYS, ROPE_KIND_KEYS: RRS-M1005, never ignored) and
    a partial_rotary_factor of FULL_ROTARY_FACTOR if any (check_full_rotation)."""
    if not isinstance(rope_object, dict):
        raise config_unreadable(f"{where} is {kind_name(rope_object)}, not an object")
    # transformers would build an empty object as an unscaled RoPE with a base from elsewhere; the config says nothing
    # in it, so it is refused rather than read as a choice (an empty rope_scaling is left out before this, as absent).
    if not rope_object:
        raise config_unreadable(f"{where} is empty")
    kind = read_rope_type(rope_object, where)
    if kind not in kinds:
        raise unsupported(family_name, f"the RoPE type {shown_value(kind)} in {where}", model_name)
    known_keys = ROPE_PARAMETERS_SHARED_KEYS + ROPE_KIND_KEYS[kind]
    for key in sorted(rope_object):
        if key not in known_keys:
            feature = f"the key {shown_text(key)} in {where}, a key a {kind} RoPE doesn't have"
            raise unsupported(family_name, feature, model_name)
    check_full_rotation(
        rope_object.get(PARTIAL_ROTARY_FACTOR_KEY), f"{where}.{PARTIAL_ROTARY_FACTOR_KEY}", family_name, model_name
    )


def check_full_rotation(value: object, field: str, family_name: str, model_name: str) -> None:
    """A partial_rotary_factor, wherever it is written, may be missing, null or FULL_ROTARY_FACTOR. Another number in
    range is RRS-M1005 (part of each head rotated); anything that isn't a number above zero RRS-M1004."""
    if value is None:
        return
    if positive_number(field, value) != FULL_ROTARY_FACTOR:
        raise unsupported(family_name, f"{field} {shown_number(value)}, not {FULL_ROTARY_FACTOR}", model_name)


def check_written_rope_values(resolved: ResolvedRope, written: list[tuple[str, str, object]]) -> None:
    """RRS-M1004 when a RoPE value the config writes isn't the value transformers resolves for it: written in a place
    the resolution overrode (a top-level rope_theta under an object's own) or dropped (Llama's rope_parameters beside
    rope_scaling). `written` holds (field, key, value) for every value written for this object; the one transformers
    uses equals itself. A null is a value left out."""
    for field, key, value in written:
        if value is None:
            continue
        if key in ROPE_TYPE_KEYS:
            used = resolved_kind(resolved)
            used_field = kind_field(resolved)
        elif key in resolved.values:
            used = resolved.values[key]
            used_field = resolved.fields[key]
        else:
            raise config_unreadable(
                f"{field} is {shown_setting(value)} but transformers drops it, as it uses {resolved.where}: "
                "the RoPE fields disagree, so keep only one of them"
            )
        # A key the resolution holds as null is refused when the object is read (read_resolved_rope), as missing.
        if used is not None and used != value:
            raise config_unreadable(
                f"{field} is {shown_setting(value)} but transformers uses {used_field}, which is "
                f"{shown_setting(used)}: the RoPE fields disagree, so keep only one of them"
            )


def kind_field(resolved: ResolvedRope) -> str:
    for key in ROPE_TYPE_KEYS:
        if key in resolved.values:
            return resolved.fields[key]
    return resolved.where


def read_rope_scaling(config: dict) -> object:
    """The config's rope_scaling, with an empty object read as absent: Llama's resolution skips an empty rope_scaling
    (`rope_scaling or rope_parameters`) and Gemma 3's merges nothing from it."""
    rope_scaling = config.get(ROPE_SCALING_KEY)
    if rope_scaling == {}:
        return None
    return rope_scaling


def check_no_null_base(config: dict, key: str) -> None:
    """RRS-M1004 for a top-level RoPE base written as null. transformers takes the null as the base where an object
    has none and raises, where a reader that treats it as missing would build another base; beside an object with a
    base of its own it ignores it. It is refused in both cases (#343 review round 2, ruling 3): one rule, and no
    config that needs it builds."""
    if key in config and config[key] is None:
        raise config_unreadable(f"{key} is null")


def written_rope_values(rope_object: dict | None, where: str) -> list[tuple[str, str, object]]:
    """Every value a RoPE object the config writes holds, as check_written_rope_values takes them. Its keys were
    checked (check_rope_object), so each is a key the message may show as written."""
    if rope_object is None:
        return []
    return [(f"{where}.{key}", key, value) for key, value in rope_object.items()]


def read_resolved_rope(
    resolved: ResolvedRope, kinds: tuple[str, ...], missing_base: str, family_name: str, model_name: str
) -> dict:
    """The attention op's RopeSettings of a resolved object, read strictly: its kind one of `kinds` (RRS-M1005), its
    base and scaling numbers with contracts 5.3's bounds (RRS-M1004), each named by the field it came from. With no
    rope_theta at all it is RRS-M1004 naming `missing_base`; a rope_theta written as null is RRS-M1004 too
    (transformers raises on it)."""
    kind = read_rope_type(resolved.values, resolved.where)
    if kind not in kinds:
        raise unsupported(family_name, f"the RoPE type {shown_value(kind)} in {resolved.where}", model_name)
    if ROPE_THETA_KEY not in resolved.values:
        raise config_unreadable(f"it has no {missing_base}")
    fields = {}
    for key, value in resolved.values.items():
        fields[resolved.fields[key]] = value
    base = read_rope_base(fields, resolved.fields[ROPE_THETA_KEY])
    return rope_settings(base, kind, resolved, fields)


def read_rope_type(rope_object: dict, where: str = ROPE_SCALING_KEY) -> object:
    """The kind a RoPE object names, as written (any JSON value but null). RRS-M1004 when it names none, or when its
    rope_type and type disagree: transformers lets one overwrite the other, so the config contradicts itself and
    neither is guessed at. `where` names the object in a message: rope_scaling, or rope_parameters or one of its
    entries."""
    kinds = [rope_object[key] for key in ROPE_TYPE_KEYS if key in rope_object]
    if len(kinds) == len(ROPE_TYPE_KEYS) and kinds[0] != kinds[1]:
        first, second = (shown_value(kind) for kind in kinds)
        raise config_unreadable(f"{where}'s rope_type ({first}) and type ({second}) disagree")
    # No kind at all is transformers' default kind (standardize_rope_params); a kind written as null it can't run.
    if not kinds:
        return DEFAULT_ROPE_KIND
    if kinds[0] is None:
        raise config_unreadable(f"{where} names no kind: its rope_type is null")
    return kinds[0]


def rope_settings(base: float, kind: str, resolved: ResolvedRope, fields: dict) -> dict:
    """The attention op's RopeSettings of a kind in ROPE_KIND_KEYS: `base`, and the scaling numbers the resolved
    object holds, each read from `fields` (its values by field name) with contracts 5.3's bounds (RRS-M1004)."""
    if kind == DEFAULT_ROPE_KIND:
        return {"base": base}
    factor = read_rope_factor(fields, resolved_field(resolved, "factor"))
    if kind == LINEAR_ROPE_KIND:
        return {"base": base, "scaling": LINEAR_ROPE_KIND, "factor": factor}
    return llama3_rope_settings(base, factor, resolved, fields)


def llama3_rope_settings(base: float, factor: float, resolved: ResolvedRope, fields: dict) -> dict:
    """Llama 3.1's scaling, every field required (a missing trained length is refused, not taken from
    max_position_embeddings as transformers would). The low band's factor must be below the high band's: the blend
    between them divides by their difference, so equal factors give NaN frequencies."""
    low_field = resolved_field(resolved, "low_freq_factor")
    high_field = resolved_field(resolved, "high_freq_factor")
    low_freq_factor = read_rope_band_factor(fields, low_field)
    high_freq_factor = read_rope_band_factor(fields, high_field)
    if low_freq_factor >= high_freq_factor:
        raise config_unreadable(f"{low_field} ({low_freq_factor}) isn't below {high_field} ({high_freq_factor})")
    return {
        "base": base,
        "scaling": LLAMA3_ROPE_KIND,
        "factor": factor,
        "original_max_position": read_integer(fields, resolved_field(resolved, ORIGINAL_MAX_POSITION_KEY)),
        "low_freq_factor": low_freq_factor,
        "high_freq_factor": high_freq_factor,
    }


def resolved_field(resolved: ResolvedRope, key: str) -> str:
    """The field a resolved key came from, or, for a key it lacks, the field a message says is missing."""
    return resolved.fields.get(key, f"{resolved.where}.{key}")


def shown_setting(value: object) -> str:
    """A RoPE value as a message shows it: a string escaped, a number as shown_number shows it, anything else by its
    JSON kind."""
    if isinstance(value, str):
        return shown_text(value)
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return kind_name(value)
    return shown_number(value)


def read_spec_dtype(config: dict) -> str:
    """The spec's default dtype: the first of CONFIG_DTYPE_KEYS that isn't null, as transformers takes it, if it is a
    dtype the spec has; else DEFAULT_SPEC_DTYPE."""
    value = config.get(CONFIG_DTYPE_KEYS[0])
    if value is None:
        value = config.get(CONFIG_DTYPE_KEYS[1])
    if isinstance(value, str) and value in SPEC_DTYPES:
        return SPEC_DTYPES[value]
    return DEFAULT_SPEC_DTYPE


def validated_spec(document: dict) -> ModelSpec:
    """The document through rastai_formats, the one validation (contracts 2.4). A refusal here is a bug in the
    family, not in the config: every value was checked on the way in."""
    validated_json = rastai_formats.load_model_spec(json.dumps(document).encode("utf-8"))
    return model_spec_from_json(json.loads(validated_json))


def model_spec_document(spec_id: str, graph: dict, blocks: dict, max_positions: int, spec_dtype: str) -> dict:
    """A decoder's ModelSpec document: token ids in, logits out of the unembedding, trained on the next token."""
    return {
        "$schema": MODEL_SCHEMA_URL,
        "type": MODEL_DOCUMENT_TYPE,
        "schema_version": MODEL_SCHEMA_VERSION,
        "id": spec_id,
        "graph": graph,
        "blocks": blocks,
        "inputs": [
            {
                "name": TOKENS_INPUT,
                "range": {"start": 0, "end": max_positions},
                "encoder_node": EMBEDDING_NODE,
            }
        ],
        "outputs": [{"name": LOGITS_OUTPUT, "graph_node": UNEMBED_NODE}],
        "objective": {"kind": NEXT_TOKEN_OBJECTIVE},
        "defaults": {
            "dtype": spec_dtype,
            "sequence_length": max_positions,
            "batch_size": SPEC_BATCH_SIZE,
        },
    }


def decoder_graph(
    embedding_attributes: dict, layer_blocks: list[str], final_norm_attributes: dict, unembed_attributes: dict
) -> dict:
    """The embedding, one block instance per layer in order (`layer_blocks` names each one's body), the final norm and
    the unembedding, in a chain."""
    nodes = [node(EMBEDDING_NODE, "embedding", embedding_attributes)]
    for layer_index, block in enumerate(layer_blocks):
        nodes.append({"node_id": layer_path(layer_index), "op": "block", "block_ref": block})
    nodes.append(node(FINAL_NORM_NODE, "rms_norm", final_norm_attributes))
    nodes.append(node(UNEMBED_NODE, "unembed", unembed_attributes))
    edges = []
    for earlier, later in zip(nodes, nodes[1:], strict=False):
        edges.append({"from_node": earlier["node_id"], "to_node": later["node_id"]})
    return {"nodes": nodes, "edges": edges}


def node(node_id: str, op: str, attributes: dict) -> dict:
    return {"node_id": node_id, "op": op, "attributes": attributes}


def edge(from_node: str, to_node: str, to_input: int = 0) -> dict:
    return {"from_node": from_node, "to_node": to_node, "to_input": to_input}


def layer_path(layer_index: int) -> str:
    return f"{LAYER_INSTANCE_PREFIX}{layer_index}"


# ---- tensor names ----


def hf_parameter_name(hf_name: str, top_level_names: dict[str, str], layer_names: dict[str, str]) -> str | None:
    """The graph parameter path of an HF tensor: from `top_level_names` for a whole-model tensor, or from
    `layer_names` (keyed by the name after `model.layers.<i>.`) under `blocks.<i>.`. None for a name neither knows.
    The layer number must be written plainly (`3`, not `03`), so two HF names never map to one path."""
    if hf_name in top_level_names:
        return top_level_names[hf_name]
    if not hf_name.startswith(HF_LAYER_PREFIX):
        return None
    layer_number, separator, rest = hf_name[len(HF_LAYER_PREFIX) :].partition(".")
    if not separator or not is_plain_layer_number(layer_number) or rest not in layer_names:
        return None
    return f"{LAYER_INSTANCE_PREFIX}{layer_number}.{layer_names[rest]}"


def is_plain_layer_number(text: str) -> bool:
    """Decimal digits with no leading zero (0 itself is plain). str.isdigit would also take other scripts' digits."""
    if not text or not all("0" <= character <= "9" for character in text):
        return False
    return text == "0" or not text.startswith("0")
