"""RingKeyValueCache (layout python.md sections 2.1, 2.3 and 2.7): a sliding layer keeps window-sized slots, and a
decode through the ring gives the logits of a decode through a full cache with the sliding mask, on a prompt that
crosses the 512-token window three times. build_caches picks the ring from each layer's window, the attribute the
model's traits are derived from. A refused or failed pass never leaves the rings out of step with the session.

The model is a small Gemma-shaped decoder, a sliding layer and then a full layer, each with its own RoPE base. It is
built as a ModelSpec document, validated by rastai_formats, and runs in float64, so the ring and the full cache agree
far below any rounding that could hide a key from the wrong position.
"""

import json

import pytest
import torch
from rastai_formats.generated.model import ModelSpec, model_spec_from_json
from rastai_models.caches.ring_cache import EMPTY_SLOT_POSITION

import rastai_formats
from rastai_models import (
    CacheSet,
    CompiledModel,
    ForwardContext,
    KeyValueCache,
    ModelError,
    ModelTraits,
    PointHook,
    RingKeyValueCache,
    build_caches,
    compile_model,
    init_weights,
)

SEED = 7
WINDOW = 512
# A session just longer than the window, so the ring and the full cache both exist, for the refusal tests.
SHORT_SESSION_LENGTH = 600
CACHE_FULL_CODE = "RRS-M4002"
# The prompt crosses the window three times: at positions 512, 1024 and 1536.
WINDOW_CROSSINGS = 3
PROMPT_LENGTH = WINDOW_CROSSINGS * WINDOW + 64
MAX_LENGTH = 2048
VOCABULARY_SIZE = 11
HIDDEN_SIZE = 8
HEAD_COUNT = 2
KV_HEAD_COUNT = 1
HEAD_DIM = 4
BATCH_SIZE = 1
SLIDING_PATH = "blocks.0.attention"
FULL_PATH = "blocks.1.attention"
SLIDING_ROPE_BASE = 10000.0
FULL_ROPE_BASE = 1000000.0
TOLERANCE = 1e-10
DTYPE = torch.float64
# Each decode step works on tensors of a few hundred numbers, where waking torch's thread pool costs far more than the
# math: on a busy 4-core runner, about 20 ms per attention call instead of 0.03 ms on one thread.
DECODE_THREAD_COUNT = 1


@pytest.fixture(autouse=True)
def one_thread():
    """Runs each test on one torch thread and gives the pool its old size back afterwards."""
    thread_count = torch.get_num_threads()
    torch.set_num_threads(DECODE_THREAD_COUNT)
    yield
    torch.set_num_threads(thread_count)


def node(node_id: str, op: str, attributes: dict) -> dict:
    return {"node_id": node_id, "op": op, "label": node_id, "attributes": attributes, "train_mode": "train"}


def edge(from_node: str, to_node: str, to_input: int | None = None) -> dict:
    document = {"from_node": from_node, "to_node": to_node}
    if to_input is not None:
        document["to_input"] = to_input
    return document


def attention_attributes(variant: str, rope_base: float, window: int | None) -> dict:
    attributes = {
        "variant": variant,
        "hidden_size": HIDDEN_SIZE,
        "head_count": HEAD_COUNT,
        "kv_head_count": KV_HEAD_COUNT,
        "head_dim": HEAD_DIM,
        "rope": {"base": rope_base},
    }
    if window is not None:
        attributes["window"] = window
    return attributes


def decoder_document(window: int) -> dict:
    """embedding, a sliding layer and a full layer (each: norm, attention, residual add), then the unembedding."""
    layers = [
        attention_attributes("sliding", SLIDING_ROPE_BASE, window),
        attention_attributes("gqa", FULL_ROPE_BASE, None),
    ]
    nodes = [node("embedding", "embedding", {"vocab_size": VOCABULARY_SIZE, "embedding_size": HIDDEN_SIZE})]
    edges: list[dict] = []
    stream = "embedding"
    for layer_index, attributes in enumerate(layers):
        prefix = f"blocks.{layer_index}"
        nodes.append(node(f"{prefix}.input_norm", "rms_norm", {"size": HIDDEN_SIZE}))
        nodes.append(node(f"{prefix}.attention", "attention", attributes))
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
        "id": "doc_01JA2B3C4D5E6F7G8H9JRINGCACHE",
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


def decoder_spec(window: int) -> ModelSpec:
    validated = rastai_formats.load_model_spec(json.dumps(decoder_document(window)).encode())
    return model_spec_from_json(json.loads(validated))


def compiled_decoder(window: int = WINDOW) -> CompiledModel:
    model = compile_model(decoder_spec(window), "cpu", DTYPE)
    init_weights(model, SEED)
    model.eval()
    return model


def prompt_tokens() -> torch.Tensor:
    generator = torch.Generator().manual_seed(SEED)
    return torch.randint(0, VOCABULARY_SIZE, (BATCH_SIZE, PROMPT_LENGTH), generator=generator)


def full_cache_set() -> CacheSet:
    """A full KeyValueCache for both layers: the sliding layer keeps every position and its mask does the window."""
    caches = {
        path: KeyValueCache(BATCH_SIZE, KV_HEAD_COUNT, HEAD_DIM, MAX_LENGTH, "cpu", DTYPE)
        for path in (SLIDING_PATH, FULL_PATH)
    }
    return CacheSet(caches=caches, max_length=MAX_LENGTH)


@torch.inference_mode()
def static_decode_logits(model: CompiledModel, caches: CacheSet, tokens: torch.Tensor) -> torch.Tensor:
    """Feeds every token as a static step (`write_at`) at a position held in a tensor, as the captured decode step
    does, and joins the logits."""
    pieces = []
    position = torch.zeros(1, dtype=torch.long)
    for index in range(tokens.shape[1]):
        position.fill_(index)
        context = ForwardContext(caches=caches, decode_position=position)
        pieces.append(model(tokens[:, index : index + 1], context=context))
    return torch.cat(pieces, dim=1)


@torch.inference_mode()
def dynamic_decode_logits(
    model: CompiledModel, caches: CacheSet, tokens: torch.Tensor, chunks: list[int]
) -> torch.Tensor:
    pieces = []
    start = 0
    for chunk_length in chunks:
        pieces.append(model(tokens[:, start : start + chunk_length], context=ForwardContext(caches=caches)))
        start += chunk_length
    return torch.cat(pieces, dim=1)


# ---- ring decode equals full-cache sliding decode ----


def test_ring_decode_equals_full_cache_sliding_decode_across_the_window_three_times() -> None:
    model = compiled_decoder()
    tokens = prompt_tokens()
    ring_logits = static_decode_logits(model, build_caches(model, BATCH_SIZE, MAX_LENGTH), tokens)
    full_cache_logits = static_decode_logits(model, full_cache_set(), tokens)
    assert torch.allclose(ring_logits, full_cache_logits, atol=TOLERANCE)
    # Both equal one pass over the whole prompt, which builds its sliding mask from scratch.
    with torch.inference_mode():
        assert torch.allclose(ring_logits, model(tokens), atol=TOLERANCE)


def test_the_window_matters_on_this_prompt() -> None:
    """The comparison above would pass for a ring that kept too much if the window cut nothing: a model whose window
    covers the whole prompt gives different logits once the prompt is longer than 512 tokens."""
    tokens = prompt_tokens()
    with torch.inference_mode():
        sliding = compiled_decoder()(tokens)
        unlimited = compiled_decoder(window=MAX_LENGTH)(tokens)
    assert torch.allclose(sliding[:, :WINDOW], unlimited[:, :WINDOW], atol=TOLERANCE)
    assert not torch.allclose(sliding[:, WINDOW:], unlimited[:, WINDOW:], atol=TOLERANCE)


def test_dynamic_passes_longer_than_the_window_equal_full_cache_decode() -> None:
    """A pass longer than the window attends over the ring as it was and its own keys, then keeps its newest
    window_size keys; the next pass and the static steps after it must still see the right ones."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    chunks = [300, 700, 1, WINDOW, PROMPT_LENGTH - 1513]
    ring_logits = dynamic_decode_logits(model, build_caches(model, BATCH_SIZE, MAX_LENGTH), tokens, chunks)
    full_cache_logits = dynamic_decode_logits(model, full_cache_set(), tokens, chunks)
    assert sum(chunks) == PROMPT_LENGTH
    assert torch.allclose(ring_logits, full_cache_logits, atol=TOLERANCE)


def test_static_steps_after_a_dynamic_prefill_equal_full_cache_decode() -> None:
    model = compiled_decoder()
    tokens = prompt_tokens()
    prefill_length = WINDOW + 100
    results = []
    for caches in (build_caches(model, BATCH_SIZE, MAX_LENGTH), full_cache_set()):
        pieces = dynamic_decode_logits(model, caches, tokens[:, :prefill_length], [prefill_length])
        steps = static_steps_from(model, caches, tokens, prefill_length, prefill_length + WINDOW + 10)
        results.append(torch.cat((pieces, steps), dim=1))
    assert torch.allclose(results[0], results[1], atol=TOLERANCE)


@torch.inference_mode()
def static_steps_from(
    model: CompiledModel, caches: CacheSet, tokens: torch.Tensor, first: int, end: int
) -> torch.Tensor:
    pieces = []
    position = torch.zeros(1, dtype=torch.long)
    for index in range(first, end):
        position.fill_(index)
        pieces.append(
            model(tokens[:, index : index + 1], context=ForwardContext(caches=caches, decode_position=position))
        )
    return torch.cat(pieces, dim=1)


# ---- the ring itself ----


def test_build_caches_gives_the_sliding_layer_a_ring_and_the_full_layer_a_full_cache() -> None:
    model = compiled_decoder()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    ring = caches.cache_for(SLIDING_PATH)
    full = caches.cache_for(FULL_PATH)
    assert isinstance(ring, RingKeyValueCache)
    assert ring.keys.shape == (BATCH_SIZE, KV_HEAD_COUNT, WINDOW, HEAD_DIM)
    assert ring.window_size == WINDOW
    assert isinstance(full, KeyValueCache)
    assert full.keys.shape == (BATCH_SIZE, KV_HEAD_COUNT, MAX_LENGTH, HEAD_DIM)


def test_a_window_as_long_as_the_session_gets_a_full_cache() -> None:
    """A window that never drops a position saves nothing as a ring, so the layer keeps a full cache."""
    model = compiled_decoder(window=MAX_LENGTH)
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    assert isinstance(caches.cache_for(SLIDING_PATH), KeyValueCache)


def test_position_p_lives_in_slot_p_modulo_the_window() -> None:
    window = 4
    ring = RingKeyValueCache(1, 1, HEAD_DIM, window, "cpu", DTYPE)
    assert torch.equal(ring.slot_positions, torch.full((window,), EMPTY_SLOT_POSITION))
    keys = torch.arange(6, dtype=DTYPE).reshape(1, 1, 6, 1).expand(1, 1, 6, HEAD_DIM)
    view = ring.write(0, keys, keys)
    # The pass attends over the empty ring and its own six keys.
    assert torch.equal(view.key_positions[window:], torch.arange(6))
    # Positions 4 and 5 overwrote 0 and 1; slots 2 and 3 hold positions 2 and 3.
    assert ring.slot_positions.tolist() == [4, 5, 2, 3]
    assert ring.keys[0, 0, :, 0].tolist() == [4.0, 5.0, 2.0, 3.0]
    step_keys = torch.full((1, 1, 1, HEAD_DIM), 6.0, dtype=DTYPE)
    ring.write_at(torch.tensor([6]), step_keys, step_keys)
    assert ring.slot_positions.tolist() == [4, 5, 6, 3]
    assert ring.keys[0, 0, :, 0].tolist() == [4.0, 5.0, 6.0, 3.0]


def record_key_counts(monkeypatch: pytest.MonkeyPatch) -> list[int]:
    """Records how many keys each SDPA call attends over."""
    counts: list[int] = []
    real_sdpa = torch.nn.functional.scaled_dot_product_attention

    def recording_sdpa(query, key, value, *args, **kwargs):
        counts.append(key.shape[2])
        return real_sdpa(query, key, value, *args, **kwargs)

    monkeypatch.setattr(torch.nn.functional, "scaled_dot_product_attention", recording_sdpa)
    return counts


def test_a_static_step_of_the_sliding_layer_reads_only_the_window(monkeypatch: pytest.MonkeyPatch) -> None:
    """What the ring is for (spike 02): the static step's sliding layer attends over window_size slots, not the
    whole session; the full layer still reads every slot."""
    model = compiled_decoder()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    counts = record_key_counts(monkeypatch)
    with torch.inference_mode():
        context = ForwardContext(caches=caches, decode_position=torch.tensor([0]))
        model(prompt_tokens()[:, :1], context=context)
    assert counts == [WINDOW, MAX_LENGTH]


# ---- refused, failed and resumed passes ----


def ring_state(caches: CacheSet) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
    ring = caches.cache_for(SLIDING_PATH)
    return ring.slot_positions.clone(), ring.keys.clone(), ring.values.clone()


def test_a_refused_pass_leaves_the_rings_untouched() -> None:
    """The sliding layer runs before the full one, so a pass the full cache has no room for must be refused before
    the ring stores anything; the next pass that fits then equals the same pass on a session that never saw it."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    prefill_length = SHORT_SESSION_LENGTH - 20
    sessions = []
    for _ in range(2):
        caches = build_caches(model, BATCH_SIZE, SHORT_SESSION_LENGTH)
        dynamic_decode_logits(model, caches, tokens[:, :prefill_length], [prefill_length])
        sessions.append(caches)
    refused, untouched = sessions
    before = ring_state(refused)
    with torch.inference_mode(), pytest.raises(ModelError) as raised:
        model(tokens[:, prefill_length : prefill_length + 30], context=ForwardContext(caches=refused))
    assert raised.value.code == CACHE_FULL_CODE
    for kept, now in zip(before, ring_state(refused), strict=True):
        assert torch.equal(kept, now)
    assert refused.length == prefill_length
    next_tokens = tokens[:, prefill_length : prefill_length + 5]
    with torch.inference_mode():
        after_refusal = model(next_tokens, context=ForwardContext(caches=refused))
        fresh = model(next_tokens, context=ForwardContext(caches=untouched))
    assert torch.equal(after_refusal, fresh)


def test_a_set_of_rings_alone_has_no_length_limit() -> None:
    """A ring never fills, so with no full cache in the set nothing refuses a pass past max_length."""
    model = compiled_decoder()
    caches = build_caches(model, BATCH_SIZE, SHORT_SESSION_LENGTH)
    del caches.caches[FULL_PATH]
    caches.check_room(SHORT_SESSION_LENGTH + 1)


class FailingHook(PointHook):
    """Raises at the full layer, after the sliding layer's ring has stored the pass's keys."""

    def at_point(self, point_name: str, tensor: torch.Tensor) -> torch.Tensor:
        if point_name == FULL_PATH:
            raise RuntimeError("stopped partway")
        return tensor


def test_a_pass_that_fails_partway_breaks_the_set() -> None:
    """The ring already holds keys of the failed pass and lost the ones they replaced, so no later pass may use the
    set: the session builds a new one (cache_set.py, layout 2.3)."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    with torch.inference_mode():
        model(tokens[:, :WINDOW], context=ForwardContext(caches=caches))
        with pytest.raises(RuntimeError, match="stopped partway"):
            model(tokens[:, WINDOW : WINDOW + 10], context=ForwardContext(caches=caches, hook=FailingHook()))
        assert caches.broken
        with pytest.raises(ValueError, match="build a new set"):
            model(tokens[:, WINDOW : WINDOW + 10], context=ForwardContext(caches=caches))
        position = torch.tensor([WINDOW])
        with pytest.raises(ValueError, match="build a new set"):
            model(tokens[:, WINDOW : WINDOW + 1], context=ForwardContext(caches=caches, decode_position=position))


def test_static_steps_then_advance_then_a_dynamic_pass_equal_one_full_pass() -> None:
    """The next chat turn after decoding: the session advances the set by its static steps, then prefills the turn
    dynamically. The steps cross the window, so a ring that counted a position twice would show it."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    prefill_length = 100
    steps_end = prefill_length + WINDOW + 20
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    pieces = [dynamic_decode_logits(model, caches, tokens[:, :prefill_length], [prefill_length])]
    pieces.append(static_steps_from(model, caches, tokens, prefill_length, steps_end))
    caches.advance(steps_end - prefill_length)
    pieces.append(dynamic_decode_logits(model, caches, tokens[:, steps_end:], [PROMPT_LENGTH - steps_end]))
    with torch.inference_mode():
        assert torch.allclose(torch.cat(pieces, dim=1), model(tokens), atol=TOLERANCE)


def test_a_dynamic_pass_after_static_steps_needs_the_advance_first() -> None:
    """Without the advance the pass would write at the prefill's length, over positions the steps already hold."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    dynamic_decode_logits(model, caches, tokens[:, :10], [10])
    static_steps_from(model, caches, tokens, 10, 13)
    with torch.inference_mode(), pytest.raises(ValueError, match="advance"):
        model(tokens[:, 13:15], context=ForwardContext(caches=caches))
    assert not caches.broken


def test_a_sliding_layer_the_traits_do_not_list_still_gets_a_ring() -> None:
    """A sliding layer inside a block body (M2-05) has a node path but no entry in ModelTraits.sliding_node_ids,
    which lists top-level node ids; build_caches reads the window from the layer itself, so it still gets a ring."""
    model = compiled_decoder()
    assert model.traits.sliding_node_ids == (SLIDING_PATH,)
    model.traits = ModelTraits()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    assert isinstance(caches.cache_for(SLIDING_PATH), RingKeyValueCache)
    assert isinstance(caches.cache_for(FULL_PATH), KeyValueCache)


# ---- the advance after static steps, checked against the rings ----


def prefilled_then_stepped(model: CompiledModel, step_count: int) -> tuple[CacheSet, int]:
    """A session with a short prefill and `step_count` static steps after it, not yet advanced."""
    tokens = prompt_tokens()
    prefill_length = 10
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    dynamic_decode_logits(model, caches, tokens[:, :prefill_length], [prefill_length])
    static_steps_from(model, caches, tokens, prefill_length, prefill_length + step_count)
    return caches, prefill_length + step_count


@pytest.mark.parametrize("advance_count", [2, 5])
def test_a_wrong_advance_count_is_refused(advance_count: int) -> None:
    """Four steps advanced by two would write the next pass over positions the steps hold; by five, it would leave a
    hole. Either way the ring's newest position disagrees with the set's length."""
    model = compiled_decoder()
    caches, stepped_length = prefilled_then_stepped(model, 4)
    caches.advance(advance_count)
    next_tokens = prompt_tokens()[:, stepped_length : stepped_length + 2]
    with torch.inference_mode(), pytest.raises(ValueError, match="exact count"):
        model(next_tokens, context=ForwardContext(caches=caches))
    assert not caches.broken


def test_the_exact_advance_count_is_accepted() -> None:
    model = compiled_decoder()
    caches, stepped_length = prefilled_then_stepped(model, 4)
    caches.advance(4)
    with torch.inference_mode():
        model(prompt_tokens()[:, stepped_length : stepped_length + 2], context=ForwardContext(caches=caches))
    assert caches.length == stepped_length + 2


def test_a_missing_advance_after_replayed_steps_is_refused() -> None:
    """A replayed CUDA graph writes the caches with no Python around it, so static_steps_pending is never set; the
    writes below stand in for such a replay. The ring check still sees the ring ahead of the set's length."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    dynamic_decode_logits(model, caches, tokens[:, :10], [10])
    step_keys = torch.zeros((BATCH_SIZE, KV_HEAD_COUNT, 1, HEAD_DIM), dtype=DTYPE)
    for cache in caches.caches.values():
        cache.write_at(torch.tensor([10]), step_keys, step_keys)
    assert not caches.static_steps_pending
    with torch.inference_mode(), pytest.raises(ValueError, match="exact count"):
        model(tokens[:, 11:13], context=ForwardContext(caches=caches))


def test_a_refused_static_step_leaves_the_set_usable() -> None:
    """A static step with two tokens is refused before the graph runs, so nothing was written and the set is not
    broken: the session carries on."""
    model = compiled_decoder()
    tokens = prompt_tokens()
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    dynamic_decode_logits(model, caches, tokens[:, :10], [10])
    with torch.inference_mode(), pytest.raises(ValueError, match="exactly one token"):
        model(tokens[:, 10:12], context=ForwardContext(caches=caches, decode_position=torch.tensor([10])))
    assert not caches.broken
    resumed = dynamic_decode_logits(model, caches, tokens[:, 10:20], [10])
    with torch.inference_mode():
        assert torch.allclose(resumed, model(tokens[:, :20])[:, 10:], atol=TOLERANCE)


def test_the_step_loop_is_private() -> None:
    """The loop applies none of the cache rules, so only run_steps (and forward) are public ways to run a pass."""
    model = compiled_decoder()
    assert not hasattr(model, "run_graph")
