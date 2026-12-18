"""Shared pytest fixtures for the repository-level Python tests run from tests/ (layout python.md 1.2 and 12):
tests/parity/ now; tests/gpu/ and tests/loop/ when they land. Settings are in tests/pyproject.toml.

hf_reference is imported here, when pytest loads this file and before any test module is imported, because importing
it sets the offline variables huggingface_hub reads once, on its own first import: no test can reach the Hub,
whichever module imports huggingface_hub first.
"""

from pathlib import Path

import hf_reference  # noqa: F401 (sets the offline variables; see above)
import pytest
import torch
from parity_models import DEFAULT_WEIGHT_SEED, write_random_weight_folder

# This file sits in tests/, one folder below the repository root.
REPO_ROOT = Path(__file__).resolve().parent.parent
# The shared test inputs of contracts 12.5. Tests read from it and never write into it.
FIXTURES_FOLDER = REPO_ROOT / "fixtures"
# fp32 must mean fp32 for parity: no TF32 matmuls on a GPU that has them (spike 01).
FLOAT32_MATMUL_PRECISION = "highest"
# The tiny models' matmuls are a few thousand values: spreading them over threads costs more than the math, and on a
# machine that is busy with a build it made the parity tests about 100 times slower (M2-08, measured on 4 cores).
# Both sides of a comparison run in this one process, so they share the setting.
# One thread is also what makes the two sides' bit identity reproducible, and it hides one difference (M2-08 review,
# N2): with 4 threads, Llama 3.2's bf16 eager logits differ from the reference's at one position of the long prompt
# (1179) by 3.9e-3, first at layer 3's attention output. Our eager kernel stacks the query heads that share a key
# head into one matmul (attention_kernel.py, group_query_heads) where transformers repeats the keys and values
# (repeat_kv), and the two matmul shapes split the 1,600-long bf16 reduction across threads differently. fp32 and
# sdpa stay identical with 4 threads. The kernel is unchanged; the question is filed apart.
CPU_THREADS = 1


def pytest_configure(config: pytest.Config) -> None:
    torch.set_float32_matmul_precision(FLOAT32_MATMUL_PRECISION)
    torch.set_num_threads(CPU_THREADS)


@pytest.fixture(scope="session")
def repo_root() -> Path:
    """The repository root."""
    return REPO_ROOT


@pytest.fixture(scope="session")
def fixtures_folder() -> Path:
    """The shared fixtures folder (contracts 12.5)."""
    return FIXTURES_FOLDER


@pytest.fixture(scope="session")
def random_weight_folder(tmp_path_factory: pytest.TempPathFactory):
    """A factory: random_weight_folder(config_file, seed) is a model folder with that config and seeded random
    weights written by our writer (parity_models.write_random_weight_folder). Each config and seed is written once
    per session and shared by every test that asks for it; tests only read it."""
    written = {}

    def folder_for(config_file: Path, seed: int = DEFAULT_WEIGHT_SEED) -> Path:
        key = (Path(config_file).resolve(), seed)
        if key not in written:
            folder = tmp_path_factory.mktemp(f"{Path(config_file).parent.name}-{seed}")
            written[key] = write_random_weight_folder(Path(config_file), folder, seed)
        return written[key]

    return folder_for
