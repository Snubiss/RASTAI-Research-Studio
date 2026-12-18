//! Reading the Hugging Face cache without leaving it (contracts 6.6, "Reading the cache never follows a link out of
//! it" and `model.list`'s bounds; 8.1). `model.list` and `model.inspect` read what the node's downloads and other HF
//! tools wrote; hf_cache.rs owns how that is written.
//!
//! - **The link rule.** A snapshot entry is read only through a symlink whose target, resolved lexically against the
//!   entry's folder (no `canonicalize`), is `<repository folder>/blobs/<name>` with `<name>` a plain id, or as a
//!   regular file in `snapshots/` (a cache made without symlinks). Either is opened with `O_NOFOLLOW` and
//!   `O_NONBLOCK` (Windows: a reparse point is refused) and must be a regular file by the open handle's metadata, so
//!   nothing can be swapped between the check and the open, and a FIFO never blocks the open. Anything else is skipped
//!   with its reason and counts 0 bytes.
//! - **Folders are never links.** The repository folder, its `blobs` and `snapshots` folders, a commit folder and
//!   every folder a snapshot file name passes through must be real folders by `symlink_metadata` (`is_real_folder`): a linked folder
//!   is skipped by the scan and refused by `open_snapshot_file`, so no folder outside the cache is read as a snapshot.
//! - **Inputs are bounded.** A repository id, a revision and a commit pass `is_repository_id`, `is_revision` and
//!   `is_commit` before they become a path; a cache folder name becomes a repository id only through
//!   `repository_of_folder`.
//! - **The scan is bounded** (`scan_cache`): at most `MAX_REPOSITORY_FOLDERS` repositories, `MAX_SNAPSHOTS_PER_REPOSITORY`
//!   snapshots each, `MAX_ENTRIES_PER_SNAPSHOT` entries each and `SCAN_ENTRY_BUDGET` directory entries and checks in
//!   all. Past any of them the scan says it was cut, and a snapshot the budget cut short is left out whole.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use crate::hf_cache::{is_safe_relative_name, ref_path};

/// The bounds of contracts 6.6 `model.list`.
pub const MAX_REPOSITORY_FOLDERS: usize = 10_000;
pub const MAX_SNAPSHOTS_PER_REPOSITORY: usize = 256;
pub const MAX_ENTRIES_PER_SNAPSHOT: usize = 4096;
/// Every `readdir` entry and every link or file checked counts one.
pub const SCAN_ENTRY_BUDGET: u64 = 1_000_000;
/// The most bytes of a `refs/<revision>` file read: a commit and a newline fit well within it.
pub const REF_READ_LIMIT_BYTES: u64 = 64;
/// The skipped entries a scan keeps the reasons of, for the caller's log; the rest are only counted.
pub const SKIPPED_REASONS_KEPT: usize = 16;
const MODEL_FOLDER_PREFIX: &str = "models--";
const REPOSITORY_SEPARATOR: &str = "--";
const BLOBS_FOLDER: &str = "blobs";
const SNAPSHOTS_FOLDER: &str = "snapshots";
const REPOSITORY_PART_LIMIT: usize = 96;
const REVISION_LIMIT_BYTES: usize = 255;
const COMMIT_HEX_DIGITS: usize = 40;
/// The characters a revision may not hold besides spaces and control characters (contracts 6.6).
const REVISION_REFUSED_CHARACTERS: &[char] = &['\\', '?', '#', '%'];
/// `O_NOFOLLOW` and `O_NONBLOCK` without libc, which this crate doesn't use (contracts 12.2): the values each kernel's
/// headers give them, named per supported target. Another target fails the build rather than open with a flag that
/// means something else there (PowerPC's `O_NOFOLLOW` is x86's `O_DIRECT`, for one).
#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
const OPEN_NO_FOLLOW: i32 = 0o100_000;
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86", target_arch = "x86_64", target_arch = "riscv64")
))]
const OPEN_NO_FOLLOW: i32 = 0o400_000;
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "riscv64"
    )
))]
const OPEN_NON_BLOCK: i32 = 0o4000;
#[cfg(all(
    target_os = "linux",
    not(any(
        target_arch = "aarch64",
        target_arch = "arm",
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "riscv64"
    ))
))]
compile_error!("hf_cache_reads.rs: name this Linux architecture's O_NOFOLLOW and O_NONBLOCK values first");
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const OPEN_NO_FOLLOW: i32 = 0x0100;
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
const OPEN_NON_BLOCK: i32 = 0x0004;
#[cfg(all(
    unix,
    not(any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))
))]
compile_error!("hf_cache_reads.rs: name this system's O_NOFOLLOW and O_NONBLOCK values first");
/// Windows: open a reparse point itself rather than what it points at, so the handle's metadata shows it.
#[cfg(windows)]
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const NOT_A_BLOB_LINK_REASON: &str = "a link whose target isn't a blob of its repository";
const NOT_A_REGULAR_FILE_REASON: &str = "not a regular file";
const LINKED_FOLDER_REASON: &str = "a linked folder";
const UNSAFE_NAME_REASON: &str = "a name that isn't a safe relative file name of at most 1024 bytes";
/// A file name inside a snapshot (contracts 6.6's bound on a plan's file names).
pub const SNAPSHOT_FILE_NAME_LIMIT_BYTES: usize = 1024;

/// A repository id: one part or two joined by `/`, each 1 to 96 characters from `A`–`Z`, `a`–`z`, `0`–`9`, `.`, `_`
/// and `-`, not starting with `.` or `-`, without `..` or `--` (contracts 6.6).
pub fn is_repository_id(text: &str) -> bool {
    let parts: Vec<&str> = text.split('/').collect();
    parts.len() <= 2 && parts.iter().all(|part| is_repository_part(part))
}

fn is_repository_part(part: &str) -> bool {
    let allowed = |character: char| character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-');
    !part.is_empty()
        && part.len() <= REPOSITORY_PART_LIMIT
        && part.chars().all(allowed)
        && !part.starts_with(['.', '-'])
        && !part.contains("..")
        && !part.contains("--")
}

/// A commit: 40 lowercase hex characters.
pub fn is_commit(text: &str) -> bool {
    text.len() == COMMIT_HEX_DIGITS && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// A revision: a commit, or 1 to 255 printable ASCII characters without a space, `\`, `?`, `#` or `%` that
/// `is_safe_relative_name` accepts (a branch such as `refs/pr/1` is two parts). An empty or `.` part (`a//b`, `a/./b`),
/// which a path would fold away, is refused too: no git ref has one, and two spellings must not name one ref file.
pub fn is_revision(text: &str) -> bool {
    if is_commit(text) {
        return true;
    }
    let printable = text.chars().all(|character| character.is_ascii_graphic());
    !text.is_empty()
        && text.len() <= REVISION_LIMIT_BYTES
        && printable
        && !text.contains(REVISION_REFUSED_CHARACTERS)
        && !text.split('/').any(|part| part.is_empty() || part == ".")
        && is_safe_relative_name(text)
}

/// The repository id a cache folder holds: `models--<org>--<name>` or `models--<name>`, when it decodes to a valid id.
pub fn repository_of_folder(folder_name: &str) -> Option<String> {
    let encoded = folder_name.strip_prefix(MODEL_FOLDER_PREFIX)?;
    let repository = encoded.replace(REPOSITORY_SEPARATOR, "/");
    is_repository_id(&repository).then_some(repository)
}

// ---- The link rule ----

/// A real folder: one by `symlink_metadata`, so a link to a folder is not one.
pub fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// A file name inside a snapshot that came from outside: a safe relative name of at most
/// `SNAPSHOT_FILE_NAME_LIMIT_BYTES`, without an empty or `.` part (which a path would fold away).
pub fn is_snapshot_file_name(name: &str) -> bool {
    let folded_part = name.split('/').any(|part| part.is_empty() || part == ".");
    name.len() <= SNAPSHOT_FILE_NAME_LIMIT_BYTES && is_safe_relative_name(name) && !folded_part
}

/// Opens the file `name` of a snapshot folder by the link rule, for a name that comes from outside (an index's
/// `weight_map`, a caller): the name must be a safe relative name of at most `SNAPSHOT_FILE_NAME_LIMIT_BYTES`, and
/// every folder it passes through a real folder of the snapshot, before anything is opened. `Err` is why not.
pub fn open_snapshot_file(repo_dir: &Path, snapshot: &Path, name: &str) -> Result<File, String> {
    if !is_snapshot_file_name(name) {
        return Err(UNSAFE_NAME_REASON.to_string());
    }
    let mut folder = snapshot.to_path_buf();
    let parts: Vec<&str> = name.split('/').collect();
    for part in &parts[..parts.len() - 1] {
        folder.push(part);
        if !is_real_folder(&folder) {
            return Err(LINKED_FOLDER_REASON.to_string());
        }
    }
    open_cached_entry(repo_dir, &snapshot.join(name))
}

/// Opens a snapshot entry by the link rule (see the top). `Err` is why it was skipped.
pub fn open_cached_entry(repo_dir: &Path, entry: &Path) -> Result<File, String> {
    let metadata = fs::symlink_metadata(entry).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() {
        let blob = blob_of_link(repo_dir, entry).ok_or_else(|| NOT_A_BLOB_LINK_REASON.to_string())?;
        // The link rule checks the target's text; a linked `blobs` folder would still lead the open outside the cache.
        if !is_real_folder(&repo_dir.join(BLOBS_FOLDER)) {
            return Err(LINKED_FOLDER_REASON.to_string());
        }
        return open_regular_file(&blob);
    }
    open_regular_file(entry)
}

/// The blob a snapshot link names, when its target resolves lexically to `<repo_dir>/blobs/<plain id>`.
fn blob_of_link(repo_dir: &Path, link: &Path) -> Option<PathBuf> {
    let target = fs::read_link(link).ok()?;
    let folder = link.parent()?;
    let resolved = resolve_lexically(folder, &target)?;
    let name = resolved.file_name()?.to_str()?;
    let blobs = repo_dir.join(BLOBS_FOLDER);
    let names_a_blob = resolved.parent() == Some(blobs.as_path()) && is_plain_id(name);
    names_a_blob.then_some(resolved)
}

/// `target` joined to `folder` with `.` and `..` worked out on the text alone. An absolute target, or one that climbs
/// above the root, resolves to nothing.
fn resolve_lexically(folder: &Path, target: &Path) -> Option<PathBuf> {
    if target.is_absolute() {
        return None;
    }
    let mut resolved = folder.to_path_buf();
    for component in target.components() {
        match component {
            Component::Normal(part) => resolved.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !resolved.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(resolved)
}

/// A blob name: letters and digits only, so it is one path part.
fn is_plain_id(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|character| character.is_ascii_alphanumeric())
}

/// Opens a file without following a final link and without waiting on a FIFO, and keeps it only when the open handle
/// is a regular file (the handle is read only after that, so `O_NONBLOCK` changes nothing for a regular file).
pub fn open_regular_file(path: &Path) -> Result<File, String> {
    let file = no_follow_options().open(path).map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.file_type().is_file() {
        return Err(NOT_A_REGULAR_FILE_REASON.to_string());
    }
    Ok(file)
}

#[cfg(unix)]
fn no_follow_options() -> OpenOptions {
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = OpenOptions::new();
    options.read(true).custom_flags(OPEN_NO_FOLLOW | OPEN_NON_BLOCK);
    options
}

#[cfg(windows)]
fn no_follow_options() -> OpenOptions {
    use std::os::windows::fs::OpenOptionsExt;
    let mut options = OpenOptions::new();
    options.read(true).custom_flags(OPEN_REPARSE_POINT);
    options
}

/// The commit `refs/<revision>` names: at most `REF_READ_LIMIT_BYTES`, read without following a link, and a commit.
pub fn read_ref_commit(repo_dir: &Path, revision: &str) -> Option<String> {
    let file = open_regular_file(&ref_path(repo_dir, revision)).ok()?;
    let mut bytes = Vec::new();
    file.take(REF_READ_LIMIT_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > REF_READ_LIMIT_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    let commit = text.trim();
    is_commit(commit).then(|| commit.to_string())
}

// ---- The scan of model.list ----

/// One snapshot the scan found: the repository id, the commit and the bytes its entries hold by the link rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotSummary {
    pub repository: String,
    pub commit: String,
    pub size_bytes: u64,
}

/// What `scan_cache` found. `cut` is true when a bound or the budget left something out; `skipped_count` entries were
/// skipped, the first `SKIPPED_REASONS_KEPT` with their path and reason in `skipped`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CacheScan {
    pub snapshots: Vec<SnapshotSummary>,
    pub cut: bool,
    pub skipped_count: u64,
    pub skipped: Vec<String>,
}

/// How much of the budget is left, the per-snapshot entry bound, and what the scan has found so far.
struct Scan {
    budget_left: u64,
    entries_per_snapshot: usize,
    found: CacheScan,
}

impl Scan {
    /// Takes one unit of the budget; false (and the scan cut) when none is left.
    fn take(&mut self) -> bool {
        if self.budget_left == 0 {
            self.found.cut = true;
            return false;
        }
        self.budget_left -= 1;
        true
    }

    fn skip(&mut self, path: &Path, reason: &str) {
        self.found.skipped_count += 1;
        if self.found.skipped.len() < SKIPPED_REASONS_KEPT {
            self.found.skipped.push(format!("{}: {reason}", path.display()));
        }
    }
}

/// Every snapshot in the hub cache under the bounds (see the top), in no particular order. A cache folder that doesn't
/// exist is an empty scan; a folder that can't be read is skipped.
pub fn scan_cache(hub_root: &Path) -> CacheScan {
    scan_cache_within(hub_root, SCAN_ENTRY_BUDGET, MAX_ENTRIES_PER_SNAPSHOT)
}

/// `scan_cache` with a budget and a per-snapshot entry bound of the caller's choosing, so a test can reach them.
pub fn scan_cache_within(hub_root: &Path, budget: u64, entries_per_snapshot: usize) -> CacheScan {
    let mut scan = Scan {
        budget_left: budget,
        entries_per_snapshot,
        found: CacheScan::default(),
    };
    let Some(mut repositories) = folder_names(&mut scan, hub_root) else {
        return scan.found;
    };
    repositories.retain(|name| repository_of_folder(name).is_some());
    repositories.sort();
    if repositories.len() > MAX_REPOSITORY_FOLDERS {
        repositories.truncate(MAX_REPOSITORY_FOLDERS);
        scan.found.cut = true;
    }
    for folder in repositories {
        if !scan_repository(&mut scan, hub_root, &folder) {
            break;
        }
    }
    scan.found
}

/// The snapshots of one repository; false once the budget is spent.
fn scan_repository(scan: &mut Scan, hub_root: &Path, folder: &str) -> bool {
    let Some(repository) = repository_of_folder(folder) else {
        return true;
    };
    let repo_dir = hub_root.join(folder);
    let snapshots_dir = repo_dir.join(SNAPSHOTS_FOLDER);
    for checked in [&repo_dir, &snapshots_dir] {
        if fs::symlink_metadata(checked).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            scan.skip(checked, LINKED_FOLDER_REASON);
            return true;
        }
    }
    let Some(mut commits) = folder_names(scan, &snapshots_dir) else {
        return scan.budget_left > 0;
    };
    commits.retain(|name| is_commit(name));
    commits.sort();
    if commits.len() > MAX_SNAPSHOTS_PER_REPOSITORY {
        commits.truncate(MAX_SNAPSHOTS_PER_REPOSITORY);
        scan.found.cut = true;
    }
    for commit in commits {
        let snapshot = snapshots_dir.join(&commit);
        if !is_real_folder(&snapshot) {
            scan.skip(&snapshot, LINKED_FOLDER_REASON);
            continue;
        }
        let Some(size_bytes) = snapshot_size(scan, &repo_dir, &snapshot) else {
            return false;
        };
        scan.found.snapshots.push(SnapshotSummary {
            repository: repository.clone(),
            commit,
            size_bytes,
        });
    }
    true
}

/// The names in a folder, each `readdir` entry taking one unit; None when the folder can't be read (skipped, or
/// missing) or the budget ran out.
fn folder_names(scan: &mut Scan, folder: &Path) -> Option<Vec<String>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
        Err(error) => {
            scan.skip(folder, &error.to_string());
            return None;
        }
    };
    let mut names = Vec::new();
    for entry in entries {
        if !scan.take() {
            return None;
        }
        match entry {
            Ok(entry) => names.push(entry.file_name().to_string_lossy().into_owned()),
            Err(error) => scan.skip(folder, &error.to_string()),
        }
    }
    Some(names)
}

/// The bytes a snapshot's entries hold by the link rule, through its real subfolders (a `readdir` entry's type is the
/// link's own, so a linked folder is an entry the link rule refuses), reading at most `Scan.entries_per_snapshot`
/// entries. None when the budget ran out inside it.
fn snapshot_size(scan: &mut Scan, repo_dir: &Path, snapshot: &Path) -> Option<u64> {
    let mut size_bytes: u64 = 0;
    let mut entries_read = 0;
    let mut folders = vec![snapshot.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) => {
                scan.skip(&folder, &error.to_string());
                continue;
            }
        };
        for entry in entries {
            if entries_read == scan.entries_per_snapshot {
                scan.found.cut = true;
                return Some(size_bytes);
            }
            entries_read += 1;
            // The readdir entry, then the check of the link or file.
            if !scan.take() || !scan.take() {
                return None;
            }
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                _ => size_bytes = size_bytes.saturating_add(entry_size(scan, repo_dir, &path)),
            }
        }
    }
    Some(size_bytes)
}

fn entry_size(scan: &mut Scan, repo_dir: &Path, entry: &Path) -> u64 {
    match open_cached_entry(repo_dir, entry).and_then(|file| file.metadata().map_err(|error| error.to_string())) {
        Ok(metadata) => metadata.len(),
        Err(reason) => {
            scan.skip(entry, &reason);
            0
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::hf_cache::{blob_path, link_snapshot, repo_dir};

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn temporary_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("rnode-cache-reads-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn write_blob(repo: &Path, blob_name: &str, bytes: &[u8]) {
        let path = blob_path(repo, blob_name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn repository_ids_and_revisions_are_bounded() {
        for good in ["gpt2", "google/gemma-3-1b-it", "a.b_c-d/E9", &"x".repeat(96)] {
            assert!(is_repository_id(good), "{good}");
        }
        for bad in [
            "",
            "/",
            "a/b/c",
            ".hidden",
            "-dash",
            "a..b",
            "a--b",
            "a b",
            "a\\b",
            &"x".repeat(97),
            "é",
        ] {
            assert!(!is_repository_id(bad), "{bad}");
        }
        for good in ["main", "refs/pr/1", "v1.0", COMMIT] {
            assert!(is_revision(good), "{good}");
        }
        for bad in [
            "",
            "a b",
            "a?b",
            "a#b",
            "a%b",
            "a\\b",
            "../main",
            "/main",
            "a//b",
            "a/./b",
            "./a",
            "a/.",
            &"x".repeat(256),
        ] {
            assert!(!is_revision(bad), "{bad}");
        }
        assert_eq!(
            repository_of_folder("models--google--gemma-3-1b-it").as_deref(),
            Some("google/gemma-3-1b-it")
        );
        assert_eq!(repository_of_folder("models--gpt2").as_deref(), Some("gpt2"));
        assert_eq!(repository_of_folder("models--a--b--c"), None);
        assert_eq!(repository_of_folder("datasets--a--b"), None);
    }

    // Contracts 6.6: a link is read only when it resolves, on its text, to a blob of its own repository; a regular
    // file in the snapshot is read; anything else is skipped.
    #[test]
    fn only_links_into_the_repositorys_blobs_and_regular_files_are_read() {
        let root = temporary_root("link-rule");
        let repo = repo_dir(&root, "acme/tiny");
        write_blob(&repo, "abc123", b"weights");
        link_snapshot(&repo, COMMIT, "model.safetensors", "abc123").unwrap();
        link_snapshot(&repo, COMMIT, "sub/config.json", "abc123").unwrap();
        let snapshot = repo.join("snapshots").join(COMMIT);
        assert!(open_cached_entry(&repo, &snapshot.join("model.safetensors")).is_ok());
        assert!(open_cached_entry(&repo, &snapshot.join("sub/config.json")).is_ok());
        fs::write(snapshot.join("plain.json"), b"{}").unwrap();
        assert!(open_cached_entry(&repo, &snapshot.join("plain.json")).is_ok());

        let outside = root.join("secret.txt");
        fs::write(&outside, b"secret").unwrap();
        let other = repo_dir(&root, "acme/other");
        write_blob(&other, "abc123", b"other");
        let refused: [(&str, PathBuf); 4] = [
            ("absolute.json", outside.clone()),
            ("climbs.json", PathBuf::from("../../../secret.txt")),
            (
                "other-repo.json",
                PathBuf::from("../../../models--acme--other/blobs/abc123"),
            ),
            ("not-plain.json", PathBuf::from("../../blobs/abc.123")),
        ];
        for (name, target) in refused {
            std::os::unix::fs::symlink(&target, snapshot.join(name)).unwrap();
            assert!(open_cached_entry(&repo, &snapshot.join(name)).is_err(), "{name}");
        }
        // A blob that is itself a link is refused by O_NOFOLLOW, whatever it points at.
        std::os::unix::fs::symlink(&outside, blob_path(&repo, "def456")).unwrap();
        link_snapshot(&repo, COMMIT, "swapped.json", "def456").unwrap();
        assert!(open_cached_entry(&repo, &snapshot.join("swapped.json")).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_ref_names_a_commit_within_its_bound() {
        let root = temporary_root("refs");
        let repo = repo_dir(&root, "acme/tiny");
        fs::create_dir_all(repo.join("refs")).unwrap();
        fs::write(repo.join("refs/main"), format!("{COMMIT}\n")).unwrap();
        assert_eq!(read_ref_commit(&repo, "main").as_deref(), Some(COMMIT));
        fs::write(repo.join("refs/long"), "a".repeat(65)).unwrap();
        assert_eq!(read_ref_commit(&repo, "long"), None);
        fs::write(repo.join("refs/branch"), "main").unwrap();
        assert_eq!(read_ref_commit(&repo, "branch"), None);
        assert_eq!(read_ref_commit(&repo, "missing"), None);
        let _ = fs::remove_dir_all(&root);
    }

    // model.list's source: one row per repository folder and commit, sized by the link rule; a skipped entry counts 0.
    #[test]
    fn the_scan_sizes_each_snapshot_by_the_link_rule() {
        let root = temporary_root("scan");
        let repo = repo_dir(&root, "acme/tiny");
        write_blob(&repo, "abc123", b"12345");
        write_blob(&repo, "def456", b"123");
        link_snapshot(&repo, COMMIT, "model.safetensors", "abc123").unwrap();
        link_snapshot(&repo, COMMIT, "sub/config.json", "def456").unwrap();
        let outside = root.join("secret.txt");
        fs::write(&outside, b"0123456789").unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("snapshots").join(COMMIT).join("leak")).unwrap();
        fs::create_dir_all(repo.join("snapshots/not-a-commit")).unwrap();
        fs::create_dir_all(root.join("models--bad--name--here")).unwrap();
        let scan = scan_cache(&root);
        assert_eq!(
            scan.snapshots,
            [SnapshotSummary {
                repository: "acme/tiny".to_string(),
                commit: COMMIT.to_string(),
                size_bytes: 8,
            }]
        );
        assert!(!scan.cut);
        assert_eq!(scan.skipped_count, 1);
        assert!(scan_cache(&root.join("missing")).snapshots.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    // The budget: a snapshot the budget cuts short is left out whole, and the scan says it was cut.
    #[test]
    fn a_spent_budget_cuts_the_scan_and_keeps_only_whole_snapshots() {
        let root = temporary_root("budget");
        for name in ["acme/a", "acme/b"] {
            let repo = repo_dir(&root, name);
            write_blob(&repo, "abc123", b"12345");
            link_snapshot(&repo, COMMIT, "one", "abc123").unwrap();
            link_snapshot(&repo, COMMIT, "two", "abc123").unwrap();
        }
        // The root (2 entries), then per repository: its snapshots (1) and 2 entries at 2 units each.
        let whole = scan_cache_within(&root, 2 + 5 + 5, MAX_ENTRIES_PER_SNAPSHOT);
        assert_eq!(whole.snapshots.len(), 2);
        assert!(!whole.cut);
        let cut = scan_cache_within(&root, 2 + 5 + 4, MAX_ENTRIES_PER_SNAPSHOT);
        assert_eq!(cut.snapshots.len(), 1);
        assert_eq!(cut.snapshots[0].repository, "acme/a");
        assert!(cut.cut);
        let _ = fs::remove_dir_all(&root);
    }

    // The per-snapshot entry bound: past it the snapshot counts what it read so far and the scan says it was cut.
    #[test]
    fn the_entry_bound_cuts_a_snapshot() {
        let root = temporary_root("entry-bound");
        let repo = repo_dir(&root, "acme/tiny");
        write_blob(&repo, "abc123", b"12345");
        for name in ["one", "two", "three"] {
            link_snapshot(&repo, COMMIT, name, "abc123").unwrap();
        }
        let whole = scan_cache_within(&root, SCAN_ENTRY_BUDGET, 3);
        assert_eq!(whole.snapshots[0].size_bytes, 15);
        assert!(!whole.cut);
        let cut = scan_cache_within(&root, SCAN_ENTRY_BUDGET, 2);
        assert_eq!(cut.snapshots[0].size_bytes, 10);
        assert!(cut.cut);
        let _ = fs::remove_dir_all(&root);
    }

    // The handle must be a regular file: a link to a blob that is a folder is refused and counts nothing.
    #[test]
    fn a_blob_that_is_a_folder_is_refused() {
        let root = temporary_root("blob-folder");
        let repo = repo_dir(&root, "acme/tiny");
        fs::create_dir_all(blob_path(&repo, "abc123")).unwrap();
        link_snapshot(&repo, COMMIT, "model.safetensors", "abc123").unwrap();
        let entry = repo.join("snapshots").join(COMMIT).join("model.safetensors");
        assert_eq!(open_cached_entry(&repo, &entry).unwrap_err(), NOT_A_REGULAR_FILE_REASON);
        let scan = scan_cache(&root);
        assert_eq!(scan.snapshots[0].size_bytes, 0);
        assert_eq!(scan.skipped_count, 1);
        let _ = fs::remove_dir_all(&root);
    }

    fn make_fifo(path: &Path) {
        let made = std::process::Command::new("mkfifo").arg(path).status().unwrap();
        assert!(made.success());
    }

    // A FIFO, as a plain entry or as the blob a link names, is refused at once: the open doesn't wait for a writer.
    #[test]
    fn a_fifo_is_refused_without_waiting() {
        let root = temporary_root("fifo");
        let repo = repo_dir(&root, "acme/tiny");
        write_blob(&repo, "abc123", b"12345");
        link_snapshot(&repo, COMMIT, "model.safetensors", "abc123").unwrap();
        let snapshot = repo.join("snapshots").join(COMMIT);
        make_fifo(&snapshot.join("plain-fifo"));
        make_fifo(&blob_path(&repo, "def456"));
        link_snapshot(&repo, COMMIT, "linked-fifo", "def456").unwrap();
        let (answered, answer) = std::sync::mpsc::channel();
        let scanned_root = root.clone();
        std::thread::spawn(move || {
            let repo = repo_dir(&scanned_root, "acme/tiny");
            let snapshot = repo.join("snapshots").join(COMMIT);
            let plain = open_cached_entry(&repo, &snapshot.join("plain-fifo")).map(|_| ());
            let linked = open_cached_entry(&repo, &snapshot.join("linked-fifo")).map(|_| ());
            let _ = answered.send((plain, linked, scan_cache(&scanned_root)));
        });
        let (plain, linked, scan) = answer.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(plain.unwrap_err(), NOT_A_REGULAR_FILE_REASON);
        assert_eq!(linked.unwrap_err(), NOT_A_REGULAR_FILE_REASON);
        assert_eq!(scan.snapshots[0].size_bytes, 5);
        assert_eq!(scan.skipped_count, 2);
        let _ = fs::remove_dir_all(&root);
    }

    /// A folder outside the cache shaped like the repository `acme/tiny`, with one 7-byte file.
    fn outside_repository(root: &Path) -> PathBuf {
        let outside = repo_dir(&root.join("outside"), "acme/tiny");
        write_blob(&outside, "abc123", b"outside");
        link_snapshot(&outside, COMMIT, "config.json", "abc123").unwrap();
        outside
    }

    // A linked `blobs` folder is refused: a link whose text names `../../blobs/<id>` would otherwise open a file
    // outside the cache, and the scan sizes such an entry 0 bytes.
    #[test]
    fn a_linked_blobs_folder_is_never_read() {
        let root = temporary_root("linked-blobs");
        let hub = root.join("hub");
        let repo = repo_dir(&hub, "acme/tiny");
        let outside = root.join("outside-blobs");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret"), b"outside bytes").unwrap();
        fs::create_dir_all(&repo).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join(BLOBS_FOLDER)).unwrap();
        link_snapshot(&repo, COMMIT, "model.safetensors", "secret").unwrap();
        let snapshot = repo.join("snapshots").join(COMMIT);
        let refused = open_cached_entry(&repo, &snapshot.join("model.safetensors")).map(|_| ());
        assert_eq!(refused, Err(LINKED_FOLDER_REASON.to_string()));
        let scan = scan_cache(&hub);
        assert_eq!(scan.snapshots.len(), 1);
        assert_eq!(scan.snapshots[0].size_bytes, 0, "the outside file is never sized");
        let _ = fs::remove_dir_all(&root);
    }

    // A linked repository folder, `snapshots` folder or commit folder is skipped by the scan: nothing outside the
    // cache is listed or sized.
    #[test]
    fn the_scan_skips_linked_folders() {
        let root = temporary_root("linked-folders");
        let hub = root.join("hub");
        fs::create_dir_all(&hub).unwrap();
        let outside = outside_repository(&root);
        let repo = repo_dir(&hub, "acme/tiny");
        let cases: [(&str, PathBuf, PathBuf); 3] = [
            ("repository", outside.clone(), repo.clone()),
            ("snapshots", outside.join("snapshots"), repo.join("snapshots")),
            (
                "commit",
                outside.join("snapshots").join(COMMIT),
                repo.join("snapshots").join(COMMIT),
            ),
        ];
        for (level, target, link) in cases {
            let _ = fs::remove_dir_all(&repo);
            let _ = fs::remove_file(&repo);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&target, &link).unwrap();
            let scan = scan_cache(&hub);
            assert!(scan.snapshots.is_empty(), "{level}");
            assert_eq!(scan.skipped_count, 1, "{level}");
            assert!(scan.skipped[0].ends_with(LINKED_FOLDER_REASON), "{level}");
        }
        let _ = fs::remove_dir_all(&root);
    }

    // A name from outside is checked before any open: unsafe or long names, and a name through a linked folder of the
    // snapshot, are refused; a real subfolder is fine.
    #[test]
    fn a_snapshot_file_name_is_checked_before_the_open() {
        let root = temporary_root("snapshot-names");
        let repo = repo_dir(&root, "acme/tiny");
        write_blob(&repo, "abc123", b"weights");
        link_snapshot(&repo, COMMIT, "sub/model.safetensors", "abc123").unwrap();
        let snapshot = repo.join("snapshots").join(COMMIT);
        assert!(open_snapshot_file(&repo, &snapshot, "sub/model.safetensors").is_ok());
        let secret = root.join("secret.txt");
        fs::write(&secret, b"SECRETKY").unwrap();
        let absolute = secret.to_string_lossy().into_owned();
        let long = "x".repeat(SNAPSHOT_FILE_NAME_LIMIT_BYTES + 1);
        for name in [
            absolute.as_str(),
            "../../../secret.txt",
            "sub//model.safetensors",
            "sub/./model.safetensors",
            &long,
        ] {
            assert_eq!(
                open_snapshot_file(&repo, &snapshot, name).unwrap_err(),
                UNSAFE_NAME_REASON,
                "{name}"
            );
        }
        // A nested folder that is a link to a folder outside: refused before the file in it is opened.
        let outside = root.join("outside-folder");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("model.safetensors"), b"outside").unwrap();
        std::os::unix::fs::symlink(&outside, snapshot.join("linked")).unwrap();
        assert_eq!(
            open_snapshot_file(&repo, &snapshot, "linked/model.safetensors").unwrap_err(),
            LINKED_FOLDER_REASON
        );
        let _ = fs::remove_dir_all(&root);
    }
}
