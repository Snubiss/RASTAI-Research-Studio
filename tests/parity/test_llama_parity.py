"""Llama parity on the two tiny random-weight configs, Llama 2 and Llama 3.2 (plan M2-09, issue #65; spec §17;
layout python.md 12): Rastai's runtime against transformers' LlamaForCausalLM, from one folder of seeded random
weights written by our writer per config, on the four prompts of parity_prompts.py. Every test runs on both configs.

Why bit identity is the gate here. Spike 01's statistics (the bf16 drift ratio of 1.25, its top-1 margin of 1 point, the
mean KL) were fixed for a real model scored over thousands of positions. On a tiny random-weight model they are both too
noisy and too weak: Rastai's bf16 sdpa logits, bit-identical to the reference's own bf16 sdpa, fail the top-1 margin
against the reference's bf16 eager on Llama 3.2's chat and code prompts (one or two flipped near-ties), while switching
Llama's norms to scale before the cast (`scale_after_cast` off, a real bf16 rounding bug) leaves the drift ratio between
0.76 and 1.05 and passes. Bit identity sees it, and the smaller bugs the fp32 bound of 5e-3 can't: a score scale off by
0.1%, a llama3 RoPE factor off by 1%, or Llama 2's scale divided by √8 instead of multiplied by 8 ** -0.5.
test_logits_are_bit_identical_to_the_reference_at_the_same_kernel holds Rastai's logits to the reference's with
torch.equal, eager with eager and sdpa with sdpa, in fp32 and bf16, on every prompt and every position: stricter than
the issue, which asks bit identity of eager Gemma 3 alone. It holds on the CPU, on one thread (tests/conftest.py
CPU_THREADS: with 4, Llama 3.2's bf16 eager logits differ at one position of the long prompt by 3.9e-3, because our
eager kernel's grouped matmul and transformers' repeat_kv split the bf16 reduction differently) and with torch
2.14.1+cpu and transformers 5.17.0 (python/envs/cpu/uv.lock), the pair the bit identity was measured with; a torch or
transformers upgrade that breaks it is a difference to investigate and explain, not a reason to loosen the test by
reflex. The spike's constants stay in parity_criteria.py for real weights (M2-10).

The spec's clauses keep a test each, named after it, and none of them can fail on logits that are equal:
- fp32 max |Δlogit| ≤ 5e-3 (test_fp32_max_abs_logit_difference_is_within_the_limit) and top-1 agreement on every scored
  position (test_fp32_top1_agrees_on_every_scored_position), for every prompt, each of Rastai's kernels (eager, sdpa,
  math) against each of the reference's (eager, sdpa). Rastai's math kernel has no counterpart in transformers; see
  below for its bf16 bound.
- bf16 drift from fp32 no worse than the reference's own (test_bf16_drift_from_fp32_is_no_worse_than_the_references):
  parity_criteria.bf16_drift_problems with everything at one kernel: Rastai's bf16 eager logits and the reference's
  bf16 eager logits, each measured from the reference's fp32 eager logits, and the same for sdpa, so equal logits
  give equal drifts and always pass.
- decode through the KV caches equals one full pass (test_decode_through_the_caches_equals_one_full_pass): the last
  DECODED_TOKEN_COUNT tokens one at a time against the full pass of each kernel, in fp32, within 5e-3.
- template-forced positions skipped (test_template_forced_positions_are_not_scored): on the chat prompt, Rastai's logits
  with every forced row replaced by nonsense still pass, the same table fails when every position is compared, and a
  scored row changed the same way fails. The chat template is Gemma 3's (fixtures/parity/README.md): for random weights
  only the skipped positions depend on it.

Rastai's math kernel, beyond the spec's clauses: in fp32 it is held to the bounds above; in bf16
(test_bf16_math_kernel_drifts_from_fp32_no_more_than_the_eager_kernel) its drift from the reference's fp32 eager logits
may be at most BF16_DRIFT_RATIO_LIMIT times that of Rastai's own bf16 eager logits, which are bit-identical to the
reference's. The ratio alone, with no top-1 margin; measured at 0.87 to 1.04 (Llama 3.2's chat prompt the lowest, Llama
2's short one the highest) on the four prompts.

What this does not prove: the weights are random and tiny (hidden size 32, 3 or 4 layers, a vocabulary of 96; Llama 2's
context of 64 cuts its long prompt to 64 tokens) and run on the CPU. It says nothing about real Llama weights, their
tensor names in a real checkpoint, a real tokenizer or Llama's own chat template, or GPU numerics, TF32 and the GPU's
SDPA kernels: those are the nightly real-weight parity (M2-10). Bit identity is measured on this CPU, one thread, and
torch 2.14.1+cpu and transformers 5.17.0 (python/envs/cpu/uv.lock) only.

The template-forced test checks the skip only: that positions in the forced set are left out and the others are not.
Whether the set is right, that it holds the positions the template wrote and no others, rests on test_template_forced.py
(M2-08, #342), which checks find_template_forced_positions and message_spans on their own. bf16 decode through the KV
caches is not tested: the decode test runs in fp32 only, and the issue asks no more.
"""

import pytest
import torch
from hf_reference import ATTENTION_EAGER, ATTENTION_SDPA, load_reference_model, reference_logits
from parity_criteria import (
    BF16_DRIFT_RATIO_LIMIT,
    DECODED_TOKEN_COUNT,
    FP32_MAX_ABS_LOGIT_DIFF_LIMIT,
    FP32_TOP1_AGREEMENT_REQUIRED,
    bf16_drift_problems,
    bit_identity_problems,
    compare_logits,
    decode_problems,
    drift_ratio,
    fp32_parity_problems,
)
from parity_models import (
    RASTAI_KERNELS,
    decoded_positions,
    load_rastai_model,
    rastai_decoded_logits,
    rastai_logits,
    read_config,
)
from parity_prompts import CHAT_PROMPT_NAME, build_parity_prompts, scored_positions
from rastai_models.attention_kernel import KERNEL_EAGER, KERNEL_MATH, KERNEL_SDPA

# Both tiny configs of fixtures/models/llama/ (its README): Llama 2 (multi-head, untied head, no RoPE scaling) and
# Llama 3.2 (grouped heads, tied head, llama3 RoPE scaling).
LLAMA_CONFIGS = ("models/llama/llama2/config.json", "models/llama/llama3_2/config.json")
DTYPES = (torch.float32, torch.bfloat16)
DTYPE_NAMES = ("float32", "bfloat16")  # the test ids of DTYPES
REFERENCE_ATTENTIONS = (ATTENTION_EAGER, ATTENTION_SDPA)
# Rastai's kernel and the reference's attention implementation that run the same computation.
SAME_KERNEL_PAIRS = ((KERNEL_EAGER, ATTENTION_EAGER), (KERNEL_SDPA, ATTENTION_SDPA))
# Added to a row's logit of its own worst token, so that token becomes the row's top-1 whatever the row held.
NONSENSE_LOGIT = 1e4


@pytest.fixture(scope="module", params=LLAMA_CONFIGS)
def config_file(request, fixtures_folder):
    return fixtures_folder / request.param


@pytest.fixture(scope="module")
def model_folder(random_weight_folder, config_file):
    return random_weight_folder(config_file)


@pytest.fixture(scope="module")
def prompts(config_file):
    return build_parity_prompts(read_config(config_file))


def reference_tables(folder, dtype: torch.dtype, attention: str, prompts) -> dict:
    model = load_reference_model(folder, dtype, attention)
    return {prompt.name: reference_logits(model, list(prompt.token_ids)) for prompt in prompts}


def rastai_tables(model, kernel: str, prompts) -> dict:
    return {prompt.name: rastai_logits(model, list(prompt.token_ids), kernel) for prompt in prompts}


@pytest.fixture(scope="module")
def reference(model_folder, prompts) -> dict:
    """The reference's logits by (dtype, attention), then by prompt name."""
    tables = {}
    for dtype in DTYPES:
        for attention in REFERENCE_ATTENTIONS:
            tables[dtype, attention] = reference_tables(model_folder, dtype, attention, prompts)
    return tables


@pytest.fixture(scope="module")
def rastai_models(model_folder) -> dict:
    return {dtype: load_rastai_model(model_folder, dtype) for dtype in DTYPES}


@pytest.fixture(scope="module")
def rastai(rastai_models, prompts) -> dict:
    """Rastai's logits by (dtype, kernel), then by prompt name."""
    tables = {}
    for dtype, model in rastai_models.items():
        for kernel in RASTAI_KERNELS:
            tables[dtype, kernel] = rastai_tables(model, kernel, prompts)
    return tables


# ---- bit identity: the gate on tiny random weights ----


@pytest.mark.parametrize(("kernel", "attention"), SAME_KERNEL_PAIRS)
@pytest.mark.parametrize("dtype", DTYPES, ids=DTYPE_NAMES)
def test_logits_are_bit_identical_to_the_reference_at_the_same_kernel(
    reference, rastai, prompts, dtype, kernel, attention
):
    """Every position, forced ones included: an exact path has no position where a difference is allowed."""
    problems = []
    for prompt in prompts:
        expected = reference[dtype, attention][prompt.name]
        actual = rastai[dtype, kernel][prompt.name]
        if not torch.equal(expected, actual):
            all_positions = list(range(len(prompt.token_ids)))
            problems += bit_identity_problems(compare_logits(prompt.name, expected, actual, all_positions))
    assert problems == []


# ---- fp32: the spec's bound ----


def fp32_comparisons(reference, rastai, prompts, kernel: str, attention: str) -> list:
    reference_fp32 = reference[torch.float32, attention]
    rastai_fp32 = rastai[torch.float32, kernel]
    return [
        compare_logits(prompt.name, reference_fp32[prompt.name], rastai_fp32[prompt.name], scored_positions(prompt))
        for prompt in prompts
    ]


@pytest.mark.parametrize("attention", REFERENCE_ATTENTIONS)
@pytest.mark.parametrize("kernel", RASTAI_KERNELS)
def test_fp32_max_abs_logit_difference_is_within_the_limit(reference, rastai, prompts, kernel, attention):
    for comparison in fp32_comparisons(reference, rastai, prompts, kernel, attention):
        assert comparison.max_abs_diff <= FP32_MAX_ABS_LOGIT_DIFF_LIMIT, fp32_parity_problems(comparison)


@pytest.mark.parametrize("attention", REFERENCE_ATTENTIONS)
@pytest.mark.parametrize("kernel", RASTAI_KERNELS)
def test_fp32_top1_agrees_on_every_scored_position(reference, rastai, prompts, kernel, attention):
    for comparison in fp32_comparisons(reference, rastai, prompts, kernel, attention):
        assert comparison.top1_agreement >= FP32_TOP1_AGREEMENT_REQUIRED, fp32_parity_problems(comparison)


# ---- bf16: the spec's drift clause, at the same kernel ----


@pytest.mark.parametrize(("kernel", "attention"), SAME_KERNEL_PAIRS)
def test_bf16_drift_from_fp32_is_no_worse_than_the_references(reference, rastai, prompts, kernel, attention):
    fp32 = reference[torch.float32, attention]
    problems = []
    for prompt in prompts:
        positions = scored_positions(prompt)
        reference_bf16 = reference[torch.bfloat16, attention][prompt.name]
        rastai_bf16 = rastai[torch.bfloat16, kernel][prompt.name]
        reference_drift = compare_logits(prompt.name, fp32[prompt.name], reference_bf16, positions)
        rastai_drift = compare_logits(prompt.name, fp32[prompt.name], rastai_bf16, positions)
        problems += bf16_drift_problems(reference_drift, rastai_drift)
    assert problems == []


# ---- bf16: the math kernel, against Rastai's own eager kernel ----


def test_bf16_math_kernel_drifts_from_fp32_no_more_than_the_eager_kernel(reference, rastai, prompts):
    """The math kernel has no counterpart in the reference, so its bf16 logits are held to Rastai's bf16 eager logits
    (bit-identical to the reference's, above): each measured from the reference's fp32 eager logits, the math
    kernel's mean |Δlogit| may be at most BF16_DRIFT_RATIO_LIMIT times the eager kernel's. The drift ratio alone, no
    top-1 margin: on a few dozen positions one flipped near-tie is more than the margin. It can't pass for want of
    something to compare: the eager drift must be above zero (a bf16 run that isn't one would leave both drifts at
    zero and the ratio at 0), and the math kernel's logits must not be the eager kernel's (a kernel name lost on the
    way would compare eager with itself and give a ratio of 1)."""
    fp32 = reference[torch.float32, ATTENTION_EAGER]
    problems = []
    for prompt in prompts:
        positions = scored_positions(prompt)
        eager_bf16 = rastai[torch.bfloat16, KERNEL_EAGER][prompt.name]
        math_bf16 = rastai[torch.bfloat16, KERNEL_MATH][prompt.name]
        assert not torch.equal(math_bf16, eager_bf16), f"prompt {prompt.name!r}: the math kernel's logits are eager's"
        eager_drift = compare_logits(prompt.name, fp32[prompt.name], eager_bf16, positions)
        math_drift = compare_logits(prompt.name, fp32[prompt.name], math_bf16, positions)
        assert eager_drift.mean_abs_diff > 0.0, f"prompt {prompt.name!r}: the bf16 eager logits don't drift from fp32"
        ratio = drift_ratio(eager_drift, math_drift)
        if ratio > BF16_DRIFT_RATIO_LIMIT:
            problems.append(
                f"prompt {prompt.name!r}: the math kernel's bf16 drift from fp32 is {ratio:.3f} times the eager"
                f" kernel's (mean |Δlogit| {math_drift.mean_abs_diff:.3e} against {eager_drift.mean_abs_diff:.3e}),"
                f" over {BF16_DRIFT_RATIO_LIMIT}"
            )
    assert problems == []


# ---- decode ----


@pytest.fixture(scope="module")
def decoded(rastai_models, prompts) -> dict:
    """Rastai's fp32 logits through the KV caches (parity_models.rastai_decoded_logits), by prompt name."""
    model = rastai_models[torch.float32]
    return {
        prompt.name: rastai_decoded_logits(model, list(prompt.token_ids), DECODED_TOKEN_COUNT) for prompt in prompts
    }


@pytest.mark.parametrize("kernel", RASTAI_KERNELS)
def test_decode_through_the_caches_equals_one_full_pass(rastai, decoded, prompts, kernel):
    problems = []
    for prompt in prompts:
        positions = decoded_positions(list(prompt.token_ids), DECODED_TOKEN_COUNT)
        full_pass = rastai[torch.float32, kernel][prompt.name]
        problems += decode_problems(compare_logits(prompt.name, full_pass, decoded[prompt.name], positions))
    assert problems == []


# ---- template-forced positions ----


def with_nonsense_rows(logits: torch.Tensor, positions) -> torch.Tensor:
    """A copy whose rows at `positions` predict the row's least likely token by a wide margin: a guess no parity
    check could accept, top-1 and |Δlogit| both."""
    changed = logits.clone()
    for position in positions:
        worst_token = int(changed[position].argmin())
        changed[position, worst_token] += NONSENSE_LOGIT
    return changed


def test_template_forced_positions_are_not_scored(rastai, prompts):
    """Rastai's chat logits against a copy of themselves with nonsense rows, so the skip alone is under test here (the
    tests above hold the scored positions to the reference)."""
    chat = next(prompt for prompt in prompts if prompt.name == CHAT_PROMPT_NAME)
    forced = sorted(chat.forced_positions)
    scored = scored_positions(chat)
    assert forced, "the chat prompt has no template-forced position to skip"
    logits = rastai[torch.float32, KERNEL_EAGER][CHAT_PROMPT_NAME]

    nonsense_at_forced = with_nonsense_rows(logits, forced)
    assert fp32_parity_problems(compare_logits(CHAT_PROMPT_NAME, logits, nonsense_at_forced, scored)) == []
    # The same table fails once the forced positions are compared, so the pass above is the skip, not a blind check.
    all_positions = list(range(len(chat.token_ids)))
    unskipped = compare_logits(CHAT_PROMPT_NAME, logits, nonsense_at_forced, all_positions)
    assert unskipped.top1_disagreements == tuple(forced)
    assert fp32_parity_problems(unskipped)
    # And a scored position changed the same way fails with only the scored positions compared.
    nonsense_at_scored = with_nonsense_rows(logits, [scored[0]])
    assert fp32_parity_problems(compare_logits(CHAT_PROMPT_NAME, logits, nonsense_at_scored, scored))
