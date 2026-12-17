"""The attention op (op `attention`, contracts 5.3): one sequence's causal self-attention with its own projections.

The variants are `mha` (one key and value head per query head), `gqa` (fewer key and value heads, shared by groups of
query heads) and `sliding` (each query sees only the last `window` positions). Queries and keys can be RMS-normalized
per head (`qk_norm`) and rotated by rotary embedding (`rope`). The op holds four projections without biases, so its
input and output have the same shape.

Observation (layout 2.2): the head outputs (before the output projection) are a point `<node path>.head_outputs`; under
full capture the attention pattern is `<node path>.attention_pattern`, and under last-token capture the newest query's
pattern is `<node path>.last_token_attention`. The points are emitted only when the pass has a hook.

A standalone call (no ForwardContext) runs the eager kernel with its matmuls written out, which is what the golden
FLOP counts describe (fixtures/ops/README.md).

With KV caches in the context (caches/), the layer stores its keys and values in its own cache, after RoPE, and
attends over what the cache returns; the mask comes from the position of each key, so a ring's slot order doesn't
matter (layout 2.3). The RoPE cos and sin and the mask are built once per pass and shared by the layers that need the
same ones (ForwardContext.pass_tables). Where the mask would only say "causal", SDPA is asked for its own causal mask
instead (`is_causal`), and a single new query that may see every key gets no mask at all.
"""

import math

import torch
from rastai_formats.generated.model import attention_attributes_from_json
from torch.nn import functional

from rastai_models.attention_kernel import (
    KERNEL_EAGER,
    apply_attention_weights,
    eager_attention_weights,
    run_attention,
    select_attention_kernel,
)
from rastai_models.blocks.norms import RmsNorm
from rastai_models.blocks.op_module import OpModule, fill_uniform, new_parameter
from rastai_models.blocks.rope import apply_rope, rope_frequencies, rotary_angles
from rastai_models.caches.kv_cache import LAYOUT_PREFIX, KeyValueView
from rastai_models.forward_context import ForwardContext
from rastai_models.observation import (
    ATTENTION_PATTERN_OUTPUT,
    ATTENTION_SIBLING_OUTPUTS,
    CAPTURE_FULL_ATTENTION,
    CAPTURE_LAST_TOKEN_ATTENTION,
    CAPTURE_NO_ATTENTION,
    HEAD_OUTPUTS_OUTPUT,
    LAST_TOKEN_ATTENTION_OUTPUT,
)

VARIANT_SLIDING = "sliding"
# Whether queries and keys are normalized per head when the settings leave it out.
DEFAULT_QK_NORM = False
DEFAULT_QK_NORM_SCALE_OFFSET = False
# The attributes of the query and key RMS norms: their width (head_dim) and whether their scale is an offset from one.
QK_NORM_SIZE_KEY = "size"
QK_NORM_SCALE_OFFSET_KEY = "scale_offset"
# The first entry of the keys of the tables the layers share within one pass (ForwardContext.pass_tables).
ROTARY_TABLE = "rotary"
MASK_TABLE = "mask"
POSITIONS_TABLE = "positions"


class Attention(OpModule):
    """Projections `query_weight` [head_count × head_dim, hidden_size], `key_weight` and `value_weight`
    [kv_head_count × head_dim, hidden_size], and `output_weight` [hidden_size, head_count × head_dim]. With `qk_norm`
    it also has `query_norm` and `key_norm`, RMS norms of head_dim, whose scale is an offset from one with
    `qk_norm_scale_offset` (Gemma 3). `score_scale` multiplies the scores; None is 1/√head_dim."""

    def __init__(self, attributes: dict, device: str | torch.device, dtype: torch.dtype) -> None:
        super().__init__()
        parsed = attention_attributes_from_json(attributes)
        self.head_count = parsed.head_count
        self.kv_head_count = parsed.head_count if parsed.kv_head_count is None else parsed.kv_head_count
        self.head_dim = parsed.head_dim
        # Only a sliding layer has a window; the others attend to every earlier position.
        self.window = parsed.window if parsed.variant == VARIANT_SLIDING else None
        query_width = self.head_count * self.head_dim
        key_value_width = self.kv_head_count * self.head_dim
        hidden_size = parsed.hidden_size
        self.query_weight = new_parameter((query_width, hidden_size), device, dtype)
        self.key_weight = new_parameter((key_value_width, hidden_size), device, dtype)
        self.value_weight = new_parameter((key_value_width, hidden_size), device, dtype)
        self.output_weight = new_parameter((hidden_size, query_width), device, dtype)
        has_qk_norm = DEFAULT_QK_NORM if parsed.qk_norm is None else parsed.qk_norm
        self.query_norm = None
        self.key_norm = None
        if has_qk_norm:
            norm_attributes = qk_norm_attributes(self.head_dim, parsed.qk_norm_scale_offset)
            self.query_norm = RmsNorm(norm_attributes, device, dtype)
            self.key_norm = RmsNorm(norm_attributes, device, dtype)
        self.score_scale = parsed.score_scale
        self.has_rope = parsed.rope is not None
        # Layers with equal settings and head size have equal RoPE tables, so the settings name the shared table.
        self.rope_settings = parsed.rope
        self.attention_factor = 1.0
        if parsed.rope is not None:
            inverse_frequencies, self.attention_factor = rope_frequencies(parsed.rope, self.head_dim)
            # The float32 table the buffer is copied from. Casting the module must not round the table, so _apply
            # restores it from here (rope.py: the frequencies are float32).
            self.inverse_frequency_master = inverse_frequencies
            # A buffer, so the table moves with the module. It is not a parameter, so it is neither trained nor counted.
            self.register_buffer("inverse_frequencies", inverse_frequencies.to(device), persistent=False)

    def _apply(self, function, recurse: bool = True):
        """Module.to(dtype) and .half() cast every floating buffer, which would round the inverse frequencies. They stay
        float32 on the module's device: only the device follows the module."""
        module = super()._apply(function, recurse)
        if self.has_rope:
            self.inverse_frequencies = self.inverse_frequency_master.to(self.inverse_frequencies.device)
        return module

    def prepare(self, device: str | torch.device) -> None:
        """The inverse frequencies on `device`, from the float32 master (a meta-built layer has a meta buffer)."""
        if self.has_rope:
            self.inverse_frequencies = self.inverse_frequency_master.to(device)

    def forward(self, hidden: torch.Tensor, context: ForwardContext | None = None) -> torch.Tensor:
        batch_size, length, _ = hidden.shape
        check_static_step(context, length)
        queries = split_heads(functional.linear(hidden, self.query_weight), self.head_dim)
        keys = split_heads(functional.linear(hidden, self.key_weight), self.head_dim)
        values = split_heads(functional.linear(hidden, self.value_weight), self.head_dim)
        if self.query_norm is not None:
            queries = self.query_norm(queries)
            keys = self.key_norm(keys)
        query_positions = pass_query_positions(context, length, hidden.device)
        if self.has_rope:
            queries, keys = self.rotate(queries, keys, query_positions, context)
        # Keys are stored after RoPE, so a stored key never needs its rotation again (layout 2.3).
        view = self.store_keys_and_values(keys, values, query_positions, context)
        mask, is_causal = self.pass_mask(query_positions, view, context, hidden.dtype)
        heads = self.attend(queries, view.keys, view.values, mask, is_causal, context)
        heads = self.observe_output(context, HEAD_OUTPUTS_OUTPUT, heads)
        merged = heads.transpose(1, 2).reshape(batch_size, length, self.head_count * self.head_dim)
        return functional.linear(merged, self.output_weight)

    def store_keys_and_values(
        self,
        keys: torch.Tensor,
        values: torch.Tensor,
        query_positions: torch.Tensor,
        context: ForwardContext | None,
    ) -> KeyValueView:
        """The keys and values the pass's queries attend over. Without caches, the pass's own; with them, what this
        layer's cache returns after storing the pass's: a dynamic write at the set's length, or a static write at the
        decode position."""
        caches = None if context is None else context.caches
        if caches is None:
            return KeyValueView(keys, values, query_positions, LAYOUT_PREFIX)
        cache = caches.cache_for(self.node_path)
        if context.decode_position is not None:
            return cache.write_at(context.decode_position, keys, values)
        return cache.write(caches.length, keys, values)

    def pass_mask(
        self,
        query_positions: torch.Tensor,
        view: KeyValueView,
        context: ForwardContext | None,
        dtype: torch.dtype,
    ) -> tuple[torch.Tensor | None, bool]:
        """The additive mask and whether SDPA masks causally by itself. No mask is needed when the keys are positions
        0 up to the newest query's and the layer has no window: one query may then see every key, and a pass from
        position 0 is plain causal, which SDPA does without a mask (not the eager kernel, which reads the mask). The
        choice doesn't depend on last-token capture, so turning the live panel on never changes which SDPA kernel
        computes the output: the newest query sees every key here, so its side pattern needs no mask either.
        Otherwise the mask is built from the positions, once per pass."""
        query_count = query_positions.shape[0]
        key_count = view.key_positions.shape[0]
        if self.window is None and view.layout == LAYOUT_PREFIX:
            if query_count == 1:
                return None, False
            kernel, _ = pass_kernel_and_capture(context)
            if query_count == key_count and kernel != KERNEL_EAGER:
                return None, True
        table_key = (MASK_TABLE, self.window, view.layout, query_count, key_count, dtype, query_positions.device)
        mask = read_pass_table(context, table_key)
        if mask is None:
            mask = position_mask(query_positions, view.key_positions, self.window, dtype)
            keep_pass_table(context, table_key, mask)
        return mask, False

    def attend(
        self,
        queries: torch.Tensor,
        keys: torch.Tensor,
        values: torch.Tensor,
        mask: torch.Tensor | None,
        is_causal: bool,
        context: ForwardContext | None,
    ) -> torch.Tensor:
        """The per-head attention outputs. Under full capture the eager kernel runs and its patterns are observed. Under
        last-token capture the newest query's pattern is observed whichever kernel runs: eager slices its own pattern,
        SDPA computes that row on the side, after its output (which never needed it)."""
        kernel, capture = pass_kernel_and_capture(context)
        if kernel == KERNEL_EAGER:
            weights = eager_attention_weights(queries, keys, mask, self.score_scale)
            if capture == CAPTURE_FULL_ATTENTION:
                weights = self.observe_output(context, ATTENTION_PATTERN_OUTPUT, weights)
            elif capture == CAPTURE_LAST_TOKEN_ATTENTION:
                # The eager pattern already has every row, so the newest query's row is a slice, not a second pass.
                self.observe_output(context, LAST_TOKEN_ATTENTION_OUTPUT, weights[:, :, -1:])
            return apply_attention_weights(weights, values)
        heads = run_attention(queries, keys, values, kernel, mask, is_causal, self.score_scale)
        if capture == CAPTURE_LAST_TOKEN_ATTENTION:
            # The side pattern is for the observer only: the output above was already computed without it.
            last_mask = None if mask is None else mask[:, :, -1:, :]
            last_pattern = eager_attention_weights(queries[:, :, -1:], keys, last_mask, self.score_scale)
            self.observe_output(context, LAST_TOKEN_ATTENTION_OUTPUT, last_pattern)
        return heads

    def rotate(
        self,
        queries: torch.Tensor,
        keys: torch.Tensor,
        positions: torch.Tensor,
        context: ForwardContext | None,
    ) -> tuple[torch.Tensor, torch.Tensor]:
        cosine, sine = self.rotary_table(positions, queries.dtype, context)
        return apply_rope(queries, cosine, sine), apply_rope(keys, cosine, sine)

    def rotary_table(
        self, positions: torch.Tensor, dtype: torch.dtype, context: ForwardContext | None
    ) -> tuple[torch.Tensor, torch.Tensor]:
        """The cos and sin of the pass's positions, built by the first layer with these RoPE settings and shared by
        the others."""
        table_key = (ROTARY_TABLE, self.rope_settings, self.head_dim, positions.shape[0], dtype, positions.device)
        table = read_pass_table(context, table_key)
        if table is None:
            table = rotary_angles(positions, self.inverse_frequencies, self.attention_factor, dtype)
            keep_pass_table(context, table_key, table)
        return table

    def sibling_points(self) -> tuple[str, ...]:
        return ATTENTION_SIBLING_OUTPUTS

    def init_parameters(self, generator: torch.Generator) -> None:
        # Each projection starts as torch.nn.Linear does: uniform in ±1/sqrt(its input size).
        for weight in (self.query_weight, self.key_weight, self.value_weight, self.output_weight):
            fill_uniform(weight, 1.0 / math.sqrt(weight.shape[1]), generator)
        if self.query_norm is not None:
            self.query_norm.init_parameters(generator)
            self.key_norm.init_parameters(generator)


def qk_norm_attributes(head_dim: int, scale_offset: bool | None) -> dict:
    """The rms_norm attributes of the query and key norms: head_dim wide, the scale an offset from one when the
    attention op says so."""
    offset = DEFAULT_QK_NORM_SCALE_OFFSET if scale_offset is None else scale_offset
    return {QK_NORM_SIZE_KEY: head_dim, QK_NORM_SCALE_OFFSET_KEY: offset}


def pass_kernel_and_capture(context: ForwardContext | None) -> tuple[str, str]:
    """The kernel and capture mode of one attention call. A standalone call has no pass: eager, nothing captured."""
    if context is None:
        return KERNEL_EAGER, CAPTURE_NO_ATTENTION
    kernel = select_attention_kernel(context.attention_kernel, context.attention_capture)
    return kernel, context.attention_capture


def split_heads(projected: torch.Tensor, head_dim: int) -> torch.Tensor:
    """[batch, length, heads × head_dim] to [batch, heads, length, head_dim]."""
    batch_size, length, width = projected.shape
    return projected.reshape(batch_size, length, width // head_dim, head_dim).transpose(1, 2)


def attention_mask(length: int, window: int | None, device: torch.device, dtype: torch.dtype) -> torch.Tensor:
    """The additive mask of one pass over its own tokens, [1, 1, length, length]: zero where a query may look at a
    key, negative infinity where it may not. A query sees itself and the positions before it, and at most `window`
    positions when sliding."""
    positions = torch.arange(length, device=device)
    return position_mask(positions, positions, window, dtype)


def position_mask(
    query_positions: torch.Tensor, key_positions: torch.Tensor, window: int | None, dtype: torch.dtype
) -> torch.Tensor:
    """The additive mask [1, 1, queries, keys] from each query's and each key's position, so it holds for keys in any
    order: a ring's slots, a whole preallocated cache. A key after the query (an unwritten slot included) is hidden,
    and so is one `window` or more positions back. Capture-safe: tensor ops only."""
    allowed = key_positions[None, :] <= query_positions[:, None]
    if window is not None:
        allowed = allowed & (key_positions[None, :] > query_positions[:, None] - window)
    zeros = torch.zeros(allowed.shape, dtype=dtype, device=query_positions.device)
    return zeros.masked_fill(~allowed, float("-inf"))[None, None]


def pass_query_positions(context: ForwardContext | None, length: int, device: torch.device) -> torch.Tensor:
    """The positions of the pass's tokens on `device`, the layer's own: the decode position of a static step, or
    `length` positions from where the caches end (0 without caches). Built once per device and pass, so a layer placed
    on another device (M6) gets its own copy and the tables built from it stay on that device."""
    table_key = (POSITIONS_TABLE, length, device)
    positions = read_pass_table(context, table_key)
    if positions is not None:
        return positions
    if context is not None and context.decode_position is not None:
        positions = context.decode_position.to(device)
    else:
        start = 0 if context is None or context.caches is None else context.caches.length
        positions = torch.arange(start, start + length, device=device)
    keep_pass_table(context, table_key, positions)
    return positions


def check_static_step(context: ForwardContext | None, length: int) -> None:
    """A static decode step stores one token in the caches. Anything else is a bug in the caller."""
    if context is None or context.decode_position is None:
        return
    if context.caches is None or length != 1:
        raise ValueError(f"a static decode step needs caches and exactly one token; this pass has {length}")


def read_pass_table(context: ForwardContext | None, table_key: tuple) -> object | None:
    """A table an earlier layer of this pass built, or None. A standalone call has no pass to share with."""
    if context is None:
        return None
    return context.pass_tables.get(table_key)


def keep_pass_table(context: ForwardContext | None, table_key: tuple, table: object) -> None:
    if context is not None:
        context.pass_tables[table_key] = table
