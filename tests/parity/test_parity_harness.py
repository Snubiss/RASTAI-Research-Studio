"""The parity harness itself (plan M2-08): identical models give exactly zero difference, a perturbed weight fails
with the prompt, the position and |Δlogit|, and the reference is transformers' own class for the config, loaded
strictly and never from the Hub. The families' parity tests (test_<family>_parity.py, M2-09) use these pieces.

Zero difference here means bit-identical logits (torch.equal, dtype included) and a max |Δlogit| of exactly 0.0
under compare_logits, for each side against itself loaded twice from one folder: transformers with eager and sdpa
attention, Rastai with its eager, sdpa and math kernels, each in fp32 and bf16, on the CPU.
"""

import os

import pytest
import torch
from hf_reference import (
    ATTENTION_EAGER,
    ATTENTION_SDPA,
    OFFLINE_ENVIRONMENT,
    load_reference_config,
    load_reference_model,
    reference_class_name,
    reference_logits,
    reference_tensor_shapes,
)
from parity_criteria import (
    DECODED_TOKEN_COUNT,
    bf16_drift_problems,
    bit_identity_problems,
    compare_logits,
    decode_problems,
    fp32_parity_problems,
)
from parity_models import (
    CONFIG_FILE_NAME,
    ONE_SHARD_BYTES,
    decoded_positions,
    load_rastai_model,
    rastai_decoded_logits,
    rastai_logits,
    read_config,
    read_weights,
    write_perturbed_folder,
)
from parity_prompts import SHORT_PROMPT_NAME, build_parity_prompts, scored_positions
from rastai_models import write_weight_files
from rastai_models.attention_kernel import KERNEL_EAGER, KERNEL_MATH, KERNEL_SDPA

GEMMA3_CONFIG = "models/gemma3/config.json"
GEMMA3_REFERENCE_CLASS = "Gemma3ForCausalLM"
EMBEDDING_TENSOR = "model.embed_tokens.weight"
# Every logit passes through the final norm, so moving one of its values moves the whole table.
FINAL_NORM_TENSOR = "model.norm.weight"
PERTURBATION = 1.0
# A repository id that would download if anything reached the Hub.
HUB_REPOSITORY = "google/gemma-3-1b-it"
DTYPES = [torch.float32, torch.bfloat16]


@pytest.fixture(scope="module")
def gemma3_config_file(fixtures_folder):
    return fixtures_folder / GEMMA3_CONFIG


@pytest.fixture(scope="module")
def gemma3_folder(random_weight_folder, gemma3_config_file):
    return random_weight_folder(gemma3_config_file)


@pytest.fixture(scope="module")
def gemma3_prompts(gemma3_config_file):
    return build_parity_prompts(read_config(gemma3_config_file))


def reference_tables(folder, dtype, attention, prompts) -> dict:
    model = load_reference_model(folder, dtype, attention)
    return {prompt.name: reference_logits(model, list(prompt.token_ids)) for prompt in prompts}


def rastai_tables(folder, dtype, kernel, prompts) -> dict:
    model = load_rastai_model(folder, dtype)
    return {prompt.name: rastai_logits(model, list(prompt.token_ids), kernel) for prompt in prompts}


def assert_zero_difference(first: dict, second: dict, prompts) -> None:
    for prompt in prompts:
        comparison = compare_logits(prompt.name, first[prompt.name], second[prompt.name], scored_positions(prompt))
        assert comparison.identical, prompt.name
        assert comparison.max_abs_diff == 0.0, prompt.name
        assert comparison.top1_agreement == 1.0, prompt.name
        assert fp32_parity_problems(comparison) == []
        assert bit_identity_problems(comparison) == []


# ---- identical models give zero difference ----


@pytest.mark.parametrize("dtype", DTYPES)
@pytest.mark.parametrize("attention", [ATTENTION_EAGER, ATTENTION_SDPA])
def test_the_reference_against_itself_gives_exactly_zero_difference(gemma3_folder, gemma3_prompts, dtype, attention):
    first = reference_tables(gemma3_folder, dtype, attention, gemma3_prompts)
    second = reference_tables(gemma3_folder, dtype, attention, gemma3_prompts)
    assert_zero_difference(first, second, gemma3_prompts)


@pytest.mark.parametrize("dtype", DTYPES)
@pytest.mark.parametrize("kernel", [KERNEL_EAGER, KERNEL_SDPA, KERNEL_MATH])
def test_rastai_against_itself_gives_exactly_zero_difference(gemma3_folder, gemma3_prompts, dtype, kernel):
    first = rastai_tables(gemma3_folder, dtype, kernel, gemma3_prompts)
    second = rastai_tables(gemma3_folder, dtype, kernel, gemma3_prompts)
    assert_zero_difference(first, second, gemma3_prompts)


def test_a_model_drifts_by_nothing_from_its_own_logits(gemma3_folder, gemma3_prompts) -> None:
    """The bf16 drift check with identical drifts on both sides passes (ratio 0 / 0 is no drift)."""
    tables = reference_tables(gemma3_folder, torch.float32, ATTENTION_EAGER, gemma3_prompts)
    for prompt in gemma3_prompts:
        same = compare_logits(prompt.name, tables[prompt.name], tables[prompt.name], scored_positions(prompt))
        assert bf16_drift_problems(same, same) == []


# ---- a perturbed weight fails with the position and |Δlogit| ----


def last_first_occurrence(token_ids: tuple[int, ...]) -> int:
    """The last position whose token appears nowhere before it."""
    return max(position for position, token_id in enumerate(token_ids) if token_id not in token_ids[:position])


def test_a_perturbed_weight_fails_with_the_prompt_position_and_difference(tmp_path, gemma3_folder, gemma3_prompts):
    """One embedding value of a token that first appears at a known position is moved. Rastai on that folder
    against the reference on the original: positions before it agree except in that token's own logit, and the
    failure names the prompt, the position and the |Δlogit| measured there."""
    prompt = next(prompt for prompt in gemma3_prompts if prompt.name == SHORT_PROMPT_NAME)
    position = last_first_occurrence(prompt.token_ids)
    token_id = prompt.token_ids[position]
    perturbed = write_perturbed_folder(
        gemma3_folder, tmp_path / "perturbed", EMBEDDING_TENSOR, (token_id, 0), PERTURBATION
    )

    reference = reference_tables(gemma3_folder, torch.float32, ATTENTION_EAGER, [prompt])[prompt.name]
    candidate = rastai_tables(perturbed, torch.float32, KERNEL_EAGER, [prompt])[prompt.name]
    comparison = compare_logits(prompt.name, reference, candidate, scored_positions(prompt))
    problems = fp32_parity_problems(comparison)

    difference = (reference - candidate).abs()
    # The head is tied to the embedding, so before the position only that token's own logit can move.
    before = difference[:position].clone()
    before[:, token_id] = 0.0
    assert torch.equal(before, torch.zeros_like(before))
    measured = float(difference[position].max())
    assert measured > 0.0
    assert problems, "a perturbed weight passed the fp32 criteria"
    assert f"prompt {SHORT_PROMPT_NAME!r}" in problems[0]
    assert f"at position {position} " in problems[0]
    assert f"max |Δlogit| {measured:.3e}" in problems[0]


def test_a_perturbed_weight_fails_the_bf16_drift_check(tmp_path, gemma3_folder, gemma3_prompts) -> None:
    perturbed = write_perturbed_folder(gemma3_folder, tmp_path / "perturbed", FINAL_NORM_TENSOR, (0,), PERTURBATION)
    fp32 = reference_tables(gemma3_folder, torch.float32, ATTENTION_EAGER, gemma3_prompts)
    reference_bf16 = reference_tables(gemma3_folder, torch.bfloat16, ATTENTION_EAGER, gemma3_prompts)
    rastai_bf16 = rastai_tables(perturbed, torch.bfloat16, KERNEL_EAGER, gemma3_prompts)
    failed = []
    for prompt in gemma3_prompts:
        positions = scored_positions(prompt)
        reference_drift = compare_logits(prompt.name, fp32[prompt.name], reference_bf16[prompt.name], positions)
        rastai_drift = compare_logits(prompt.name, fp32[prompt.name], rastai_bf16[prompt.name], positions)
        failed += bf16_drift_problems(reference_drift, rastai_drift)
    assert any("times the reference's" in problem for problem in failed)


def test_decode_through_the_caches_equals_one_full_pass_and_a_shifted_table_fails(gemma3_folder, gemma3_prompts):
    model = load_rastai_model(gemma3_folder, torch.float32)
    for prompt in gemma3_prompts:
        token_ids = list(prompt.token_ids)
        positions = decoded_positions(token_ids, DECODED_TOKEN_COUNT)
        full = rastai_logits(model, token_ids, KERNEL_SDPA)
        decoded = rastai_decoded_logits(model, token_ids, DECODED_TOKEN_COUNT)
        assert decode_problems(compare_logits(prompt.name, full, decoded, positions)) == []
        shifted = decode_problems(compare_logits(prompt.name, full, decoded.roll(1, dims=0), positions))
        assert shifted and f"prompt {prompt.name!r}" in shifted[0]


# ---- the reference: transformers' own class, strict, offline ----


def test_the_reference_is_transformers_own_gemma3_class(gemma3_folder) -> None:
    assert reference_class_name(gemma3_folder) == GEMMA3_REFERENCE_CLASS


def test_the_reference_names_come_from_transformers_without_the_tied_head(gemma3_folder) -> None:
    names = set(reference_tensor_shapes(gemma3_folder))
    assert EMBEDDING_TENSOR in names
    assert "lm_head.weight" not in names
    assert names == set(read_weights(gemma3_folder))


def test_the_reference_refuses_a_folder_with_a_missing_weight(tmp_path, gemma3_folder) -> None:
    tensors = read_weights(gemma3_folder)
    del tensors[FINAL_NORM_TENSOR]
    folder = tmp_path / "missing"
    folder.mkdir()
    (folder / CONFIG_FILE_NAME).write_bytes((gemma3_folder / CONFIG_FILE_NAME).read_bytes())
    write_weight_files(folder, tensors, ONE_SHARD_BYTES)
    with pytest.raises(ValueError, match=FINAL_NORM_TENSOR):
        load_reference_model(folder, torch.float32, ATTENTION_EAGER)


def test_the_reference_never_reaches_the_hub() -> None:
    for name, value in OFFLINE_ENVIRONMENT.items():
        assert os.environ[name] == value
    with pytest.raises(OSError):
        load_reference_config(HUB_REPOSITORY)
