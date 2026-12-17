"""The Family base class and the readers of a config.json field (layout python.md sections 2.1, 2.2 and 2.8).

A family maps one Hugging Face architecture to the runtime: `build_spec` turns its config.json into a ModelSpec of the
contracts 5.3 ops, `parameter_name` turns each HF tensor name into the graph parameter path that tensor fills, and
`convert_tensor` changes a tensor that is stored differently from the op's parameter (a transposed weight, a
quantized one). bind_weights calls the last two for every tensor of the folder's weight files (compiler/weights.py).

A config.json comes from a downloaded folder, so it is untrusted input (ADR-0037): every field a family reads goes
through one of the readers below, which accept only the JSON kind and range the family needs and raise RRS-M1004
for anything else, before any spec is built. A field that is present and readable but asks for something the family
can't run is the family's own RRS-M1005.
"""

import math

import torch
from rastai_formats.generated.model import ModelSpec
from rastai_plugin.catalog.generated import RRS_M1004

from rastai_models.errors import ModelError

# The file a family's fields come from, named in every RRS-M1004 message.
CONFIG_FILE_NAME = "config.json"
# The key every Hugging Face config names its architecture with; families are picked by it (registry.py).
MODEL_TYPE_KEY = "model_type"
# The largest whole number a config field may hold. Sizes, head counts and lengths of real models are far below it,
# and a bigger one (or one Python would happily hold with a thousand digits) is refused before it sizes anything.
MAX_CONFIG_INTEGER = 2**31 - 1
# A string from the config shown in a message is cut to this many characters: the file is untrusted, and a message
# must stay readable.
MAX_SHOWN_CHARACTERS = 64
# The range of a number a config field may hold. The upper end matches the integers'; the lower end keeps a tiny or
# subnormal value from reaching a reciprocal or a power and coming back infinite. Every real field (epsilons near
# 1e-6, RoPE bases near 1e6, scalars near 256) is well inside it.
MIN_CONFIG_NUMBER = 1e-12
MAX_CONFIG_NUMBER = float(MAX_CONFIG_INTEGER)
# How an RRS-M1005 message names the model when the caller gives no name (load_model gives the folder's).
UNNAMED_MODEL = "This model"


class Family:
    """Maps one HF architecture to ModelSpec blocks and weight names. One file per family; registry.py lists them.

    `name` is the family's id (the ModelSpec `weights[].family` value) and `model_types` the config.json
    `model_type` values it claims. A subclass overrides `build_spec` and `parameter_name`; `convert_tensor` keeps a
    tensor as it is unless the family stores one differently."""

    name: str = ""
    model_types: tuple[str, ...] = ()

    def build_spec(self, config: dict, model_name: str = UNNAMED_MODEL) -> ModelSpec:
        """The validated ModelSpec of the model `config` describes. RRS-M1004 for a field it can't read, RRS-M1005 for
        a variant the family doesn't support, naming the model `model_name`."""
        raise NotImplementedError(f"{type(self).__name__} doesn't build a spec")

    def parameter_name(self, hf_name: str) -> str | None:
        """The graph parameter path the HF tensor `hf_name` fills, or None for a name the family doesn't know.
        bind_weights refuses a None as a tensor the spec doesn't use (RRS-M2003): a family never drops a tensor."""
        raise NotImplementedError(f"{type(self).__name__} doesn't map tensor names")

    def convert_tensor(self, hf_name: str, tensor: torch.Tensor) -> torch.Tensor:
        """The tensor as its parameter holds it. Kept as it is unless a family stores it otherwise."""
        return tensor

    def claims(self, config: dict) -> bool:
        """Whether the config's `model_type` is one of this family's. Anything but a string claims nothing."""
        model_type = config.get(MODEL_TYPE_KEY)
        return isinstance(model_type, str) and model_type in self.model_types


def config_unreadable(reason: str) -> ModelError:
    return ModelError(RRS_M1004, f"The model configuration {CONFIG_FILE_NAME} can't be read: {reason}.")


def read_integer(config: dict, key: str, minimum: int = 1) -> int:
    """A whole number from `minimum` to MAX_CONFIG_INTEGER. A bool or a float (even 2.0) is the wrong kind: JSON
    writes counts without a point, and true is not 1."""
    value = read_present(config, key)
    if isinstance(value, bool) or not isinstance(value, int):
        raise config_unreadable(f"{key} is {kind_name(value)}, not a whole number")
    if value < minimum or value > MAX_CONFIG_INTEGER:
        raise config_unreadable(f"{key} is {value}, outside {minimum} to {MAX_CONFIG_INTEGER}")
    return value


def read_positive_number(config: dict, key: str) -> float:
    """A number from MIN_CONFIG_NUMBER to MAX_CONFIG_NUMBER, written with or without a point."""
    value = read_present(config, key)
    return positive_number(key, value)


def read_optional_positive_number(config: dict, key: str) -> float | None:
    """A number from MIN_CONFIG_NUMBER to MAX_CONFIG_NUMBER, or None when the key is missing or null."""
    value = config.get(key)
    if value is None:
        return None
    return positive_number(key, value)


def read_string(config: dict, key: str) -> str:
    value = read_present(config, key)
    if not isinstance(value, str):
        raise config_unreadable(f"{key} is {kind_name(value)}, not a string")
    return value


def read_optional_bool(config: dict, key: str, default: bool) -> bool:
    """A JSON true or false, or `default` when the key is missing or null."""
    value = config.get(key)
    if value is None:
        return default
    if not isinstance(value, bool):
        raise config_unreadable(f"{key} is {kind_name(value)}, not true or false")
    return value


def read_optional_object(config: dict, key: str) -> dict | None:
    value = config.get(key)
    if value is None:
        return None
    if not isinstance(value, dict):
        raise config_unreadable(f"{key} is {kind_name(value)}, not an object")
    return value


def read_present(config: dict, key: str) -> object:
    """The value of a field the family needs. A missing key and a null are both missing."""
    value = config.get(key)
    if value is None:
        raise config_unreadable(f"it has no {key}")
    return value


def positive_number(key: str, value: object) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise config_unreadable(f"{key} is {kind_name(value)}, not a number")
    # An int with hundreds of digits overflows float(); it is out of range like any other huge value.
    if isinstance(value, int) and value > MAX_CONFIG_INTEGER:
        raise config_unreadable(f"{key} is {value}, larger than {MAX_CONFIG_INTEGER}")
    number = float(value)
    if not math.isfinite(number) or number <= 0:
        raise config_unreadable(f"{key} is {value}, not a number above 0")
    if number < MIN_CONFIG_NUMBER or number > MAX_CONFIG_NUMBER:
        raise config_unreadable(f"{key} is {value}, outside {MIN_CONFIG_NUMBER} to {MAX_CONFIG_NUMBER}")
    return number


def shown_text(text: str) -> str:
    """An untrusted string as a message shows it: quoted with its control characters escaped (repr), and cut."""
    if len(text) > MAX_SHOWN_CHARACTERS:
        return repr(text[:MAX_SHOWN_CHARACTERS]) + "..."
    return repr(text)


def kind_name(value: object) -> str:
    """The JSON kind of a value, as a message names it."""
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "true or false"
    if isinstance(value, (int, float)):
        return "a number"
    if isinstance(value, str):
        return "a string"
    if isinstance(value, list):
        return "a list"
    return "an object"
