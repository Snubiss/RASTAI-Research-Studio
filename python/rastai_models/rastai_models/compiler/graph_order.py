"""The order a ModelSpec's graph nodes run in, after block instances are stamped out (layout python.md section 2.1).

The spec arrives validated by rastai-formats (`rastai_formats.load_model_spec`): every edge and input map entry names
a graph node, every input of a TextCNN op is fed exactly once (RRS-E2007), a loop needs an `rnn` node (RRS-E2003),
and every block instance names a block whose body holds no instances and has one output node (contracts 5.2). So this
file only expands the instances and puts the nodes in an order where each runs after everything that feeds it.

Block instances (op `block`, contracts 5.2). An instance stamps its block's body once, or `repeat` times. Each stamped
node gets a path, which is its node id from here on: `<instance id>.<body node id>` for an instance without `repeat`,
and `<instance id>.<copy>.<body node id>` for copy 0 to repeat - 1 when `repeat` is set, so a family's `blocks`
instance with `repeat` gives the standard points `blocks.<i>.attention_out` (contracts 5.3). Inside a copy, an input
of a body node that no body edge feeds takes the copy's input: the instance's own input for copy 0, the previous
copy's output after it. The instance stands for its last copy's output node, so an edge or an output head that names
the instance reads that node. A stamped node keeps its own `train_mode` and `observe`. What the two fields mean on the
instance itself (does freezing an instance freeze its body?) is the owner's open question, and validation writes each
field's default into every body node, so "the body node didn't say" can't be told from "it said train". Until the
owner decides, an instance whose `train_mode` isn't `train` or whose `observe` is false is refused with RRS-E2006
rather than compiled into something that silently ignores the setting.

Paths must name one node each: the KV caches are keyed by attention node path. A node id may hold a dot, so a
top-level node can collide with a stamped path (`blocks.0.attention` beside an instance `blocks`); validation doesn't
see the paths, so that is refused here with RRS-E2005, the code of an id used twice. Parameter and observation point
names, which add a dotted suffix to the path, are checked the same way once the modules exist (compile.py).

Ties in the order go to the node listed first, counting a stamped node at its instance's place and then in body order,
so one spec always gives one order.
"""

import heapq
from dataclasses import dataclass, replace

from rastai_formats.generated.model import GraphNode, InputSpan, ModelGraph, ModelSpec
from rastai_plugin.catalog.generated import RRS_E2005, RRS_E2006

from rastai_models.errors import ModelError

# An edge without `to_input` feeds input 0 (contracts 5.2).
DEFAULT_TO_INPUT = 0
# An input map entry feeds its encoder node's input 0 (contracts 5.2).
ENCODER_INPUT = 0
# The op of a block instance (contracts 5.2; BLOCK_OP in rastai-formats' model_blocks.rs).
BLOCK_OP = "block"
# The one op with two fixed inputs; every other op has one, and `concat` takes as many as are fed (contracts 5.3;
# fixed_input_count in rastai-formats' model_ops.rs).
TWO_INPUTS_OP = "residual_add"
TWO_INPUTS = 2
ONE_INPUT = 1
PATH_SEPARATOR = "."
# The values a block instance may hold until the owner decides what its train_mode and observe mean (contracts 5.2:
# `train` and true are the defaults validation writes).
INSTANCE_TRAIN_MODE = "train"
INSTANCE_OBSERVE = True


@dataclass(frozen=True)
class StepInput:
    """Where one input of a graph step comes from: the output of the graph node at path `from_node`, or, for an input
    map entry, the positions `input_range` of the model's input sequence. Exactly one of the two is set."""

    from_node: str | None = None
    input_range: InputSpan | None = None


@dataclass(frozen=True)
class GraphStep:
    """One graph node and its inputs in `to_input` order. The node's `node_id` is its path: a top-level node's own id,
    or a stamped body node's path."""

    node: GraphNode
    inputs: list[StepInput]


@dataclass
class ExpandedGraph:
    """The graph with every block instance replaced by its stamped nodes. `nodes` are in place order, each with its
    path as its node_id; `inputs_by_path` holds each node's inputs by input number."""

    nodes: list[GraphNode]
    inputs_by_path: dict[str, dict[int, StepInput]]


def order_graph(spec: ModelSpec) -> list[GraphStep]:
    """Every graph node of `spec`, block instances stamped out, as a step after the nodes that feed it."""
    expanded = expand_blocks(spec)
    steps = []
    for node in topological_order(expanded):
        numbered_inputs = expanded.inputs_by_path[node.node_id]
        steps.append(GraphStep(node=node, inputs=[numbered_inputs[number] for number in sorted(numbered_inputs)]))
    return steps


def output_path(spec: ModelSpec, node_id: str) -> str:
    """The path of the node whose output a top-level node id stands for: the node itself, or for a block instance
    the output node of its last copy."""
    for node in spec.graph.nodes:
        if node.node_id == node_id and node.op == BLOCK_OP:
            body = spec.blocks[node.block_ref]
            return copy_prefixes(node)[-1] + body_output_id(body)
    return node_id


def expand_blocks(spec: ModelSpec) -> ExpandedGraph:
    """The top-level nodes in file order, each block instance replaced by its copies' nodes."""
    instance_inputs: dict[str, StepInput] = {}
    inputs_by_path: dict[str, dict[int, StepInput]] = {}
    for node in spec.graph.nodes:
        if node.op != BLOCK_OP:
            inputs_by_path[node.node_id] = {}
    for entry in spec.inputs:
        feed_top_level(
            entry.encoder_node, ENCODER_INPUT, StepInput(input_range=entry.range), instance_inputs, inputs_by_path
        )
    for edge in spec.graph.edges or []:
        to_input = DEFAULT_TO_INPUT if edge.to_input is None else edge.to_input
        source = StepInput(from_node=output_path(spec, edge.from_node))
        feed_top_level(edge.to_node, to_input, source, instance_inputs, inputs_by_path)

    nodes: list[GraphNode] = []
    for node in spec.graph.nodes:
        if node.op == BLOCK_OP:
            check_instance_settings(node)
            body = spec.blocks[node.block_ref]
            stamp_instance(node, body, instance_inputs[node.node_id], nodes, inputs_by_path)
        else:
            nodes.append(node)
    check_unique_paths(nodes)
    return ExpandedGraph(nodes=nodes, inputs_by_path=inputs_by_path)


def feed_top_level(
    node_id: str,
    to_input: int,
    source: StepInput,
    instance_inputs: dict[str, StepInput],
    inputs_by_path: dict[str, dict[int, StepInput]],
) -> None:
    """Records that `source` feeds input `to_input` of the top-level node `node_id`. A block instance has one input
    (validation refuses any other), which its first copy hands to the body."""
    if node_id in inputs_by_path:
        inputs_by_path[node_id][to_input] = source
    else:
        instance_inputs[node_id] = source


def check_instance_settings(instance: GraphNode) -> None:
    """Refuses a `train_mode` or `observe` set on a block instance (RRS-E2006): neither is applied to the stamped
    nodes yet, and a setting that is silently ignored would train a layer the user froze."""
    if instance.train_mode not in (None, INSTANCE_TRAIN_MODE):
        message = (
            f"train_mode {instance.train_mode} on the block instance {instance.node_id} isn't train: a block "
            f"instance's train_mode isn't supported yet. Set train_mode on the nodes of block {instance.block_ref}."
        )
        raise ModelError(RRS_E2006, message)
    if instance.observe not in (None, INSTANCE_OBSERVE):
        message = (
            f"observe false on the block instance {instance.node_id} isn't true: a block instance's observe isn't "
            f"supported yet. Set observe on the nodes of block {instance.block_ref}."
        )
        raise ModelError(RRS_E2006, message)


def stamp_instance(
    instance: GraphNode,
    body: ModelGraph,
    instance_input: StepInput,
    nodes: list[GraphNode],
    inputs_by_path: dict[str, dict[int, StepInput]],
) -> None:
    """Appends the nodes of every copy of `body` to `nodes`. Each copy after the first reads the previous one's
    output."""
    copy_input = instance_input
    for prefix in copy_prefixes(instance):
        stamp_copy(prefix, body, copy_input, nodes, inputs_by_path)
        copy_input = StepInput(from_node=prefix + body_output_id(body))


def stamp_copy(
    prefix: str,
    body: ModelGraph,
    copy_input: StepInput,
    nodes: list[GraphNode],
    inputs_by_path: dict[str, dict[int, StepInput]],
) -> None:
    """One copy of `body` under `prefix`: its edges between the copy's own nodes, and `copy_input` at every input
    that no body edge feeds."""
    fed_inputs: dict[str, dict[int, StepInput]] = {prefix + node.node_id: {} for node in body.nodes}
    for edge in body.edges or []:
        to_input = DEFAULT_TO_INPUT if edge.to_input is None else edge.to_input
        fed_inputs[prefix + edge.to_node][to_input] = StepInput(from_node=prefix + edge.from_node)
    for body_node in body.nodes:
        path = prefix + body_node.node_id
        numbered_inputs = fed_inputs[path]
        for number in range(input_count(body_node.op, numbered_inputs)):
            if number not in numbered_inputs:
                numbered_inputs[number] = copy_input
        inputs_by_path[path] = numbered_inputs
        nodes.append(stamped_node(body_node, path))


def input_count(op: str, fed_inputs: dict[int, StepInput]) -> int:
    """How many inputs a body node has: its op's fixed count, or for `concat` as many as its edges reach (with no
    edge, the one input the block hands it)."""
    fixed_count = TWO_INPUTS if op == TWO_INPUTS_OP else ONE_INPUT
    if not fed_inputs:
        return fixed_count
    return max(fixed_count, max(fed_inputs) + 1)


def stamped_node(body_node: GraphNode, path: str) -> GraphNode:
    """`body_node` under its path, with its own train mode and observe."""
    return replace(body_node, node_id=path)


def copy_prefixes(instance: GraphNode) -> list[str]:
    """The path prefix of each copy an instance stamps, in order."""
    if instance.repeat is None:
        return [instance.node_id + PATH_SEPARATOR]
    return [f"{instance.node_id}{PATH_SEPARATOR}{copy}{PATH_SEPARATOR}" for copy in range(instance.repeat)]


def body_output_id(body: ModelGraph) -> str:
    """The id of the body's output: its one node that no body edge leaves (validation checks there is one)."""
    left_nodes = {edge.from_node for edge in body.edges or []}
    for node in body.nodes:
        if node.node_id not in left_nodes:
            return node.node_id
    raise ValueError("a block body has no output node; compile only a spec rastai_formats validated")


def check_unique_paths(nodes: list[GraphNode]) -> None:
    seen_paths = set()
    for node in nodes:
        if node.node_id in seen_paths:
            message = (
                f"Two graph nodes have the path {node.node_id}: a node id with dots names the same node as a block "
                "instance's stamped node. Rename one of them."
            )
            raise ModelError(RRS_E2005, message)
        seen_paths.add(node.node_id)


def topological_order(expanded: ExpandedGraph) -> list[GraphNode]:
    """Kahn's algorithm: a node is ready once every node feeding it has run. The ready nodes wait in a heap keyed
    by their place, so the earliest-placed ready node always runs next."""
    nodes = expanded.nodes
    place_by_path = {node.node_id: place for place, node in enumerate(nodes)}
    feeding_counts = [0] * len(nodes)
    fed_places: list[list[int]] = [[] for _ in nodes]
    for to_place, node in enumerate(nodes):
        # One count per input, so a node fed twice by one node (a residual add whose both inputs are a block's input)
        # waits for it once per input and is released by the same number of decrements.
        for source in expanded.inputs_by_path[node.node_id].values():
            if source.from_node is not None:
                feeding_counts[to_place] += 1
                fed_places[place_by_path[source.from_node]].append(to_place)

    ready = [place for place, count in enumerate(feeding_counts) if count == 0]
    heapq.heapify(ready)
    order = []
    while ready:
        place = heapq.heappop(ready)
        order.append(nodes[place])
        for fed_place in fed_places[place]:
            feeding_counts[fed_place] -= 1
            if feeding_counts[fed_place] == 0:
                heapq.heappush(ready, fed_place)

    if len(order) != len(nodes):
        # Only a loop leaves nodes behind. Validation lets a loop through only beside an `rnn` node, which has no
        # implementation yet, so reaching this means the spec skipped validation: a bug in the caller.
        left = [nodes[place].node_id for place, count in enumerate(feeding_counts) if count > 0]
        raise ValueError(f"the graph has a loop through {left}; compile only a spec rastai_formats validated")
    return order
