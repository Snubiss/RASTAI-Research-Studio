"""Block instances and `repeat` (compiler/graph_order.py, contracts 5.2): each stamped node gets a stable, unique path,
an unfed body input takes the copy's input, the copies chain, and a stamped model computes exactly what the same layers
written out by hand compute. Every spec goes through `rastai_formats.load_model_spec` first, as a worker's does.
"""

import copy
import json
from pathlib import Path

import pytest
import torch
from rastai_formats.generated.model import ModelSpec, model_spec_from_json
from rastai_models.compiler.graph_order import order_graph

import rastai_formats
from rastai_models import (
    ForwardContext,
    KeyValueCache,
    ModelError,
    PointHook,
    RingKeyValueCache,
    build_caches,
    compile_model,
    init_weights,
)

SEED = 11
DTYPE = torch.float64
BATCH_SIZE = 2
LENGTH = 8
VOCABULARY_SIZE = 32
MAX_LENGTH = 64
SLIDING_WINDOW = 4
DUPLICATE_PATH_CODE = "RRS-E2005"
VALUE_FORM_CODE = "RRS-E2006"
MODEL_FIXTURES = Path("documents") / "rastai.model" / "valid"


class RecordingHook(PointHook):
    def __init__(self) -> None:
        self.point_names: list[str] = []

    def at_point(self, point_name: str, tensor: torch.Tensor) -> torch.Tensor:
        self.point_names.append(point_name)
        return tensor


def read_document(fixtures_folder: Path, name: str) -> dict:
    return json.loads((fixtures_folder / MODEL_FIXTURES / name).read_text(encoding="utf-8"))


def validated(document: dict) -> ModelSpec:
    return model_spec_from_json(json.loads(rastai_formats.load_model_spec(json.dumps(document).encode())))


def tokens() -> torch.Tensor:
    generator = torch.Generator().manual_seed(SEED)
    return torch.randint(0, VOCABULARY_SIZE, (BATCH_SIZE, LENGTH), generator=generator)


def flattened(document: dict) -> dict:
    """The same model with the block instance `layers` written out by hand: every body node at its stamped path,
    the residual add's unfed input 0 fed by the layer's input."""
    flat = copy.deepcopy(document)
    instance = next(node for node in flat["graph"]["nodes"] if node["op"] == "block")
    body = flat["blocks"].pop(instance["block_ref"])
    del flat["blocks"]
    nodes = []
    edges = []
    stream = "embed"
    for copy_index in range(instance["repeat"]):
        prefix = f"{instance['node_id']}.{copy_index}."
        for body_node in body["nodes"]:
            nodes.append({**body_node, "node_id": prefix + body_node["node_id"]})
        for body_edge in body["edges"]:
            edges.append(
                {**body_edge, "from_node": prefix + body_edge["from_node"], "to_node": prefix + body_edge["to_node"]}
            )
        edges.append({"from_node": stream, "to_node": prefix + "norm", "to_input": 0})
        edges.append({"from_node": stream, "to_node": prefix + "residual", "to_input": 0})
        stream = prefix + "residual"
    top_nodes = flat["graph"]["nodes"]
    flat["graph"]["nodes"] = [top_nodes[0], *nodes, *top_nodes[2:]]
    flat["graph"]["edges"] = [
        {"from_node": stream, "to_node": "final_norm", "to_input": 0},
        {"from_node": "final_norm", "to_node": "head", "to_input": 0},
        *edges,
    ]
    return flat


def test_repeat_gives_each_copy_its_own_paths(fixtures_folder) -> None:
    spec = validated(read_document(fixtures_folder, "block_residual.rrsmodel"))
    paths = [step.node.node_id for step in order_graph(spec)]
    assert paths == [
        "embed",
        "layers.0.norm",
        "layers.0.attn",
        "layers.0.residual",
        "layers.1.norm",
        "layers.1.attn",
        "layers.1.residual",
        "final_norm",
        "head",
    ]


def test_an_unfed_body_input_takes_the_copy_input(fixtures_folder) -> None:
    """The residual add's input 0 has no body edge: copy 0 reads the instance's input, copy 1 the output of copy 0.
    The instance stands for the last copy's output."""
    spec = validated(read_document(fixtures_folder, "block_residual.rrsmodel"))
    inputs = {step.node.node_id: [source.from_node for source in step.inputs] for step in order_graph(spec)}
    assert inputs["layers.0.norm"] == ["embed"]
    assert inputs["layers.0.residual"] == ["embed", "layers.0.attn"]
    assert inputs["layers.1.norm"] == ["layers.0.residual"]
    assert inputs["layers.1.residual"] == ["layers.0.residual", "layers.1.attn"]
    assert inputs["final_norm"] == ["layers.1.residual"]


def test_a_stamped_model_equals_the_layers_written_out(fixtures_folder) -> None:
    """Same parameters by path, same seeded values, same logits: the expansion is the flat graph."""
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    stamped = compile_model(validated(document), "cpu", DTYPE)
    written_out = compile_model(validated(flattened(document)), "cpu", DTYPE)
    init_weights(stamped, SEED)
    init_weights(written_out, SEED)
    assert list(stamped.graph_parameters()) == list(written_out.graph_parameters())
    for name, parameter in stamped.graph_parameters().items():
        assert torch.equal(parameter, written_out.graph_parameters()[name]), name
    with torch.inference_mode():
        assert torch.equal(stamped(tokens()), written_out(tokens()))


def test_an_instance_without_repeat_is_one_copy_under_its_id(fixtures_folder) -> None:
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    del document["graph"]["nodes"][1]["repeat"]
    paths = [step.node.node_id for step in order_graph(validated(document))]
    assert paths[1:4] == ["layers.norm", "layers.attn", "layers.residual"]


def test_points_and_parameters_use_the_stamped_paths(fixtures_folder) -> None:
    model = compile_model(validated(read_document(fixtures_folder, "block_residual.rrsmodel")), "cpu", DTYPE)
    init_weights(model, SEED)
    hook = RecordingHook()
    with torch.inference_mode():
        model(tokens(), context=ForwardContext(hook=hook))
    assert "layers.1.attn.head_outputs" in hook.point_names
    assert "layers.1.residual" in hook.point_names
    assert hook.point_names == [name for name in model.point_names() if name in hook.point_names]
    assert "layers.0.attn.query_weight" in model.graph_parameters()


def test_an_output_head_may_name_an_instance(fixtures_folder) -> None:
    """The instance stands for its last copy's output node, for the heads too."""
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    document["outputs"] = [{"name": "hidden", "graph_node": "layers"}]
    model = compile_model(validated(document), "cpu", DTYPE)
    assert model.head_path == "layers.1.residual"
    init_weights(model, SEED)
    with torch.inference_mode():
        assert model(tokens()).shape == (BATCH_SIZE, LENGTH, 16)


def test_each_stamped_node_keeps_its_own_train_mode(fixtures_folder) -> None:
    """Every copy of a body node frozen in the block is frozen; its siblings train."""
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    document["blocks"]["decoder_layer"]["nodes"][1]["train_mode"] = "freeze"
    model = compile_model(validated(document), "cpu", DTYPE)
    parameters = model.graph_parameters()
    for copy_index in range(2):
        assert not parameters[f"layers.{copy_index}.attn.query_weight"].requires_grad
        assert parameters[f"layers.{copy_index}.norm.weight"].requires_grad


def test_a_node_id_that_equals_a_stamped_path_is_refused(fixtures_folder) -> None:
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    document["graph"]["nodes"][2]["node_id"] = "layers.1.norm"
    for edge in document["graph"]["edges"]:
        for end in ("from_node", "to_node"):
            if edge[end] == "final_norm":
                edge[end] = "layers.1.norm"
    with pytest.raises(ModelError) as raised:
        compile_model(validated(document), "cpu", DTYPE)
    assert raised.value.code == DUPLICATE_PATH_CODE


def test_a_repeated_sliding_layer_gets_one_ring_per_copy(fixtures_folder) -> None:
    """build_caches keys caches by node path, so each copy of a sliding layer has its own ring (M2-04's hand-off)."""
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    document["graph"]["nodes"][1]["repeat"] = 3
    attention = document["blocks"]["decoder_layer"]["nodes"][1]["attributes"]
    attention["variant"] = "sliding"
    attention["window"] = SLIDING_WINDOW
    model = compile_model(validated(document), "cpu", DTYPE)
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    assert sorted(caches.caches) == ["layers.0.attn", "layers.1.attn", "layers.2.attn"]
    assert all(isinstance(cache, RingKeyValueCache) for cache in caches.caches.values())
    assert len({id(cache) for cache in caches.caches.values()}) == 3


def test_a_repeated_full_layer_gets_one_cache_per_copy(fixtures_folder) -> None:
    model = compile_model(validated(read_document(fixtures_folder, "block_residual.rrsmodel")), "cpu", DTYPE)
    caches = build_caches(model, BATCH_SIZE, MAX_LENGTH)
    assert sorted(caches.caches) == ["layers.0.attn", "layers.1.attn"]
    assert all(isinstance(cache, KeyValueCache) for cache in caches.caches.values())


def test_a_tied_unembedding_is_bound_to_the_embedding_at_compile(fixtures_folder) -> None:
    """tiny_gemma3 ties its unembedding: a pass works, and its logits are the hidden state against the embedding."""
    model = compile_model(validated(read_document(fixtures_folder, "tiny_gemma3.rrsmodel")), "cpu", DTYPE)
    init_weights(model, SEED)
    unembed = model.op_modules[-1]
    assert unembed.bound_weights[0] is model.graph_parameters()["embed.weight"]
    with torch.inference_mode():
        assert model(tokens()).shape == (BATCH_SIZE, LENGTH, VOCABULARY_SIZE)


def test_a_tied_unembedding_with_no_embedding_of_its_shape_is_refused_at_compile(fixtures_folder) -> None:
    """The vocabulary sizes differ, so nothing can be tied: refused when compiled, not on the first pass."""
    document = read_document(fixtures_folder, "tiny_gemma3.rrsmodel")
    document["graph"]["nodes"][-1]["attributes"]["vocab_size"] = VOCABULARY_SIZE + 8
    with pytest.raises(ModelError) as raised:
        compile_model(validated(document), "cpu", DTYPE)
    assert raised.value.code == VALUE_FORM_CODE
    assert "no embedding of that shape" in raised.value.message


def test_a_tied_unembedding_with_two_embeddings_of_its_shape_is_refused(fixtures_folder) -> None:
    """Two [32, 16] embeddings summed into the stream: which one the tie means can't be told."""
    document = read_document(fixtures_folder, "tiny_gemma3.rrsmodel")
    nodes = document["graph"]["nodes"]
    nodes.insert(0, {"node_id": "aux_embed", "op": "embedding", "attributes": {"vocab_size": 32, "embedding_size": 16}})
    nodes.insert(2, {"node_id": "embed_sum", "op": "residual_add", "attributes": {}})
    for edge in document["graph"]["edges"]:
        if edge["from_node"] == "embed":
            edge["from_node"] = "embed_sum"
    document["graph"]["edges"] += [
        {"from_node": "aux_embed", "to_node": "embed_sum", "to_input": 0},
        {"from_node": "embed", "to_node": "embed_sum", "to_input": 1},
    ]
    document["inputs"] = [
        {"name": "tokens", "range": {"start": 0, "end": 8}, "encoder_node": "embed"},
        {"name": "aux_tokens", "range": {"start": 0, "end": 8}, "encoder_node": "aux_embed"},
    ]
    with pytest.raises(ModelError) as raised:
        compile_model(validated(document), "cpu", DTYPE)
    assert raised.value.code == VALUE_FORM_CODE
    assert "2 embeddings of that shape (aux_embed, embed)" in raised.value.message


@pytest.mark.parametrize("setting", [{"train_mode": "freeze"}, {"train_mode": "lora"}, {"observe": False}])
def test_a_train_mode_or_observe_on_a_block_instance_is_refused(fixtures_folder, setting) -> None:
    """Until the owner decides what they mean on an instance, they are refused, never silently dropped."""
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    document["graph"]["nodes"][1].update(setting)
    with pytest.raises(ModelError) as raised:
        compile_model(validated(document), "cpu", DTYPE)
    assert raised.value.code == VALUE_FORM_CODE
    assert "isn't supported yet" in raised.value.message and "decoder_layer" in raised.value.message


def test_a_block_instance_with_the_default_settings_compiles(fixtures_folder) -> None:
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    document["graph"]["nodes"][1].update({"train_mode": "train", "observe": True})
    compile_model(validated(document), "cpu", DTYPE)


def dotted_neighbour(document: dict, node_id: str) -> dict:
    """`document` with a top-level rms_norm named `node_id` between the block instance and the final norm."""
    document["graph"]["nodes"].insert(2, {"node_id": node_id, "op": "rms_norm", "attributes": {"size": 16}})
    document["graph"]["edges"] = [
        {"from_node": "embed", "to_node": "layers"},
        {"from_node": "layers", "to_node": node_id},
        {"from_node": node_id, "to_node": "final_norm"},
        {"from_node": "final_norm", "to_node": "head"},
    ]
    return document


def test_a_parameter_name_two_nodes_share_is_refused(fixtures_folder) -> None:
    """The stamped attention's query norm and a top-level node `layers.0.attn.query_norm` both give
    `layers.0.attn.query_norm.weight`, though every path is unique."""
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    document["blocks"]["decoder_layer"]["nodes"][1]["attributes"]["qk_norm"] = True
    with pytest.raises(ModelError) as raised:
        compile_model(validated(dotted_neighbour(document, "layers.0.attn.query_norm")), "cpu", DTYPE)
    assert raised.value.code == DUPLICATE_PATH_CODE
    assert "layers.0.attn.query_norm.weight" in raised.value.message


def test_an_observation_point_name_two_nodes_share_is_refused(fixtures_folder) -> None:
    """A node `layers.0.attn.head_outputs` has the name of the stamped attention's head outputs point."""
    document = read_document(fixtures_folder, "block_residual.rrsmodel")
    with pytest.raises(ModelError) as raised:
        compile_model(validated(dotted_neighbour(document, "layers.0.attn.head_outputs")), "cpu", DTYPE)
    assert raised.value.code == DUPLICATE_PATH_CODE
    assert "observation point name layers.0.attn.head_outputs" in raised.value.message
