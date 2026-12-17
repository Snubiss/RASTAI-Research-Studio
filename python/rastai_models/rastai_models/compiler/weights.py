"""Filling a compiled model's parameters (layout python.md sections 2.1 and 2.2).

Two ways in, nothing else:
- `bind_weights`: strictly from safetensors files, read through SafetensorsFile, so every header has passed the
  rastai_formats check first (contracts 2.4 rule 10) and nothing is ever unpickled. Strict means every parameter
  needs a tensor and every tensor a parameter, with the same shape. A tensor's dtype is converted to its parameter's
  (a bf16 file loads into an fp32 model) when both are floating point; an integer or bool tensor for a float
  parameter, or the reverse, is RRS-M2004 unless a family's conversion produced a fitting one. Every name, and every
  shape and dtype kind the headers give, is checked before the first value is read, so a refused bind leaves the
  model as it was.
- `init_weights`: a fresh design, from one seed. Each op module draws its values in graph order from one CPU
  generator, so the same seed gives the same weights every time, on any device and in any dtype.

Tensor names are graph parameter paths, `<node path>.<name>` (CompiledModel.graph_parameters). A pretrained model's
tensors are renamed and converted through its family (families/family.py, `parameter_name(hf_name)` and
`convert_tensor(hf_name, tensor)`): a conversion may change a shape (a transposed GPT-2 weight), so with a family each
shape is checked after conversion, and every tensor is loaded and checked before the first is placed. A name the
family doesn't know (`parameter_name` gives None) is a tensor the spec doesn't use, RRS-M2003 under its file name: a
family never drops a tensor. The spec's `weights[]` family, prefixes and name mappings aren't applied yet (#334).

Two kinds of model:
- compiled on a real device (a resume, a test): each tensor is copied into its parameter, one at a time;
- compiled on the meta device (load_model): the parameters have no memory, so the loaded tensors become them, through
  `load_state_dict(strict=True, assign=True)` (spike gemma3.load_model). Peak memory is then the weights once, plus
  the file pages the reader maps. The tied unembeddings are bound again, since they hold the old Parameter objects.
"""

from dataclasses import dataclass

import torch
from rastai_plugin.catalog.generated import RRS_M2002, RRS_M2003, RRS_M2004

from rastai_models.compiler.compile import bind_tied_unembeds
from rastai_models.compiler.compiled_model import CompiledModel
from rastai_models.errors import ModelError
from rastai_models.families.family import Family
from rastai_models.io.safetensors_reader import SafetensorsFile

# How many tensor names an error message lists before it says how many more there are.
SHOWN_NAME_COUNT = 10
# The attribute CompiledModel keeps its op modules under: the first part of a parameter's state_dict key.
OP_MODULES_ATTRIBUTE = "op_modules"
# torch writes a dtype as `torch.float32`; messages show `float32`.
TORCH_DTYPE_PREFIX = "torch."


@dataclass(frozen=True)
class BindReport:
    """What a successful bind filled: each parameter's graph path in graph order, and the values copied."""

    parameter_names: list[str]
    value_count: int


@dataclass(frozen=True)
class TensorSource:
    """Where one parameter's tensor is: the file holding it and its name in that file (its HF name with a family)."""

    weight_file: SafetensorsFile
    file_name: str


def init_weights(model: CompiledModel, seed: int) -> None:
    """Fills every parameter of a fresh design from `seed`."""
    generator = torch.Generator(device="cpu").manual_seed(seed)
    for op_module in model.op_modules:
        op_module.init_parameters(generator)


def bind_weights(
    model: CompiledModel,
    weight_files: list[SafetensorsFile],
    family: Family | None = None,
    device: str | torch.device | None = None,
) -> BindReport:
    """Fills every parameter from `weight_files`, converting each tensor to its parameter's dtype. A model compiled
    on a real device keeps each parameter's device (`device` must be None); one compiled on the meta device gets its
    tensors on `device`, which it then needs. Raises ModelError before placing anything: RRS-M2002 when a parameter has
    no tensor, RRS-M2003 when a tensor has no parameter (or two files hold it), RRS-M2004 when a tensor's shape
    differs from its parameter's."""
    parameters = model.graph_parameters()
    on_meta = is_on_meta_device(parameters)
    check_device_argument(on_meta, device)
    sources, repeated_names, unmapped_names = locate_tensors(weight_files, family)
    check_names(parameters, sources, repeated_names + unmapped_names)
    if family is None:
        check_header_shapes(parameters, sources)

    if on_meta:
        tensors = load_all_tensors(parameters, sources, family, device)
        assign_tensors(model, tensors)
    elif family is None:
        copy_tensors_one_at_a_time(parameters, sources)
    else:
        tensors = load_all_tensors(parameters, sources, family, None)
        copy_tensors(parameters, tensors)
    value_count = sum(parameter.numel() for parameter in parameters.values())
    return BindReport(parameter_names=list(parameters), value_count=value_count)


def is_on_meta_device(parameters: dict[str, torch.nn.Parameter]) -> bool:
    """Whether the model was compiled on the meta device. Part meta and part real is a bug in whoever built it."""
    meta_count = sum(1 for parameter in parameters.values() if parameter.is_meta)
    if 0 < meta_count < len(parameters):
        raise ValueError("some parameters are on the meta device and some aren't; compile the model on one device")
    return meta_count > 0


def check_device_argument(on_meta: bool, device: str | torch.device | None) -> None:
    if on_meta and device is None:
        raise ValueError("the model is on the meta device; give bind_weights the device its weights go to")
    if not on_meta and device is not None:
        raise ValueError("the model already has a device; bind_weights fills each parameter where it is")


def locate_tensors(
    weight_files: list[SafetensorsFile], family: Family | None
) -> tuple[dict[str, TensorSource], list[str], list[str]]:
    """Where the tensor for each graph parameter name is, the names a second tensor maps to again (a second file
    holding a name, or two names a family maps to one parameter), and the file names a family maps to nothing."""
    sources: dict[str, TensorSource] = {}
    repeated_names = []
    unmapped_names = []
    for weight_file in weight_files:
        for file_name in weight_file.names():
            name = file_name if family is None else family.parameter_name(file_name)
            if name is None:
                unmapped_names.append(file_name)
            elif name in sources:
                repeated_names.append(name)
            else:
                sources[name] = TensorSource(weight_file=weight_file, file_name=file_name)
    return sources, repeated_names, unmapped_names


def check_names(
    parameters: dict[str, torch.nn.Parameter],
    sources: dict[str, TensorSource],
    unused_names: list[str],
) -> None:
    """RRS-M2002 for a parameter without a tensor; RRS-M2003 for a tensor without a parameter, including
    `unused_names`: repeated names and the file names a family maps to nothing."""
    missing = [name for name in parameters if name not in sources]
    if missing:
        message = f"The weights lack tensors the ModelSpec needs: {shown_names(missing)}."
        raise ModelError(RRS_M2002, message)
    # A repeated name's second copy is a tensor nothing uses: which file is meant can't be told.
    unused = sorted(set(name for name in sources if name not in parameters) | set(unused_names))
    if unused:
        message = f"The weights hold tensors the ModelSpec doesn't use: {shown_names(unused)}."
        raise ModelError(RRS_M2003, message)


def check_header_shapes(parameters: dict[str, torch.nn.Parameter], sources: dict[str, TensorSource]) -> None:
    """Every shape and dtype kind from the headers, before any tensor byte is read. Only without a family: a
    conversion may change both, so then each is checked after it (load_parameter_tensor)."""
    for name, parameter in parameters.items():
        source = sources[name]
        check_shape(name, source.weight_file.shape(source.file_name), parameter)
        check_dtype_kind(name, source.weight_file.dtype(source.file_name), parameter)


def check_shape(name: str, found_shape: list[int], parameter: torch.nn.Parameter) -> None:
    expected_shape = list(parameter.shape)
    if found_shape != expected_shape:
        message = f"Tensor {name} has shape {found_shape}, but the ModelSpec needs {expected_shape}."
        raise ModelError(RRS_M2004, message)


def check_dtype_kind(name: str, found_dtype: torch.dtype, parameter: torch.nn.Parameter) -> None:
    """A tensor converts to its parameter's dtype only when both are floating point, or both aren't. An integer or
    bool tensor for a float parameter is a quantized or wrong file, which a plain cast would hide (RRS-M2004, the
    code of a tensor that doesn't fit its parameter); a family that dequantizes converts it first."""
    if found_dtype.is_floating_point != parameter.dtype.is_floating_point:
        found = dtype_name(found_dtype)
        expected = dtype_name(parameter.dtype)
        message = (
            f"Tensor {name} has dtype {found}, but the ModelSpec needs {expected}: floating point values and integer "
            "or bool values don't convert into each other."
        )
        raise ModelError(RRS_M2004, message)


def dtype_name(dtype: torch.dtype) -> str:
    return str(dtype).removeprefix(TORCH_DTYPE_PREFIX)


def load_parameter_tensor(
    name: str,
    parameter: torch.nn.Parameter,
    source: TensorSource,
    family: Family | None,
    device: str | torch.device,
) -> torch.Tensor:
    """One parameter's tensor on `device` in the parameter's dtype. A family converts it in the file's own dtype
    first (a dequantization needs the stored values), and the converted shape is checked."""
    if family is None:
        return source.weight_file.load(source.file_name, device=device, dtype=parameter.dtype)
    tensor = source.weight_file.load(source.file_name, device=device)
    tensor = family.convert_tensor(source.file_name, tensor)
    check_shape(name, list(tensor.shape), parameter)
    check_dtype_kind(name, tensor.dtype, parameter)
    return tensor.to(dtype=parameter.dtype)


def load_all_tensors(
    parameters: dict[str, torch.nn.Parameter],
    sources: dict[str, TensorSource],
    family: Family | None,
    device: str | torch.device | None,
) -> dict[str, torch.Tensor]:
    """Every parameter's tensor, loaded and checked before any is placed. `device` None: each parameter's own."""
    tensors = {}
    for name, parameter in parameters.items():
        tensor_device = parameter.device if device is None else device
        tensors[name] = load_parameter_tensor(name, parameter, sources[name], family, tensor_device)
    return tensors


def assign_tensors(model: CompiledModel, tensors: dict[str, torch.Tensor]) -> None:
    """The loaded tensors become the meta model's parameters. strict=True: every parameter (and persistent buffer)
    must be given, which the name check already made sure of for the parameters."""
    state = {}
    for graph_name, state_name in state_dict_names(model).items():
        state[state_name] = tensors[graph_name]
    model.load_state_dict(state, strict=True, assign=True)
    bind_tied_unembeds(model)


def state_dict_names(model: CompiledModel) -> dict[str, str]:
    """Each parameter's graph path with its state_dict key, `op_modules.<step index>.<name>`."""
    names = {}
    for index, (step, op_module) in enumerate(zip(model.graph_steps, model.op_modules, strict=True)):
        for name, _parameter in op_module.named_parameters():
            names[f"{step.node.node_id}.{name}"] = f"{OP_MODULES_ATTRIBUTE}.{index}.{name}"
    return names


def copy_tensors_one_at_a_time(parameters: dict[str, torch.nn.Parameter], sources: dict[str, TensorSource]) -> None:
    """Loads and copies one tensor at a time, so a real-device model never holds a second copy of its weights."""
    for name, parameter in parameters.items():
        source = sources[name]
        tensor = source.weight_file.load(source.file_name, device=parameter.device, dtype=parameter.dtype)
        with torch.no_grad():
            parameter.copy_(tensor)


def copy_tensors(parameters: dict[str, torch.nn.Parameter], tensors: dict[str, torch.Tensor]) -> None:
    for name, parameter in parameters.items():
        with torch.no_grad():
            parameter.copy_(tensors[name])


def shown_names(names: list[str]) -> str:
    """The first names in a message, then how many more there are."""
    shown = ", ".join(names[:SHOWN_NAME_COUNT])
    hidden_count = len(names) - SHOWN_NAME_COUNT
    if hidden_count > 0:
        shown += f" and {hidden_count} more"
    return shown
