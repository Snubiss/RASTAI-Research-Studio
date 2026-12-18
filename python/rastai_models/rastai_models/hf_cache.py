"""Find a downloaded model in the user's Hugging Face cache (layout python.md section 2.1; spike hf_cache.py). For the
standalone SDK only: a job gets its model folders from job.json, and nothing here downloads (layout 2.6).

The cache is read in place (contracts 8.1): `$HF_HUB_CACHE`, else `$HF_HOME/hub`, else `~/.cache/huggingface/hub`,
the order `hf_cache_dir` in rastai-core uses. A repository `<org>/<name>` lives in `models--<org>--<name>/`, with
`refs/<revision>` holding the commit a branch or tag names and `snapshots/<commit>/` holding the files (rastai-node's
hf_cache.rs writes the same layout). A revision that is a commit has no ref file and names its snapshot directly.

The repository id, the revision and a ref file's text all become parts of a path, so each must be a safe relative
name, by the rule rastai-node's `is_safe_relative_name` applies to the same names: no root, no `..`, no leading `.`,
no backslash, at least one part; an empty part or a `.` after the first part is skipped, as Rust's
`Path::components` skips it. Two refusals are this side's own: a NUL, which no path can hold, and a `:`, which on
Windows names a drive or a stream (Rust refuses only the drive form, and only on Windows). Anything else, like a model
that isn't there, is RRS-M2001.
"""

import os
from pathlib import Path

from rastai_plugin.catalog.generated import RRS_M2001

from rastai_models.errors import ModelError

HUB_CACHE_VARIABLE = "HF_HUB_CACHE"
HF_HOME_VARIABLE = "HF_HOME"
HUB_SUBFOLDER = "hub"
# Under the home folder when neither variable is set.
DEFAULT_HUB_CACHE_PARTS = (".cache", "huggingface", "hub")
MODEL_FOLDER_PREFIX = "models--"
# huggingface_hub writes the "/" of a repository id as "--" in its folder name.
REPOSITORY_SEPARATOR = "--"
SNAPSHOTS_FOLDER = "snapshots"
REFS_FOLDER = "refs"
DEFAULT_REVISION = "main"
NAME_SEPARATOR = "/"
# A repository id is `<name>` or `<org>/<name>`.
MAX_REPOSITORY_PARTS = 2
PARENT_PART = ".."
CURRENT_PART = "."
# Never safe in a name: a backslash is a separator on Windows, a NUL ends a path, a `:` names a drive or a stream.
REFUSED_CHARACTERS = ("\\", "\x00", ":")


def hf_cache_folder() -> Path:
    """The Hugging Face hub cache the HF tools use, from the same environment variables."""
    if os.environ.get(HUB_CACHE_VARIABLE):
        return Path(os.environ[HUB_CACHE_VARIABLE])
    if os.environ.get(HF_HOME_VARIABLE):
        return Path(os.environ[HF_HOME_VARIABLE]) / HUB_SUBFOLDER
    return Path.home().joinpath(*DEFAULT_HUB_CACHE_PARTS)


def repo_folder_name(repo_id: str) -> str:
    """`models--<org>--<name>` for `<org>/<name>`."""
    return MODEL_FOLDER_PREFIX + repo_id.replace(NAME_SEPARATOR, REPOSITORY_SEPARATOR)


def repo_id_of_snapshot(folder: Path) -> str | None:
    """`<org>/<name>` for a snapshot folder `.../models--<org>--<name>/snapshots/<revision>`, or None for any other
    folder. The reverse of repo_folder_name, so a model read from the cache is named as its repository."""
    repository_folder = folder.parent.parent
    if folder.parent.name != SNAPSHOTS_FOLDER or not repository_folder.name.startswith(MODEL_FOLDER_PREFIX):
        return None
    folder_name = repository_folder.name[len(MODEL_FOLDER_PREFIX) :]
    if not folder_name:
        return None
    return folder_name.replace(REPOSITORY_SEPARATOR, NAME_SEPARATOR)


def find_snapshot(repo_id: str, revision: str = DEFAULT_REVISION, hub_cache: Path | None = None) -> Path:
    """The snapshot folder of `repo_id` at `revision` (a branch, a tag or a commit) in the hub cache, `hub_cache` or
    the user's. Raises ModelError RRS-M2001 when it isn't there."""
    cache = hf_cache_folder() if hub_cache is None else Path(hub_cache)
    shown_name = f"{repo_id}@{revision}"
    if not is_repository_id(repo_id) or not is_plain_relative_name(revision):
        raise not_in_cache(shown_name, "that isn't a repository id and revision")
    repository_folder = cache / repo_folder_name(repo_id)
    commit = read_commit(repository_folder, revision, shown_name)
    snapshot = repository_folder / SNAPSHOTS_FOLDER / commit
    if not snapshot.is_dir():
        raise not_in_cache(shown_name, f"there is no {snapshot}")
    return snapshot


def read_commit(repository_folder: Path, revision: str, shown_name: str) -> str:
    """The commit `refs/<revision>` names, or the revision itself when it has no ref file (it is a commit)."""
    ref_file = repository_folder / REFS_FOLDER / revision
    if not ref_file.is_file():
        commit = revision
    else:
        try:
            commit = ref_file.read_text(encoding="utf-8").strip()
        except (OSError, UnicodeDecodeError) as error:
            raise not_in_cache(shown_name, f"its ref {ref_file} can't be read ({error})") from None
    # A commit is one folder name under snapshots/; a ref that says anything else is damaged.
    if NAME_SEPARATOR in commit or not is_plain_relative_name(commit):
        raise not_in_cache(shown_name, f"its ref {ref_file} doesn't hold a commit")
    return commit


def is_repository_id(repo_id: str) -> bool:
    parts = repo_id.split(NAME_SEPARATOR)
    return len(parts) <= MAX_REPOSITORY_PARTS and is_plain_relative_name(repo_id)


def is_plain_relative_name(name: str) -> bool:
    """Safe to join under a folder, by rastai-node's is_safe_relative_name rule (see the module docstring)."""
    if any(character in name for character in REFUSED_CHARACTERS):
        return False
    parts = name.split(NAME_SEPARATOR)
    # A leading "" is a root and a leading "." is Rust's CurDir component; both are refused there.
    if parts[0] in ("", CURRENT_PART):
        return False
    kept_parts = [part for part in parts if part not in ("", CURRENT_PART)]
    return PARENT_PART not in kept_parts and len(kept_parts) > 0


def not_in_cache(shown_name: str, reason: str) -> ModelError:
    message = f"The weights of {shown_name} are not in the Hugging Face cache ({reason}); nothing is downloaded."
    return ModelError(RRS_M2001, message)
