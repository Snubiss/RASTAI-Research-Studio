"""The families Rastai has, and find_family (layout python.md sections 2.1 and 2.2).

A plain list: a family is added by writing its file and listing it here, never by an import side effect. The first
family that claims a config's `model_type` builds it; at most one should, and test_families.py checks that.
"""

from rastai_models.families.family import Family
from rastai_models.families.gemma3 import Gemma3Family
from rastai_models.families.llama import LlamaFamily

FAMILIES: list[Family] = [Gemma3Family(), LlamaFamily()]


def find_family(config: dict) -> Family | None:
    """The family whose model_types holds the config's `model_type`, or None when no family claims it (an unknown
    architecture, or a config without a string `model_type`)."""
    for family in FAMILIES:
        if family.claims(config):
            return family
    return None
