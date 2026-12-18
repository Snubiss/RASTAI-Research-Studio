"""The parity reference: Hugging Face transformers, the only test-time file that imports it (contracts 2.5; spec
§17 and §27, the engine row: "parity reference in tests").

What the parity suite measures with it: on tiny random-weight configs (CI), that Rastai's runtime computes the same
function as transformers' own implementation of the same config, from the same safetensors files. It does not
check real weights, the tensor names of real checkpoints or a real tokenizer; those are the nightly real-weight
parity on the GPU runner (M2-10, tests/gpu/test_real_weight_parity.py), which calls these same functions on a
model folder from the HF cache.

Rules this file keeps:
- Nothing comes from the Hub. The offline variables huggingface_hub and transformers read are set before transformers
  is imported, and every load passes local_files_only, so a folder or file that isn't there fails at once instead
  of downloading.
- No pickle and no remote code: models load with use_safetensors and trust_remote_code off, so the pickle loader
  and repository code are unreachable. Model folders hold our writer's safetensors files.
- A load that leaves a weight missing, unused or of another shape is refused here; transformers only warns.
"""

import os
from dataclasses import dataclass
from pathlib import Path

import torch

# Read by huggingface_hub and transformers when they are imported, so they are set before the import below.
# HF_HUB_OFFLINE turns every Hub call into an error; the other two stop telemetry and token lookups.
OFFLINE_ENVIRONMENT = {
    "HF_HUB_OFFLINE": "1",
    "TRANSFORMERS_OFFLINE": "1",
    "HF_HUB_DISABLE_TELEMETRY": "1",
    "HF_HUB_DISABLE_IMPLICIT_TOKEN": "1",
}
os.environ.update(OFFLINE_ENVIRONMENT)

import transformers  # noqa: E402 (the offline variables above must be set first)
from transformers import AutoConfig, AutoModelForCausalLM, AutoTokenizer  # noqa: E402
from transformers.utils.hub import is_offline_mode  # noqa: E402

# transformers' attention implementations: eager is the exact path (spike 01: bit-identical in fp32), sdpa its
# default.
ATTENTION_EAGER = "eager"
ATTENTION_SDPA = "sdpa"
ATTENTION_IMPLEMENTATIONS = (ATTENTION_EAGER, ATTENTION_SDPA)
# The keys of from_pretrained's loading info; each must come back empty.
LOADING_PROBLEM_KEYS = ("missing_keys", "unexpected_keys", "mismatched_keys", "error_msgs")
META_DEVICE = "meta"
# The file a model folder's configuration is in; save_pretrained writes it under this name.
CONFIG_FILE_NAME = "config.json"
# The key reference_rope_frequencies gives a model whose layers all share one RoPE (Llama).
ALL_LAYER_TYPES = "all_layers"

transformers.utils.logging.disable_progress_bar()


@dataclass(frozen=True)
class RenderedChat:
    """A conversation rendered by the tokenizer's chat template, and its tokens. `offsets` holds each token's
    character span in `text` as (start, end); a special token's span covers its text, `<bos>` included."""

    text: str
    token_ids: tuple[int, ...]
    offsets: tuple[tuple[int, int], ...]


def reference_version() -> str:
    return transformers.__version__


def load_reference_config(model_folder: Path):
    return AutoConfig.from_pretrained(model_folder, local_files_only=True, trust_remote_code=False)


def reference_offline_mode() -> bool:
    """Whether the Hub client runs offline. huggingface_hub reads HF_HUB_OFFLINE once, when it is first imported, so
    True here means the variable was set before that import."""
    return is_offline_mode()


def load_config_from_hub(repository: str):
    """A config load that doesn't pass local_files_only, so only offline mode stands between it and the Hub. For the
    test that offline mode takes effect; no parity code calls it."""
    return AutoConfig.from_pretrained(repository, trust_remote_code=False)


def reference_class_name(model_folder: Path) -> str:
    """The transformers class that runs the folder's config.json as a causal language model."""
    with torch.device(META_DEVICE):
        model = AutoModelForCausalLM.from_config(load_reference_config(model_folder))
    return type(model).__name__


def reference_tensor_shapes(model_folder: Path) -> dict[str, tuple[int, ...]]:
    """Each tensor a checkpoint of the folder's config holds, by its HF name, with its shape: transformers' own model
    class, built on the meta device (no memory, no values), less the weights it ties to another one, which a
    checkpoint stores once. These names come from transformers, not from a Rastai family, so a family's name mapping
    is checked against them, not against itself."""
    with torch.device(META_DEVICE):
        model = AutoModelForCausalLM.from_config(load_reference_config(model_folder))
    tied_names = set(model.all_tied_weights_keys)
    return {name: tuple(tensor.shape) for name, tensor in model.state_dict().items() if name not in tied_names}


def load_reference_model(model_folder: Path, dtype: torch.dtype, attention: str):
    """transformers' model for the folder, on the CPU in `dtype`, in eval mode, with the given attention
    implementation. Raises ValueError when any weight was missing, unused or of another shape."""
    if attention not in ATTENTION_IMPLEMENTATIONS:
        raise ValueError(f"attention must be one of {ATTENTION_IMPLEMENTATIONS}, not {attention!r}")
    model, loading_info = AutoModelForCausalLM.from_pretrained(
        model_folder,
        dtype=dtype,
        attn_implementation=attention,
        local_files_only=True,
        use_safetensors=True,
        trust_remote_code=False,
        output_loading_info=True,
    )
    problems = {key: loading_info[key] for key in LOADING_PROBLEM_KEYS if loading_info.get(key)}
    if problems:
        raise ValueError(f"transformers didn't load {model_folder} cleanly: {problems}")
    return model.eval()


def save_reference_config(model_folder: Path, folder: Path) -> Path:
    """The folder's config.json read by transformers and written back by its own save_pretrained into `folder`, as
    the pinned version writes it: transformers 5 writes the newer rope_parameters layout and dtype in place of the
    older RoPE fields and torch_dtype (#343). Returns the written config.json."""
    load_reference_config(model_folder).save_pretrained(folder)
    return folder / CONFIG_FILE_NAME


def save_reference_model(model, folder: Path) -> Path:
    """The model written by transformers' own save_pretrained into `folder`: its config.json in the pinned version's
    layout and its weights as safetensors (safe_serialization, never pickle). Returns `folder`."""
    model.save_pretrained(folder, safe_serialization=True)
    return folder


def reference_rope_frequencies(model_folder: Path) -> dict[str, tuple[torch.Tensor, float]]:
    """The inverse RoPE frequencies and the attention scaling transformers computes for the folder's config.json, by
    layer type, or under ALL_LAYER_TYPES for a model whose layers share one RoPE: its causal LM's rotary embedding,
    built on the CPU from the config alone (random weights, never loaded). Raises what transformers raises for a
    config it can't build."""
    model = AutoModelForCausalLM.from_config(load_reference_config(model_folder))
    rotary = model.model.rotary_emb
    if hasattr(rotary, "inv_freq"):
        return {ALL_LAYER_TYPES: (rotary.inv_freq.clone(), rotary.attention_scaling)}
    frequencies = {}
    for layer_type in rotary.layer_types:
        inverse = getattr(rotary, f"{layer_type}_inv_freq").clone()
        frequencies[layer_type] = (inverse, getattr(rotary, f"{layer_type}_attention_scaling"))
    return frequencies


@torch.inference_mode()
def reference_logits(model, token_ids: list[int]) -> torch.Tensor:
    """[positions, vocabulary] logits of one full pass, in the model's dtype."""
    return model(input_ids=torch.tensor([token_ids])).logits[0]


def load_reference_tokenizer(tokenizer_folder: Path):
    """transformers' tokenizer for the folder's tokenizer.json, with the chat template beside it."""
    return AutoTokenizer.from_pretrained(tokenizer_folder, local_files_only=True, trust_remote_code=False)


def begin_text_id(tokenizer) -> int:
    return tokenizer.bos_token_id


def encode_text(tokenizer, text: str) -> list[int]:
    """The text's token ids with no special token added. Special tokens written in the text are recognised."""
    return tokenizer.encode(text, add_special_tokens=False)


def render_chat(tokenizer, messages: list[dict], add_generation_prompt: bool = True) -> RenderedChat:
    """The conversation rendered by the tokenizer's chat template (transformers renders the Jinja), then tokenized
    with offsets. The template writes `<bos>` itself, so no special token is added."""
    text = tokenizer.apply_chat_template(messages, tokenize=False, add_generation_prompt=add_generation_prompt)
    encoding = tokenizer(text, add_special_tokens=False, return_offsets_mapping=True)
    offsets = tuple((start, end) for start, end in encoding["offset_mapping"])
    return RenderedChat(text=text, token_ids=tuple(encoding["input_ids"]), offsets=offsets)
