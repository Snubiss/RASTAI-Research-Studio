"""RoPE settings written in more than one place, checked against transformers itself (issue #343, review round 1 of
#362): a config a family accepts must give exactly the RoPE frequencies transformers 5.17.0 computes from it, and
one it can't match must be refused, never built differently.

transformers resolves a config's RoPE by rules of its own (Llama: a rope_scaling replaces rope_parameters whole, the
top-level rope_theta fills a missing base, a top-level original_max_position_embeddings overrides llama3's; Gemma 3:
rope_scaling is merged into the full layers' object, rope_theta and rope_local_base_freq fill missing bases, a
top-level partial_rotary_factor fills every object). The review found configs the readers built with other
frequencies than those rules give; each is a case here, with the configs around it that must still build.

Each case is a tiny config (fixtures/models/, either layout) with a few fields changed, and the outcome the family
must give: `BUILDS`, in which case every layer type's inverse frequencies (torch.equal) and attention scaling equal
those of transformers' own rotary embedding for the same config.json (hf_reference.reference_rope_frequencies), or
`REFUSED`, with the catalog code. Frequencies only: the logits of the saved configs are compared in
test_rope_parameters_parity.py.
"""

import json
from pathlib import Path

import pytest
import torch
from hf_reference import ALL_LAYER_TYPES, reference_rope_frequencies
from parity_models import read_config
from rastai_formats.generated.model import RopeSettings, model_spec_to_json
from rastai_models import ModelError
from rastai_models.blocks.rope import rope_frequencies
from rastai_models.families.registry import find_family

CONFIG_FILE_NAME = "config.json"
GEMMA3 = "models/gemma3/config.json"
GEMMA3_SAVED = "models/gemma3/rope_parameters/config.json"
LLAMA2 = "models/llama/llama2/config.json"
LLAMA2_SAVED = "models/llama/llama2/rope_parameters/config.json"
LLAMA3_2 = "models/llama/llama3_2/config.json"
LLAMA3_2_SAVED = "models/llama/llama3_2/rope_parameters/config.json"
BUILDS = "builds"
CONFIG_UNREADABLE = "RRS-M1004"
UNSUPPORTED = "RRS-M1005"
# Each block body of a family's spec and the layer type transformers names its RoPE by.
LAYER_TYPES_BY_BLOCK = {
    "full_layer": "full_attention",
    "sliding_layer": "sliding_attention",
    "decoder_layer": ALL_LAYER_TYPES,
}
REMOVE = object()  # a change that deletes the key
LLAMA3_SCALING = {
    "factor": 32.0,
    "high_freq_factor": 4.0,
    "low_freq_factor": 1.0,
    "original_max_position_embeddings": 8192,
    "rope_type": "llama3",
}
LLAMA3_2_ROPE_WITHOUT_LENGTH = {
    key: value for key, value in LLAMA3_SCALING.items() if key != "original_max_position_embeddings"
}
GEMMA3_FULL = {"factor": 8.0, "rope_theta": 1000000.0, "rope_type": "linear"}
GEMMA3_SLIDING = {"rope_theta": 10000.0, "rope_type": "default"}

# (case id, tiny config, changes, outcome).
CASES = [
    # The six tiny configs, as they are.
    ("gemma3", GEMMA3, {}, BUILDS),
    ("gemma3 saved", GEMMA3_SAVED, {}, BUILDS),
    ("llama2", LLAMA2, {}, BUILDS),
    ("llama2 saved", LLAMA2_SAVED, {}, BUILDS),
    ("llama3_2", LLAMA3_2, {}, BUILDS),
    ("llama3_2 saved", LLAMA3_2_SAVED, {}, BUILDS),
    # Both layouts given alike, or one filling what the other leaves out, as transformers fills it.
    ("llama2 saved + rope_theta 10000 (int)", LLAMA2_SAVED, {"rope_theta": 10000}, BUILDS),
    (
        "llama3_2 saved + older fields alike",
        LLAMA3_2_SAVED,
        {"rope_theta": 500000.0, "rope_scaling": LLAMA3_SCALING},
        BUILDS,
    ),
    (
        "gemma3 saved + older fields alike",
        GEMMA3_SAVED,
        {"rope_theta": 1e6, "rope_local_base_freq": 1e4, "rope_scaling": {"rope_type": "linear", "factor": 8.0}},
        BUILDS,
    ),
    ("gemma3 saved + rope_scaling by type", GEMMA3_SAVED, {"rope_scaling": {"type": "linear", "factor": 8.0}}, BUILDS),
    (
        "llama2 saved, base from rope_theta",
        LLAMA2_SAVED,
        {"rope_parameters": {"rope_type": "default"}, "rope_theta": 20000.0},
        BUILDS,
    ),
    (
        "gemma3 saved, bases from the older fields",
        GEMMA3_SAVED,
        {
            "rope_parameters": {
                "full_attention": {"rope_type": "linear", "factor": 2.0},
                "sliding_attention": {"rope_type": "default"},
            },
            "rope_theta": 5e5,
            "rope_local_base_freq": 5e3,
        },
        BUILDS,
    ),
    # Review B1: Llama's rope_scaling replaces rope_parameters whole, so rope_parameters.rope_theta is lost.
    ("B1 llama3_2 saved + rope_scaling alike", LLAMA3_2_SAVED, {"rope_scaling": LLAMA3_SCALING}, CONFIG_UNREADABLE),
    (
        "B1 llama2 rope_parameters base 500000 + rope_scaling default",
        LLAMA2_SAVED,
        {"rope_parameters": {"rope_type": "default", "rope_theta": 500000.0}, "rope_scaling": {"rope_type": "default"}},
        CONFIG_UNREADABLE,
    ),
    # Review B2: a rope_theta inside rope_scaling beside rope_parameters.
    (
        "B2 llama3_2 saved + rope_scaling with its own rope_theta",
        LLAMA3_2_SAVED,
        {"rope_scaling": dict(LLAMA3_SCALING, rope_theta=10.0)},
        CONFIG_UNREADABLE,
    ),
    (
        "B2 gemma3 saved + rope_scaling with its own rope_theta",
        GEMMA3_SAVED,
        {"rope_scaling": {"rope_type": "linear", "factor": 8.0, "rope_theta": 5.0}},
        CONFIG_UNREADABLE,
    ),
    # Review B3: a missing entry transformers would fill.
    (
        "B3 gemma3 saved without sliding_attention + rope_local_base_freq",
        GEMMA3_SAVED,
        {"rope_parameters": {"full_attention": GEMMA3_FULL}, "rope_local_base_freq": 10000.0},
        CONFIG_UNREADABLE,
    ),
    # Review P1: rope_theta and partial_rotary_factor inside the older rope_scaling.
    (
        "P1 llama3_2 + rope_scaling rope_theta 10",
        LLAMA3_2,
        {"rope_scaling": dict(LLAMA3_SCALING, rope_theta=10.0)},
        CONFIG_UNREADABLE,
    ),
    (
        "P1 llama3_2 base only in rope_scaling",
        LLAMA3_2,
        {"rope_scaling": dict(LLAMA3_SCALING, rope_theta=10.0), "rope_theta": REMOVE},
        BUILDS,
    ),
    (
        "P1 gemma3 + rope_scaling rope_theta 5",
        GEMMA3,
        {"rope_scaling": {"rope_type": "linear", "factor": 8.0, "rope_theta": 5.0}},
        CONFIG_UNREADABLE,
    ),
    (
        "P1 gemma3 full base only in rope_scaling",
        GEMMA3,
        {"rope_scaling": {"rope_type": "linear", "factor": 8.0, "rope_theta": 5.0}, "rope_theta": REMOVE},
        BUILDS,
    ),
    (
        "P1 gemma3 + rope_scaling partial_rotary_factor 0.5",
        GEMMA3,
        {"rope_scaling": {"rope_type": "linear", "factor": 8.0, "partial_rotary_factor": 0.5}},
        UNSUPPORTED,
    ),
    (
        "P1 llama3_2 + rope_scaling partial_rotary_factor 0.5",
        LLAMA3_2,
        {"rope_scaling": dict(LLAMA3_SCALING, partial_rotary_factor=0.5)},
        UNSUPPORTED,
    ),
    # Review P2: Llama's top-level original_max_position_embeddings overrides llama3's.
    (
        "P2 llama3_2 + original_max_position_embeddings 4096",
        LLAMA3_2,
        {"original_max_position_embeddings": 4096},
        CONFIG_UNREADABLE,
    ),
    (
        "P2 llama3_2 saved + original_max_position_embeddings 4096",
        LLAMA3_2_SAVED,
        {"original_max_position_embeddings": 4096},
        CONFIG_UNREADABLE,
    ),
    (
        "P2 llama3_2 + original_max_position_embeddings alike",
        LLAMA3_2,
        {"original_max_position_embeddings": 8192},
        BUILDS,
    ),
    (
        "P2 llama3_2 saved, trained length only at the top",
        LLAMA3_2_SAVED,
        {
            "rope_parameters": {
                key: value
                for key, value in dict(LLAMA3_SCALING, rope_theta=500000.0).items()
                if key != "original_max_position_embeddings"
            },
            "original_max_position_embeddings": 4096,
        },
        BUILDS,
    ),
    # Review P3: Gemma 3's top-level partial_rotary_factor.
    ("P3 gemma3 + partial_rotary_factor 0.5", GEMMA3, {"partial_rotary_factor": 0.5}, UNSUPPORTED),
    ("P3 gemma3 saved + partial_rotary_factor 0.5", GEMMA3_SAVED, {"partial_rotary_factor": 0.5}, UNSUPPORTED),
    ("P3 gemma3 + partial_rotary_factor 1", GEMMA3, {"partial_rotary_factor": 1.0}, BUILDS),
    # Review round 2, ruling 1: a kind left out is `default`, and llama3 without a trained length takes
    # max_position_embeddings (131072 for the Llama 3.2 config), as transformers fills them.
    ("llama2 saved, kind left out", LLAMA2_SAVED, {"rope_parameters": {"rope_theta": 20000.0}}, BUILDS),
    (
        "gemma3 saved, sliding kind left out",
        GEMMA3_SAVED,
        {"rope_parameters": {"full_attention": GEMMA3_FULL, "sliding_attention": {"rope_theta": 10000.0}}},
        BUILDS,
    ),
    (
        "gemma3 saved, full kind left out beside its factor",
        GEMMA3_SAVED,
        {
            "rope_parameters": {
                "full_attention": {"factor": 8.0, "rope_theta": 1e6},
                "sliding_attention": GEMMA3_SLIDING,
            }
        },
        UNSUPPORTED,
    ),
    (
        "llama3_2 saved, no trained length",
        LLAMA3_2_SAVED,
        {"rope_parameters": dict(LLAMA3_2_ROPE_WITHOUT_LENGTH, rope_theta=500000.0)},
        BUILDS,
    ),
    ("llama3_2, rope_scaling without trained length", LLAMA3_2, {"rope_scaling": LLAMA3_2_ROPE_WITHOUT_LENGTH}, BUILDS),
    # Ruling 2: an empty rope_scaling is absent.
    ("llama2 + rope_scaling {}", LLAMA2, {"rope_scaling": {}}, BUILDS),
    ("llama3_2 saved + rope_scaling {}", LLAMA3_2_SAVED, {"rope_scaling": {}}, BUILDS),
    ("gemma3 + rope_scaling {}", GEMMA3, {"rope_scaling": {}}, BUILDS),
    ("gemma3 saved + rope_scaling {}", GEMMA3_SAVED, {"rope_scaling": {}}, BUILDS),
    # Ruling 3: a top-level base of null is refused in every case. transformers raises when it needs it as a base
    # (the first two) and ignores it beside an entry with a rope_theta of its own (the third).
    ("llama2 + rope_theta null", LLAMA2, {"rope_theta": None}, CONFIG_UNREADABLE),
    ("gemma3 + rope_local_base_freq null", GEMMA3, {"rope_local_base_freq": None}, CONFIG_UNREADABLE),
    ("gemma3 saved + rope_theta null", GEMMA3_SAVED, {"rope_theta": None}, CONFIG_UNREADABLE),
    # Ruling 4: Gemma 3's layout given to Llama beside a rope_scaling, which transformers runs in its place.
    (
        "llama2 saved, per-layer-type rope_parameters + rope_scaling",
        LLAMA2_SAVED,
        {
            "rope_parameters": {"full_attention": {"rope_type": "default", "rope_theta": 1e4}},
            "rope_scaling": {"rope_type": "default"},
        },
        CONFIG_UNREADABLE,
    ),
    # Found while fixing: an older Gemma 3 rope_scaling that names its kind by `type` alone is merged under the
    # default rope_type already there, so transformers runs no scaling; the family built it linear.
    (
        "gemma3 + rope_scaling by type alone",
        GEMMA3,
        {"rope_scaling": {"type": "linear", "factor": 8.0}},
        CONFIG_UNREADABLE,
    ),
]


def changed(config: dict, changes: dict) -> dict:
    result = dict(config)
    for key, value in changes.items():
        if value is REMOVE:
            result.pop(key, None)
        else:
            result[key] = value
    return result


def rastai_rope_frequencies(config: dict) -> dict[str, tuple[torch.Tensor, float]]:
    """The inverse frequencies and attention scaling of each attention op in the family's spec, by layer type."""
    document = model_spec_to_json(find_family(config).build_spec(config))
    frequencies = {}
    for block_id, block in document["blocks"].items():
        for graph_node in block["nodes"]:
            if graph_node["op"] == "attention":
                attributes = graph_node["attributes"]
                settings = RopeSettings(**attributes["rope"])
                frequencies[LAYER_TYPES_BY_BLOCK[block_id]] = rope_frequencies(settings, attributes["head_dim"])
    return frequencies


@pytest.mark.parametrize(("case_id", "config_path", "changes", "outcome"), CASES, ids=[case[0] for case in CASES])
def test_a_config_builds_transformers_rope_or_is_refused(
    fixtures_folder, tmp_path, case_id, config_path, changes, outcome
):
    config = changed(read_config(fixtures_folder / config_path), changes)
    if outcome != BUILDS:
        with pytest.raises(ModelError) as raised:
            rastai_rope_frequencies(config)
        assert raised.value.code == outcome, raised.value.message
        return
    (tmp_path / CONFIG_FILE_NAME).write_text(json.dumps(config), encoding="utf-8")
    expected = reference_rope_frequencies(tmp_path)
    actual = rastai_rope_frequencies(config)
    assert sorted(actual) == sorted(expected)
    for layer_type, (inverse, scaling) in expected.items():
        assert torch.equal(actual[layer_type][0], inverse), layer_type
        assert actual[layer_type][1] == scaling, layer_type


# The cases that were silent mismatches before the fix, each with the changes that give the config the family read it
# as (the tiny config unchanged when it ignored every changed field): transformers builds each case, with other
# frequencies than that config.
MISMATCHES = {
    "B1 llama3_2 saved + rope_scaling alike": {},
    "B1 llama2 rope_parameters base 500000 + rope_scaling default": {
        "rope_parameters": {"rope_type": "default", "rope_theta": 500000.0}
    },
    "B2 llama3_2 saved + rope_scaling with its own rope_theta": {},
    "B2 gemma3 saved + rope_scaling with its own rope_theta": {},
    "P1 llama3_2 + rope_scaling rope_theta 10": {},
    "P1 gemma3 + rope_scaling rope_theta 5": {},
    "P1 gemma3 + rope_scaling partial_rotary_factor 0.5": {},
    "P1 llama3_2 + rope_scaling partial_rotary_factor 0.5": {},
    "P2 llama3_2 + original_max_position_embeddings 4096": {},
    "P2 llama3_2 saved + original_max_position_embeddings 4096": {},
    "P3 gemma3 + partial_rotary_factor 0.5": {},
    "P3 gemma3 saved + partial_rotary_factor 0.5": {},
    "gemma3 + rope_scaling by type alone": {},
}
MISMATCH_CASES = [case for case in CASES if case[0] in MISMATCHES]


def test_every_mismatch_is_a_case_and_is_refused() -> None:
    assert len(MISMATCH_CASES) == len(MISMATCHES)
    assert [case[0] for case in MISMATCH_CASES if case[3] == BUILDS] == []


def written_reference_frequencies(folder: Path, config: dict) -> dict[str, tuple[torch.Tensor, float]]:
    (folder / CONFIG_FILE_NAME).write_text(json.dumps(config), encoding="utf-8")
    return reference_rope_frequencies(folder)


@pytest.mark.parametrize(
    ("case_id", "config_path", "changes", "outcome"), MISMATCH_CASES, ids=[case[0] for case in MISMATCH_CASES]
)
def test_each_mismatch_is_a_config_transformers_builds_differently(
    fixtures_folder, tmp_path, case_id, config_path, changes, outcome
):
    """The refusals of the mismatches aren't refusals of configs transformers can't run: transformers builds each,
    with other frequencies than the config the family read it as, so the family's build was wrong."""
    original = read_config(fixtures_folder / config_path)
    case_frequencies = written_reference_frequencies(tmp_path, changed(original, changes))
    read_as_frequencies = written_reference_frequencies(tmp_path, changed(original, MISMATCHES[case_id]))
    differs = []
    for layer_type, (inverse, _) in case_frequencies.items():
        other = read_as_frequencies[layer_type][0]
        differs.append(inverse.shape != other.shape or not torch.equal(inverse, other))
    assert any(differs)
