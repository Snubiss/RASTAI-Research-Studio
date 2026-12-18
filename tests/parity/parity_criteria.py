"""The parity criteria (spec §17, layout python.md 12) and the comparison they read, ported from spike experiment 01,
whose pass criteria were fixed before its first run.

- fp32: max |Δlogit| ≤ FP32_MAX_ABS_LOGIT_DIFF_LIMIT, mean KL ≤ FP32_MEAN_KL_LIMIT and top-1 agreement on every
  scored position. Eager Gemma 3 is expected to be bit-identical (`identical`; spike 01 measured 0 on both GPUs).
- bf16: Rastai's drift from the fp32 reference no worse than the reference's own bf16 drift, as the spike measured
  it: the ratio of mean |Δlogit| at most BF16_DRIFT_RATIO_LIMIT, and top-1 agreement with fp32 within
  BF16_TOP1_MARGIN of the reference's.
- decode: feeding the last DECODED_TOKEN_COUNT prompt tokens one at a time through the KV caches gives the logits of
  one full pass within DECODE_MAX_ABS_LOGIT_DIFF_LIMIT.
- Positions whose next token the chat template forces are not scored (template_forced.py).

Each check returns a list of problems, empty when it passes, and every problem names the prompt, the position and
the |Δlogit| it found, so a failing assert says where to look.

Where these constants hold (M2-09). FP32_MEAN_KL_LIMIT, BF16_DRIFT_RATIO_LIMIT and BF16_TOP1_MARGIN are spike 01's,
fixed for a real model scored over thousands of positions, and they are kept for the real-weight parity (M2-10). On
the tiny random-weight configs they are both too noisy and too weak: one flipped near-tie on a prompt of 46 scored
positions is 2.2 points of top-1, and a real bf16 rounding bug (a norm that casts before it scales) moves the drift
ratio by a few percent. There the gate is bit identity with the reference at matching kernels (the family modules,
test_<family>_parity.py), and the spec's clauses are checked beside it. bf16_drift_problems must be given two drifts
measured at the same attention kernel: two kernels sum in different orders, which in bf16 flips near-ties (spike
01b), so a pair of kernels measures the kernels, not Rastai. With the same kernel, equal logits give equal drifts,
and equal drifts always pass.
"""

from dataclasses import dataclass

import torch
import torch.nn.functional as functional

# Pass criteria (spike 01, fixed before its first run). The KL and bf16 ones are for real weights; see the docstring.
FP32_MAX_ABS_LOGIT_DIFF_LIMIT = 5e-3
FP32_MEAN_KL_LIMIT = 1e-6
FP32_TOP1_AGREEMENT_REQUIRED = 1.0
BF16_DRIFT_RATIO_LIMIT = 1.25  # Rastai's bf16 drift from fp32 over the reference's bf16 drift from fp32
BF16_TOP1_MARGIN = 0.01  # Rastai's bf16 top-1 agreement with fp32 may trail the reference's by at most 1 point
DECODE_MAX_ABS_LOGIT_DIFF_LIMIT = 5e-3
DECODED_TOKEN_COUNT = 64  # (spike 01) the last prompt tokens fed one at a time through the caches
# How many disagreeing positions a problem lists before it says "and N more".
LISTED_POSITIONS = 8


@dataclass(frozen=True)
class LogitComparison:
    """Two [positions, vocabulary] logit tables compared on the scored positions, in float32."""

    prompt_name: str
    scored_count: int
    max_abs_diff: float
    worst_position: int  # the position of max_abs_diff (the first one, on a tie)
    worst_token_id: int  # the vocabulary id of max_abs_diff at that position
    mean_abs_diff: float
    top1_agreement: float
    top1_disagreements: tuple[int, ...]  # positions whose argmax differs
    mean_kl: float  # KL(reference || candidate) per position, averaged
    identical: bool  # bit-identical on the scored positions, dtype included


def compare_logits(
    prompt_name: str, reference: torch.Tensor, candidate: torch.Tensor, positions: list[int]
) -> LogitComparison:
    """Compares the rows `positions` of two [positions, vocabulary] tables."""
    if reference.shape != candidate.shape:
        raise ValueError(
            f"prompt {prompt_name!r}: logits of shapes {tuple(reference.shape)} and"
            f" {tuple(candidate.shape)} can't be compared"
        )
    if not positions:
        raise ValueError(f"prompt {prompt_name!r}: no position to compare")
    index = torch.tensor(positions)
    reference_rows = reference[index]
    candidate_rows = candidate[index]
    reference_float = reference_rows.float()
    candidate_float = candidate_rows.float()
    difference = (reference_float - candidate_float).abs()
    worst_row, worst_token_id = divmod(int(difference.argmax()), difference.shape[1])
    agreeing = reference_float.argmax(dim=-1) == candidate_float.argmax(dim=-1)
    reference_log_probs = functional.log_softmax(reference_float, dim=-1)
    candidate_log_probs = functional.log_softmax(candidate_float, dim=-1)
    kl_per_position = (reference_log_probs.exp() * (reference_log_probs - candidate_log_probs)).sum(dim=-1)
    return LogitComparison(
        prompt_name=prompt_name,
        scored_count=len(positions),
        max_abs_diff=float(difference.max()),
        worst_position=positions[worst_row],
        worst_token_id=worst_token_id,
        mean_abs_diff=float(difference.double().mean()),
        top1_agreement=float(agreeing.double().mean()),
        top1_disagreements=tuple(positions[row] for row in (~agreeing).nonzero().flatten().tolist()),
        mean_kl=float(kl_per_position.double().mean()),
        identical=reference_rows.dtype == candidate_rows.dtype and torch.equal(reference_rows, candidate_rows),
    )


def listed(positions: tuple[int, ...]) -> str:
    shown = ", ".join(str(position) for position in positions[:LISTED_POSITIONS])
    hidden = len(positions) - LISTED_POSITIONS
    return f"{shown} and {hidden} more" if hidden > 0 else shown


def worst_difference(comparison: LogitComparison) -> str:
    return (
        f"max |Δlogit| {comparison.max_abs_diff:.3e} at position {comparison.worst_position}"
        f" (vocabulary id {comparison.worst_token_id})"
    )


def fp32_parity_problems(comparison: LogitComparison) -> list[str]:
    """The fp32 criteria: max |Δlogit|, mean KL and top-1 agreement on every scored position."""
    name = comparison.prompt_name
    problems = []
    if comparison.max_abs_diff > FP32_MAX_ABS_LOGIT_DIFF_LIMIT:
        problems.append(f"prompt {name!r}: {worst_difference(comparison)} is over {FP32_MAX_ABS_LOGIT_DIFF_LIMIT}")
    if comparison.mean_kl > FP32_MEAN_KL_LIMIT:
        problems.append(f"prompt {name!r}: mean KL {comparison.mean_kl:.3e} is over {FP32_MEAN_KL_LIMIT}")
    if comparison.top1_agreement < FP32_TOP1_AGREEMENT_REQUIRED:
        problems.append(
            f"prompt {name!r}: top-1 differs at positions {listed(comparison.top1_disagreements)};"
            f" {worst_difference(comparison)}"
        )
    return problems


def bit_identity_problems(comparison: LogitComparison) -> list[str]:
    """For a path expected to be exact (eager Gemma 3 in fp32): any difference at all is a problem."""
    if comparison.identical:
        return []
    return [f"prompt {comparison.prompt_name!r}: not bit-identical; {worst_difference(comparison)}"]


def drift_ratio(reference_drift: LogitComparison, rastai_drift: LogitComparison) -> float:
    """Rastai's mean |Δlogit| from fp32 over the reference's. A reference with no drift at all leaves Rastai none."""
    if reference_drift.mean_abs_diff == 0.0:
        return 0.0 if rastai_drift.mean_abs_diff == 0.0 else float("inf")
    return rastai_drift.mean_abs_diff / reference_drift.mean_abs_diff


def bf16_drift_problems(reference_drift: LogitComparison, rastai_drift: LogitComparison) -> list[str]:
    """The bf16 criteria. `reference_drift` compares the reference's fp32 logits with its own bf16 ones,
    `rastai_drift` the reference's fp32 logits with Rastai's bf16 ones, on the same positions."""
    name = rastai_drift.prompt_name
    problems = []
    ratio = drift_ratio(reference_drift, rastai_drift)
    if ratio > BF16_DRIFT_RATIO_LIMIT:
        problems.append(
            f"prompt {name!r}: bf16 drift from fp32 is {ratio:.3f} times the reference's (mean |Δlogit|"
            f" {rastai_drift.mean_abs_diff:.3e} against {reference_drift.mean_abs_diff:.3e}), over"
            f" {BF16_DRIFT_RATIO_LIMIT}; {worst_difference(rastai_drift)}"
        )
    if rastai_drift.top1_agreement < reference_drift.top1_agreement - BF16_TOP1_MARGIN:
        problems.append(
            f"prompt {name!r}: bf16 top-1 agreement with fp32 is {rastai_drift.top1_agreement:.1%} against the"
            f" reference's {reference_drift.top1_agreement:.1%}; top-1 differs at positions"
            f" {listed(rastai_drift.top1_disagreements)}"
        )
    return problems


def decode_problems(comparison: LogitComparison) -> list[str]:
    """Token-by-token decode against one full pass of the same model."""
    if comparison.max_abs_diff <= DECODE_MAX_ABS_LOGIT_DIFF_LIMIT:
        return []
    return [
        f"prompt {comparison.prompt_name!r}: decode differs from one full pass, {worst_difference(comparison)} is"
        f" over {DECODE_MAX_ABS_LOGIT_DIFF_LIMIT}"
    ]
