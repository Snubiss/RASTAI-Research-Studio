"""compile_model: a validated ModelSpec → a CompiledModel of plain torch modules (layout python.md section 2.2).

The steps: stamp out the block instances and put the nodes in graph order (graph_order.py), find each node's op
module class (RRS-M0001 for one with no implementation), build each op module from its attributes, apply each node's
train mode, and give each tied unembedding the embedding's weight. The parameters start as zeros; `init_weights` (a
fresh design) or `bind_weights` (weights from safetensors files) fills them.

On the meta device (`META_DEVICE`, what load_model compiles on) the modules hold no memory at all: bind_weights assigns
the loaded tensors in their place and CompiledModel.prepare builds the tables on the real device (loading.py).

The spec must come through `rastai_formats.load_model_spec`, the one validation (contracts 2.4 rule 10): this file
checks nothing a validated spec already guarantees.
"""

import torch
from rastai_formats.generated.model import GraphNode, ModelSpec
from rastai_plugin.catalog.generated import RRS_E2005, RRS_E2006

from rastai_models.blocks.embedding import Embedding
from rastai_models.blocks.op_module import OpModule
from rastai_models.blocks.unembed import Unembed
from rastai_models.compiler.compiled_model import CompiledModel
from rastai_models.compiler.graph_order import expand_blocks, order_graph
from rastai_models.compiler.op_table import find_op_module_class
from rastai_models.compiler.train_modes import apply_train_modes
from rastai_models.errors import ModelError

# The device a model is built on when its weights come from files: shapes and dtypes only, no memory.
META_DEVICE = "meta"


def compile_model(spec: ModelSpec, device: str | torch.device, dtype: torch.dtype) -> CompiledModel:
    """The design `spec` as a CompiledModel on `device`, its parameters in `dtype` and set to zero."""
    # Looked up before ordering, so a node with no implementation is reported as RRS-M0001 even when it sits on a
    # loop (only an `rnn` node, which has none yet, may close one). Block instances are looked up through the nodes
    # they stamp: `block` itself is never an op module.
    expanded = expand_blocks(spec)
    op_classes = {node.node_id: find_op_module_class(node) for node in expanded.nodes}
    graph_steps = order_graph(spec)
    op_modules = [build_op_module(step.node, op_classes[step.node.node_id], device, dtype) for step in graph_steps]
    model = CompiledModel(spec, graph_steps, op_modules)
    check_unique_names(model)
    apply_train_modes(model)
    bind_tied_unembeds(model)
    return model


def bind_tied_unembeds(model: CompiledModel) -> None:
    """Gives each tied unembedding the weight of the one embedding whose weight has its shape [vocab_size,
    hidden_size]. Contracts 5.3 says only that a tied weight is "the embedding's", so a tie is bound only when exactly
    one embedding can be meant: none, or two of that shape, is refused at compile with RRS-E2006, never left for the
    first pass to find. bind_weights calls this again after it assigns new parameters, because a tied op holds the
    embedding's Parameter object, not its name."""
    embeddings = [
        (step.node.node_id, op_module)
        for step, op_module in zip(model.graph_steps, model.op_modules, strict=True)
        if isinstance(op_module, Embedding)
    ]
    for step, op_module in zip(model.graph_steps, model.op_modules, strict=True):
        if not isinstance(op_module, Unembed) or not op_module.is_tied:
            continue
        wanted_shape = (op_module.vocab_size, op_module.hidden_size)
        matches = [(path, embedding) for path, embedding in embeddings if tuple(embedding.weight.shape) == wanted_shape]
        if len(matches) != 1:
            raise tie_error(step.node.node_id, wanted_shape, [path for path, _embedding in matches])
        op_module.bind_tied_weight(matches[0][1].weight)


def tie_error(unembed_path: str, wanted_shape: tuple[int, int], matching_paths: list[str]) -> ModelError:
    expected = f"a tie to exactly one embedding of shape [{wanted_shape[0]}, {wanted_shape[1]}]"
    if matching_paths:
        found = f"{len(matching_paths)} embeddings of that shape ({', '.join(matching_paths)})"
    else:
        found = "no embedding of that shape"
    message = f"tied true on {unembed_path} isn't {expected}: the design has {found}. Untie it or fix the sizes."
    return ModelError(RRS_E2006, message)


def check_unique_names(model: CompiledModel) -> None:
    """Every parameter name (`<path>.<parameter>`) and every observation point name names one thing (RRS-E2005).
    Both add a dotted suffix to a node path, so unique paths aren't enough: a top-level node `layers.0.attn.query_norm`
    and the query norm inside a stamped attention would share `layers.0.attn.query_norm.weight`, and weight files and
    hooks are keyed by those names."""
    parameter_names = []
    for step, op_module in zip(model.graph_steps, model.op_modules, strict=True):
        for name, _parameter in op_module.named_parameters():
            parameter_names.append(f"{step.node.node_id}.{name}")
    refuse_repeated(parameter_names, "parameter")
    refuse_repeated(model.point_names(), "observation point")


def refuse_repeated(names: list[str], kind: str) -> None:
    seen = set()
    for name in names:
        if name in seen:
            message = (
                f"The {kind} name {name} is used more than once: a node id with dots names the same {kind} as "
                "another node's. Rename one of the nodes."
            )
            raise ModelError(RRS_E2005, message)
        seen.add(name)


def build_op_module(
    node: GraphNode, op_class: type[OpModule], device: str | torch.device, dtype: torch.dtype
) -> OpModule:
    """The op module of `node`. Its node path is set here, so the module can name its sibling observation points."""
    op_module = op_class(node.attributes or {}, device, dtype)
    op_module.node_path = node.node_id
    return op_module
