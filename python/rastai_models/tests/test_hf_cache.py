"""Finding a downloaded model in the Hugging Face cache (hf_cache.py): a fake cache in tmp_path with the layout
huggingface_hub writes (refs and snapshots), never the network. A model that isn't there, or a name or ref that
would lead out of the cache, is RRS-M2001.
"""

from pathlib import Path

import pytest
from rastai_models.hf_cache import is_plain_relative_name, repo_folder_name

from rastai_models import ModelError, find_snapshot, hf_cache_folder

REPO_ID = "google/gemma-3-1b-it"
COMMIT = "0123456789abcdef0123456789abcdef01234567"
OTHER_COMMIT = "fedcba9876543210fedcba9876543210fedcba98"
NOT_FOUND_CODE = "RRS-M2001"


def fake_cache(hub_cache: Path) -> Path:
    """One repository with `main` at COMMIT and a second snapshot only reachable by its commit."""
    repository = hub_cache / "models--google--gemma-3-1b-it"
    (repository / "refs").mkdir(parents=True)
    (repository / "refs" / "main").write_text(COMMIT + "\n", encoding="utf-8")
    for commit in (COMMIT, OTHER_COMMIT):
        (repository / "snapshots" / commit).mkdir(parents=True)
    return repository


def not_found_code(repo_id: str, revision: str, hub_cache: Path) -> str:
    with pytest.raises(ModelError) as raised:
        find_snapshot(repo_id, revision, hub_cache)
    return raised.value.code


def test_main_resolves_through_its_ref(tmp_path) -> None:
    repository = fake_cache(tmp_path)
    assert find_snapshot(REPO_ID, hub_cache=tmp_path) == repository / "snapshots" / COMMIT


def test_a_commit_names_its_snapshot_directly(tmp_path) -> None:
    repository = fake_cache(tmp_path)
    assert find_snapshot(REPO_ID, OTHER_COMMIT, tmp_path) == repository / "snapshots" / OTHER_COMMIT


def test_an_absent_model_is_refused(tmp_path) -> None:
    fake_cache(tmp_path)
    assert not_found_code("google/gemma-3-4b-it", "main", tmp_path) == NOT_FOUND_CODE


def test_an_absent_revision_is_refused(tmp_path) -> None:
    fake_cache(tmp_path)
    assert not_found_code(REPO_ID, "v2", tmp_path) == NOT_FOUND_CODE


def test_a_ref_naming_a_missing_snapshot_is_refused(tmp_path) -> None:
    repository = fake_cache(tmp_path)
    (repository / "snapshots" / COMMIT).rmdir()
    assert not_found_code(REPO_ID, "main", tmp_path) == NOT_FOUND_CODE


@pytest.mark.parametrize("ref_text", ["../../../outside", "a/b", "..", ""])
def test_a_ref_that_isnt_a_commit_is_refused(tmp_path, ref_text) -> None:
    repository = fake_cache(tmp_path)
    (tmp_path / "outside").mkdir()
    (repository / "refs" / "main").write_text(ref_text, encoding="utf-8")
    assert not_found_code(REPO_ID, "main", tmp_path) == NOT_FOUND_CODE


@pytest.mark.parametrize(
    "repo_id, revision",
    [("../google/gemma", "main"), ("a/b/c", "main"), ("/abs", "main"), (REPO_ID, "../main"), (REPO_ID, "")],
)
def test_a_name_that_would_leave_the_cache_is_refused(tmp_path, repo_id, revision) -> None:
    fake_cache(tmp_path)
    assert not_found_code(repo_id, revision, tmp_path) == NOT_FOUND_CODE


# rastai-node's is_safe_relative_name test cases (crates/rastai-node/src/hf_cache.rs), then the ones Rust's
# Path::components decides: an empty part or a "." after the first part is skipped, a leading "." is refused.
@pytest.mark.parametrize(
    "name, safe",
    [
        ("config.json", True),
        ("refs/pr/1", True),
        ("../secret", False),
        ("a/../../b", False),
        ("/etc/passwd", False),
        ("./config.json", False),
        ("", False),
        ("a\\b", False),
        ("a//b", True),
        ("a/./b", True),
        ("a/", True),
        ("a/..", False),
        (".", False),
        ("..", False),
        ("/", False),
    ],
)
def test_a_relative_name_is_safe_by_the_rust_rule(name, safe) -> None:
    assert is_plain_relative_name(name) == safe


# This side's own refusals, which the Rust rule lets through on Linux.
@pytest.mark.parametrize("name", ["c:main", "main:stream", "a\x00b"])
def test_a_colon_or_a_nul_is_refused(name) -> None:
    assert not is_plain_relative_name(name)


def test_a_revision_with_a_colon_is_refused(tmp_path) -> None:
    repository = fake_cache(tmp_path)
    (repository / "refs" / "v1:x").write_text(COMMIT, encoding="utf-8")
    assert not_found_code(REPO_ID, "v1:x", tmp_path) == NOT_FOUND_CODE


def test_repository_folders_follow_huggingface_hub() -> None:
    assert repo_folder_name("google/gemma-2b") == "models--google--gemma-2b"
    assert repo_folder_name("gpt2") == "models--gpt2"


def test_the_cache_folder_follows_the_hf_variables(tmp_path, monkeypatch) -> None:
    monkeypatch.setenv("HF_HUB_CACHE", str(tmp_path / "hub-cache"))
    monkeypatch.setenv("HF_HOME", str(tmp_path / "home"))
    assert hf_cache_folder() == tmp_path / "hub-cache"
    monkeypatch.delenv("HF_HUB_CACHE")
    assert hf_cache_folder() == tmp_path / "home" / "hub"
    monkeypatch.delenv("HF_HOME")
    monkeypatch.setenv("HOME", str(tmp_path / "user"))
    assert hf_cache_folder() == tmp_path / "user" / ".cache" / "huggingface" / "hub"


def test_the_default_cache_is_read_when_none_is_given(tmp_path, monkeypatch) -> None:
    repository = fake_cache(tmp_path)
    monkeypatch.setenv("HF_HUB_CACHE", str(tmp_path))
    assert find_snapshot(REPO_ID) == repository / "snapshots" / COMMIT
