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

from rastai_models.blocks.embedding import Embedding
from rastai_models.blocks.op_module import OpModule
from rastai_models.blocks.unembed import Unembed
from rastai_models.compiler.compiled_model import CompiledModel
from rastai_models.compiler.graph_order import expand_blocks, order_graph
from rastai_models.compiler.op_table import find_op_module_class
from rastai_models.compiler.train_modes import apply_train_modes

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
    apply_train_modes(model)
    bind_tied_unembeds(model)
    return model


def bind_tied_unembeds(model: CompiledModel) -> None:
    """Gives each tied unembedding the weight of the first embedding, in graph order, whose weight has the
    unembedding's shape [vocab_size, hidden_size]. Without one, the unembedding stays unbound and a pass through it is
    RRS-M0005. bind_weights calls this again after it assigns new parameters, because a tied op holds the embedding's
    Parameter object, not its name."""
    embeddings = [op_module for op_module in model.op_modules if isinstance(op_module, Embedding)]
    for op_module in model.op_modules:
        if not isinstance(op_module, Unembed) or not op_module.is_tied:
            continue
        wanted_shape = (op_module.vocab_size, op_module.hidden_size)
        for embedding in embeddings:
            if tuple(embedding.weight.shape) == wanted_shape:
                op_module.bind_tied_weight(embedding.weight)
                break


def build_op_module(
    node: GraphNode, op_class: type[OpModule], device: str | torch.device, dtype: torch.dtype
) -> OpModule:
    """The op module of `node`. Its node path is set here, so the module can name its sibling observation points."""
    op_module = op_class(node.attributes or {}, device, dtype)
    op_module.node_path = node.node_id
    return op_module
