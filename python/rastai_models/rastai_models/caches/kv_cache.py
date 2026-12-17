"""KeyValueCache: one attention layer's keys and values, preallocated for a whole session (layout python.md 2.1, 2.3).

The buffers are allocated once, at the session's maximum length, so decoding never allocates. There are two ways to
write (ported from the spike's gemma3.py):

- `write` (dynamic): a pass of any number of tokens stores them after the ones already there, at a start position the
  cache set tracks in Python. Prefill and tests use it.
- `write_at` (static): one token at a position held in a 1-element tensor. Every shape stays the same from step to
  step and no Python value depends on the position, so the step can be captured as a CUDA graph and replayed. The
  queries then attend over the whole buffer; the slots after the position are hidden by the causal mask.

Each write returns a KeyValueView: the keys and values the pass's queries attend over and the position of each key,
which is what the attention mask is built from. Keys are stored after RoPE, so a stored key never needs its position
again except for the mask.
"""

from dataclasses import dataclass

import torch
from rastai_plugin.catalog.generated import RRS_M4002

from rastai_models.errors import ModelError

# How a view's keys are laid out, which decides the mask an attention layer needs (blocks/attention.py).
# Positions 0 up to the newest query's, in order: no cache, or a dynamic write into a KeyValueCache.
LAYOUT_PREFIX = "prefix"
# Every slot of a KeyValueCache, slot i holding position i; the slots after the newest position are not written yet.
LAYOUT_SLOTS = "slots"
# A ring's slots in slot order, then (dynamic writes only) the pass's own keys (ring_cache.py).
LAYOUT_RING = "ring"
# The axis of a [batch, kv_heads, length, head_dim] key or value tensor that holds the positions.
POSITION_AXIS = 2


@dataclass(frozen=True)
class KeyValueView:
    """What a pass's queries attend over: keys and values [batch, kv_heads, key_count, head_dim], the position of
    each key [key_count], and how the keys are laid out (one of the LAYOUT_ names)."""

    keys: torch.Tensor
    values: torch.Tensor
    key_positions: torch.Tensor
    layout: str


class KeyValueCache:
    """One layer's preallocated keys and values, [batch, kv_heads, max_length, head_dim] each."""

    def __init__(
        self,
        batch_size: int,
        kv_head_count: int,
        head_dim: int,
        max_length: int,
        device: str | torch.device,
        dtype: torch.dtype,
    ) -> None:
        shape = (batch_size, kv_head_count, max_length, head_dim)
        self.keys = torch.zeros(shape, device=device, dtype=dtype)
        self.values = torch.zeros(shape, device=device, dtype=dtype)
        # Slot i holds position i. Built once, so a static step reads it instead of building a range.
        self.slot_positions = torch.arange(max_length, device=device)
        self.max_length = max_length

    def write(self, start: int, keys: torch.Tensor, values: torch.Tensor) -> KeyValueView:
        """Dynamic pass: stores the pass's keys and values at positions `start` onward and returns every position
        stored so far, the new ones included. RRS-M4002 when they don't fit: CacheSet.check_room refuses such a pass
        before any layer writes, and this check is the backstop for a cache used on its own."""
        end = start + keys.shape[POSITION_AXIS]
        check_cache_room(end, self.max_length)
        self.keys[:, :, start:end] = keys
        self.values[:, :, start:end] = values
        return KeyValueView(self.keys[:, :, :end], self.values[:, :, :end], self.slot_positions[:end], LAYOUT_PREFIX)

    def write_at(self, position: torch.Tensor, keys: torch.Tensor, values: torch.Tensor) -> KeyValueView:
        """Static decode step: stores one token at `position` (a 1-element long tensor) and returns the whole buffers.
        Capture-safe: no Python value depends on the position. The caller keeps the position below max_length."""
        self.keys.index_copy_(POSITION_AXIS, position, keys)
        self.values.index_copy_(POSITION_AXIS, position, values)
        return KeyValueView(self.keys, self.values, self.slot_positions, LAYOUT_SLOTS)


def check_cache_room(end: int, max_length: int) -> None:
    """RRS-M4002 (layout 2.3: a full cache) when a pass would end past the session's maximum length."""
    if end > max_length:
        raise ModelError(
            RRS_M4002,
            f"the session holds at most {max_length} tokens; this pass would reach {end}",
        )
