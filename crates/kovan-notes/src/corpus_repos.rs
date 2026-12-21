//! The Git repositories that hold literature (GitHub issues #253, #255).
//!
//! What belongs here, and nothing GUI-side:
//!
//! - [`ensure_repo`]: make a directory a Git repository, by leaving an
//!   existing one alone, cloning a remote into it, or initialising it locally
//!   so the user can add a remote and push later.
//! - [`ensure_library_corpora`]: do that for ~~a Kovan folder's two corpus
//!   repositories, the **open corpus** ([`KovanRoot::open_corpus_dir`]) and
//!   the **proprietary corpus** ([`KovanRoot::restricted_sources_dir`]), from
//!   the remotes in its `[corpora]` table ([`crate::root::CorporaConfig`])~~
//!   **CORRECTED 2026-09-30** (it already covered the standard corpus too,
//!   and since GitHub issue #458 a tier may hold several repositories):
//!   **every** corpus repository of the folder, standard, open and
//!   proprietary, as [`crate::corpus_tiers::resolve`] lists them (the
//!   `[corpora]` remotes are each tier's first repository).
//! - [`ensure_standard_corpus`]: clone Kovan's standard corpus
//!   ([`crate::corpus::CORPUS_REPOSITORY_URL`]) once into the platform
//!   application-data folder, shared by every Kovan folder.
//! - [`open_corpus_pdfs`]: find the PDFs of an open corpus in either of the two
//!   accepted layouts.
//! - [`DownloadProgress`] (GitHub issue #1016): every clone and submodule
//!   fetch here runs with `--progress` and reports Git's phase, percentage,
//!   bytes and rate into a shared progress the GUI draws as a bar and
//!   `kovan-cli` prints as one updating line ([`progress`]).
//!
//! # Safety rules
//!
//! - **Nothing is ever overwritten.** A clone into a directory that already
//!   holds files is refused ([`CorpusRepoError::NotEmpty`]); initialising in
//!   place keeps every file that is there.
//! - **Nothing is pulled blindly.** An existing repository is returned as it is
//!   ([`RepoState::Existing`]); updating one is an explicit, separate action.
//!   **One exception, 2026-10-06:** Kovan's own application-data clone of the
//!   standard corpus, in the folder the user chose for it, is fast-forwarded
//!   at every start ([`update_standard_corpus`]), and only when nothing local
//!   would be lost.
//!   A Kovan folder's own corpus repositories are still never pulled here.
//! - **Failures are values, never panics**, so a failed clone (offline, no
//!   `git`, a bad URL) leaves the caller free to carry on: the built-in map
//!   never depends on any of this (epic #247).
//! - **A cancelled clone puts its folder back as it was** (#1016): only a
//!   plain clone ([`clone`]) can be cancelled, and only into a folder that
//!   was absent or empty, so removing what Git wrote restores it exactly,
//!   as Git's own clean-up on an interrupt does. Submodule fetches inside a
//!   Kovan folder cannot be cancelled.
//!
//! Network operations use the system `git` binary, as
//! [`crate::advanced_git`]'s remote operations do (the workspace's `gix` is
//! built without network features); local initialisation uses `gix::init`, as
//! [`KovanRoot::create`] does.

use crate::root::KovanRoot;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod progress;
pub use progress::{run_reporting, CloneProgress, DownloadProgress};

/// What [`ensure_repo`] found or did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoState {
    /// Already a Git repository; left exactly as it was.
    Existing,
    /// Cloned from the remote.
    Cloned,
    /// Initialised as a new local repository (no remote given), keeping any
    /// files already in the directory.
    Initialised,
    /// Already a repository with no `origin`; the given remote was added as
    /// `origin` (a corpus first created locally, whose URL the user gave
    /// later), so it can be pushed without typing the URL again.
    RemoteAdded,
    /// Mounted in the Kovan folder as a Git submodule of its remote: cloned
    /// as one, or an existing repository at the path adopted as one.
    SubmoduleAdded,
}

/// Why [`ensure_repo`] could not make a directory a repository.
#[derive(Debug)]
pub enum CorpusRepoError {
    /// No usable system `git` binary, which cloning needs.
    GitUnavailable,
    /// The directory already holds files and is not a repository, so cloning
    /// into it could destroy them. Nothing was changed.
    NotEmpty(PathBuf),
    /// `git clone` ran and failed (offline, a bad URL, no access).
    Clone { remote: String, stderr: String },
    /// Local initialisation failed.
    Init(String),
    /// A filesystem error.
    Io(std::io::Error),
    /// The user cancelled the download ([`DownloadProgress::request_cancel`]);
    /// the folder was put back as it was before the clone.
    Cancelled,
    /// The remote has no commits yet (a repository just created on GitHub
    /// with nothing pushed): a submodule of it cannot be checked out (#2130).
    /// Nothing was changed.
    EmptyRemote(String),
}

impl std::fmt::Display for CorpusRepoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::GitUnavailable => {
                write!(f, "no usable system `git` binary, so nothing can be cloned")
            }
            Self::NotEmpty(dir) => write!(
                f,
                "{} already holds files and is not a Git repository; not cloning over it",
                dir.display()
            ),
            Self::Clone { remote, stderr } => write!(f, "cloning {remote} failed: {stderr}"),
            Self::Init(e) => write!(f, "initialising a repository failed: {e}"),
            Self::Io(e) => write!(f, "{e}"),
            Self::Cancelled => write!(f, "the download was cancelled"),
            Self::EmptyRemote(remote) => write!(
                f,
                "{remote} has no commits yet: push a first commit (a README is enough), then add it again"
            ),
        }
    }
}

impl std::error::Error for CorpusRepoError {}

impl From<std::io::Error> for CorpusRepoError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Whether `dir` is the top of a Git repository (has its own `.git`).
pub fn is_git_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}

/// Make `dir` a Git repository. See the module doc's safety rules.
///
/// - Already a repository: [`RepoState::Existing`], untouched, except that a
///   given `remote` is added as `origin` when the repository has no `origin`
///   yet ([`RepoState::RemoteAdded`]). An existing `origin` is never changed.
/// - `remote` given: cloned into `dir` (`branch`, if given, is the branch to
///   check out), provided `dir` is absent or empty.
/// - No `remote`: initialised in place, creating `dir` if needed.
pub fn ensure_repo(
    dir: &Path,
    remote: Option<&str>,
    branch: Option<&str>,
) -> Result<RepoState, CorpusRepoError> {
    ensure_repo_with_progress(dir, remote, branch, &DownloadProgress::new())
}

/// [`ensure_repo`], reporting a clone's progress into `progress` (#1016).
pub fn ensure_repo_with_progress(
    dir: &Path,
    remote: Option<&str>,
    branch: Option<&str>,
    progress: &DownloadProgress,
) -> Result<RepoState, CorpusRepoError> {
    if is_git_repo(dir) {
        if let Some(url) = remote {
            let has_origin = crate::advanced_git::list_remotes_in(dir)
                .map(|rs| rs.iter().any(|r| r.name == "origin"))
                .unwrap_or(true);
            if !has_origin {
                crate::advanced_git::add_remote_in(dir, "origin", url).map_err(|e| {
                    CorpusRepoError::Clone {
                        remote: url.to_string(),
                        stderr: e.to_string(),
                    }
                })?;
                return Ok(RepoState::RemoteAdded);
            }
        }
        return Ok(RepoState::Existing);
    }
    let has_files = dir.is_dir() && std::fs::read_dir(dir)?.next().is_some();
    match remote {
        Some(url) => {
            if has_files {
                return Err(CorpusRepoError::NotEmpty(dir.to_path_buf()));
            }
            clone(url, dir, branch, progress)?;
            Ok(RepoState::Cloned)
        }
        None => {
            std::fs::create_dir_all(dir)?;
            gix::init(dir).map_err(|e| CorpusRepoError::Init(e.to_string()))?;
            Ok(RepoState::Initialised)
        }
    }
}

/// Clone `url` into `dir`, **with its submodules**.
///
/// A Kovan repository keeps its whole literature corpus in submodules, so a
/// clone that does not recurse lands a folder of empty directories and no
/// PDFs — which is what a user sees as "nothing was cloned in" (maintainer
/// report, 2026-09-22).
///
/// **A submodule that cannot be fetched does not fail the clone.** Git exits
/// non-zero from `--recurse-submodules` if *any* submodule fetch fails, and
/// the ordinary case is a **private** corpus the user has no credentials for
/// (`literature/proprietary`). The superproject is on disk by then, so this
/// reports success and leaves the unfetched corpus to [`ensure_corpus`],
/// which fetches each one separately and reports per-corpus failures the
/// caller can show. Failing the whole clone here would abort the setup before
/// the Kovan folder is ever opened.
///
/// `GIT_TERMINAL_PROMPT=0` so a private submodule fails fast instead of
/// blocking the background job on a credential prompt no GUI window can
/// answer. Configured credential helpers (including GUI askpass) still run —
/// this disables only Git's own terminal prompt.
///
/// **Progress (#1016):** `--progress` makes Git write its phases to stderr,
/// which [`progress::run_git`] reads as they arrive into `progress`. The
/// clone can be cancelled ([`DownloadProgress::request_cancel`]): Git is
/// stopped and the folder put back as it was ([`undo_cancelled_clone`]),
/// then [`CorpusRepoError::Cancelled`] is returned.
fn clone(
    url: &str,
    dir: &Path,
    branch: Option<&str>,
    progress: &DownloadProgress,
) -> Result<(), CorpusRepoError> {
    if !crate::advanced_git::system_git_available() {
        return Err(CorpusRepoError::GitUnavailable);
    }
    let existed = dir.exists();
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut cmd = Command::new("git");
    // Local file-path remotes under test: Git refuses them for submodules by
    // default, and only `-c` reaches the clone Git runs for each submodule.
    // Same reasoning as `submodule_git`.
    #[cfg(any(test, feature = "test-support"))]
    cmd.args(["-c", "protocol.file.allow=always"]);
    cmd.arg("clone").arg("--progress").arg("--recurse-submodules");
    if let Some(b) = branch {
        cmd.args(["--branch", b]);
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.arg(url).arg(dir);
    match progress::run_git(cmd, progress, true)? {
        None => {
            undo_cancelled_clone(dir, existed)?;
            Err(CorpusRepoError::Cancelled)
        }
        Some(run) if run.success || is_git_repo(dir) => Ok(()),
        Some(run) => Err(CorpusRepoError::Clone {
            remote: url.to_string(),
            stderr: run.stderr,
        }),
    }
}

/// Put `dir` back as it was before a cancelled [`clone`]: absent when it did
/// not exist (`existed` false), else empty. [`ensure_repo_with_progress`]
/// clones only into an absent or empty folder, so everything in it was
/// written by the cancelled Git; this is what Git's own clean-up on an
/// interrupt (`remove_junk` in `builtin/clone.c`) does, which a killed
/// process cannot run. Without it the half-written `.git` would be taken
/// for a finished clone at the next start.
///
/// The removal is retried briefly: a helper Git started (`index-pack`) can
/// still be writing for a moment after the clone itself was stopped.
fn undo_cancelled_clone(dir: &Path, existed: bool) -> Result<(), CorpusRepoError> {
    let mut attempts = 0;
    while dir.exists() {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => {}
            Err(_) if attempts < 10 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    }
    if existed {
        std::fs::create_dir(dir)?;
    }
    Ok(())
}

/// The outcome for each of a Kovan folder's corpus repositories: the first
/// repository of each tier in the three named fields, as before GitHub
/// issue #458, and every further one in [`Self::others`].
#[derive(Debug)]
pub struct CorporaSetup {
    /// Kovan's standard corpus, the same for every user (the tier's first
    /// repository).
    pub standard: Result<RepoState, CorpusRepoError>,
    /// The user's open corpus (the tier's first repository).
    pub open: Result<RepoState, CorpusRepoError>,
    /// The user's proprietary (closed) corpus (the tier's first repository).
    pub proprietary: Result<RepoState, CorpusRepoError>,
    /// Every further repository (`[[repos.<tier>]]`, #458), in order, with
    /// its tier and name.
    pub others: Vec<(
        crate::corpus_tiers::Tier,
        String,
        Result<RepoState, CorpusRepoError>,
    )>,
}

/// Make the corpus repositories of `root` (maintainer direction,
/// 2026-09-22: a Kovan folder is its own repository plus the standard, open
/// and closed corpora):
///
/// - **standard corpus** at [`KovanRoot::standard_corpus_dir`], from
///   [`crate::corpus::CORPUS_REPOSITORY_URL`], the same for every user;
/// - **open corpus** at [`KovanRoot::open_corpus_dir`] and **proprietary
///   corpus** at [`KovanRoot::restricted_sources_dir`], from the user's own
///   remotes in `[corpora]`;
/// - since GitHub issue #458, **every further repository** of each tier
///   (`[[repos.<tier>]]`, [`crate::corpus_tiers`]), from its own remote and
///   branch, reported in [`CorporaSetup::others`].
///
/// Each is attempted independently; one failing does not stop the others.
/// See [`ensure_corpus`] for how each is set up.
///
/// Each download reports into `progress` (#1016), named by its tier and
/// repository ([`DownloadProgress::set_subject`]).
pub fn ensure_library_corpora(root: &KovanRoot, progress: &DownloadProgress) -> CorporaSetup {
    ensure_library_corpora_with_progress(
        root,
        crate::corpus::CORPUS_REPOSITORY_URL,
        crate::corpus::CORPUS_REPOSITORY_BRANCH,
        progress,
    )
}

/// [`ensure_library_corpora`] with the **built-in** standard corpus's remote
/// and branch given, so tests can use a local repository instead of the
/// network. Every repository of every tier ([`crate::corpus_tiers`], #458)
/// is set up, each independently, from its own remote and branch.
///
/// The proprietary repository at `[paths] restricted_sources` is set up
/// from `[corpora] proprietary_remote` only, exactly as before #458 (a
/// `[private_submodule] remote` alone never made setup clone it).
pub fn ensure_library_corpora_with(
    root: &KovanRoot,
    standard_remote: &str,
    standard_branch: &str,
) -> CorporaSetup {
    ensure_library_corpora_with_progress(
        root,
        standard_remote,
        standard_branch,
        &DownloadProgress::new(),
    )
}

/// [`ensure_library_corpora_with`], reporting each download into `progress`
/// (#1016).
pub fn ensure_library_corpora_with_progress(
    root: &KovanRoot,
    standard_remote: &str,
    standard_branch: &str,
    progress: &DownloadProgress,
) -> CorporaSetup {
    use crate::corpus_tiers::{RepoOrigin, Tier};
    let missing = |tier: Tier| {
        Err(CorpusRepoError::Io(std::io::Error::other(format!(
            "this folder configures no {} repository",
            tier.key()
        ))))
    };
    let mut setup = CorporaSetup {
        standard: missing(Tier::Standard),
        open: missing(Tier::Open),
        proprietary: missing(Tier::Proprietary),
        others: Vec::new(),
    };
    // Best effort: a `.gitignore` that cannot be written must not stop setup.
    let _ = root.ensure_repo_paths_ignored();
    let mut firsts: Vec<Tier> = Vec::new();
    let mut builtin_seen = false;
    let mut done: Vec<PathBuf> = Vec::new();
    for r in root.corpus_repos() {
        let (remote, branch) = if r.origin == RepoOrigin::Builtin && !builtin_seen {
            builtin_seen = true;
            (
                Some(standard_remote.to_string()),
                Some(standard_branch.to_string()),
            )
        } else {
            (
                crate::corpus_tiers::setup_remote(root.config(), &r),
                r.branch.clone(),
            )
        };
        // A checkout mounted in two tiers is set up once.
        let result = if done.contains(&r.dir) {
            Ok(RepoState::Existing)
        } else {
            done.push(r.dir.clone());
            progress.set_subject(format!(
                "{} ({})",
                r.tier.label().to_lowercase(),
                r.name
            ));
            ensure_corpus_with_progress(
                root,
                &r.dir,
                remote.as_deref(),
                branch.as_deref(),
                progress,
            )
        };
        if firsts.contains(&r.tier) {
            setup.others.push((r.tier, r.name, result));
        } else {
            firsts.push(r.tier);
            match r.tier {
                Tier::Standard => setup.standard = result,
                Tier::Open => setup.open = result,
                Tier::Proprietary => setup.proprietary = result,
            }
        }
    }
    setup
}

/// Set up one corpus repository at `dir` inside `root`.
///
/// - **`root` is a Git repository and `remote` is known:** the corpus becomes
///   a **submodule** of `root` ([`RepoState::SubmoduleAdded`]), cloned into
///   `dir` or, if a repository is already there, adopted as it is (its files
///   are never replaced). Already a submodule: [`RepoState::Existing`], or
///   [`RepoState::Cloned`] after fetching one that was registered but not yet
///   fetched (a plain clone of someone's Kovan repository).
///   `--force` is used because the corpus paths are gitignored for the local
///   case below; ignore rules do not apply to tracked paths.
/// - Otherwise: [`ensure_repo`], a plain clone or a local repository.
pub fn ensure_corpus(
    root: &KovanRoot,
    dir: &Path,
    remote: Option<&str>,
    branch: Option<&str>,
) -> Result<RepoState, CorpusRepoError> {
    ensure_corpus_with_progress(root, dir, remote, branch, &DownloadProgress::new())
}

/// [`ensure_corpus`], reporting the download into `progress` (#1016). The
/// submodule commands run with `--progress` and cannot be cancelled: a
/// half-added submodule would leave the Kovan folder's own repository to
/// repair, which a plain clone's folder never does.
pub fn ensure_corpus_with_progress(
    root: &KovanRoot,
    dir: &Path,
    remote: Option<&str>,
    branch: Option<&str>,
    progress: &DownloadProgress,
) -> Result<RepoState, CorpusRepoError> {
    let Some(url) = remote.filter(|_| root.has_git()) else {
        return ensure_repo_with_progress(dir, remote, branch, progress);
    };
    let rel = dir.strip_prefix(root.path()).unwrap_or(dir);
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    if is_submodule(root.path(), &rel_str) {
        if is_git_repo(dir) {
            return Ok(RepoState::Existing);
        }
        // Registered but not fetched, as after a plain clone of someone's
        // Kovan repository: fetch it now.
        let mut cmd = submodule_git(root.path());
        cmd.args(["submodule", "update", "--init", "--progress", "--", &rel_str]);
        run_submodule_git(cmd, progress, url)?;
        attach_to_branch(dir);
        return Ok(RepoState::Cloned);
    }
    remove_commitless_checkout(dir);
    let has_files = dir.is_dir() && std::fs::read_dir(dir)?.next().is_some();
    if has_files && !is_git_repo(dir) {
        return Err(CorpusRepoError::NotEmpty(dir.to_path_buf()));
    }
    if dir.is_dir() && !has_files {
        // The folder skeleton's empty directory: `git submodule add` refuses
        // an existing path that is not a repository, empty or not.
        std::fs::remove_dir(dir)?;
    }
    if !crate::advanced_git::system_git_available() {
        return Err(CorpusRepoError::GitUnavailable);
    }
    // #2130: an empty remote cannot be checked out, and a failed add left a
    // commit-less git directory that every later `--force` add reactivated.
    if remote_has_commits(url) == Some(false) {
        return Err(CorpusRepoError::EmptyRemote(url.to_string()));
    }
    let module = module_dir(root.path(), &rel_str);
    if let Some(m) = &module {
        remove_commitless_module(m);
    }
    let adopted = is_git_repo(dir);
    let before = Before {
        gitmodules: std::fs::read(root.path().join(".gitmodules")).ok(),
        module_existed: module.as_ref().is_some_and(|m| m.exists()),
        gitmodules_tracked: in_index(root.path(), ".gitmodules"),
    };
    let mut cmd = submodule_git(root.path());
    cmd.args(["submodule", "add", "--progress", "--force"]);
    if let (Some(b), false) = (branch, adopted) {
        cmd.args(["-b", b]);
    }
    cmd.arg(url).arg(&rel_str);
    match run_submodule_git(cmd, progress, url) {
        Ok(()) => Ok(RepoState::SubmoduleAdded),
        Err(e) => {
            undo_failed_add(root.path(), &rel_str, dir, adopted, module.as_deref(), &before);
            Err(e)
        }
    }
}

/// What a submodule add may change, read before it runs (#2130).
struct Before {
    /// `.gitmodules`' bytes, `None` when there was none.
    gitmodules: Option<Vec<u8>>,
    /// Whether the submodule's git directory already existed.
    module_existed: bool,
    /// Whether `.gitmodules` was in the index.
    gitmodules_tracked: bool,
}

/// Whether `url` has any commit: `Some(false)` for a reachable repository
/// with no refs, `None` when it could not be asked (offline, no access), in
/// which case the add itself reports the failure.
fn remote_has_commits(url: &str) -> Option<bool> {
    let out = Command::new("git").env("GIT_TERMINAL_PROMPT", "0").args(["ls-remote", "--quiet", url]).output();
    match out {
        Ok(o) if o.status.success() => Some(!o.stdout.is_empty()),
        Ok(_) => None,
        Err(_) => None,
    }
}

/// Where Git keeps the submodule `rel`'s own git directory inside the
/// repository at `root` (`<git-dir>/modules/<rel>`), if `root` has one.
fn module_dir(root: &Path, rel: &str) -> Option<PathBuf> {
    let out = Command::new("git").arg("-C").arg(root).args(["rev-parse", "--git-dir"]).output();
    let git_dir = match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Ok(_) => return None,
        Err(_) => return None,
    };
    let git_dir = PathBuf::from(git_dir);
    let git_dir = if git_dir.is_absolute() { git_dir } else { root.join(git_dir) };
    Some(git_dir.join("modules").join(rel))
}

/// Remove the submodule git directory `m` when it holds no commit: what a
/// failed add of an empty remote left behind (#2130). It has nothing to
/// lose; one with commits is left for `--force` to reactivate.
fn remove_commitless_module(m: &Path) {
    if !m.is_dir() {
        return;
    }
    let head = Command::new("git").arg("--git-dir").arg(m).args(["rev-parse", "-q", "--verify", "HEAD"]).output();
    let has_commit = match head {
        Ok(o) => o.status.success(),
        Err(_) => true,
    };
    if !has_commit {
        match std::fs::remove_dir_all(m) {
            Ok(()) => {}
            // Best effort: the add then reports what is wrong.
            Err(_) => {}
        }
    }
}

/// Whether `path` is in the index of the repository at `root`.
fn in_index(root: &Path, path: &str) -> bool {
    let out = Command::new("git").arg("-C").arg(root).args(["ls-files", "--error-unmatch", "--", path]).output();
    match out {
        Ok(o) => o.status.success(),
        Err(_) => false,
    }
}

/// Remove `dir` when it is a checkout holding nothing but its `.git` and no
/// commit: what a failed add of an empty remote left (#2130). Anything with
/// a file or a commit in it is left alone.
fn remove_commitless_checkout(dir: &Path) {
    if !is_git_repo(dir) {
        return;
    }
    let only_git = match std::fs::read_dir(dir) {
        Ok(entries) => entries.filter_map(|e| e.ok()).all(|e| e.file_name() == ".git"),
        Err(_) => false,
    };
    let head = Command::new("git").arg("-C").arg(dir).args(["rev-parse", "-q", "--verify", "HEAD"]).output();
    let has_commit = match head {
        Ok(o) => o.status.success(),
        Err(_) => true,
    };
    if only_git && !has_commit {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => {}
            Err(_) => {}
        }
    }
}

/// Put the Kovan folder's repository back as it was before a submodule add
/// that failed (#2130): the gitlink and `.gitmodules` out of the index,
/// `.gitmodules` restored, the submodule's config section and any git
/// directory or checkout the add created removed. A repository that was
/// adopted (already at `dir`) is never removed. Best effort: each step runs
/// even if one before it fails.
fn undo_failed_add(root: &Path, rel: &str, dir: &Path, adopted: bool, module: Option<&Path>, before: &Before) {
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(root).args(args).output();
    match git(&["rm", "-q", "--cached", "--ignore-unmatch", "--", rel]) {
        Ok(_) => {}
        Err(_) => {}
    }
    let gitmodules = root.join(".gitmodules");
    let restored = match &before.gitmodules {
        Some(bytes) => std::fs::write(&gitmodules, bytes),
        None if gitmodules.exists() => std::fs::remove_file(&gitmodules),
        None => Ok(()),
    };
    match restored {
        Ok(()) => {}
        Err(_) => {}
    }
    // Back in the index as it was: staged again if it was there, out if not.
    let index = if before.gitmodules_tracked && gitmodules.exists() {
        git(&["add", "--", ".gitmodules"])
    } else {
        git(&["rm", "-q", "--cached", "--ignore-unmatch", "--", ".gitmodules"])
    };
    match index {
        Ok(_) => {}
        Err(_) => {}
    }
    match git(&["config", "--remove-section", &format!("submodule.{rel}")]) {
        Ok(_) => {}
        Err(_) => {}
    }
    if let (Some(m), false) = (module, before.module_existed) {
        match std::fs::remove_dir_all(m) {
            Ok(()) => {}
            Err(_) => {}
        }
    }
    if !adopted && dir.exists() {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => {}
            Err(_) => {}
        }
    }
}

/// Run a `git submodule` command fetching from `url`, reporting into
/// `progress`; a failure is [`CorpusRepoError::Clone`] with Git's stderr
/// (without its progress lines), as before #1016.
fn run_submodule_git(
    cmd: Command,
    progress: &DownloadProgress,
    url: &str,
) -> Result<(), CorpusRepoError> {
    match progress::run_git(cmd, progress, false)? {
        Some(run) if run.success => Ok(()),
        Some(run) => Err(CorpusRepoError::Clone {
            remote: url.to_string(),
            stderr: run.stderr,
        }),
        None => Err(CorpusRepoError::Cancelled),
    }
}

/// Put a freshly fetched submodule at `dir` back on a branch: `git
/// submodule update` leaves it on a detached `HEAD`, where a commit (an
/// ingested PDF) is on no branch and cannot simply be pushed. Only a remote
/// branch whose tip IS the recorded commit is used, so nothing moves; when
/// there is none, the submodule stays detached. Best effort.
pub(crate) fn attach_to_branch(dir: &Path) {
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(dir).args(args).output();
    let Ok(out) = git(&[
        "for-each-ref",
        "--points-at",
        "HEAD",
        "--format=%(refname:strip=3)",
        "refs/remotes/origin",
    ]) else {
        return;
    };
    let branches = String::from_utf8_lossy(&out.stdout).to_string();
    if let Some(branch) = branches.lines().find(|b| !b.is_empty() && *b != "HEAD") {
        let _ = git(&[
            "checkout",
            "-q",
            "-B",
            branch,
            "--track",
            &format!("origin/{branch}"),
        ]);
    }
}

/// `git -C root`, for a submodule command. Under test, local file-path
/// remotes are allowed: Git refuses them for submodules by default, the
/// tests' stand-in remotes are local paths, and a repository-local setting
/// does not reach the clone Git runs for the submodule, whereas `-c` does.
fn submodule_git(root: &Path) -> Command {
    let mut cmd = Command::new("git");
    #[cfg(any(test, feature = "test-support"))]
    cmd.args(["-c", "protocol.file.allow=always"]);
    // Fail fast rather than block a background job on a credential prompt;
    // see `clone`.
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.arg("-C").arg(root);
    cmd
}

/// Whether `rel` (a path relative to the repository at `root`) is a
/// submodule there: tracked as a gitlink, index mode `160000`.
fn is_submodule(root: &Path, rel: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "--stage", "--", rel])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).starts_with("160000"))
        .unwrap_or(false)
}

/// The folder Kovan suggests for its standard corpus, and the one it used
/// before the user chose (until 2026-10-06): the platform application-data
/// folder (`~/.local/share/kovan/standard-corpus` on Linux). `None` when the
/// platform reports no home directory.
pub fn default_standard_corpus_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("org", "OUTRAM PARK", "kovan")
        .map(|d| d.data_dir().join("standard-corpus"))
}

/// The file that records the user's choice of standard-corpus folder, in
/// Kovan's platform config folder. `None` under test, so a test never reads
/// or writes the user's real choice. "Under test" includes the tests of a
/// crate that enables the `test-support` feature (`kovan`'s, since this
/// module moved here on 2026-12-15, #2098), where `cfg(test)` is off.
fn standard_corpus_choice_file() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        return None;
    }
    directories::ProjectDirs::from("org", "OUTRAM PARK", "kovan")
        .map(|d| d.config_dir().join("standard_corpus.toml"))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct StandardCorpusChoice {
    folder: PathBuf,
}

/// The folder the user chose for the standard corpus (maintainer direction,
/// 2026-10-06: *"when kovan opens, the user also needs to specify an empty
/// folder (or existing one) for the public corpus, so that kovan knows where
/// to dump the pdfs"*), or `None` when they have not chosen one yet.
pub fn chosen_standard_corpus_dir() -> Option<PathBuf> {
    let text = std::fs::read_to_string(standard_corpus_choice_file()?).ok()?;
    toml::from_str::<StandardCorpusChoice>(&text).ok().map(|c| c.folder)
}

/// Record `dir` as the standard-corpus folder.
pub fn choose_standard_corpus_dir(dir: &Path) -> std::io::Result<()> {
    let Some(file) = standard_corpus_choice_file() else {
        return Ok(());
    };
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let choice = StandardCorpusChoice {
        folder: dir.to_path_buf(),
    };
    std::fs::write(file, toml::to_string(&choice).map_err(std::io::Error::other)?)
}

/// Whether `dir` can hold the standard corpus: it does not exist yet, is
/// empty, or is already a clone of `remote` (which is then refreshed).
/// Anything else is refused with the reason, so Kovan never clones over a
/// folder of someone's files or adopts some other repository.
pub fn check_standard_corpus_folder(dir: &Path, remote: &str) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    if !dir.is_dir() {
        return Err(format!("{} is a file, not a folder", dir.display()));
    }
    if is_git_repo(dir) {
        let origin = crate::advanced_git::list_remotes_in(dir)
            .ok()
            .and_then(|rs| rs.into_iter().find(|r| r.name == "origin"))
            .map(|r| r.url);
        let normal = crate::save_push::normalize_url;
        return match origin {
            Some(o) if normal(&o) == normal(remote) => Ok(()),
            Some(o) => Err(format!(
                "{} is a clone of {o}, not of the standard corpus ({remote})",
                dir.display()
            )),
            None => Err(format!("{} is a Git repository with no origin", dir.display())),
        };
    }
    match std::fs::read_dir(dir).map(|mut entries| entries.next().is_none()) {
        Ok(true) => Ok(()),
        Ok(false) => Err(format!(
            "{} already holds files and is not a clone of the standard corpus; \
             choose an empty folder or an existing clone",
            dir.display()
        )),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

/// Where Kovan keeps its clone of the standard corpus: ~~the platform
/// application-data folder, shared by every Kovan folder~~ **CHANGED
/// 2026-10-06:** the folder the user chose
/// ([`chosen_standard_corpus_dir`]), else the old application-data default
/// ([`default_standard_corpus_dir`]), which is still searched so an earlier
/// clone keeps working. Shared by every Kovan folder.
pub fn standard_corpus_dir() -> Option<PathBuf> {
    chosen_standard_corpus_dir().or_else(default_standard_corpus_dir)
}

/// Clone the standard corpus ([`crate::corpus::CORPUS_REPOSITORY_URL`], branch
/// [`crate::corpus::CORPUS_REPOSITORY_BRANCH`]) into [`standard_corpus_dir`]
/// if it is not there yet (#253). An existing clone is left as it is.
pub fn ensure_standard_corpus() -> Result<RepoState, CorpusRepoError> {
    let dir = standard_corpus_dir().ok_or_else(|| {
        CorpusRepoError::Io(std::io::Error::other(
            "no application-data directory on this platform",
        ))
    })?;
    ensure_repo(
        &dir,
        Some(crate::corpus::CORPUS_REPOSITORY_URL),
        Some(crate::corpus::CORPUS_REPOSITORY_BRANCH),
    )
}

/// Bring the standard-corpus clone at `dir` up to its remote branch,
/// cloning it first if it is not there (maintainer direction, 2026-10-06:
/// *"when kovan opens, the standard corpus should always refresh on open"*).
/// Run in the background at every start, on the folder the user chose
/// ([`chosen_standard_corpus_dir`]).
///
/// Before this, the clone was made once and never updated, so documents
/// added to the corpus later stayed "not downloaded" for good.
///
/// Only this clone is updated, never a Kovan folder's corpus repositories
/// (those follow the folder's Pull and Save). It is fast-forwarded only when
/// nothing local would be lost ([`crate::save_push::follow_branch`]); a
/// clone with local changes is left alone and reported.
///
/// The download reports into `progress` (#1016) and can be cancelled there.
/// The fast-forward's fetch has no byte progress of its own
/// ([`crate::save_push::follow_branch`] runs it); it shows as a busy
/// "checking for updates" step.
pub fn update_standard_corpus(
    dir: &Path,
    progress: &DownloadProgress,
) -> Result<crate::save_push::CorpusPullOutcome, CorpusRepoError> {
    update_standard_corpus_in(
        dir,
        crate::corpus::CORPUS_REPOSITORY_URL,
        crate::corpus::CORPUS_REPOSITORY_BRANCH,
        progress,
    )
}

/// [`update_standard_corpus`] for a clone at `dir` of `remote`'s `branch`,
/// so tests can use a local repository instead of the network.
pub fn update_standard_corpus_in(
    dir: &Path,
    remote: &str,
    branch: &str,
    progress: &DownloadProgress,
) -> Result<crate::save_push::CorpusPullOutcome, CorpusRepoError> {
    use crate::save_push::CorpusPullOutcome;
    progress.set_subject("standard corpus");
    if ensure_repo_with_progress(dir, Some(remote), Some(branch), progress)? == RepoState::Cloned
    {
        let head = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["rev-parse", "HEAD"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        return Ok(CorpusPullOutcome::Downloaded {
            branch: branch.to_string(),
            head,
        });
    }
    if !crate::advanced_git::system_git_available() {
        return Err(CorpusRepoError::GitUnavailable);
    }
    progress.busy("checking for updates");
    let outcome = crate::save_push::follow_branch(dir, "origin".to_string(), branch.to_string());
    progress.finish();
    Ok(outcome)
}

/// The local path of a hardcoded corpus entry's PDF
/// ([`crate::corpus::CorpusLiterature::corpus_file`]) in the standard-corpus
/// clone, if the clone is present and holds it.
pub fn standard_corpus_pdf(corpus_file: &str) -> Option<PathBuf> {
    let path = standard_corpus_dir()?.join(corpus_file);
    path.is_file().then_some(path)
}

/// The folders of an open-corpus repository that hold its documents, in the
/// two accepted layouts (maintainer direction, 2026-09-22):
///
/// 1. **Top-level folders whose name contains `open-corpus`**, such as
///    `theodore-open-corpus/` or `kovan-standard-open-corpus/`. When any
///    exist, only they are used.
/// 2. Otherwise **the repository root itself**.
pub fn open_corpus_folders(repo: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = std::fs::read_dir(repo)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter(|e| e.file_name().to_string_lossy().contains("open-corpus"))
        .map(|e| e.path())
        .collect();
    folders.sort();
    if folders.is_empty() {
        vec![repo.to_path_buf()]
    } else {
        folders
    }
}

/// Where an ingested open PDF is stored in the open-corpus repository at
/// `repo`: the user's own `*open-corpus*` folder when there is exactly one
/// besides [`crate::corpus::STANDARD_CORPUS_FOLDER`] (so a user whose open
/// corpus is `reactor-literature` ingests into `theodore-open-corpus/`, never
/// the standard corpus), otherwise the repository root.
///
/// The root is right for a plain open corpus. With several folders of the
/// user's own, which one a document belongs in is theirs to decide, so it
/// goes to the root to be moved by hand.
pub fn open_corpus_ingest_dir(repo: &Path) -> PathBuf {
    let own: Vec<PathBuf> = open_corpus_folders(repo)
        .into_iter()
        .filter(|f| f != repo)
        .filter(|f| {
            f.file_name()
                .is_none_or(|n| n != crate::corpus::STANDARD_CORPUS_FOLDER)
        })
        .collect();
    match own.as_slice() {
        [one] => one.clone(),
        _ => repo.to_path_buf(),
    }
}

/// Every PDF in an open-corpus repository's document folders
/// ([`open_corpus_folders`]), searched recursively, skipping `.git`, sorted.
pub fn open_corpus_pdfs(repo: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                if e.file_name() != ".git" {
                    walk(&path, out);
                }
            } else if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("pdf"))
            {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    for folder in open_corpus_folders(repo) {
        walk(&folder, &mut out);
    }
    out.sort();
    out
}

/// Where the OUTRAM PARK workspace mounts the standard corpus
/// ([`crate::corpus::CORPUS_REPOSITORY_URL`]) as a Git submodule, relative to
/// the workspace root.
pub const WORKSPACE_CORPUS_PATH: &str = "crates/kovan-literature/reactor-literature";

/// Fetch the workspace's own literature submodule ([`WORKSPACE_CORPUS_PATH`])
/// when it is registered but not checked out.
///
/// A plain `git clone` of the workspace leaves the path an **empty directory
/// rather than an error**, so nothing complains until something looks for a
/// PDF and does not find one. Before 2026-09-30 nothing in Kovan fetched it:
/// [`ensure_library_corpora`] and [`ensure_standard_corpus`] only ever touch a
/// *Kovan folder* and the application-data clone, never this mount, and an
/// audit that needed the HTR-10 literature found the directory empty.
///
/// - Not a submodule of `workspace` (another checkout layout, or a test
///   tree): `Ok(None)`, nothing done.
/// - Already checked out: `Ok(Some(`[`RepoState::Existing`]`))`, untouched —
///   updating it is an explicit, separate action, per the module's safety
///   rules.
/// - Registered but empty: `git submodule update --init`, then put on its
///   remote's default branch; `Ok(Some(`[`RepoState::Cloned`]`))`.
///
/// Failures (offline, no `git`) are values, as everywhere in this module.
/// The fetch reports into `progress` (#1016); `kovan-cli` prints it as one
/// updating line ([`run_reporting`]).
pub fn ensure_workspace_corpus(
    workspace: &Path,
    progress: &DownloadProgress,
) -> Result<Option<RepoState>, CorpusRepoError> {
    if !is_submodule(workspace, WORKSPACE_CORPUS_PATH) {
        return Ok(None);
    }
    let dir = workspace.join(WORKSPACE_CORPUS_PATH);
    if is_git_repo(&dir) {
        return Ok(Some(RepoState::Existing));
    }
    if !crate::advanced_git::system_git_available() {
        return Err(CorpusRepoError::GitUnavailable);
    }
    let mut cmd = submodule_git(workspace);
    cmd.args([
        "submodule",
        "update",
        "--init",
        "--progress",
        "--",
        WORKSPACE_CORPUS_PATH,
    ]);
    progress.set_subject("literature");
    run_submodule_git(cmd, progress, crate::corpus::CORPUS_REPOSITORY_URL)?;
    attach_to_branch(&dir);
    Ok(Some(RepoState::Cloned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root::RootConfig;

    fn touch(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"%PDF-1.4").unwrap();
    }

    /// With no remote a directory is initialised in place, keeping its files;
    /// a second call finds the repository and leaves it alone.
    #[test]
    fn with_no_remote_a_repository_is_initialised_and_files_are_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("literature/proprietary");
        touch(&dir.join("already-here.pdf"));
        assert_eq!(
            ensure_repo(&dir, None, None).unwrap(),
            RepoState::Initialised
        );
        assert!(is_git_repo(&dir));
        assert!(dir.join("already-here.pdf").exists(), "nothing removed");
        assert_eq!(ensure_repo(&dir, None, None).unwrap(), RepoState::Existing);
    }

    /// A corpus created locally gets its URL as `origin` when the user gives
    /// one later; an existing `origin` is never replaced.
    #[test]
    fn a_later_url_becomes_origin_but_never_replaces_one() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("open-corpus");
        assert_eq!(
            ensure_repo(&dir, None, None).unwrap(),
            RepoState::Initialised
        );
        let url = "https://example.com/mine.git";
        assert_eq!(
            ensure_repo(&dir, Some(url), None).unwrap(),
            RepoState::RemoteAdded
        );
        let origin = |d: &Path| {
            crate::advanced_git::list_remotes_in(d)
                .unwrap()
                .into_iter()
                .find(|r| r.name == "origin")
                .map(|r| r.url)
        };
        assert_eq!(origin(&dir).as_deref(), Some(url));
        assert_eq!(
            ensure_repo(&dir, Some("https://example.com/other.git"), None).unwrap(),
            RepoState::Existing
        );
        assert_eq!(origin(&dir).as_deref(), Some(url), "not replaced");
    }

    /// A clone never overwrites a folder that already holds files.
    #[test]
    fn cloning_over_existing_files_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("open-corpus");
        touch(&dir.join("mine.pdf"));
        let err = ensure_repo(&dir, Some("https://example.invalid/x.git"), None).unwrap_err();
        assert!(matches!(err, CorpusRepoError::NotEmpty(_)), "{err}");
        assert!(dir.join("mine.pdf").exists());
        assert!(!is_git_repo(&dir));
    }

    /// Cloning works, from a local repository so the test needs no network;
    /// skipped when there is no system `git`.
    #[test]
    fn a_remote_is_cloned() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("source");
        touch(&src.join("theodore-open-corpus/a.pdf"));
        let git = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(&src)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "x"]);
        let dest = tmp.path().join("lib/literature/open-corpus");
        let url = src.to_string_lossy().to_string();
        assert_eq!(
            ensure_repo(&dest, Some(&url), None).unwrap(),
            RepoState::Cloned
        );
        assert!(dest.join("theodore-open-corpus/a.pdf").exists());
        assert_eq!(
            ensure_repo(&dest, Some(&url), None).unwrap(),
            RepoState::Existing
        );
    }

    /// Kovan's standard-corpus clone follows its remote: cloned on the first
    /// start, fast-forwarded to a new commit on a later one, and left alone
    /// (reported, not overwritten) when it holds a local change.
    #[test]
    fn the_standard_corpus_clone_follows_its_remote() {
        use crate::save_push::CorpusPullOutcome;
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("source");
        let url = source_repo(&src, "kovan-standard-open-corpus/a.pdf");
        let clone = tmp.path().join("data/standard-corpus");
        assert!(matches!(
            update_standard_corpus_in(&clone, &url, "main", &DownloadProgress::new()).unwrap(),
            CorpusPullOutcome::Downloaded { .. }
        ));
        assert!(matches!(
            update_standard_corpus_in(&clone, &url, "main", &DownloadProgress::new()).unwrap(),
            CorpusPullOutcome::UpToDate { .. }
        ));
        // A document is added upstream; the next start picks it up.
        touch(&src.join("kovan-standard-open-corpus/b.pdf"));
        let git = |args: &[&str]| {
            assert!(Command::new("git")
                .arg("-C")
                .arg(&src)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .status()
                .unwrap()
                .success());
        };
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "b"]);
        assert!(matches!(
            update_standard_corpus_in(&clone, &url, "main", &DownloadProgress::new()).unwrap(),
            CorpusPullOutcome::Updated { .. }
        ));
        assert!(clone.join("kovan-standard-open-corpus/b.pdf").exists());
        // A local change is never overwritten.
        touch(&clone.join("mine.pdf"));
        touch(&src.join("kovan-standard-open-corpus/c.pdf"));
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "c"]);
        assert!(matches!(
            update_standard_corpus_in(&clone, &url, "main", &DownloadProgress::new()).unwrap(),
            CorpusPullOutcome::NeedsConfirmation { .. }
        ));
        assert!(clone.join("mine.pdf").exists());
        assert!(!clone.join("kovan-standard-open-corpus/c.pdf").exists());
    }

    /// The standard-corpus folder may be new, empty or a clone of the
    /// corpus; a folder of other files, or a clone of something else, is
    /// refused.
    #[test]
    fn a_standard_corpus_folder_is_new_empty_or_a_clone() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let url = source_repo(&tmp.path().join("source"), "kovan-standard-open-corpus/a.pdf");
        let new = tmp.path().join("new");
        assert!(check_standard_corpus_folder(&new, &url).is_ok());
        std::fs::create_dir_all(&new).unwrap();
        assert!(check_standard_corpus_folder(&new, &url).is_ok());
        let clone = tmp.path().join("clone");
        update_standard_corpus_in(&clone, &url, "main", &DownloadProgress::new()).unwrap();
        assert!(check_standard_corpus_folder(&clone, &url).is_ok());
        let full = tmp.path().join("full");
        touch(&full.join("thesis.pdf"));
        assert!(check_standard_corpus_folder(&full, &url).is_err());
        let other = source_repo(&tmp.path().join("other"), "x.pdf");
        assert!(check_standard_corpus_folder(&clone, &other).is_err());
    }

    /// A local repository with one commit, standing in for a remote.
    fn source_repo(dir: &Path, file: &str) -> String {
        touch(&dir.join(file));
        let git = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "x"]);
        dir.to_string_lossy().to_string()
    }

    /// A Kovan folder that is not a Git repository and has no remotes of its
    /// own gets local repositories for its corpora; the standard corpus is
    /// cloned.
    #[test]
    fn a_library_without_git_or_remotes_gets_local_repositories() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let standard = source_repo(&tmp.path().join("std"), "kovan-standard-open-corpus/a.pdf");
        let lib = tmp.path().join("lib");
        let root = KovanRoot::create(&lib, RootConfig::new("lib", "Lib"), false).unwrap();
        let setup = ensure_library_corpora_with(&root, &standard, "main");
        assert_eq!(setup.standard.unwrap(), RepoState::Cloned);
        assert_eq!(setup.open.unwrap(), RepoState::Initialised);
        assert_eq!(setup.proprietary.unwrap(), RepoState::Initialised);
        assert!(
            root.standard_corpus_dir()
                .join("kovan-standard-open-corpus/a.pdf")
                .exists()
        );
    }

    /// In a Kovan folder that is a Git repository, every corpus with a remote
    /// becomes a submodule; one without stays a local repository; a second
    /// run changes nothing.
    #[test]
    fn corpora_with_remotes_become_submodules() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let standard = source_repo(&tmp.path().join("std"), "kovan-standard-open-corpus/a.pdf");
        let open = source_repo(&tmp.path().join("open"), "my-open-corpus/b.pdf");
        let lib = tmp.path().join("lib");
        let mut root = KovanRoot::create(&lib, RootConfig::new("lib", "Lib"), true).unwrap();
        root.set_corpora(crate::root::CorporaConfig {
            open_remote: Some(open.clone()),
            proprietary_remote: None,
        })
        .unwrap();
        let progress = DownloadProgress::new();
        let setup = ensure_library_corpora_with_progress(&root, &standard, "main", &progress);
        // #1016: each repository is named as it is set up.
        assert!(!progress.snapshot().subject.is_empty());
        assert!(!progress.snapshot().active);
        assert_eq!(setup.standard.unwrap(), RepoState::SubmoduleAdded);
        assert_eq!(setup.open.unwrap(), RepoState::SubmoduleAdded);
        assert_eq!(setup.proprietary.unwrap(), RepoState::Initialised);
        assert!(is_submodule(&lib, "literature/standard-corpus"));
        assert!(is_submodule(&lib, "literature/open-corpus"));
        assert!(!is_submodule(&lib, "literature/proprietary"));
        assert!(root.open_corpus_dir().join("my-open-corpus/b.pdf").exists());
        let again = ensure_library_corpora_with(&root, &standard, "main");
        assert_eq!(again.standard.unwrap(), RepoState::Existing);
        assert_eq!(again.open.unwrap(), RepoState::Existing);
    }

    /// Cloning someone's Kovan repository brings its corpus submodules **with
    /// it** — `clone` recurses, so the PDFs are there before any setup runs
    /// (maintainer report 2026-09-22: a non-recursive clone landed a folder of
    /// empty directories). Setting it up afterwards then finds them present.
    #[test]
    fn a_cloned_kovan_repository_brings_its_corpora_with_it() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let standard = source_repo(&tmp.path().join("std"), "kovan-standard-open-corpus/a.pdf");
        let open = source_repo(&tmp.path().join("open"), "my-open-corpus/b.pdf");
        let lib = tmp.path().join("lib");
        let mut root = KovanRoot::create(&lib, RootConfig::new("lib", "Lib"), true).unwrap();
        root.set_corpora(crate::root::CorporaConfig {
            open_remote: Some(open),
            proprietary_remote: None,
        })
        .unwrap();
        ensure_library_corpora_with(&root, &standard, "main");
        for args in [&["add", "-A"][..], &["commit", "-q", "-m", "corpora"]] {
            let ok = Command::new("git")
                .arg("-C")
                .arg(&lib)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        }

        let copy = tmp.path().join("copy");
        assert_eq!(
            ensure_repo(&copy, Some(&lib.to_string_lossy()), None).unwrap(),
            RepoState::Cloned
        );
        let cloned = KovanRoot::open(&copy).unwrap();
        // The clone recursed: the corpus PDFs are already on disk.
        assert!(
            cloned
                .open_corpus_dir()
                .join("my-open-corpus/b.pdf")
                .exists()
        );
        let setup = ensure_library_corpora_with(&cloned, &standard, "main");
        assert_eq!(setup.standard.unwrap(), RepoState::Existing);
        assert_eq!(setup.open.unwrap(), RepoState::Existing);
    }

    /// #2130: adding a remote with no commits is refused and changes
    /// nothing; the debris an older failed add left (a commit-less checkout
    /// and submodule git directory, which `--force` then reactivated with
    /// "You are on a branch yet to be born") is cleared; once the remote has
    /// its first commit, the add succeeds; a failed add leaves the folder's
    /// repository as it was.
    #[test]
    fn a_new_repository_is_added_after_its_first_commit_and_failures_leave_nothing() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let remote = tmp.path().join("remote.git");
        let run = |dir: &Path, args: &[&str]| {
            Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "protocol.file.allow=always"])
                .args(args)
                .output()
                .unwrap()
        };
        assert!(run(tmp.path(), &["init", "-q", "--bare", "-b", "main", "remote.git"]).status.success());
        let url = remote.to_string_lossy().to_string();
        let lib = tmp.path().join("lib");
        let root = KovanRoot::create(&lib, RootConfig::new("lib", "Lib"), true).unwrap();
        assert!(run(&lib, &["add", "-A"]).status.success());
        assert!(run(&lib, &["commit", "-q", "-m", "root"]).status.success());
        let clean = |what: &str| {
            let status = String::from_utf8_lossy(&run(&lib, &["status", "--porcelain"]).stdout).to_string();
            assert!(status.trim().is_empty(), "{what}: {status}");
            assert!(!lib.join(".gitmodules").exists(), "{what}: .gitmodules");
            assert!(!lib.join(".git/modules/literature/new").exists(), "{what}: module dir");
        };
        clean("before");
        let dir = lib.join("literature").join("new");

        // 1. Empty remote: refused, nothing changed.
        let err = ensure_corpus(&root, &dir, Some(&url), None).unwrap_err();
        assert!(matches!(err, CorpusRepoError::EmptyRemote(_)), "{err}");
        clean("empty remote");

        // 2. The debris an older kovan left: a raw `--force` add of the empty remote.
        let raw = run(&lib, &["submodule", "add", "-q", "--force", &url, "literature/new"]);
        assert!(!raw.status.success());
        assert!(lib.join(".git/modules/literature/new").exists(), "debris made");

        // 3. The first commit arrives; the add now succeeds through the debris.
        let work = tmp.path().join("work");
        let _ = source_repo(&work, "README.md");
        assert!(run(&work, &["push", "-q", &url, "main"]).status.success());
        let state = ensure_corpus(&root, &dir, Some(&url), None).unwrap();
        assert_eq!(state, RepoState::SubmoduleAdded);
        assert!(dir.join("README.md").exists(), "checked out");

        // 4. A failed add (an unreachable remote) leaves the folder as it was.
        let before = String::from_utf8_lossy(&run(&lib, &["status", "--porcelain"]).stdout).to_string();
        let gitmodules = std::fs::read(lib.join(".gitmodules")).unwrap();
        let other = lib.join("literature").join("other");
        let missing = tmp.path().join("missing.git").to_string_lossy().to_string();
        assert!(ensure_corpus(&root, &other, Some(&missing), None).is_err());
        assert_eq!(String::from_utf8_lossy(&run(&lib, &["status", "--porcelain"]).stdout), before);
        assert_eq!(std::fs::read(lib.join(".gitmodules")).unwrap(), gitmodules);
        assert!(!other.exists() && !lib.join(".git/modules/literature/other").exists());
    }

    /// The recovery path still works for a repository cloned by some other
    /// means — `git clone` without `--recurse-submodules`, someone else's
    /// script, an older Kovan. The corpora are registered but empty, and
    /// setting the folder up fetches them.
    #[test]
    fn a_repository_cloned_without_recursion_still_fetches_its_corpora() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let standard = source_repo(&tmp.path().join("std"), "kovan-standard-open-corpus/a.pdf");
        let open = source_repo(&tmp.path().join("open"), "my-open-corpus/b.pdf");
        let lib = tmp.path().join("lib");
        let mut root = KovanRoot::create(&lib, RootConfig::new("lib", "Lib"), true).unwrap();
        root.set_corpora(crate::root::CorporaConfig {
            open_remote: Some(open),
            proprietary_remote: None,
        })
        .unwrap();
        ensure_library_corpora_with(&root, &standard, "main");
        for args in [&["add", "-A"][..], &["commit", "-q", "-m", "corpora"]] {
            let ok = Command::new("git")
                .arg("-C")
                .arg(&lib)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        }

        // Deliberately non-recursive, standing in for a clone Kovan did not make.
        let copy = tmp.path().join("copy");
        let ok = Command::new("git")
            .args(["-c", "protocol.file.allow=always", "clone", "-q"])
            .arg(&lib)
            .arg(&copy)
            .status()
            .unwrap()
            .success();
        assert!(ok, "plain clone");
        let cloned = KovanRoot::open(&copy).unwrap();
        assert!(
            !cloned
                .open_corpus_dir()
                .join("my-open-corpus/b.pdf")
                .exists()
        );
        let setup = ensure_library_corpora_with(&cloned, &standard, "main");
        assert_eq!(setup.standard.unwrap(), RepoState::Cloned);
        assert_eq!(setup.open.unwrap(), RepoState::Cloned);
        assert!(
            cloned
                .open_corpus_dir()
                .join("my-open-corpus/b.pdf")
                .exists()
        );
        // Fetched onto its branch, not a detached HEAD, so an ingest there
        // can be committed and pushed.
        assert_eq!(
            crate::advanced_git::current_branch_in(&cloned.open_corpus_dir()).as_deref(),
            Some("main")
        );
    }

    /// A submodule that cannot be fetched — the ordinary case for a
    /// **private** corpus the user has no credentials for — must not fail the
    /// whole clone. The superproject lands, and the unfetched corpus is left
    /// for `ensure_corpus` to report on its own.
    #[test]
    fn an_unreachable_submodule_does_not_fail_the_clone() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let standard = source_repo(&tmp.path().join("std"), "kovan-standard-open-corpus/a.pdf");
        let secret_dir = tmp.path().join("secret");
        let secret = source_repo(&secret_dir, "private/c.pdf");
        let lib = tmp.path().join("lib");
        let mut root = KovanRoot::create(&lib, RootConfig::new("lib", "Lib"), true).unwrap();
        root.set_corpora(crate::root::CorporaConfig {
            open_remote: None,
            proprietary_remote: Some(secret),
        })
        .unwrap();
        ensure_library_corpora_with(&root, &standard, "main");
        for args in [&["add", "-A"][..], &["commit", "-q", "-m", "corpora"]] {
            let ok = Command::new("git")
                .arg("-C")
                .arg(&lib)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        }
        // Make the proprietary corpus unreachable, as a private repository is
        // to someone without credentials.
        std::fs::remove_dir_all(&secret_dir).unwrap();

        let copy = tmp.path().join("copy");
        assert_eq!(
            ensure_repo(&copy, Some(&lib.to_string_lossy()), None).unwrap(),
            RepoState::Cloned,
            "an unfetchable submodule must not fail the clone"
        );
        // The superproject is there, which is what lets setup continue.
        assert!(copy.join("kovan_root.toml").exists());
        assert!(KovanRoot::open(&copy).is_ok());
    }

    /// A `file://` superproject with one submodule, so Git transfers a pack
    /// and prints its progress (a plain-path remote is copied locally,
    /// without any). Returns the superproject's URL.
    fn file_remote_with_submodule(t: &Path) -> String {
        let sub = source_repo(&t.join("sub"), "kovan-standard-open-corpus/a.pdf");
        let sup = t.join("sup");
        touch(&sup.join("README.pdf"));
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&sup)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "protocol.file.allow=always"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["submodule", "add", "-q", &format!("file://{sub}"), "lit"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "x"]);
        format!("file://{}", sup.display())
    }

    /// Every file under `dir` outside `.git`, relative and sorted, with its
    /// contents.
    fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(base: &Path, dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let path = e.path();
                if e.file_name() == ".git" {
                    continue;
                }
                if path.is_dir() {
                    walk(base, &path, out);
                } else {
                    let rel = path.strip_prefix(base).unwrap().to_path_buf();
                    out.push((rel, std::fs::read(&path).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    /// GitHub issue #1016: a clone reports Git's progress, its receive
    /// phase reaches 100 %, the submodule being fetched is named, and the
    /// clone it lands is the same as one made the old way (no `--progress`).
    #[test]
    fn a_clone_reports_progress_and_lands_the_same_clone() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let url = file_remote_with_submodule(tmp.path());
        let progress = DownloadProgress::new();
        progress.set_subject("standard corpus");
        let dest = tmp.path().join("data/standard-corpus");
        assert_eq!(
            ensure_repo_with_progress(&dest, Some(&url), Some("main"), &progress).unwrap(),
            RepoState::Cloned
        );
        let s = progress.snapshot();
        assert!(!s.active, "finished");
        assert_eq!(s.subject, "standard corpus");
        assert!(
            s.completed_phases.iter().any(|p| p == "Receiving objects"),
            "{:?}",
            s.completed_phases
        );
        assert_eq!(s.percent, Some(100), "{s:?}");
        assert!(s.repository.ends_with("lit"), "the submodule was named: {s:?}");

        let old = tmp.path().join("old");
        let ok = Command::new("git")
            .args(["-c", "protocol.file.allow=always", "clone", "-q"])
            .args(["--recurse-submodules", "--branch", "main", &url])
            .arg(&old)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        assert_eq!(tree(&dest), tree(&old));
        assert!(dest.join("lit/kovan-standard-open-corpus/a.pdf").exists());
        let head = |d: &Path| {
            Command::new("git")
                .arg("-C")
                .arg(d)
                .args(["rev-parse", "HEAD"])
                .output()
                .unwrap()
                .stdout
        };
        assert_eq!(head(&dest), head(&old));
        assert_eq!(head(&dest.join("lit")), head(&old.join("lit")));
    }

    /// A bad URL still fails as before #1016: [`CorpusRepoError::Clone`] with
    /// Git's own message, and no progress lines in it.
    #[test]
    fn a_bad_url_still_fails_with_gits_message() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("x");
        let bad = format!("file://{}", tmp.path().join("nowhere").display());
        let progress = DownloadProgress::new();
        match ensure_repo_with_progress(&dest, Some(&bad), None, &progress) {
            Err(CorpusRepoError::Clone { remote, stderr }) => {
                assert_eq!(remote, bad);
                assert!(stderr.contains("fatal:"), "{stderr}");
                assert!(!stderr.contains('%'), "no progress lines: {stderr}");
            }
            other => panic!("expected a clone error, got {other:?}"),
        }
        assert!(!progress.snapshot().active);
        assert!(!is_git_repo(&dest));
    }

    /// Cancelling a clone stops Git and puts the folder back as it was: an
    /// empty folder stays, empty; one that did not exist is not left behind.
    #[test]
    fn a_cancelled_clone_puts_the_folder_back() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let url = file_remote_with_submodule(tmp.path());
        let dest = tmp.path().join("chosen");
        std::fs::create_dir_all(&dest).unwrap();
        let progress = DownloadProgress::new();
        let result = std::thread::scope(|s| {
            let watcher = progress.clone();
            s.spawn(move || {
                // Cancel as soon as the clone is running.
                let start = std::time::Instant::now();
                while !watcher.snapshot().cancellable {
                    assert!(start.elapsed().as_secs() < 30, "clone never started");
                    std::thread::yield_now();
                }
                watcher.request_cancel();
            });
            ensure_repo_with_progress(&dest, Some(&url), None, &progress)
        });
        assert!(matches!(result, Err(CorpusRepoError::Cancelled)), "{result:?}");
        assert!(dest.is_dir());
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0, "put back empty");
        assert!(!progress.snapshot().active);

        let absent = tmp.path().join("absent");
        std::fs::create_dir_all(absent.join(".git/objects")).unwrap();
        undo_cancelled_clone(&absent, false).unwrap();
        assert!(!absent.exists(), "a folder the clone made is removed");
    }

    /// Ingest goes to the user's own open-corpus folder, never the standard
    /// corpus's; to the root when there is no single one.
    #[test]
    fn ingest_goes_to_the_users_own_open_corpus_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("r");
        touch(&repo.join("kovan-standard-open-corpus/a.pdf"));
        assert_eq!(open_corpus_ingest_dir(&repo), repo);
        touch(&repo.join("theodore-open-corpus/b.pdf"));
        assert_eq!(
            open_corpus_ingest_dir(&repo),
            repo.join("theodore-open-corpus")
        );
        touch(&repo.join("second-open-corpus/c.pdf"));
        assert_eq!(open_corpus_ingest_dir(&repo), repo);
        let plain = tmp.path().join("plain");
        touch(&plain.join("x.pdf"));
        assert_eq!(open_corpus_ingest_dir(&plain), plain);
    }

    /// Both accepted layouts: `*open-corpus*` top-level folders when present
    /// (and only those), otherwise the repository root.
    #[test]
    fn open_corpus_pdfs_are_found_in_either_layout() {
        let tmp = tempfile::tempdir().unwrap();
        let foldered = tmp.path().join("a");
        touch(&foldered.join("theodore-open-corpus/nrc/x.pdf"));
        touch(&foldered.join("kovan-standard-open-corpus/y.PDF"));
        touch(&foldered.join("notes/ignored.pdf"));
        let names: Vec<String> = open_corpus_pdfs(&foldered)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, ["y.PDF", "x.pdf"], "only the open-corpus folders");

        let flat = tmp.path().join("b");
        touch(&flat.join("paper.pdf"));
        touch(&flat.join("sub/other.pdf"));
        touch(&flat.join(".git/objects/not-a-doc.pdf"));
        assert_eq!(open_corpus_folders(&flat), vec![flat.clone()]);
        assert_eq!(
            open_corpus_pdfs(&flat).len(),
            2,
            "root layout, .git skipped"
        );
    }

    /// A plain clone of a workspace that mounts the literature at
    /// [`WORKSPACE_CORPUS_PATH`] leaves it empty; [`ensure_workspace_corpus`]
    /// fetches it, and a second call leaves it alone. A workspace without the
    /// submodule is not touched.
    #[test]
    fn the_workspace_literature_submodule_is_fetched_when_empty() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path();
        let git = |dir: &Path, args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "protocol.file.allow=always"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        };
        let literature = source_repo(&t.join("lit"), "kovan-standard-open-corpus/a.pdf");
        let upstream = t.join("workspace");
        std::fs::create_dir_all(&upstream).unwrap();
        git(&upstream, &["init", "-q", "-b", "main"]);
        git(&upstream, &["submodule", "add", "-q", &literature, WORKSPACE_CORPUS_PATH]);
        git(&upstream, &["commit", "-q", "-m", "mount literature"]);

        let clone = t.join("clone");
        git(t, &["clone", "-q", &upstream.to_string_lossy(), &clone.to_string_lossy()]);
        let pdf = clone.join(WORKSPACE_CORPUS_PATH).join("kovan-standard-open-corpus/a.pdf");
        assert!(!pdf.exists(), "a plain clone should leave the mount empty");

        let progress = DownloadProgress::new();
        assert_eq!(ensure_workspace_corpus(&clone, &progress).unwrap(), Some(RepoState::Cloned));
        assert_eq!(progress.snapshot().subject, "literature");
        assert!(!progress.snapshot().active);
        assert!(pdf.exists());
        assert_eq!(ensure_workspace_corpus(&clone, &DownloadProgress::new()).unwrap(), Some(RepoState::Existing));

        let bare = t.join("no-mount");
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "-q"]);
        assert_eq!(ensure_workspace_corpus(&bare, &DownloadProgress::new()).unwrap(), None);
    }
}
