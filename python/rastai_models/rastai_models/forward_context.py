"""ForwardContext: the per-pass inputs that every op module reads (layout python.md section 2.2).

One pass of the model takes one context, or none for a plain forward. The context says which attention kernel runs,
how much attention is captured, which hook sees the points, and which outputs the caller wants. It is plain data: the
caller builds it for each pass and the model reads it, never keeps it.

A pass with `caches` reads and writes the KV caches (caches/): a dynamic pass stores its tokens after the ones the
caches hold, and a static decode step (`decode_position`) stores one token at that position.

`pass_tables` is the pass's own scratch: the attention layers build the RoPE cos and sin and the mask once per pass
and share them there, instead of each layer building its own. CompiledModel.run_steps gives every pass an empty one,
so a caller never sets it.
"""

from dataclasses import dataclass, field
from typing import TYPE_CHECKING

import torch

from rastai_models.attention_kernel import KERNEL_SDPA
from rastai_models.observation import CAPTURE_NO_ATTENTION, PointHook

if TYPE_CHECKING:
    # Only for the annotation: the cache set reads the compiled model, which imports this module.
    from rastai_models.caches.cache_set import CacheSet


@dataclass
class ForwardContext:
    # The session's KV caches (build_caches). None: the pass attends over its own tokens only and stores nothing.
    caches: "CacheSet | None" = None
    # A 1-element GPU tensor holding the position of a static decode step (layout 2.3); the pass then has one token
    # and needs caches. None for a prefill or a full-sequence pass.
    decode_position: torch.Tensor | None = None
    # The attention kernel the caller asks for; select_attention_kernel may change it when attention is captured.
    attention_kernel: str = KERNEL_SDPA
    attention_capture: str = CAPTURE_NO_ATTENTION
    # Sees every observation point in graph order and returns the tensor the model continues with. None: no hook.
    hook: PointHook | None = None
    # The output head reads only the last position (decode and last-token readouts). Read by the decoder graph's
    # output with the static decode step (M3).
    last_position_only: bool = False
    # False: return the final normalized hidden state, not the logits (the fused logit lens). Read by the decoder
    # graph's output with the static decode step (M3).
    unembed_output: bool = True
    # Extra losses an op adds during the pass, such as the MoE load-balancing loss. The trainer adds them to the loss.
    auxiliary_losses: list[torch.Tensor] = field(default_factory=list)
    # Tables the attention layers share within one pass, by a key that names what each holds (blocks/attention.py).
    pass_tables: dict[tuple, object] = field(default_factory=dict)
