"""KeyValueCache and CacheSet (layout python.md sections 2.1, 2.3 and 2.7): a decode token by token through the caches
gives the logits of one full pass, with dynamic writes and with static `write_at` steps (and, in float32, within
rounding of it); a pass past the session's length is RRS-M4002; and the RoPE tables and masks are built once per pass
on each layer's device, with SDPA masking a plain causal pass by itself whether or not the last token's attention is
captured (the M2-03 review item carried to M2-04).

The model is a small two-layer decoder built as a ModelSpec document and validated by rastai_formats, as a worker's
is. It runs in float64, so the cached and the full computations agree far below any rounding that could hide a wrong
position.
"""

import json

import pytest
import torch
from rastai_formats.generated.model import ModelSpec, model_spec_from_json
from rastai_models.attention_kernel import KERNEL_EAGER
from rastai_models.blocks import attention
from rastai_models.observation import CAPTURE_LAST_TOKEN_ATTENTION, LAST_TOKEN_ATTENTION_OUTPUT

import rastai_formats
from rastai_models import (
    CompiledModel,
    ForwardContext,
    KeyValueCache,
    ModelError,
    PointHook,
    build_caches,
    compile_model,
    init_weights,
)

SEED = 5
LAYER_COUNT = 2
VOCABULARY_SIZE = 11
HIDDEN_SIZE = 8
HEAD_COUNT = 2
KV_HEAD_COUNT = 1
HEAD_DIM = 4
BATCH_SIZE = 2
PROMPT_LENGTH = 12
MAX_LENGTH = 16
# Each layer has its own RoPE base, so the two layers' tables differ and must not be shared.
ROPE_BASES = (10000.0, 1000000.0)
TOLERANCE = 1e-10
DTYPE = torch.float64
CACHE_FULL_CODE = "RRS-M4002"


def node(node_id: str, op: str, attributes: dict) -> dict:
    return {"node_id": node_id, "op": op, "label": node_id, "attributes": attributes, "train_mode": "train"}


def edge(from_node: str, to_node: str, to_input: int | None = None) -> dict:
    document = {"from_node": from_node, "to_node": to_node}
    if to_input is not None:
        document["to_input"] = to_input
    return document


def attention_attributes(layer_index: int) -> dict:
    return {
        "variant": "gqa",
        "hidden_size": HIDDEN_SIZE,
        "head_count": HEAD_COUNT,
        "kv_head_count": KV_HEAD_COUNT,
        "head_dim": HEAD_DIM,
        "qk_norm": True,
        "rope": {"base": ROPE_BASES[layer_index]},
    }


def decoder_document() -> dict:
    """embedding, then per layer: norm, attention, residual add; then the unembedding."""
    nodes = [node("embedding", "embedding", {"vocab_size": VOCABULARY_SIZE, "embedding_size": HIDDEN_SIZE})]
    edges: list[dict] = []
    stream = "embedding"
    for layer_index in range(LAYER_COUNT):
        prefix = f"blocks.{layer_index}"
        nodes.append(node(f"{prefix}.input_norm", "rms_norm", {"size": HIDDEN_SIZE}))
        nodes.append(node(f"{prefix}.attention", "attention", attention_attributes(layer_index)))
        nodes.append(node(f"{prefix}.residual_out", "residual_add", {}))
        edges += [
            edge(stream, f"{prefix}.input_norm"),
            edge(f"{prefix}.input_norm", f"{prefix}.attention"),
            edge(stream, f"{prefix}.residual_out", 0),
            edge(f"{prefix}.attention", f"{prefix}.residual_out", 1),
        ]
        stream = f"{prefix}.residual_out"
    nodes.append(node("unembed", "unembed", {"hidden_size": HIDDEN_SIZE, "vocab_size": VOCABULARY_SIZE}))
    edges.append(edge(stream, "unembed"))
    return {
        "$schema": "https://schemas.rastai.dev/rastai.model/1.json",
        "type": "rastai.model",
        "schema_version": 1,
        "created_with": "rastai 0.1.0",
        "id": "doc_01JA2B3C4D5E6F7G8H9JKVCACHE",
        "content_hash": "",
        "derived_from": [],
        "authors": ["Rastai Research Studio"],
        "license": "Apache-2.0",
        "source_url": "",
        "requires": {},
        "graph": {"nodes": nodes, "edges": edges},
        "inputs": [{"name": "tokens", "range": {"start": 0, "end": MAX_LENGTH}, "encoder_node": "embedding"}],
        "outputs": [{"name": "logits", "graph_node": "unembed"}],
        "objective": {"kind": "next_token", "settings": {}},
        "defaults": {"dtype": "fp32", "sequence_length": MAX_LENGTH, "batch_size": BATCH_SIZE},
        "weights": [],
        "placement": {},
    }


def decoder_spec() -> ModelSpec:
    validated = rastai_formats.load_model_spec(json.dumps(decoder_document()).encode())
    return model_spec_from_json(json.loads(validated))


def compiled_decoder(dtype: torch.dtype = DTYPE) -> CompiledModel:
    model = compile_model(decoder_spec(), "cpu", dtype)
    init_weights(model, SEED)
    model.eval()
    return model


def prompt_tokens() -> torch.Tensor:
    generator = torch.Generator().manual_seed(SEED)
    return torch.randint(0, VOCABULARY_SIZE, (BATCH_SIZE, PROMPT_LENGTH), generator=generator)


def attention_paths() -> list[str]:
    return [f"blocks.{layer_index}.attention" for layer_index in range(LAYER_COUNT)]


@torch.inference_mode()
def full_pass_logits(model: CompiledModel, tokens: torch.Tensor) -> torch.Tensor:
    return model(tokens)


@torch.inference_mode()
def dynamic_decode_logits(model: CompiledModel, tokens: torch.Tensor, chunk_lengths: list[int]) -> torch.Tensor:
    """Runs the prompt through the caches in dynamic passes of the given lengths and joins their logits."""
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    pieces = []
    start = 0
    for chunk_length in chunk_lengths:
        pieces.append(model(tokens[:, start : start + chunk_length], context=ForwardContext(caches=caches)))
        start += chunk_length
    assert caches.length == tokens.shape[1]
    return torch.cat(pieces, dim=1)


@torch.inference_mode()
def static_decode_logits(model: CompiledModel, tokens: torch.Tensor, prefill_length: int) -> torch.Tensor:
    """Prefills the first tokens in one dynamic pass, then feeds each later token as a static step (`write_at`) at a
    position held in a tensor, as the captured decode step does."""
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    pieces = [model(tokens[:, :prefill_length], context=ForwardContext(caches=caches))]
    position = torch.zeros(1, dtype=torch.long)
    for index in range(prefill_length, tokens.shape[1]):
        position.fill_(index)
        context = ForwardContext(caches=caches, decode_position=position)
        pieces.append(model(tokens[:, index : index + 1], context=context))
    # A static step leaves the set's length to the session that runs the steps.
    assert caches.length == prefill_length
    return torch.cat(pieces, dim=1)


# ---- token by token equals one full pass ----


def test_token_by_token_dynamic_decode_equals_one_full_pass() -> None:
    model = compiled_decoder()
    tokens = prompt_tokens()
    expected = full_pass_logits(model, tokens)
    decoded = dynamic_decode_logits(model, tokens, [1] * PROMPT_LENGTH)
    assert torch.allclose(decoded, expected, atol=TOLERANCE)


def test_dynamic_decode_in_chunks_equals_one_full_pass() -> None:
    """Passes of several tokens that start after cached ones: the mask is built from the positions, not causal."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    expected = full_pass_logits(model, tokens)
    decoded = dynamic_decode_logits(model, tokens, [5, 1, 4, 2])
    assert torch.allclose(decoded, expected, atol=TOLERANCE)


@pytest.mark.parametrize("prefill_length", [1, 4])
def test_static_write_at_decode_equals_one_full_pass(prefill_length: int) -> None:
    """Each static step attends over the whole preallocated cache; the unwritten slots must stay hidden."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    expected = full_pass_logits(model, tokens)
    decoded = static_decode_logits(model, tokens, prefill_length)
    assert torch.allclose(decoded, expected, atol=TOLERANCE)


def test_decode_matches_on_the_eager_kernel_too() -> None:
    model = compiled_decoder()
    tokens = prompt_tokens()
    expected = full_pass_logits(model, tokens)
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    pieces = []
    with torch.inference_mode():
        for index in range(PROMPT_LENGTH):
            context = ForwardContext(caches=caches, attention_kernel=KERNEL_EAGER)
            pieces.append(model(tokens[:, index : index + 1], context=context))
    assert torch.allclose(torch.cat(pieces, dim=1), expected, atol=TOLERANCE)


# ---- the caches ----


def test_build_caches_gives_every_attention_layer_a_full_cache() -> None:
    model = compiled_decoder()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    assert sorted(caches.caches) == attention_paths()
    for cache in caches.caches.values():
        assert isinstance(cache, KeyValueCache)
        assert cache.keys.shape == (BATCH_SIZE, KV_HEAD_COUNT, MAX_LENGTH, HEAD_DIM)
        assert cache.values.shape == cache.keys.shape
        assert cache.keys.dtype == DTYPE
    assert caches.length == 0
    assert caches.max_length == MAX_LENGTH


def test_a_dynamic_write_stores_the_keys_at_their_positions() -> None:
    cache = KeyValueCache(1, KV_HEAD_COUNT, HEAD_DIM, MAX_LENGTH, "cpu", DTYPE)
    keys = torch.ones((1, KV_HEAD_COUNT, 3, HEAD_DIM), dtype=DTYPE)
    view = cache.write(2, keys, keys * 2)
    assert view.keys.shape[2] == 5
    assert torch.equal(view.key_positions, torch.arange(5))
    assert torch.equal(cache.keys[:, :, 2:5], keys)
    assert torch.equal(cache.values[:, :, 2:5], keys * 2)
    assert torch.count_nonzero(cache.keys[:, :, 5:]) == 0


def test_a_pass_past_the_session_length_is_cache_full() -> None:
    model = compiled_decoder()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    tokens = torch.zeros((BATCH_SIZE, MAX_LENGTH - 2), dtype=torch.long)
    with torch.inference_mode():
        model(tokens, context=ForwardContext(caches=caches))
        with pytest.raises(ModelError) as raised:
            model(tokens[:, :3], context=ForwardContext(caches=caches))
    assert raised.value.code == CACHE_FULL_CODE
    assert str(MAX_LENGTH) in raised.value.message
    # The refused pass stored nothing, so the session can still take the two tokens it has room for.
    assert caches.length == MAX_LENGTH - 2


def test_a_static_step_needs_caches_and_one_token() -> None:
    model = compiled_decoder()
    position = torch.zeros(1, dtype=torch.long)
    with pytest.raises(ValueError, match="static decode step"):
        model(prompt_tokens()[:, :1], context=ForwardContext(decode_position=position))
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    with pytest.raises(ValueError, match="static decode step"):
        model(prompt_tokens()[:, :2], context=ForwardContext(caches=caches, decode_position=position))


# ---- tables built once per pass ----


def count_calls(monkeypatch: pytest.MonkeyPatch, name: str) -> list[int]:
    """Counts the calls attention.py makes to one of its table builders."""
    calls: list[int] = []
    real_function = getattr(attention, name)

    def counting_function(*args, **kwargs):
        calls.append(1)
        return real_function(*args, **kwargs)

    monkeypatch.setattr(attention, name, counting_function)
    return calls


def test_the_mask_is_built_once_per_pass(monkeypatch: pytest.MonkeyPatch) -> None:
    """Both layers need the same mask (the eager kernel reads one), so the first builds it and the second reuses it."""
    model = compiled_decoder()
    mask_calls = count_calls(monkeypatch, "position_mask")
    with torch.inference_mode():
        model(prompt_tokens(), context=ForwardContext(attention_kernel=KERNEL_EAGER))
        assert len(mask_calls) == 1
        # A new pass with the same context builds its own: a table never carries over between passes.
        model(prompt_tokens(), context=ForwardContext(attention_kernel=KERNEL_EAGER))
    assert len(mask_calls) == 2


def test_rotary_tables_are_built_once_per_pass_and_settings(monkeypatch: pytest.MonkeyPatch) -> None:
    """The two layers have different RoPE bases, so each builds its own table, once per pass."""
    model = compiled_decoder()
    rotary_calls = count_calls(monkeypatch, "rotary_angles")
    context = ForwardContext()
    with torch.inference_mode():
        model(prompt_tokens(), context=context)
        model(prompt_tokens(), context=context)
    assert len(rotary_calls) == 2 * LAYER_COUNT
    # The caller's context is left as it was: the pass's tables lived in the pass's own copy.
    assert context.pass_tables == {}


def test_layers_with_the_same_rope_settings_share_one_table(monkeypatch: pytest.MonkeyPatch) -> None:
    model = compiled_decoder()
    first, second = (module for module in model.op_modules if isinstance(module, attention.Attention))
    second.rope_settings = first.rope_settings
    second.inverse_frequencies = first.inverse_frequencies
    rotary_calls = count_calls(monkeypatch, "rotary_angles")
    with torch.inference_mode():
        model(prompt_tokens())
    assert len(rotary_calls) == 1


def record_sdpa_masks(monkeypatch: pytest.MonkeyPatch) -> list[tuple[torch.Tensor | None, bool]]:
    """Records the mask and is_causal of every SDPA call the attention kernel makes."""
    calls: list[tuple[torch.Tensor | None, bool]] = []
    real_sdpa = torch.nn.functional.scaled_dot_product_attention

    def recording_sdpa(*args, attn_mask=None, is_causal=False, **kwargs):
        calls.append((attn_mask, is_causal))
        return real_sdpa(*args, attn_mask=attn_mask, is_causal=is_causal, **kwargs)

    monkeypatch.setattr(torch.nn.functional, "scaled_dot_product_attention", recording_sdpa)
    return calls


def test_sdpa_masks_a_pass_from_position_zero_by_itself(monkeypatch: pytest.MonkeyPatch) -> None:
    model = compiled_decoder()
    calls = record_sdpa_masks(monkeypatch)
    with torch.inference_mode():
        model(prompt_tokens())
    assert calls == [(None, True)] * LAYER_COUNT


def test_one_new_token_after_the_cached_ones_needs_no_mask(monkeypatch: pytest.MonkeyPatch) -> None:
    model = compiled_decoder()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    tokens = prompt_tokens()
    calls = record_sdpa_masks(monkeypatch)
    with torch.inference_mode():
        model(tokens[:, :4], context=ForwardContext(caches=caches))
        model(tokens[:, 4:5], context=ForwardContext(caches=caches))
    assert calls[LAYER_COUNT:] == [(None, False)] * LAYER_COUNT


class LastTokenRecorder(PointHook):
    def __init__(self) -> None:
        self.patterns: list[torch.Tensor] = []

    def at_point(self, point_name: str, tensor: torch.Tensor) -> torch.Tensor:
        if point_name.endswith(LAST_TOKEN_ATTENTION_OUTPUT):
            self.patterns.append(tensor)
        return tensor


def test_a_cached_step_captures_the_last_token_pattern_of_the_full_pass() -> None:
    """The live panel's pattern for a new token, whose step runs without a mask, equals the one a full pass gives
    for its last token."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    full_hook = LastTokenRecorder()
    step_hook = LastTokenRecorder()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    with torch.inference_mode():
        model(tokens, context=ForwardContext(attention_capture=CAPTURE_LAST_TOKEN_ATTENTION, hook=full_hook))
        model(tokens[:, :-1], context=ForwardContext(caches=caches))
        step_context = ForwardContext(caches=caches, attention_capture=CAPTURE_LAST_TOKEN_ATTENTION, hook=step_hook)
        model(tokens[:, -1:], context=step_context)
    assert len(step_hook.patterns) == LAYER_COUNT
    for full_pattern, step_pattern in zip(full_hook.patterns, step_hook.patterns, strict=True):
        assert torch.allclose(step_pattern, full_pattern, atol=TOLERANCE)


# ---- float32, devices and capture ----

# float32 sums in a different order token by token than in one pass, so the two agree to rounding only.
FLOAT32_TOLERANCE = 1e-5


def test_float32_decode_equals_one_full_pass_within_rounding() -> None:
    """The float64 tests find a key at a wrong position; this one finds a cache whose dtype isn't the model's."""
    model = compiled_decoder(torch.float32)
    tokens = prompt_tokens()
    expected = full_pass_logits(model, tokens)
    for decoded in (dynamic_decode_logits(model, tokens, [1] * PROMPT_LENGTH), static_decode_logits(model, tokens, 3)):
        assert decoded.dtype == torch.float32
        assert torch.allclose(decoded, expected, atol=FLOAT32_TOLERANCE)
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    assert all(cache.keys.dtype == torch.float32 for cache in caches.caches.values())


@pytest.mark.parametrize("decode_position", [None, torch.tensor([3])])
def test_query_positions_are_on_the_layer_device(decode_position: torch.Tensor | None) -> None:
    """A layer placed on another device (M6) gets its positions, and the tables built from them, on its own device,
    even when the decode position lives on the first one. The meta device stands in for a second GPU."""
    model = compiled_decoder()
    context = ForwardContext(caches=build_caches(model, BATCH_SIZE, MAX_LENGTH), decode_position=decode_position)
    other_device = torch.device("meta")
    positions = attention.pass_query_positions(context, 1, other_device)
    assert positions.device == other_device
    assert attention.pass_query_positions(context, 1, other_device) is positions


def test_last_token_capture_keeps_sdpa_on_its_own_causal_mask(monkeypatch: pytest.MonkeyPatch) -> None:
    """Turning the live panel on must not hand SDPA a mask the uncaptured pass doesn't have: on a GPU that can pick
    another kernel and change the logits. The side pattern of the newest query needs no mask."""
    model = compiled_decoder()
    calls = record_sdpa_masks(monkeypatch)
    with torch.inference_mode():
        model(prompt_tokens(), context=ForwardContext(attention_capture=CAPTURE_LAST_TOKEN_ATTENTION))
    assert calls == [(None, True)] * LAYER_COUNT


@pytest.mark.parametrize("dtype", [torch.float32, torch.bfloat16])
def test_captured_prefill_gives_the_logits_of_the_uncaptured_one(dtype: torch.dtype) -> None:
    model = compiled_decoder(dtype)
    tokens = prompt_tokens()
    with torch.inference_mode():
        plain = model(tokens)
        captured = model(tokens, context=ForwardContext(attention_capture=CAPTURE_LAST_TOKEN_ATTENTION))
    assert torch.equal(plain, captured)
