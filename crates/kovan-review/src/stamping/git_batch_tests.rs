//! Tests of [`super::GitBatch`]: every batched answer against the `git`
//! command it replaces, on a throwaway repository with a branch, a merge and
//! a commit outside `HEAD`'s history.

use super::*;
use crate::stamping::states::stamp_commit;

/// A repository: `main` adds `review.md` (`A`), adds `X`, branches `side`
/// (edits `lib.rs`, adds `Y` above `A`), removes `X` on `main`, merges `side` (the
/// merge's `review.md` differs from both parents), adds `X` again; `other`
/// holds one commit outside `HEAD`'s history.
fn repo() -> (tempfile::TempDir, Vec<String>) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().to_path_buf();
    let run = |a: &[&str]| git::git(&p, a).unwrap();
    let write = |f: &str, t: &str| std::fs::write(p.join(f), t).unwrap();
    let commit = |m: &str| {
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", m]);
        run(&["rev-parse", "HEAD"]).trim().to_string()
    };
    run(&["init", "-q", "-b", "main"]);
    run(&["config", "user.email", "t@example.org"]);
    run(&["config", "user.name", "T"]);
    run(&["config", "commit.gpgsign", "false"]);
    std::fs::create_dir(p.join("sub")).unwrap();
    write("sub/k.toml", "k = 1\n");
    write("review.md", "A\n");
    write("lib.rs", "fn a() {}\nfn b() {}\nfn c() {}\n");
    let c1 = commit("one");
    write("review.md", "A\nX\n");
    let c2 = commit("add X\n\nCo-Authored-By: Agent <noreply@anthropic.com>");
    run(&["checkout", "-q", "-b", "side"]);
    write("lib.rs", "fn a() {}\nfn b() { 1; }\nfn c() {}\n");
    let c3 = commit("edit b");
    write("review.md", "Y\nA\nX\n");
    let c4 = commit("add Y");
    run(&["checkout", "-q", "main"]);
    write("review.md", "A\n");
    let c5 = commit("drop X");
    run(&["merge", "-q", "--no-ff", "-m", "merge side", "side"]);
    let m = run(&["rev-parse", "HEAD"]).trim().to_string();
    write("review.md", "Y\nA\nX\n");
    let c6 = commit("X again");
    run(&["checkout", "-q", "-b", "other", &c1]);
    write("lib.rs", "fn other() {}\n");
    let o = commit("other");
    run(&["checkout", "-q", "main"]);
    (d, vec![c1, c2, c3, c4, c5, m, c6, o])
}

/// The stamp commit as the refresh found it before #1023: `git log -1
/// -S<value>` and three more commands (the oracle).
fn pickaxe(root: &Path, review_md: &str, needle: &str, certified: &str) -> Option<StampCommit> {
    if !git::show(root, "HEAD", review_md)?.contains(needle) {
        return None;
    }
    let out = git::git(root, &["log", "-1", "--format=%H%x1f%ct%x1f%B", &format!("-S{needle}"), "--", review_md]).ok()?;
    let mut parts = out.splitn(3, '\x1f');
    let commit = parts.next()?.trim().to_string();
    let time = parts.next().and_then(|t| t.trim().parse().ok());
    let body = parts.next().unwrap_or("");
    if commit.is_empty() {
        return None;
    }
    let descendant = git::git(root, &["merge-base", "--is-ancestor", certified, &commit]).is_ok();
    let same = git::rev_parse(root, certified).is_ok_and(|c| c == commit);
    let in_history = git::git(root, &["merge-base", "--is-ancestor", certified, "HEAD"]).is_ok();
    Some(StampCommit {
        commit,
        after_certified: descendant && !same,
        certified_in_history: in_history,
        agent_trailer: kovan_common::review::types::agent_trailer(body).0,
        committer_time: time,
    })
}

/// Methodology (GitHub #1023, "the results must not change"): on the
/// repository above, every question the batch answers is also put to the
/// `git` command it replaces, and the answers must be equal: `show` for
/// each commit and a blob, a missing file and a directory (which the batch
/// hands back to `git show`); `rev-parse` and `cat-file -e` for each commit,
/// `HEAD~1`, a branch name, names that are no commit (one empty, one with a
/// space, a full id not in the clone), and the `cat-file` still running
/// after all of them; `merge-base
/// --is-ancestor` for every ordered pair of those (in and out of `HEAD`'s
/// history); `show -s --format=%ct`; the last commit to change a file; the
/// stamp commit (`log -1 -S`) for values added, removed, re-added across a
/// merge, present only in a merge's result, and absent, each against every
/// certified commit; and `git blame` of several ranges at once (one past
/// the end of the file, an uncommitted edit) against one `blame` each.
///
/// Result (2026-10-22): passes; every answer equal.
#[test]
fn batched_answers_equal_the_commands_they_replace() {
    let (d, commits) = repo();
    let p = d.path();
    let mut b = GitBatch::new(p);
    let mut revs: Vec<String> = commits.clone();
    revs.extend(["HEAD".into(), "HEAD~1".into(), "side".into(), "nope".into(), String::new(), "a b".into(), "0123456789abcdef0123456789abcdef01234567".into()]);
    for rev in &revs {
        for file in ["review.md", "lib.rs", "missing.rs", "sub", "sub/k.toml"] {
            assert_eq!(b.show(rev, file), git::show(p, rev, file), "show {rev}:{file}");
        }
        assert_eq!(b.resolve(rev), git::rev_parse(p, rev).ok(), "rev-parse {rev}");
        let exists = git::git(p, &["cat-file", "-e", &format!("{rev}^{{commit}}")]).is_ok();
        assert_eq!(b.in_clone(rev), exists, "cat-file -e {rev}");
        let ct = git::git(p, &["show", "-s", "--format=%ct", rev]).ok().and_then(|s| s.trim().parse::<i64>().ok());
        assert_eq!(b.committer_time(rev), ct, "%ct {rev}");
        for other in &revs {
            let want = git::git(p, &["merge-base", "--is-ancestor", rev, other]).is_ok();
            assert_eq!(b.is_ancestor(rev, other), want, "is-ancestor {rev} {other}");
        }
    }
    assert!(b.cat_running(), "no answer broke the cat-file stream");
    for f in ["review.md", "lib.rs", "nothing.rs"] {
        let want = git::git(p, &["log", "-1", "--format=%H", "--", f]).ok().map(|s| s.trim().to_string());
        assert_eq!(b.last_change(f), want, "last change {f}");
    }
    let mut found = 0;
    for needle in ["X", "Y", "A", "Y\nA", "A\nX", "zzz"] {
        for certified in &revs {
            let want = pickaxe(p, "review.md", needle, certified);
            found += usize::from(want.is_some());
            assert_eq!(stamp_commit(&mut b, "review.md", needle, certified), want, "-S{needle:?} certified {certified}");
        }
    }
    assert!(found > 20, "the values are found: {found}");
    assert!(pickaxe(p, "review.md", "X", &commits[0]).is_some_and(|s| s.commit == commits[6] && !s.agent_trailer));

    std::fs::write(p.join("lib.rs"), "fn a() {}\nfn b() { 1; }\nfn c() { 2; }\n").unwrap();
    for ranges in [vec![[1, 1], [2, 3]], vec![[1, 3], [3, 3]], vec![[2, 2], [1, 99]]] {
        let set: BTreeSet<[u32; 2]> = ranges.iter().copied().collect();
        let got = b.blame("lib.rs", &set);
        for [x, y] in ranges {
            assert_eq!(got[&[x, y]], blame_range(p, "lib.rs", x, y), "blame {x},{y}");
        }
    }
    assert_eq!(b.blame("lib.rs", &BTreeSet::from([[1, 3]]))[&[1, 3]], vec!["t@example.org".to_string()]);
}

/// Methodology (GitHub #1023, "per-HEAD caching where safe"): a batch
/// dropped keeps its stamp commits, history and blame for the next batch
/// at the same `HEAD`; ~~after a new commit nothing carries over~~
/// (CHANGED 2026-12-06, #2061: after a new commit only what it touched is
/// dropped; here `review.md`'s stamp commit goes and `lib.rs`'s blame,
/// untouched, is carried and equals a fresh `git blame`); a commit
/// outside `HEAD`'s history is never kept (it can be collected without
/// `HEAD` moving): after `other` is deleted and collected, a new batch at
/// the same `HEAD` says it is gone, as `git` does.
///
/// Result (2026-10-22): passes; again 2026-12-06 with the carry.
#[test]
fn answers_are_kept_per_head_only() {
    let (d, commits) = repo();
    let p = d.path();
    // Its own context (#2096): the tests beside it cannot evict its root
    // from the kept answers, the flake of #1880.
    let ctx = crate::stamping::KovanContext::new();
    let key = ("review.md".to_string(), "X".to_string(), commits[0].clone());
    {
        let mut b = GitBatch::new_in(p, ctx.clone());
        assert!(b.in_clone(&commits[7]));
        assert!(b.committer_time(&commits[7]).is_some());
        let found = stamp_commit(&mut b, "review.md", "X", &commits[0]);
        b.keep_added(key.clone(), found);
        b.blame("lib.rs", &BTreeSet::from([[1, 2]]));
    }
    {
        let mut b = GitBatch::new_in(p, ctx.clone());
        assert!(b.kept_added(&key).is_some(), "kept for this HEAD");
        assert!(b.kept.history.is_some());
        assert_eq!(b.kept.blame.len(), 1);
        assert!(b.kept.times.is_empty(), "a commit outside HEAD's history is not kept");
    }
    git::git(p, &["branch", "-q", "-D", "other"]).unwrap();
    git::git(p, &["reflog", "expire", "--expire=now", "--all"]).unwrap();
    git::git(p, &["gc", "-q", "--prune=now"]).unwrap();
    {
        let mut b = GitBatch::new_in(p, ctx.clone());
        assert!(!b.in_clone(&commits[7]));
        assert_eq!(b.committer_time(&commits[7]), None);
    }
    std::fs::write(p.join("review.md"), "B\n").unwrap();
    git::git(p, &["commit", "-q", "-am", "new head"]).unwrap();
    let mut b = GitBatch::new_in(p, ctx.clone());
    assert_eq!(b.kept_added(&key), None, "review.md was touched: its stamp commits are asked again");
    // ~~`assert!(b.kept.blame.is_empty())`: a new HEAD started afresh~~
    // CHANGED 2026-12-06 (#2061): the new commit touched only review.md,
    // so lib.rs's blame is carried, and it is what git says now.
    assert_eq!(b.kept.blame.len(), 1);
    let ranges = BTreeSet::from([[1, 2]]);
    assert_eq!(b.blame("lib.rs", &ranges), run_blame(p, "lib.rs", &ranges));
}

/// Methodology: the parsers on hand-written input. A commit header gives
/// its committer seconds, and a header this does not read gives `None`
/// (the caller then asks git); `rev-list --parents` gives each commit's
/// parents and the walk reaches ancestors only; porcelain blame maps final
/// lines to e-mails; a log entry keeps its body with the newline git ends
/// it with.
///
/// Result (2026-10-22): passes.
#[test]
fn the_parsers_read_what_git_writes() {
    let c = b"tree 1\nparent 2\nauthor A <a@x> 10 +0000\ncommitter C <c@x> 1700000000 +0800\n\nmsg\n";
    assert_eq!(committer_seconds(c), Some(Some(1_700_000_000)));
    assert_eq!(committer_seconds(b"tree 1\ncommitter C <c@x> soon +0800\n\nm"), None);
    assert_eq!(committer_seconds(b"tree 1\n\ncommitter C <c@x> 1 +0000\n"), None, "a message line is not the header");
    let h = History::parse("c b\nb a x\na\nx\n");
    assert!(h.reaches("c", "a") && h.reaches("c", "c") && h.reaches("b", "x"));
    assert!(!h.reaches("b", "c"));
    let sha = "a".repeat(40);
    let por = format!("{sha} 1 7 2\nauthor-mail <m@x>\n\tline\n{sha} 2 8\nauthor-mail <n@x>\n\tauthor-mail <no@x>\n");
    assert_eq!(porcelain_mails(&por), BTreeMap::from([(7, "<m@x>".to_string()), (8, "<n@x>".to_string())]));
    let log = LogCommit::parse_all("\0a\x1fb c\x1f12\x1fsubject\n\nbody\n\n\0d\x1f\x1f\x1fx\n");
    assert_eq!(log.len(), 2);
    assert_eq!((log[0].parents.len(), log[0].time, log[0].body.as_str()), (2, Some(12), "subject\n\nbody\n\n"));
    assert_eq!((log[1].parents.len(), log[1].time), (0, None));
}

/// Methodology (GitHub #2061): the per-`HEAD` answers are filled at `main`'s
/// tip (the logs and last changes of `review.md` and `lib.rs`, a commit
/// time), then `HEAD` moves four ways and a new batch's carried answers are
/// checked against git:
/// 1. a commit touching only `lib.rs`: `review.md`'s log and last change are
///    kept and equal a fresh `git log` at the new `HEAD`; `lib.rs`'s are
///    dropped; commit times are kept; the history walk is redone;
/// 2. a merge of a branch that edited `review.md`, after a kept fill: the
///    merge touched it through the branch, so its log is dropped;
/// 3. a checkout of `other`, which does not descend from the kept `HEAD`:
///    nothing is carried;
/// 4. the rule alone ([`carry_untouched`]): a stamp's "added in" is kept
///    only for an untouched `review.md` and a certified commit already in
///    history (or no stamp commit), and a touched file's blame is dropped.
///
/// Result (2026-12-06): passes.
#[test]
fn a_new_head_carries_only_what_its_commits_did_not_touch() {
    let (d, ids) = repo();
    let p = d.path();
    let run = |a: &[&str]| git::git(p, a).unwrap();
    let commit = |m: &str| {
        run(&["add", "-A"]);
        run(&["commit", "-q", "-m", m]);
        run(&["rev-parse", "HEAD"]).trim().to_string()
    };
    // The answers at the current HEAD, taken from the batch itself (not
    // through the process-wide store, which tests running beside this one
    // may clear when they pass its root limit).
    let fill = || -> Kept {
        let mut b = GitBatch::new(p);
        assert!(b.head().is_some());
        for f in ["review.md", "lib.rs"] {
            assert!(b.file_log(f).is_some(), "{f}");
            assert!(b.last_change(f).is_some(), "{f}");
        }
        assert!(b.committer_time(&ids[0]).is_some());
        assert!(b.history().is_some());
        b.kept.clone()
    };
    let old = fill();
    // 1. Only lib.rs changes.
    std::fs::write(p.join("lib.rs"), "fn a() {}\nfn b() { 2; }\nfn c() {}\n").unwrap();
    let c7 = commit("edit b again");
    let mut b = GitBatch::new(p);
    b.kept = carry(p, old, &c7);
    b.head = Some(Some(c7.clone()));
    assert!(b.kept.logs.contains_key("review.md"));
    assert!(!b.kept.logs.contains_key("lib.rs"));
    assert!(b.kept.last_change.contains_key("review.md"));
    assert!(!b.kept.last_change.contains_key("lib.rs"));
    assert!(b.kept.times.contains_key(&ids[0]));
    assert!(b.kept.history.is_none());
    let ids_of = |l: Option<Arc<Vec<LogCommit>>>| l.map(|l| l.iter().map(|c| c.id.clone()).collect::<Vec<_>>());
    assert_eq!(ids_of(b.file_log("review.md")), ids_of(run_file_log(p, &c7, "review.md")));
    assert_eq!(b.last_change("review.md"), Some(run(&["log", "-1", "--format=%H", "--", "review.md"]).trim().to_string()));
    drop(b);
    // 2. A merge brings a review.md edit from a branch.
    run(&["checkout", "-q", "-b", "side2"]);
    std::fs::write(p.join("review.md"), "Z\nY\nA\nX\n").unwrap();
    commit("add Z");
    run(&["checkout", "-q", "main"]);
    std::fs::write(p.join("sub/k.toml"), "k = 2\n").unwrap();
    commit("k two");
    let old = fill();
    run(&["merge", "-q", "--no-ff", "-m", "merge side2", "side2"]);
    let merged = run(&["rev-parse", "HEAD"]).trim().to_string();
    let new = carry(p, old, &merged);
    assert!(!new.logs.contains_key("review.md"), "the merge touched review.md");
    assert!(new.logs.contains_key("lib.rs"), "nothing in the merge touched lib.rs");
    // 3. Not a descendant: nothing carried.
    let old = fill();
    run(&["checkout", "-q", &ids[7]]);
    let new = carry(p, old, &ids[7]);
    assert_eq!(new.head, ids[7]);
    assert!(new.logs.is_empty() && new.last_change.is_empty() && new.times.is_empty());
    forget(&crate::stamping::KovanContext::shared(), p);
    // 4. The rule alone.
    let stamp = |in_history: bool| StampCommit {
        commit: "c".into(),
        after_certified: true,
        certified_in_history: in_history,
        agent_trailer: false,
        committer_time: None,
    };
    let k = |f: &str, n: &str| (f.to_string(), n.to_string(), "cert".to_string());
    let old = Kept {
        head: "old".into(),
        added: BTreeMap::from([
            (k("a/review.md", "in"), Some(stamp(true))),
            (k("a/review.md", "out"), Some(stamp(false))),
            (k("a/review.md", "none"), None),
            (k("b/review.md", "in"), Some(stamp(true))),
        ]),
        blame: BTreeMap::from([
            (("a.rs".to_string(), 1, 2, vec![[1, 2]]), Arc::new(BTreeMap::new())),
            (("b.rs".to_string(), 1, 2, vec![[1, 2]]), Arc::new(BTreeMap::new())),
        ]),
        ..Kept::default()
    };
    let touched = BTreeSet::from(["b/review.md".to_string(), "b.rs".to_string()]);
    let new = carry_untouched(old, "new", &touched);
    assert_eq!(new.head, "new");
    let added: BTreeSet<_> = new.added.keys().map(|(f, n, _)| format!("{f}:{n}")).collect();
    assert_eq!(added, BTreeSet::from(["a/review.md:in".to_string(), "a/review.md:none".to_string()]));
    let blamed: BTreeSet<_> = new.blame.keys().map(|k| k.0.clone()).collect();
    assert_eq!(blamed, BTreeSet::from(["a.rs".to_string()]));
}
