"""Ops without parameters (contracts 5.3): `activation`, `dropout`, `concat` and `identity`."""

import torch
from rastai_formats.generated.model import (
    activation_attributes_from_json,
    concat_attributes_from_json,
    dropout_attributes_from_json,
    identity_attributes_from_json,
)
from torch.nn import functional

from rastai_models.blocks.op_module import OpModule
from rastai_models.forward_context import ForwardContext

DEFAULT_CONCAT_AXIS = -1
# torch's name for GELU's tanh approximation (Hugging Face's gelu_pytorch_tanh, which Gemma uses).
TANH_APPROXIMATION = "tanh"


def gelu_tanh(values: torch.Tensor) -> torch.Tensor:
    """GELU with the tanh approximation: `gelu_tanh` (contracts 5.3). Gemma's feed-forward layers were trained with it,
    and the exact `gelu` differs from it in the fourth decimal."""
    return functional.gelu(values, approximate=TANH_APPROXIMATION)


# Each `function` attribute value and the elementwise function it names.
ACTIVATION_FUNCTIONS = {
    "relu": functional.relu,
    "gelu": functional.gelu,
    "silu": functional.silu,
    "tanh": torch.tanh,
    "sigmoid": torch.sigmoid,
    "gelu_tanh": gelu_tanh,
}


class Activation(OpModule):
    """An elementwise function; the shape is unchanged."""

    def __init__(self, attributes: dict, device: str | torch.device, dtype: torch.dtype) -> None:
        super().__init__()
        self.function_name = activation_attributes_from_json(attributes).function
        self.function = ACTIVATION_FUNCTIONS[self.function_name]

    def forward(self, values: torch.Tensor, context: ForwardContext | None = None) -> torch.Tensor:
        return self.function(values)


class Dropout(OpModule):
    """Zeroes each element with chance `probability` while training (and scales the rest up to keep the mean);
    passes values through unchanged in eval mode."""

    def __init__(self, attributes: dict, device: str | torch.device, dtype: torch.dtype) -> None:
        super().__init__()
        self.probability = dropout_attributes_from_json(attributes).probability

    def forward(self, values: torch.Tensor, context: ForwardContext | None = None) -> torch.Tensor:
        return functional.dropout(values, self.probability, self.training)


class Identity(OpModule):
    """Its input, unchanged (op `identity`): a node, and so an observation point, for a value that has none of its own,
    such as a Llama layer's attention output, which no norm follows."""

    def __init__(self, attributes: dict, device: str | torch.device, dtype: torch.dtype) -> None:
        super().__init__()
        identity_attributes_from_json(attributes)

    def forward(self, values: torch.Tensor, context: ForwardContext | None = None) -> torch.Tensor:
        return values


class Concat(OpModule):
    """Joins its inputs, in `to_input` order, along `axis` (the last by default)."""

    def __init__(self, attributes: dict, device: str | torch.device, dtype: torch.dtype) -> None:
        super().__init__()
        axis = concat_attributes_from_json(attributes).axis
        self.axis = DEFAULT_CONCAT_AXIS if axis is None else axis

    def forward(self, *inputs: torch.Tensor, context: ForwardContext | None = None) -> torch.Tensor:
        return torch.cat(inputs, dim=self.axis)
