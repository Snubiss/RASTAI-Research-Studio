"""The parity harness itself (plan M2-08): identical models give exactly zero difference, a perturbed weight fails
with the prompt, the position and |Δlogit|, and the reference is transformers' own class for the config, loaded
strictly and never from the Hub. The families' parity tests (test_<family>_parity.py, M2-09) use these pieces.

Zero difference here means bit-identical logits (torch.equal, dtype included) and a max |Δlogit| of exactly 0.0
under compare_logits, for each side against itself loaded twice from one folder: transformers with eager and sdpa
attention, Rastai with its eager, sdpa and math kernels, each in fp32 and bf16, on the CPU. Every test runs on each
tiny config of fixtures/models/ (Gemma 3, Llama 2, Llama 3.2) through the same code.

Rastai against the reference, side against side, is not asserted here: the family modules (test_gemma3_parity.py and
test_llama_parity.py, M2-09) hold each tiny config's logits to the reference's bit for bit at matching kernels
(eager with eager, sdpa with sdpa), in fp32 and bf16, on all four prompts, so the claim is tested once, there.

Bit identity holds on one CPU thread (tests/conftest.py CPU_THREADS): with 4, Llama 3.2's bf16 eager logits differ
from the reference's at one position of the long prompt by 3.9e-3, because our eager kernel's grouped matmul and
transformers' repeat_kv split a bf16 reduction across threads differently. fp32 and sdpa stay identical.

What tiny random weights exercise weakly (M2-08 review, N5): their logits stay small (|logit| at most about 5 for
Gemma 3, 3 for Llama), so Gemma's final softcap of 30 bends them by about 0.045 at most, a margin of only 6 to 9
times over the fp32 tolerance of 5e-3; and a llama3 RoPE factor off by 1% (|Δlogit| 4.5e-5) or a score scale off by
0.1% (1.1e-4) is far below that tolerance, so only bit identity sees them. Well exercised: the sliding window (128
tokens over a window of 4), all three llama3 frequency bands, grouped against plain heads and tied against untied
output layers.
"""

import os
import socket

import pytest
import torch
from hf_reference import (
    ATTENTION_EAGER,
    ATTENTION_SDPA,
    OFFLINE_ENVIRONMENT,
    load_config_from_hub,
    load_reference_config,
    load_reference_model,
    reference_class_name,
    reference_logits,
    reference_offline_mode,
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

# Every tiny config of fixtures/models/, with transformers' class for it. A family takes part with its config alone:
# nothing below is specific to one.
TINY_CONFIGS = {
    "models/gemma3/config.json": "Gemma3ForCausalLM",
    "models/llama/llama2/config.json": "LlamaForCausalLM",
    "models/llama/llama3_2/config.json": "LlamaForCausalLM",
}
TIE_KEY = "tie_word_embeddings"
HEAD_TENSOR = "lm_head.weight"
EMBEDDING_TENSOR = "model.embed_tokens.weight"
# Every logit passes through the final norm, so moving one of its values moves the whole table.
FINAL_NORM_TENSOR = "model.norm.weight"
PERTURBATION = 1.0
# A repository id that would download if anything reached the Hub.
HUB_REPOSITORY = "google/gemma-3-1b-it"
DTYPES = [torch.float32, torch.bfloat16]


@pytest.fixture(scope="module", params=sorted(TINY_CONFIGS))
def config_path(request):
    return request.param


@pytest.fixture(scope="module")
def config_file(fixtures_folder, config_path):
    return fixtures_folder / config_path


@pytest.fixture(scope="module")
def model_folder(random_weight_folder, config_file):
    return random_weight_folder(config_file)


@pytest.fixture(scope="module")
def prompts(config_file):
    return build_parity_prompts(read_config(config_file))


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
def test_the_reference_against_itself_gives_exactly_zero_difference(model_folder, prompts, dtype, attention):
    first = reference_tables(model_folder, dtype, attention, prompts)
    second = reference_tables(model_folder, dtype, attention, prompts)
    assert_zero_difference(first, second, prompts)


@pytest.mark.parametrize("dtype", DTYPES)
@pytest.mark.parametrize("kernel", [KERNEL_EAGER, KERNEL_SDPA, KERNEL_MATH])
def test_rastai_against_itself_gives_exactly_zero_difference(model_folder, prompts, dtype, kernel):
    first = rastai_tables(model_folder, dtype, kernel, prompts)
    second = rastai_tables(model_folder, dtype, kernel, prompts)
    assert_zero_difference(first, second, prompts)


def test_a_model_drifts_by_nothing_from_its_own_logits(model_folder, prompts) -> None:
    """The bf16 drift check with identical drifts on both sides passes (ratio 0 / 0 is no drift)."""
    tables = reference_tables(model_folder, torch.float32, ATTENTION_EAGER, prompts)
    for prompt in prompts:
        same = compare_logits(prompt.name, tables[prompt.name], tables[prompt.name], scored_positions(prompt))
        assert bf16_drift_problems(same, same) == []


def test_equal_bf16_drifts_always_pass(model_folder, prompts) -> None:
    """Two runs at the same kernel that give equal bf16 logits give equal drifts, and the bf16 check passes them,
    flipped near-ties and all: the reference's own bf16 drift against itself."""
    fp32 = reference_tables(model_folder, torch.float32, ATTENTION_EAGER, prompts)
    bf16 = reference_tables(model_folder, torch.bfloat16, ATTENTION_EAGER, prompts)
    for prompt in prompts:
        drift = compare_logits(prompt.name, fp32[prompt.name], bf16[prompt.name], scored_positions(prompt))
        assert drift.mean_abs_diff > 0.0
        assert bf16_drift_problems(drift, drift) == []


# ---- a perturbed weight fails with the position and |Δlogit| ----


def last_first_occurrence(token_ids: tuple[int, ...]) -> int:
    """The last position whose token appears nowhere before it."""
    return max(position for position, token_id in enumerate(token_ids) if token_id not in token_ids[:position])


def test_a_perturbed_weight_fails_with_the_prompt_position_and_difference(tmp_path, model_folder, prompts):
    """One embedding value of a token that first appears at a known position is moved. Rastai on that folder
    against the reference on the original: positions before it agree except in that token's own logit, the whole
    row moves from that position on, and the failure names the prompt, the position of the largest |Δlogit| and
    its value."""
    prompt = next(prompt for prompt in prompts if prompt.name == SHORT_PROMPT_NAME)
    position = last_first_occurrence(prompt.token_ids)
    token_id = prompt.token_ids[position]
    perturbed = write_perturbed_folder(
        model_folder, tmp_path / "perturbed", EMBEDDING_TENSOR, (token_id, 0), PERTURBATION
    )

    reference = reference_tables(model_folder, torch.float32, ATTENTION_EAGER, [prompt])[prompt.name]
    candidate = rastai_tables(perturbed, torch.float32, KERNEL_EAGER, [prompt])[prompt.name]
    comparison = compare_logits(prompt.name, reference, candidate, scored_positions(prompt))
    problems = fp32_parity_problems(comparison)

    difference = (reference - candidate).abs()
    # A tied head shares the embedding, so before the position only that token's own logit can move; from the
    # position on, the changed input moves every logit.
    other_columns = difference.clone()
    other_columns[:, token_id] = 0.0
    assert torch.equal(other_columns[:position], torch.zeros_like(other_columns[:position]))
    assert float(other_columns[position].max()) > 0.0
    # The tied column can make an earlier position the worst one, so the expected position is found here.
    row_maxima = difference.max(dim=1).values
    worst_position = max(scored_positions(prompt), key=lambda scored: float(row_maxima[scored]))
    measured = float(row_maxima[worst_position])
    assert problems, "a perturbed weight passed the fp32 criteria"
    assert f"prompt {SHORT_PROMPT_NAME!r}" in problems[0]
    assert f"at position {worst_position} " in problems[0]
    assert f"max |Δlogit| {measured:.3e}" in problems[0]


def test_a_perturbed_weight_fails_the_bf16_drift_check(tmp_path, model_folder, prompts) -> None:
    perturbed = write_perturbed_folder(model_folder, tmp_path / "perturbed", FINAL_NORM_TENSOR, (0,), PERTURBATION)
    fp32 = reference_tables(model_folder, torch.float32, ATTENTION_EAGER, prompts)
    reference_bf16 = reference_tables(model_folder, torch.bfloat16, ATTENTION_EAGER, prompts)
    rastai_bf16 = rastai_tables(perturbed, torch.bfloat16, KERNEL_EAGER, prompts)
    failed = []
    for prompt in prompts:
        positions = scored_positions(prompt)
        reference_drift = compare_logits(prompt.name, fp32[prompt.name], reference_bf16[prompt.name], positions)
        rastai_drift = compare_logits(prompt.name, fp32[prompt.name], rastai_bf16[prompt.name], positions)
        failed += bf16_drift_problems(reference_drift, rastai_drift)
    assert any("times the reference's" in problem for problem in failed)


def test_decode_through_the_caches_equals_one_full_pass_and_a_shifted_table_fails(model_folder, prompts):
    model = load_rastai_model(model_folder, torch.float32)
    for prompt in prompts:
        token_ids = list(prompt.token_ids)
        positions = decoded_positions(token_ids, DECODED_TOKEN_COUNT)
        full = rastai_logits(model, token_ids, KERNEL_SDPA)
        decoded = rastai_decoded_logits(model, token_ids, DECODED_TOKEN_COUNT)
        assert decode_problems(compare_logits(prompt.name, full, decoded, positions)) == []
        shifted = decode_problems(compare_logits(prompt.name, full, decoded.roll(1, dims=0), positions))
        assert shifted and f"prompt {prompt.name!r}" in shifted[0]


# ---- the reference: transformers' own class, strict, offline ----


def test_the_reference_is_transformers_own_class_for_the_config(model_folder, config_path) -> None:
    assert reference_class_name(model_folder) == TINY_CONFIGS[config_path]


def test_the_reference_names_come_from_transformers_with_a_tied_head_left_out(model_folder, config_file) -> None:
    names = set(reference_tensor_shapes(model_folder))
    assert EMBEDDING_TENSOR in names
    # transformers ties the head unless the config says not to (Llama 2 has its own lm_head).
    tied = read_config(config_file).get(TIE_KEY, True)
    assert (HEAD_TENSOR in names) == (not tied)
    assert names == set(read_weights(model_folder))


def test_the_reference_refuses_a_folder_with_a_missing_weight(tmp_path, model_folder) -> None:
    tensors = read_weights(model_folder)
    del tensors[FINAL_NORM_TENSOR]
    folder = tmp_path / "missing"
    folder.mkdir()
    (folder / CONFIG_FILE_NAME).write_bytes((model_folder / CONFIG_FILE_NAME).read_bytes())
    write_weight_files(folder, tensors, ONE_SHARD_BYTES)
    with pytest.raises(ValueError, match=FINAL_NORM_TENSOR):
        load_reference_model(folder, torch.float32, ATTENTION_EAGER)


def test_the_reference_never_reaches_the_hub(monkeypatch) -> None:
    """The offline variables are set, the Hub client read them when it was imported (it reads them only then), and a
    load that doesn't pass local_files_only still fails, as offline mode makes it, without trying the network: every
    host lookup and socket connection is recorded and refused, and none may happen. (transformers turns a refused
    connection into the same OSError as offline mode, so the record, not the exception, is the evidence.)"""
    for name, value in OFFLINE_ENVIRONMENT.items():
        assert os.environ[name] == value
    assert reference_offline_mode()
    attempts = []

    def refuse_network(*arguments, **keywords):
        attempts.append(arguments[:1])
        raise OSError("network refused by the test")

    monkeypatch.setattr(socket, "getaddrinfo", refuse_network)
    monkeypatch.setattr(socket, "create_connection", refuse_network)
    monkeypatch.setattr(socket.socket, "connect", refuse_network)
    with pytest.raises(OSError):
        load_config_from_hub(HUB_REPOSITORY)
    assert attempts == []
    with pytest.raises(OSError):
        load_reference_config(HUB_REPOSITORY)
