"""The family table both sides read (contracts 6.6, `model.inspect`): fixtures/models/families.json, which the daemon
embeds at build time to name a model's family. The Python registry must claim exactly the model types the table gives
each family, so no second table is kept by hand."""

import json
from pathlib import Path

from rastai_models.families.registry import FAMILIES, find_family

FAMILY_TABLE = Path(__file__).resolve().parents[3] / "fixtures" / "models" / "families.json"


def read_family_table() -> dict[str, set[str]]:
    table = json.loads(FAMILY_TABLE.read_text(encoding="utf-8"))
    return {family["name"]: set(family["model_types"]) for family in table["families"]}


def test_the_registry_claims_exactly_the_tables_model_types():
    table = read_family_table()
    registry = {family.name: set(family.model_types) for family in FAMILIES}
    assert registry == table


def test_each_model_type_of_the_table_finds_its_family():
    for name, model_types in read_family_table().items():
        for model_type in model_types:
            family = find_family({"model_type": model_type})
            assert family is not None and family.name == name, model_type
    assert find_family({"model_type": "not_a_family"}) is None
