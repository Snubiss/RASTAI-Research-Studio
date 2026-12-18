"""The configs transformers 5 writes, read by Rastai's families (issue #343): the reference's own save_pretrained is
the writer, and Rastai's runtime must read what it writes to the very model it computes.

transformers 5.17.0 (python/envs/cpu/uv.lock) builds its classes from our older-layout tiny configs (rope_theta,
rope_scaling and, for Gemma 3, rope_local_base_freq), but its save_pretrained writes the newer layout and drops the
older keys: `rope_parameters` (for Gemma 3 one object per layer type, `full_attention` and `sliding_attention`; for
Llama one object with the kind, `rope_theta` and the scaling numbers), `dtype` in place of `torch_dtype`, Gemma 3's
`layer_types`, and other keys Rastai doesn't read. Before #343 every family refused that layout (RRS-M1005), so a
checkpoint a recent transformers saved couldn't load.

What this checks, on each tiny config of fixtures/models/:
- the committed `rope_parameters/config.json` beside each tiny config is what the pinned transformers writes for it
  (test_the_committed_configs_are_what_the_reference_writes), so the unit tests in python/rastai_models/tests, which
  can't import transformers, test the real writer's output and not a remembered one. A transformers upgrade that
  writes something else fails here first;
- a model folder written by the reference's own model.save_pretrained (its config.json and its safetensors weights)
  loads in Rastai's runtime and gives the reference's logits bit for bit, eager with eager and sdpa with sdpa, in
  fp32 and bf16, on every prompt and position: the bar of test_gemma3_parity.py and test_llama_parity.py
  (test_a_model_the_reference_saved_matches_it_bit_for_bit). Both sides load the saved folder;
- Rastai's logits from the saved folder equal its logits from the older-layout folder the same weights came from, so
  either layout reads to the same model (test_both_layouts_load_to_the_same_logits).

What this does not prove: other transformers versions, real checkpoints from the Hub, real weights, GPU numerics. The
tiny configs use only the RoPE kinds they hold (Gemma 3 linear on full layers, Llama 2 none, Llama 3.2 llama3).
"""

import pytest
import torch
from hf_reference import (
    ATTENTION_EAGER,
    ATTENTION_SDPA,
    load_reference_model,
    reference_logits,
    save_reference_config,
    save_reference_model,
)
from parity_models import load_rastai_model, rastai_logits, read_config
from parity_prompts import build_parity_prompts
from rastai_models.attention_kernel import KERNEL_EAGER, KERNEL_SDPA

# Each tiny config (the older layout) and, beside it, the config transformers 5.17.0 writes for it.
TINY_CONFIGS = (
    "models/gemma3/config.json",
    "models/llama/llama2/config.json",
    "models/llama/llama3_2/config.json",
)
SAVED_CONFIG_FOLDER = "rope_parameters"
CONFIG_FILE_NAME = "config.json"
# The older layout's keys the pinned transformers drops when it writes a config, and the key it writes instead.
OLDER_LAYOUT_KEYS = ("rope_theta", "rope_scaling", "rope_local_base_freq", "torch_dtype")
NEWER_LAYOUT_KEY = "rope_parameters"
# save_pretrained writes the model's own dtype into config.json; the committed config is the config's own save, which
# keeps the tiny config's dtype. Every other key is the same in both.
DTYPE_KEY = "dtype"
DTYPES = (torch.float32, torch.bfloat16)
DTYPE_NAMES = ("float32", "bfloat16")
SAME_KERNEL_PAIRS = ((KERNEL_EAGER, ATTENTION_EAGER), (KERNEL_SDPA, ATTENTION_SDPA))
# The reference model whose save_pretrained writes the folder: loaded in float32, so the saved weights are the drawn
# float32 values exactly.
SAVED_MODEL_DTYPE = torch.float32


@pytest.fixture(scope="module", params=TINY_CONFIGS)
def config_file(request, fixtures_folder):
    return fixtures_folder / request.param


@pytest.fixture(scope="module")
def committed_saved_config(config_file) -> dict:
    return read_config(config_file.parent / SAVED_CONFIG_FOLDER / CONFIG_FILE_NAME)


@pytest.fixture(scope="module")
def older_folder(random_weight_folder, config_file):
    """Seeded random weights written by our writer, with the older-layout tiny config."""
    return random_weight_folder(config_file)


@pytest.fixture(scope="module")
def saved_folder(older_folder, tmp_path_factory):
    """The reference model of the older folder, written back by transformers' own model.save_pretrained."""
    model = load_reference_model(older_folder, SAVED_MODEL_DTYPE, ATTENTION_EAGER)
    return save_reference_model(model, tmp_path_factory.mktemp("saved-by-reference"))


@pytest.fixture(scope="module")
def prompts(config_file):
    return build_parity_prompts(read_config(config_file))


def reference_tables(folder, dtype: torch.dtype, attention: str, prompts) -> dict:
    model = load_reference_model(folder, dtype, attention)
    return {prompt.name: reference_logits(model, list(prompt.token_ids)) for prompt in prompts}


def rastai_tables(folder, dtype: torch.dtype, kernel: str, prompts) -> dict:
    model = load_rastai_model(folder, dtype)
    return {prompt.name: rastai_logits(model, list(prompt.token_ids), kernel) for prompt in prompts}


def unequal_prompts(expected: dict, actual: dict) -> list[str]:
    return [name for name in expected if not torch.equal(expected[name], actual[name])]


def test_the_committed_configs_are_what_the_reference_writes(config_file, committed_saved_config, tmp_path):
    """The committed saved config is the pinned transformers' own output for the tiny config, key for key and value
    for value (the file itself is prettier's formatting of it)."""
    written = read_config(save_reference_config(config_file.parent, tmp_path))
    assert written == committed_saved_config


def test_the_reference_writes_the_newer_layout_and_drops_the_older_one(committed_saved_config, saved_folder):
    """What #343 is about: the pinned transformers writes rope_parameters and none of the older RoPE keys, both when
    it saves a config and when it saves a model, so the tests below exercise the newer layout and nothing else."""
    saved_model_config = read_config(saved_folder / CONFIG_FILE_NAME)
    for config in (committed_saved_config, saved_model_config):
        assert NEWER_LAYOUT_KEY in config
        assert [key for key in OLDER_LAYOUT_KEYS if key in config] == []
    without_dtype = {key: value for key, value in saved_model_config.items() if key != DTYPE_KEY}
    assert without_dtype == {key: value for key, value in committed_saved_config.items() if key != DTYPE_KEY}


@pytest.mark.parametrize(("kernel", "attention"), SAME_KERNEL_PAIRS)
@pytest.mark.parametrize("dtype", DTYPES, ids=DTYPE_NAMES)
def test_a_model_the_reference_saved_matches_it_bit_for_bit(saved_folder, prompts, dtype, kernel, attention):
    expected = reference_tables(saved_folder, dtype, attention, prompts)
    actual = rastai_tables(saved_folder, dtype, kernel, prompts)
    assert unequal_prompts(expected, actual) == []


@pytest.mark.parametrize("dtype", DTYPES, ids=DTYPE_NAMES)
def test_both_layouts_load_to_the_same_logits(older_folder, saved_folder, prompts, dtype):
    expected = rastai_tables(older_folder, dtype, KERNEL_EAGER, prompts)
    actual = rastai_tables(saved_folder, dtype, KERNEL_EAGER, prompts)
    assert unequal_prompts(expected, actual) == []
