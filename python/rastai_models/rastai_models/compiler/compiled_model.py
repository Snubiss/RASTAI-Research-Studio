"""CompiledModel: a ModelSpec as one torch module that runs its graph steps in order (layout python.md section 2.2).

The op modules sit in a ModuleList in graph order rather than under their node ids, because a node id is any string
(contracts 5.2) and torch refuses a module name with a dot in it. Their parameters are named by graph path instead,
`<node_id>.<name>` (`graph_parameters`), which is the name weight files use.

The model's input is one sequence, [batch, length]; each input map entry hands the positions in its range to its
encoder node (contracts 5.2). Each node's output is an observation point named by the node's id (observation.py): the
hook in the pass's ForwardContext sees every point in graph order and may edit the tensor the graph goes on with. An op
with extra outputs (attention's head outputs and patterns) passes its sibling points to the hook inside its own forward,
before the node's point. A node's `observe` covers only its own output; its sibling points are emitted whenever the
pass has a hook. A pass with KV caches in its context checks and updates them around the graph (caches/). Block
instances are stamped out by graph_order.py, so a step's node id is its path (`blocks.3.attention`) and the head an
output names may be a block instance's last copy (`head_path`). `prepare` builds each op's per-device tables, which a
model compiled on the meta device lacks until then (loading.py). The decoder-only `final_norm` and `unembed` of the
layout's interface, and the context's `last_position_only` and `unembed_output`, join with their first reader, the
static decode step (M3); placement is applied by apply_placement (M6) from the spec's `placement{}` field, which
Python never plans (contracts 2.4 rule 10).
"""

from dataclasses import replace

import torch
from rastai_formats.generated.model import GraphNode, ModelSpec
from torch import nn

from rastai_models.blocks.attention import check_static_step
from rastai_models.blocks.op_module import OpModule
from rastai_models.compiler.graph_order import GraphStep, StepInput, output_path
from rastai_models.forward_context import ForwardContext
from rastai_models.model_traits import model_traits_of

# The device type whose index-less name means "the current device", which torch reads anew at each allocation.
CUDA_DEVICE_TYPE = "cuda"


class CompiledModel(nn.Module):
    """The compiled graph. `forward` runs every step in order and returns the output of the first head."""

    def __init__(self, spec: ModelSpec, graph_steps: list[GraphStep], op_modules: list[OpModule]) -> None:
        super().__init__()
        self.spec = spec
        self.traits = model_traits_of(spec)
        self.graph_steps = graph_steps
        self.op_modules = nn.ModuleList(op_modules)
        # The path of the node whose output `forward` returns: the first head, or its block instance's last copy.
        self.head_path = output_path(spec, spec.outputs[0].graph_node)

    def forward(self, input_sequence: torch.Tensor, *, context: ForwardContext | None = None) -> torch.Tensor:
        outputs = self.run_steps(input_sequence, context=context)
        # TextCNN has one head. Designs with several (a reward head beside the logits) choose theirs in M5.
        return outputs[self.head_path]

    def run_steps(
        self, input_sequence: torch.Tensor, *, context: ForwardContext | None = None
    ) -> dict[str, torch.Tensor]:
        """Every graph node's output by node id. With a hook in `context`, each observed output goes through it before
        the graph's later steps read it, so an edit at a point reaches every node after it. A pass without a context
        runs the default one (SDPA, nothing captured, no hook).

        The pass gets its own empty `pass_tables`, so tables never carry over from an earlier pass that used the same
        context; the copy shares everything else (the caches, the hook, the auxiliary loss list).

        With caches (caches/cache_set.py has the rules): a dynamic pass is checked for room before any layer writes and
        advances the set by its token count once every layer has written; a static step marks the set as waiting for
        the session's advance. Every check runs before the graph, so a refused pass leaves the set as it was; any
        exception inside the graph marks the set broken, because some rings may already hold the pass's keys."""
        if context is None:
            context = ForwardContext()
        context = replace(context, pass_tables={})
        caches = context.caches
        is_dynamic = context.decode_position is None
        # The model's input is one token sequence, [batch, length], so its length is the pass's token count.
        token_count = input_sequence.shape[1]
        check_static_step(context, token_count)
        if caches is not None:
            caches.check_usable()
            if is_dynamic:
                caches.check_room(token_count)
        try:
            outputs = self._run_graph(input_sequence, context)
        except BaseException:
            if caches is not None:
                caches.broken = True
            raise
        if caches is not None and is_dynamic:
            caches.advance(token_count)
        elif caches is not None:
            caches.static_steps_pending = True
        return outputs

    def _run_graph(self, input_sequence: torch.Tensor, context: ForwardContext) -> dict[str, torch.Tensor]:
        """The step loop of run_steps. Private: it applies none of the cache rules, so a caller goes through
        run_steps (or forward)."""
        outputs: dict[str, torch.Tensor] = {}
        for step, op_module in zip(self.graph_steps, self.op_modules, strict=True):
            step_inputs = [read_step_input(source, input_sequence, outputs) for source in step.inputs]
            output = op_module(*step_inputs, context=context)
            if is_observed(step.node) and context.hook is not None:
                output = context.hook.at_point(step.node.node_id, output)
            outputs[step.node.node_id] = output
        return outputs

    def prepare(self, device: str | torch.device) -> None:
        """Builds every op's per-device tables (the RoPE inverse frequencies, the embedding scale) on `device`: after
        bind_weights filled a model compiled on the meta device, and before any graph capture, which may not copy
        from the CPU. Raises ValueError when a parameter or buffer is still on the meta device afterwards (its
        weights were never bound) or on another device than `device` (it was bound to another one): a pass would
        otherwise fail later, inside a kernel, with a message that names no tensor."""
        # Resolved first, so the tables are built on the one device every tensor is then checked against.
        wanted = resolve_device(device)
        for op_module in self.op_modules:
            op_module.prepare(wanted)
        tensors = list(self.named_parameters()) + list(self.named_buffers())
        left_on_meta = [name for name, tensor in tensors if tensor.is_meta]
        if left_on_meta:
            raise ValueError(f"{left_on_meta[:3]} are still on the meta device; bind the weights before prepare")
        elsewhere = [
            f"{name} on {tensor.device}" for name, tensor in tensors if not is_on_device(tensor.device, wanted)
        ]
        if elsewhere:
            raise ValueError(f"{elsewhere[:3]} aren't on {wanted}; bind the weights to the device prepare is given")

    def point_names(self) -> list[str]:
        """The observation points a pass can emit, in graph order. A node's sibling points come first, in the order its
        op emits them, and its own point last: the order the hook sees them in. The sibling points are listed whether
        or not the node is observed, and some passes emit only some of them (layout 2.2)."""
        names: list[str] = []
        for step, op_module in zip(self.graph_steps, self.op_modules, strict=True):
            names.extend(f"{step.node.node_id}.{output}" for output in op_module.sibling_points())
            if is_observed(step.node):
                names.append(step.node.node_id)
        return names

    def graph_parameters(self) -> dict[str, nn.Parameter]:
        """Every parameter by its graph path, `<node_id>.<name>`, in graph order."""
        parameters = {}
        for step, op_module in zip(self.graph_steps, self.op_modules, strict=True):
            for name, parameter in op_module.named_parameters():
                parameters[f"{step.node.node_id}.{name}"] = parameter
        return parameters


def is_observed(node: GraphNode) -> bool:
    """Whether a node's output is an observation point. The spec's `observe` is true by default (contracts 5.2), so
    only an explicit false takes a node out."""
    return node.observe is not False


def read_step_input(source: StepInput, input_sequence: torch.Tensor, outputs: dict[str, torch.Tensor]) -> torch.Tensor:
    if source.from_node is not None:
        return outputs[source.from_node]
    # Positions are the second axis of a [batch, length] sequence. A sequence shorter than the design's
    # sequence_length gives the range what it has, as slicing does; TextCNN pools over whatever length arrives.
    span = source.input_range
    return input_sequence[:, span.start : span.end]


def resolve_device(device: str | torch.device) -> torch.device:
    """`cuda` without an index becomes the current CUDA device, `cuda:<index>`: otherwise a model bound to `cuda:1`
    and prepared for `cuda` would get its tables on the current device and pass the check. Other devices are kept as
    given, so a CPU or meta device never calls into CUDA."""
    wanted = torch.device(device)
    if wanted.type == CUDA_DEVICE_TYPE and wanted.index is None:
        return torch.device(CUDA_DEVICE_TYPE, current_cuda_index())
    return wanted


def current_cuda_index() -> int:
    return torch.cuda.current_device()


def is_on_device(tensor_device: torch.device, wanted: torch.device) -> bool:
    """Whether a tensor's device is `wanted`, a device resolve_device gave. Only an index-less device that isn't CUDA
    (`cpu`, `mps`) matches any index of its type."""
    if tensor_device.type != wanted.type:
        return False
    return wanted.index is None or tensor_device.index == wanted.index
