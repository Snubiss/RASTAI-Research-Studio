"""CacheSet and build_caches: one cache per attention layer, the kind chosen from each layer's window (layout python.md
sections 2.1 and 2.3).

A layer with a sliding window shorter than the session gets a RingKeyValueCache of its window; every other attention
layer gets a KeyValueCache of the session's maximum length. A window as long as the session or longer never drops a
position, so that layer gets a KeyValueCache too: a ring would be larger and save nothing. The window is read from the
layer's own module, the attribute `ModelTraits.sliding_node_ids` is derived from: the traits list top-level nodes by
id, while the caches are keyed by node path, and a sliding layer inside a block body (M2-05) has a path but no traits
entry. For top-level nodes the two give the same layers. Each cache takes the device and dtype of its layer's key
projection, so a model split across devices keeps each layer's cache next to it.

The rules a session (M3) follows:

- **Length.** The set tracks the start of the next dynamic pass (`length`): every layer of a pass writes at the same
  positions, and the compiled model advances the set once the pass is over. A static decode step takes its position
  from the forward context and leaves `length` alone, because a replayed graph runs no Python. After static steps the
  session calls `advance(n)` with the number of steps before the next dynamic pass; a dynamic pass before that raises
  ValueError (`static_steps_pending`), since it would write at a stale length.
- **Full.** A dynamic pass that would end past `max_length` while the set holds a KeyValueCache is refused with
  RRS-M4002 before any layer writes (`check_room`), so the session keeps every token it had. A ring never fills, so a
  set of rings alone has no limit.
- **Failure.** A pass that fails after its first layer wrote (a hook that raised, out of memory, a cancel) leaves some
  rings holding keys of a pass that never finished, and the keys they replaced are gone. The compiled model then marks
  the set `broken`, and every later pass with it raises ValueError: the session builds a new set and prefills again.
"""

from dataclasses import dataclass

from rastai_plugin.catalog.generated import RRS_M4002

from rastai_models.blocks.attention import Attention
from rastai_models.caches.kv_cache import KeyValueCache
from rastai_models.caches.ring_cache import RingKeyValueCache
from rastai_models.compiler.compiled_model import CompiledModel
from rastai_models.errors import ModelError


@dataclass
class CacheSet:
    # One cache per attention layer, by the layer's node path (OpModule.node_path).
    caches: dict[str, KeyValueCache | RingKeyValueCache]
    # The most tokens a session holds: the length of every KeyValueCache.
    max_length: int
    # Tokens stored by dynamic passes: the position the next dynamic pass starts at.
    length: int = 0
    # Static steps ran since the last advance; the next dynamic pass waits for advance(n).
    static_steps_pending: bool = False
    # A pass failed after it began writing; the caches no longer hold one consistent session.
    broken: bool = False

    def cache_for(self, node_path: str) -> KeyValueCache | RingKeyValueCache:
        """The cache of the attention layer at `node_path`. A layer without one is a bug in whoever built the set."""
        if node_path not in self.caches:
            raise ValueError(f"no cache for the attention layer {node_path!r}; build the set with build_caches")
        return self.caches[node_path]

    def check_usable(self) -> None:
        """Every pass first: a broken set is a bug in the session that kept using it."""
        if self.broken:
            raise ValueError("a pass failed partway through these caches; build a new set and prefill again")

    def check_room(self, token_count: int) -> None:
        """A dynamic pass first, before any layer writes: RRS-M4002 when its tokens don't fit a KeyValueCache, and
        ValueError when static steps ran since the last advance."""
        if self.static_steps_pending:
            raise ValueError("static decode steps ran since the last advance; call advance(step_count) first")
        end = self.length + token_count
        has_full_cache = any(isinstance(cache, KeyValueCache) for cache in self.caches.values())
        if has_full_cache and end > self.max_length:
            raise ModelError(
                RRS_M4002, f"the session holds at most {self.max_length} tokens; this pass would reach {end}"
            )

    def advance(self, token_count: int) -> None:
        """Adds `token_count` stored tokens: called by the compiled model after a dynamic pass, and by the session
        after `token_count` static steps."""
        self.length += token_count
        self.static_steps_pending = False


def build_caches(model: CompiledModel, batch_size: int, max_length: int) -> CacheSet:
    """Empty caches for every attention layer of `model`, for sessions of `batch_size` sequences of at most
    `max_length` tokens."""
    caches = {}
    for op_module in model.op_modules:
        if isinstance(op_module, Attention):
            uses_ring = op_module.window is not None and op_module.window < max_length
            caches[op_module.node_path] = build_layer_cache(op_module, batch_size, max_length, uses_ring)
    return CacheSet(caches=caches, max_length=max_length)


def build_layer_cache(
    attention: Attention, batch_size: int, max_length: int, uses_ring: bool
) -> KeyValueCache | RingKeyValueCache:
    device = attention.key_weight.device
    dtype = attention.key_weight.dtype
    if uses_ring:
        return RingKeyValueCache(
            batch_size, attention.kv_head_count, attention.head_dim, attention.window, device, dtype
        )
    return KeyValueCache(batch_size, attention.kv_head_count, attention.head_dim, max_length, device, dtype)
