"""RingKeyValueCache: a sliding-window layer's keys and values in window-sized slots (layout python.md 2.1 and 2.3).

A sliding layer's query sees only the last `window_size` positions, so the layer needs only that many slots: position
`p` lives in slot `p % window_size` and overwrites the position one window older, which no later query can see. A
static decode step then attends over window_size slots instead of the whole session; the spike measured 110 tok/s on a
long context with the full cache against 155 tok/s on a short one (spike 02), and the ring is the fix it named.

Keys are stored after RoPE, so the slot order doesn't matter: each key already carries its position's rotation. The
mask reads the position each slot holds from `slot_positions`, a tensor written in the same step as the keys.
"""

import torch

from rastai_models.caches.kv_cache import LAYOUT_RING, POSITION_AXIS, KeyValueView

# The position an empty slot claims: so far back that no window reaches it, so the sliding mask hides an empty slot
# with no test of its own. Far from the int64 limits, so `position - window` can't overflow next to it.
EMPTY_SLOT_POSITION = -(2**62)
SLOT_AXIS = 0


class RingKeyValueCache:
    """One sliding layer's keys and values, [batch, kv_heads, window_size, head_dim] each, and the position each slot
    holds, [window_size]."""

    def __init__(
        self,
        batch_size: int,
        kv_head_count: int,
        head_dim: int,
        window_size: int,
        device: str | torch.device,
        dtype: torch.dtype,
    ) -> None:
        shape = (batch_size, kv_head_count, window_size, head_dim)
        self.keys = torch.zeros(shape, device=device, dtype=dtype)
        self.values = torch.zeros(shape, device=device, dtype=dtype)
        self.slot_positions = torch.full((window_size,), EMPTY_SLOT_POSITION, dtype=torch.long, device=device)
        self.window_size = window_size

    def write(self, start: int, keys: torch.Tensor, values: torch.Tensor) -> KeyValueView:
        """Dynamic pass of any length at positions `start` onward. Its queries attend over the ring as it was before
        the pass (the window before `start`) and over the pass's own keys, so a pass longer than the window still sees
        every key its window needs. Then the pass's newest window_size keys go into their slots."""
        length = keys.shape[POSITION_AXIS]
        new_positions = torch.arange(start, start + length, device=self.slot_positions.device)
        # torch.cat copies, so the view keeps the keys the store below overwrites.
        view = KeyValueView(
            torch.cat((self.keys, keys), dim=POSITION_AXIS),
            torch.cat((self.values, values), dim=POSITION_AXIS),
            torch.cat((self.slot_positions, new_positions)),
            LAYOUT_RING,
        )
        kept = min(length, self.window_size)
        self.store(new_positions[-kept:], keys[:, :, -kept:], values[:, :, -kept:])
        return view

    def write_at(self, position: torch.Tensor, keys: torch.Tensor, values: torch.Tensor) -> KeyValueView:
        """Static decode step: stores one token in slot `position % window_size` and returns the whole ring.
        Capture-safe: the slot is computed on the device, and no Python value depends on it."""
        self.store(position, keys, values)
        return KeyValueView(self.keys, self.values, self.slot_positions, LAYOUT_RING)

    def newest_position(self) -> int:
        """The newest position the ring holds, EMPTY_SLOT_POSITION while it is empty. It reads the value back from the
        device, so it is for the eager checks before a dynamic pass, never for a captured step."""
        return int(self.slot_positions.max().item())

    def store(self, positions: torch.Tensor, keys: torch.Tensor, values: torch.Tensor) -> None:
        """Writes the keys and values of at most window_size consecutive positions into their slots. Consecutive
        positions fall in different slots, so no two writes land on the same one."""
        slots = torch.remainder(positions, self.window_size)
        self.keys.index_copy_(POSITION_AXIS, slots, keys)
        self.values.index_copy_(POSITION_AXIS, slots, values)
        self.slot_positions.index_copy_(SLOT_AXIS, slots, positions)
