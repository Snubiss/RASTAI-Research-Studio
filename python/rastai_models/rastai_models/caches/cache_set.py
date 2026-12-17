"""CacheSet and build_caches: one cache per attention layer, the kind chosen from the model's traits (layout python.md
sections 2.1 and 2.3).

A layer the traits list as sliding (`ModelTraits.sliding_node_ids`) gets a RingKeyValueCache of its window; every
other attention layer gets a KeyValueCache of the session's maximum length. A sliding window as long as the session or
longer never drops a position, so that layer gets a KeyValueCache too: a ring would be larger and save nothing. Each
cache takes the device and dtype of its layer's key projection, so a model split across devices keeps each layer's
cache next to it.

The set tracks the start of the next dynamic pass (`length`): every layer of a pass writes at the same positions, and
the compiled model advances the set once the pass is over. A static decode step takes its position from the forward
context instead and leaves `length` alone; the session that runs the steps tracks it (M3).
"""

from dataclasses import dataclass

from rastai_models.blocks.attention import Attention
from rastai_models.caches.kv_cache import KeyValueCache
from rastai_models.caches.ring_cache import RingKeyValueCache
from rastai_models.compiler.compiled_model import CompiledModel


@dataclass
class CacheSet:
    # One cache per attention layer, by the layer's node path (OpModule.node_path).
    caches: dict[str, KeyValueCache | RingKeyValueCache]
    # The most tokens a session holds: the length of every KeyValueCache.
    max_length: int
    # Tokens stored by dynamic passes: the position the next dynamic pass starts at.
    length: int = 0

    def cache_for(self, node_path: str) -> KeyValueCache | RingKeyValueCache:
        """The cache of the attention layer at `node_path`. A layer without one is a bug in whoever built the set."""
        if node_path not in self.caches:
            raise ValueError(f"no cache for the attention layer {node_path!r}; build the set with build_caches")
        return self.caches[node_path]

    def advance(self, token_count: int) -> None:
        """Called once per dynamic pass, after every layer has written its `token_count` tokens. A KeyValueCache has
        already refused a pass past max_length (RRS-M4002); a ring never fills, so a set of rings alone has no limit."""
        self.length += token_count


def build_caches(model: CompiledModel, batch_size: int, max_length: int) -> CacheSet:
    """Empty caches for every attention layer of `model`, for sessions of `batch_size` sequences of at most
    `max_length` tokens."""
    sliding_node_ids = set(model.traits.sliding_node_ids)
    caches = {}
    for step, op_module in zip(model.graph_steps, model.op_modules, strict=True):
        if isinstance(op_module, Attention):
            uses_ring = step.node.node_id in sliding_node_ids and op_module.window < max_length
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
