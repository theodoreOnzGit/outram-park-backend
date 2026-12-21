// SPDX-License-Identifier: AGPL-3.0-only
//! Every submodule a Kovan folder registers, cloned or not, and cloning the
//! ones that are missing (maintainer, 2026-12-21: "when i click pull on the
//! main kovan repository, i want all submodules cloned in. Also, all
//! submodules, initiated or not, should appear under the advanced tab").
//!
//! [`list`] reads `.gitmodules` itself, so it needs no system `git` and
//! lists a submodule whether or not `git submodule init` has run.
//! [`clone_missing`] runs `git submodule update --init --recursive` on each
//! registered submodule that has no checkout yet, and on nothing else: a
//! submodule already cloned is never moved, so local work in it (a code
//! repository's, or a corpus that [`crate::save_push::pull_corpora`] has
//! just put on its branch) is untouched. A fresh clone is put back on the
//! branch whose tip it is, as [`crate::corpus_repos`] does for a corpus.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::root::KovanRoot;

/// One submodule registered in a Kovan folder's `.gitmodules`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submodule {
    /// The name in `[submodule "<name>"]`.
    pub name: String,
    /// The path relative to the Kovan folder, with `/` separators.
    pub rel: String,
    /// Absolute.
    pub dir: PathBuf,
    pub url: Option<String>,
    /// `branch =`, if given.
    pub branch: Option<String>,
}

impl Submodule {
    /// Whether it is cloned here: its folder has its own `.git` (a file, for
    /// a submodule, pointing into the Kovan folder's `.git/modules`).
    pub fn is_cloned(&self) -> bool {
        self.dir.join(".git").exists()
    }
}

/// What [`clone_missing`] did to one submodule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmoduleClone {
    pub submodule: Submodule,
    /// `Ok` when it is now cloned; Git's words when it is not.
    pub result: Result<(), String>,
}

impl SubmoduleClone {
    /// One line for the pull's message.
    pub fn line(&self) -> String {
        match &self.result {
            Ok(()) => format!("Submodule {}: cloned.", self.submodule.rel),
            Err(e) => format!("Submodule {}: not cloned: {e}", self.submodule.rel),
        }
    }
}

/// Every submodule the Kovan folder at `root` registers in its
/// `.gitmodules`, in file order; empty when there is no such file. Entries
/// without a `path` are skipped (Git cannot check them out either).
pub fn list(root: &Path) -> Vec<Submodule> {
    let text = match std::fs::read_to_string(root.join(".gitmodules")) {
        Ok(t) => t,
        Err(_) => return Vec::new(),
    };
    parse(root, &text)
}

/// [`list`] over `.gitmodules` text: `[submodule "name"]` sections with
/// `path`, `url` and `branch` keys; `#` and `;` start comments.
fn parse(root: &Path, text: &str) -> Vec<Submodule> {
    let mut out: Vec<Submodule> = Vec::new();
    let mut current: Option<(String, Option<String>, Option<String>, Option<String>)> = None;
    let finish = |entry: Option<(String, Option<String>, Option<String>, Option<String>)>, out: &mut Vec<Submodule>| {
        if let Some((name, Some(rel), url, branch)) = entry {
            let rel = rel.replace('\\', "/");
            out.push(Submodule { name, dir: root.join(&rel), rel, url, branch });
        }
    };
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') {
            finish(current.take(), &mut out);
            current = line
                .strip_prefix("[submodule")
                .and_then(|rest| rest.trim().strip_suffix(']'))
                .map(|q| q.trim().trim_matches('"').to_string())
                .map(|name| (name, None, None, None));
            continue;
        }
        let (Some(entry), Some((key, value))) = (current.as_mut(), line.split_once('=')) else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_string();
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "path" => entry.1 = Some(value),
            "url" => entry.2 = Some(value),
            "branch" => entry.3 = Some(value),
            _ => {}
        }
    }
    finish(current.take(), &mut out);
    out
}

/// Clone every submodule of `root` that is registered but has no checkout
/// ([`clone_one`] on each), and report one entry per submodule it tried.
/// Submodules already cloned are left exactly as they are. Empty when
/// nothing was missing.
pub fn clone_missing(root: &KovanRoot) -> Vec<SubmoduleClone> {
    list(root.path())
        .into_iter()
        .filter(|s| !s.is_cloned())
        .map(|s| {
            let result = clone_one(root.path(), &s);
            SubmoduleClone { submodule: s, result }
        })
        .collect()
}

/// Clone submodule `s` of the repository at `root` with `git submodule
/// update --init --recursive`, then put it on the branch whose tip it is.
/// An empty folder the checkout would land in is fine; Git fills it.
pub fn clone_one(root: &Path, s: &Submodule) -> Result<(), String> {
    if !crate::advanced_git::system_git_available() {
        return Err("no usable system `git`, which cloning needs".into());
    }
    let mut cmd = Command::new("git");
    // Under test, the stand-in remotes are local paths, which Git refuses
    // for submodules unless allowed for this command (as `corpus_repos`).
    #[cfg(any(test, feature = "test-support"))]
    cmd.args(["-c", "protocol.file.allow=always"]);
    // Fail fast rather than block on a credential prompt.
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    cmd.arg("-C").arg(root).args(["submodule", "update", "--init", "--recursive", "--", &s.rel]);
    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => return Err(format!("could not run git: {e}")),
    };
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    if !s.is_cloned() {
        return Err("git reported success but the folder has no checkout".into());
    }
    crate::corpus_repos::attach_to_branch(&s.dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(["-c", "protocol.file.allow=always", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"])
            .arg("-C")
            .arg(dir)
            .args(args)
            .output();
        match out {
            Ok(o) if o.status.success() => {}
            Ok(o) => panic!("git {args:?}: {}", String::from_utf8_lossy(&o.stderr)),
            Err(e) => panic!("git {args:?}: {e}"),
        }
    }

    /// A repository at `dir` with one commit.
    fn repo_with_commit(dir: &Path) {
        std::fs::create_dir_all(dir).expect("dir");
        git(dir, &["init", "-q"]);
        std::fs::write(dir.join("README.md"), "x\n").expect("file");
        git(dir, &["add", "."]);
        git(dir, &["commit", "-q", "-m", "first"]);
    }

    /// `.gitmodules` as Git writes it, with a comment, a branch, a quoted
    /// value and an entry without a path.
    #[test]
    fn gitmodules_is_read_in_file_order() {
        let root = Path::new("/k");
        let text = "# comment\n[submodule \"literature/open\"]\n\tpath = literature/open\n\turl = https://example.org/open.git\n\tbranch = main\n\
                    [submodule \"code\"]\n\tpath = \"code/my code\"\n\turl = git@example.org:me/code.git\n\
                    [submodule \"broken\"]\n\turl = https://example.org/x.git\n";
        let s = parse(root, text);
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!((s[0].name.as_str(), s[0].rel.as_str(), s[0].branch.as_deref()), ("literature/open", "literature/open", Some("main")));
        assert_eq!(s[0].url.as_deref(), Some("https://example.org/open.git"));
        assert_eq!(s[1].rel, "code/my code");
        assert_eq!(s[1].dir, root.join("code/my code"));
        assert_eq!(s[1].branch, None);
        assert!(list(Path::new("/no/such/folder")).is_empty());
    }

    /// Methodology: a Kovan folder with two submodules (from local stand-in
    /// remotes) is cloned plainly, as a new machine would, so neither
    /// submodule has a checkout. Then one is cloned by hand and given a
    /// local commit. Pass: [`list`] shows both before anything is cloned;
    /// [`clone_missing`] clones only the missing one, onto its branch, and
    /// leaves the other's local commit where it was; a second call has
    /// nothing to do.
    ///
    /// Result (2026-12-21): passes.
    #[test]
    fn every_missing_submodule_is_cloned_and_a_cloned_one_is_left_alone() {
        if !crate::advanced_git::system_git_available() {
            return;
        }
        let t = tempfile::tempdir().expect("tempdir");
        let (a, b, upstream) = (t.path().join("a"), t.path().join("b"), t.path().join("upstream"));
        repo_with_commit(&a);
        repo_with_commit(&b);
        repo_with_commit(&upstream);
        git(&upstream, &["submodule", "add", "-q", &a.to_string_lossy(), "literature/a"]);
        git(&upstream, &["submodule", "add", "-q", &b.to_string_lossy(), "code/b"]);
        git(&upstream, &["commit", "-q", "-m", "submodules"]);
        let here = t.path().join("here");
        git(t.path(), &["clone", "-q", &upstream.to_string_lossy(), "here"]);
        let listed = list(&here);
        assert_eq!(listed.iter().map(|s| s.rel.as_str()).collect::<Vec<_>>(), ["literature/a", "code/b"]);
        assert!(listed.iter().all(|s| !s.is_cloned()), "a plain clone has no submodule checkouts");
        // One cloned by hand, with local work in it.
        clone_one(&here, &listed[1]).expect("clone b");
        std::fs::write(here.join("code/b/work.txt"), "mine\n").expect("work");
        git(&here.join("code/b"), &["add", "."]);
        git(&here.join("code/b"), &["commit", "-q", "-m", "local work"]);
        let head = |dir: &Path| {
            let o = Command::new("git").arg("-C").arg(dir).args(["rev-parse", "HEAD"]).output().expect("git");
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        let b_head = head(&here.join("code/b"));
        let root = KovanRoot::create(&here, crate::root::RootConfig::new("t", "T"), false).expect("root");
        let done = clone_missing(&root);
        assert_eq!(done.len(), 1, "{done:?}");
        assert_eq!(done[0].submodule.rel, "literature/a");
        assert!(done[0].result.is_ok(), "{}", done[0].line());
        assert!(here.join("literature/a/README.md").is_file(), "cloned with its files");
        let branch = Command::new("git").arg("-C").arg(here.join("literature/a")).args(["branch", "--show-current"]).output().expect("git");
        assert_eq!(String::from_utf8_lossy(&branch.stdout).trim(), "main", "on its branch, not detached");
        assert_eq!(head(&here.join("code/b")), b_head, "the cloned one is not moved");
        assert!(clone_missing(&root).is_empty(), "nothing left to clone");
    }
}
