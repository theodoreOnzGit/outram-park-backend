//! One test per #739 D6 scenario and per #765 rule. Every test builds the
//! three inputs (review.md entries, current kovan.toml indexes, git facts)
//! by hand and checks the engine's state; nothing touches disk or git.
//!
//! Result (2026-10-07): all pass.

use super::*;
use crate::review::id::mint_fn_id;
use crate::review::root::Role;
use crate::review::index::{FunctionIndex, ItemKind, ModuleIndex};
use crate::review::review_md::{
    Entry, EntryMeta, NeedsFixBody, NeedsFixEntry, ParsedEntry, ReviewBody, Unreadable,
};
use crate::review::state::FlagKind;
use crate::review::wizard::GateReason;
use crate::review::root::{
    Qualification, QualificationBasis, QualificationRecord, Reviewer,
};

pub(super) const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
pub(super) const M: &str = "github:m";
pub(super) const R: &str = "github:r";

/// The stable id of the test function first seen at `path`.
pub(super) fn fid(path: &str) -> String {
    mint_fn_id(path, "t", "t")
}

pub(super) fn h(c: char) -> String {
    format!("sha256:{}", c.to_string().repeat(64))
}

pub(super) fn fun(id: &str, hash: char, callees: &[&str], tests: &[&str]) -> FunctionIndex {
    let qual = id.rsplit_once(".rs::").map(|(_, q)| q.to_string()).unwrap_or_default();
    FunctionIndex {
        id: fid(id),
        name: qual.rsplit("::").next().unwrap_or("").into(),
        qual,
        item: ItemKind::Fn,
        shape: None,
        uses: Vec::new(),
        lines: [1, 5],
        hash: h(hash),
        doc_hash: h('d'),
        callees: callees.iter().map(|s| fid(s)).collect(),
        reached_by: tests.iter().map(|s| s.to_string()).collect(),
        test: false,
        index_out_of_date: false,
        physical_interface: false,
    }
}

/// An index of `dir` holding `file` with `fns` (ids may name another file:
/// the indexer keeps a moved function's id).
pub(super) fn folder(krate: &str, dir: &str, files: &[(&str, Vec<FunctionIndex>)]) -> FolderIndex {
    let mut idx = FolderIndex::new(krate, dir);
    idx.crate_root = dir.ends_with("/src");
    for (file, fns) in files {
        idx.modules.insert(
            file.to_string(),
            ModuleIndex {
                path: format!("crate::{}", file.trim_end_matches(".rs")),
                functions: fns.clone(),
            },
        );
    }
    idx.test_run = Some(TestRun {
        commit: SHA.into(),
        cargo_lock: h('1'),
        suite: Suite::Full,
        passed: vec!["t::ok".into(), "t::ok2".into()],
        failed: vec!["t::bad".into()],
        edited: vec!["t::edited".into()],
        targets: Vec::new(),
    });
    idx
}

/// A complete wizard answer set that stamps at rung 3 (the gate is re-run
/// on read, so a review without one is invalid).
pub(super) fn clean() -> BTreeMap<String, String> {
    [
        ("doc_matches_behaviour", "yes"),
        ("limits_and_guards", "guarded_returns_result"),
        ("error_handling", "returns_result"),
        ("numerical_hazards", "none_found"),
        ("test_reach", "reached_and_checked"),
        ("vv_evidence", "unit_tests_only"),
        ("vv_case_author", "agent_wrote_or_cowrote"),
        ("maintainability", "yes"),
        ("independence", "someone_else"),
        ("unintended_function", "no"),
        ("coding_standards", "yes"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

/// A review of `id` (target = where it was), hash `hash`.
pub(super) fn review(id: &str, by: &str, hash: char, callees: &[(&str, char)]) -> ReviewEntry {
    let qual = id.split_once(".rs::").map(|(_, q)| q).unwrap();
    ReviewEntry {
        kovan: EntryMeta {
            id: format!("review-{qual}-{by}"),
            kind: "review".into(),
            origin: Some("human".into()),
            created: "c".into(),
            modified: "m".into(),
            target: Some(fid(id)),
        },
        review: ReviewBody {
            path: Some(id.into()),
            by: by.into(),
            rung: 3,
            signed_at: None,
            date: "2026-10-07".into(),
            commit: SHA.into(),
            hash: h(hash),
            doc_hash: h('d'),
            cargo_lock: Some(h('1')),
            callees: callees.iter().map(|(c, x)| (fid(c), h(*x))).collect(),
            checklist: clean(),
            no_concept: None,
            authorship: None,
            moved: vec![],
            separation_attestation: None,
            signature: None,
        },
        relations: vec![],
    }
}

fn entries(e: Vec<Entry>) -> ReviewDocument {
    ReviewDocument {
        entries: e
            .into_iter()
            .map(|entry| ParsedEntry {
                heading: "h".into(),
                line: 1,
                entry,
                body: String::new(),
            })
            .collect(),
        unreadable: vec![],
    }
}

pub(super) fn reviews_in(krate: &str, dir: &str, rs: Vec<ReviewEntry>) -> FolderReviews {
    FolderReviews {
        krate: krate.into(),
        dir: dir.into(),
        doc: entries(rs.into_iter().map(Entry::Review).collect()),
    }
}

pub(super) fn root() -> ReviewRoot {
    let rv = |id: &str, role: Role, scope: &[&str]| Reviewer {
        id: id.into(),
        name: None,
        role,
        scope: scope.iter().map(|s| s.to_string()).collect(),
        qualification: vec![],
        admitted: None,
        admitted_by: None,
        keys: vec![],
        revoked: None,
        organisations: vec![],
        separations: vec![],
    };
    ReviewRoot {
        code_review: None,
        reviewers: vec![
            rv(M, Role::Maintainer, &[]),
            rv(R, Role::Reviewer, &["crates/x/**"]),
            rv("github:q", Role::Reviewer, &["crates/x/**"]),
        ],
        deleted_crates: vec![],
    }
}

/// Git facts that make every given review authentic.
pub(super) fn git_for(rs: &[&FolderReviews]) -> GitFacts {
    let mut g = GitFacts {
        head: "f".repeat(40),
        cargo_lock: h('1'),
        ..GitFacts::default()
    };
    for fr in rs {
        for r in fr.doc.reviews() {
            g.stamps.insert(
                ReviewKey {
                    function: r.function_id(),
                    by: r.review.by.clone(),
                },
                StampFacts {
                    hash_at_commit: Some(r.review.hash.clone()),
                    added_in: Some(StampCommit {
                        commit: "e".repeat(40),
                        after_certified: true,
                        certified_in_history: true,
                        agent_trailer: false,
                        committer_time: None,
                    }),
                    tests_at_review: None,
                    reviewed_commit_time: None,
                    carried_forward: None,
                },
            );
        }
    }
    g
}

/// [`evaluate`] with the run's hashes filled in for every function the
/// test did not set: by default nothing changed since the recorded run.
pub(super) fn eval(
    revs: &[FolderReviews],
    idx: &[FolderIndex],
    rt: &ReviewRoot,
    g: &GitFacts,
    concepts: &ConceptAreas,
    policy: SignaturePolicy,
) -> Evaluation {
    let mut g = g.clone();
    for i in idx {
        for (_, f) in i.functions() {
            g.hashes_at_test_run.entry(f.id.clone()).or_insert_with(|| f.hash.clone());
            g.hashes_at_targeted_run.entry(f.id.clone()).or_insert_with(|| f.hash.clone());
        }
    }
    evaluate(revs, idx, rt, &g, concepts, policy)
}

fn run(revs: &[FolderReviews], idx: &[FolderIndex]) -> Evaluation {
    let refs: Vec<&FolderReviews> = revs.iter().collect();
    eval(revs, idx, &root(), &git_for(&refs), &ConceptAreas::new(), SignaturePolicy::NotChecked)
}

fn kind(ev: &Evaluation, path: &str) -> StateKind {
    ev.functions[&fid(path)].state.kind()
}

pub(super) const D: &str = "crates/x/src";
pub(super) const F: &str = "crates/x/src/a.rs::f";

/// Baseline: an unchanged reviewed function is valid at rung 3; an
/// unreviewed one is new; a changed one is directly stale; a doc-only edit
/// is doc changed.
#[test]
fn baseline_valid_new_stale_doc() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let ev = run(&revs, &[folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &["t::ok"]), fun("crates/x/src/a.rs::g", 'b', &[], &[])])])]);
    assert_eq!(kind(&ev, F), StateKind::Valid);
    assert_eq!(ev.functions[&fid(F)].rung, Some(3));
    assert_eq!(kind(&ev, "crates/x/src/a.rs::g"), StateKind::New);
    assert!(ev.functions[&fid("crates/x/src/a.rs::g")].untested);

    let ev = run(&revs, &[folder("x", D, &[("a.rs", vec![fun(F, 'z', &[], &[])])])]);
    assert_eq!(kind(&ev, F), StateKind::DirectlyStale);

    let mut f = fun(F, 'a', &[], &[]);
    f.doc_hash = h('e');
    let ev = run(&revs, &[folder("x", D, &[("a.rs", vec![f])])]);
    assert_eq!(kind(&ev, F), StateKind::DocChanged);
}

/// D6 rename only: the function is found by hash under a new name; the
/// review follows it (moved, awaiting acknowledge) and the id match is
/// reported. Also when the indexer kept the id and only `qual` changed.
#[test]
fn d6_rename_only_review_follows() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let g = "crates/x/src/a.rs::g";
    let ev = run(&revs, &[folder("x", D, &[("a.rs", vec![fun(g, 'a', &[], &["t::ok"])])])]);
    assert_eq!(ev.id_matches, vec![IdMatch { review_function: fid(F), current_id: fid(g) }]);
    match &ev.functions[&fid(g)].state {
        StampState::Moved { from, to, tests, .. } => {
            assert_eq!(from.as_ref().unwrap().qual, "f");
            assert_eq!(to.qual, "g");
            assert_eq!(*tests, TestVerdict::Reach(ReachVerdict::Passed { passed: vec!["t::ok".into()], not_run: vec![] }));
        }
        s => panic!("{s:?}"),
    }
    assert!(ev.deleted.is_empty());

    let mut kept = fun(F, 'a', &[], &[]);
    kept.qual = "g".into(); // the indexer kept the id; only the name changed
    let ev = run(&revs, &[folder("x", D, &[("a.rs", vec![kept])])]);
    assert_eq!(kind(&ev, F), StateKind::Moved);
}

/// D6 rename and edit in one commit: no carry-over. The new function is
/// new; the old review is deleted and its history row goes to the folder's
/// review.md.
#[test]
fn d6_rename_and_edit_is_new() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let g = "crates/x/src/a.rs::g";
    let ev = run(&revs, &[folder("x", D, &[("a.rs", vec![fun(g, 'b', &[], &[])])])]);
    assert_eq!(kind(&ev, g), StateKind::New);
    assert_eq!(ev.deleted.len(), 1);
    assert_eq!(ev.deleted[0].id, fid(F));
    assert_eq!(ev.history[0].placement, HistoryPlacement::FolderReviewMd { dir: D.into() });
    assert_eq!(ev.history[0].row.last_review_commit, SHA);
}

/// D6 file rename: the review entry stays; the function is moved to the new
/// file and awaits acknowledge.
#[test]
fn d6_file_rename_is_a_move() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let ev = run(&revs, &[folder("x", D, &[("b.rs", vec![fun(F, 'a', &[], &[])])])]);
    match &ev.functions[&fid(F)].state {
        StampState::Moved { to, .. } => assert_eq!(to.file, "crates/x/src/b.rs"),
        s => panic!("{s:?}"),
    }
}

/// D6 file split in two: the functions that stay are valid; the one that
/// lands in another folder is moved, and the batch names both folders.
#[test]
fn d6_file_split_moves_only_what_left() {
    let f2 = "crates/x/src/a.rs::f2";
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[]), review(f2, M, 'b', &[])])];
    let ev = run(
        &revs,
        &[
            folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])]),
            folder("x", "crates/x/src/sub", &[("c.rs", vec![fun(f2, 'b', &[], &[])])]),
        ],
    );
    assert_eq!(kind(&ev, F), StateKind::Valid);
    assert_eq!(kind(&ev, f2), StateKind::Moved);
    let batches = ev.move_batches();
    assert_eq!(batches[&(D.to_string(), "crates/x/src/sub".to_string())], vec![fid(f2)]);
}

/// D6 whole folder moved: every function is moved, in one batch.
#[test]
fn d6_folder_move_is_one_batch() {
    let old = "crates/x/src/old";
    let (a, b) = ("crates/x/src/old/m.rs::a", "crates/x/src/old/m.rs::b");
    let revs = [reviews_in("x", old, vec![review(a, M, 'a', &[]), review(b, M, 'b', &[])])];
    let ev = run(&revs, &[folder("x", "crates/x/src/new", &[("m.rs", vec![fun(a, 'a', &[], &[]), fun(b, 'b', &[], &[])])])]);
    let batches = ev.move_batches();
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[&(old.to_string(), "crates/x/src/new".to_string())], {
        let mut v = vec![fid(a), fid(b)];
        v.sort();
        v
    });
}

/// D6 function deleted: removed, with a history row in its folder's
/// review.md carrying the deleting commit and its reviewers.
#[test]
fn d6_function_delete_history_in_folder() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[]), review(F, R, 'a', &[])])];
    let refs: Vec<&FolderReviews> = revs.iter().collect();
    let mut g = git_for(&refs);
    g.deleted_in.insert(fid(F), "9".repeat(40));
    let idx = [folder("x", D, &[("a.rs", vec![fun("crates/x/src/a.rs::other", 'q', &[], &[])])])];
    let ev = eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked);
    assert_eq!(ev.deleted[0].reviews.len(), 2);
    let h = &ev.history[0];
    assert_eq!(h.placement, HistoryPlacement::FolderReviewMd { dir: D.into() });
    assert_eq!(h.row.deleted_commit.as_deref(), Some("9".repeat(40).as_str()));
    assert_eq!(h.row.reviewers, vec![M.to_string(), R.to_string()]);
}

/// D6 whole folder deleted: its history goes to the crate root kovan.toml.
#[test]
fn d6_folder_delete_history_in_crate_index() {
    let old = "crates/x/src/old";
    let revs = [reviews_in("x", old, vec![review("crates/x/src/old/m.rs::a", M, 'a', &[])])];
    let ev = run(&revs, &[folder("x", D, &[("lib.rs", vec![])])]);
    assert_eq!(
        ev.history[0].placement,
        HistoryPlacement::CrateIndex { krate: "x".into(), dir: D.into(), deleted_folder: old.into() }
    );
}

/// D6 crate deleted: its history goes to kovan_root.toml.
#[test]
fn d6_crate_delete_history_in_root() {
    let revs = [reviews_in("gone", "crates/gone/src", vec![review("crates/gone/src/lib.rs::a", M, 'a', &[])])];
    let ev = run(&revs, &[folder("x", D, &[("lib.rs", vec![])])]);
    assert_eq!(
        ev.history[0].placement,
        HistoryPlacement::WorkspaceRoot { krate: "gone".into(), dir: "crates/gone/src".into() }
    );
}

/// GitHub #1106, tentative stamps: in the chain f -> g -> h, a stamp on f
/// and g with h unstamped leaves both tentative (the wait carries up
/// through g), no rung counted, each naming its own callee; stamping h
/// makes all three valid with no re-stamp. A needs-fix or stale callee holds
/// its caller the same way.
#[test]
fn a_stamp_is_tentative_until_everything_underneath_is_valid() {
    let g = "crates/x/src/a.rs::g";
    let hh = "crates/x/src/a.rs::h";
    let idx = [folder(
        "x",
        D,
        &[("a.rs", vec![fun(F, 'a', &[g], &[]), fun(g, 'b', &[hh], &[]), fun(hh, 'c', &[], &[])])],
    )];
    let f_rev = review(F, M, 'a', &[(g, 'b')]);
    let g_rev = review(g, M, 'b', &[(hh, 'c')]);
    let ev = run(&[reviews_in("x", D, vec![f_rev.clone(), g_rev.clone()])], &idx);
    assert_eq!(kind(&ev, hh), StateKind::New);
    assert_eq!(ev.functions[&fid(g)].state, StampState::Tentative { waiting_on: vec![fid(hh)] });
    assert_eq!(ev.functions[&fid(F)].state, StampState::Tentative { waiting_on: vec![fid(g)] });
    assert_eq!(ev.functions[&fid(F)].rung, None);
    assert!(ev.functions[&fid(F)].reviews.iter().all(|r| r.state.kind() == StateKind::Tentative));
    assert!(!StateKind::Tentative.counts() && StateKind::Tentative.review_holds());
    assert_eq!(ev.functions[&fid(F)].blocked_by, vec![fid(g)]);

    let ev = run(&[reviews_in("x", D, vec![f_rev.clone(), g_rev.clone(), review(hh, M, 'c', &[])])], &idx);
    for p in [F, g, hh] {
        assert_eq!(kind(&ev, p), StateKind::Valid, "{p}");
    }
    assert!(ev.functions[&fid(F)].rung.is_some());

    // h stamped but changed since: stale, so g and f wait again.
    let changed = [folder(
        "x",
        D,
        &[("a.rs", vec![fun(F, 'a', &[g], &[]), fun(g, 'b', &[hh], &[]), fun(hh, 'z', &[], &[])])],
    )];
    let ev = run(&[reviews_in("x", D, vec![f_rev, review(hh, M, 'c', &[])])], &changed);
    assert_eq!(kind(&ev, hh), StateKind::DirectlyStale);
    assert_eq!(kind(&ev, g), StateKind::New);
    assert_eq!(ev.functions[&fid(F)].state, StampState::Tentative { waiting_on: vec![fid(g)] });
}

/// GitHub #1106, recursion: f and g call each other. With only f stamped,
/// f is tentative waiting on its partner g (a cycle of tentative stamps
/// would otherwise wait on itself); with both stamped, both are valid.
/// A group whose member calls an unstamped h waits on h.
#[test]
fn a_recursion_group_becomes_valid_together() {
    let g = "crates/x/src/a.rs::g";
    let hh = "crates/x/src/a.rs::h";
    let idx = |g_calls: &[&str]| {
        [folder(
            "x",
            D,
            &[("a.rs", vec![fun(F, 'a', &[g], &[]), fun(g, 'b', g_calls, &[]), fun(hh, 'c', &[], &[])])],
        )]
    };
    let f_rev = review(F, M, 'a', &[(g, 'b')]);
    let g_rev = |calls_h: bool| {
        let callees: Vec<(&str, char)> = if calls_h { vec![(F, 'a'), (hh, 'c')] } else { vec![(F, 'a')] };
        review(g, M, 'b', &callees)
    };
    let ev = run(&[reviews_in("x", D, vec![f_rev.clone()])], &idx(&[F]));
    assert_eq!(ev.functions[&fid(F)].state, StampState::Tentative { waiting_on: vec![fid(g)] });
    let ev = run(&[reviews_in("x", D, vec![f_rev.clone(), g_rev(false)])], &idx(&[F]));
    assert_eq!(kind(&ev, F), StateKind::Valid);
    assert_eq!(kind(&ev, g), StateKind::Valid);
    let ev = run(&[reviews_in("x", D, vec![f_rev, g_rev(true)])], &idx(&[F, hh]));
    assert_eq!(ev.functions[&fid(g)].state, StampState::Tentative { waiting_on: vec![fid(hh)] });
    assert_eq!(ev.functions[&fid(F)].state, StampState::Tentative { waiting_on: vec![fid(g)] });
}

/// D6 callee changed: the caller always needs a re-confirm, even with every
/// reaching test passing (necessary, not sufficient); a failing reaching
/// test blocks the re-confirm.
#[test]
fn d6_callee_change_needs_reconfirm_and_failing_test_blocks() {
    let g = "crates/x/src/a.rs::g";
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[(g, 'b')]), review(g, M, 'b', &[])])];
    let idx = |tests: &[&str]| [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[g], tests), fun(g, 'c', &[], &[])])])];
    let ev = run(&revs, &idx(&["t::ok"]));
    assert_eq!(kind(&ev, g), StateKind::DirectlyStale);
    match &ev.functions[&fid(F)].state {
        StampState::InheritedStale { cause, blocked, tests } => {
            assert_eq!(*cause, InheritedCause::Callees(vec![fid(g)]));
            assert!(!blocked);
            assert_eq!(*tests, TestVerdict::Reach(ReachVerdict::Passed { passed: vec!["t::ok".into()], not_run: vec![] }));
        }
        s => panic!("{s:?}"),
    }
    assert_eq!(ev.functions[&fid(F)].blocked_by, vec![fid(g)]);
    let ev = run(&revs, &idx(&["t::ok", "t::bad"]));
    match &ev.functions[&fid(F)].state {
        StampState::InheritedStale { blocked, tests, .. } => {
            assert!(*blocked);
            assert_eq!(*tests, TestVerdict::Reach(ReachVerdict::Failed { failed: vec!["t::bad".into()] }));
        }
        s => panic!("{s:?}"),
    }
    // A test edited in the same change does not count.
    let ev = run(&revs, &idx(&["t::edited"]));
    assert!(matches!(
        &ev.functions[&fid(F)].state,
        StampState::InheritedStale { tests: TestVerdict::Reach(ReachVerdict::NoneRan { .. }), blocked: true, .. }
    ));
}

/// D6 / external dependency update: a Cargo.lock change leaves the stamp
/// pending a workspace test; a full pass at the new lock clears it with no
/// re-confirm; a reaching test failing at the new lock makes it inherited
/// stale.
#[test]
fn d6_cargo_lock_change_pending_until_full_pass() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let refs: Vec<&FolderReviews> = revs.iter().collect();
    let mut g = git_for(&refs);
    g.cargo_lock = h('2');
    let ev_at = |run_lock: char, tests: &[&str], g: &GitFacts| {
        let mut idx = folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], tests)])]);
        idx.test_run.as_mut().unwrap().cargo_lock = h(run_lock);
        eval(&revs, &[idx], &root(), g, &ConceptAreas::new(), SignaturePolicy::NotChecked)
    };
    assert_eq!(kind(&ev_at('1', &["t::ok"], &g), F), StateKind::PendingWorkspaceTest);
    assert_eq!(kind(&ev_at('2', &["t::ok"], &g), F), StateKind::Valid);
    assert_eq!(kind(&ev_at('2', &[], &g), F), StateKind::Valid, "a full pass clears an untested one too");
    let failing = ev_at('2', &["t::bad"], &g);
    assert!(matches!(
        &failing.functions[&fid(F)].state,
        StampState::InheritedStale { cause: InheritedCause::LockTestFailed, blocked: true, .. }
    ));
    // The function changed since the recorded run: the run does not speak
    // for it, so the stamp stays pending.
    let mut changed = g.clone();
    changed.hashes_at_test_run.insert(fid(F), h('z'));
    assert_eq!(kind(&ev_at('2', &["t::ok"], &changed), F), StateKind::PendingWorkspaceTest);
}

/// #1048: a `Cargo.lock` change outside the crate's dependency closure.
/// Methodology: the review and the run at lock 1, the tree at lock 2; the
/// per-crate fingerprints of both locks set by hand. Pass: crate `x`'s
/// fingerprint equal in both → valid with no new run; different → pending
/// a workspace test; lock 1's fingerprints unknown (git no longer holds
/// it) → pending, the whole-lock rule as before.
#[test]
fn d6_lock_change_outside_the_crate_keeps_the_stamp() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let refs: Vec<&FolderReviews> = revs.iter().collect();
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &["t::ok"])])])];
    let fps = |x: &str| BTreeMap::from([("x".to_string(), x.to_string()), ("gui".to_string(), "g".to_string())]);
    let at = |old: Option<&str>, new: &str| {
        let mut g = git_for(&refs);
        g.cargo_lock = h('2');
        g.lock_fingerprints.insert(h('2'), fps(new));
        if let Some(o) = old {
            g.lock_fingerprints.insert(h('1'), fps(o));
        }
        kind(&eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked), F)
    };
    assert_eq!(at(Some("same"), "same"), StateKind::Valid);
    assert_eq!(at(Some("old"), "new"), StateKind::PendingWorkspaceTest);
    assert_eq!(at(None, "same"), StateKind::PendingWorkspaceTest);
}

/// GitHub #1052: a targeted run of the pending stamps' reaching tests at
/// the new lock clears a pending stamp only when it targeted every reaching
/// test, none failed and the function is unchanged since the run; a
/// failure makes it inherited stale, as a full run's does. The full run's
/// `[test_run]` (at the old lock) is left as it was.
#[test]
fn targeted_run_clears_pending_only_when_it_covers_every_reaching_test() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let refs: Vec<&FolderReviews> = revs.iter().collect();
    let mut g = git_for(&refs);
    g.cargo_lock = h('2');
    let ev_with = |reach: &[&str], targets: &[&str], passed: &[&str], failed: &[&str], lock: char, g: &GitFacts| {
        let mut idx = folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], reach)])]);
        let v = |s: &[&str]| s.iter().map(|t| t.to_string()).collect::<Vec<_>>();
        idx.targeted_run = Some(TestRun {
            commit: SHA.into(),
            cargo_lock: h(lock),
            suite: Suite::Targeted,
            passed: v(passed),
            failed: v(failed),
            edited: Vec::new(),
            targets: v(targets),
        });
        eval(&revs, &[idx], &root(), g, &ConceptAreas::new(), SignaturePolicy::NotChecked)
    };
    let both = ["t::a", "t::b"];
    assert_eq!(kind(&ev_with(&both, &both, &both, &[], '2', &g), F), StateKind::Valid);
    // One reaching test not targeted: the run cannot speak for F.
    assert_eq!(
        kind(&ev_with(&both, &["t::a"], &["t::a"], &[], '2', &g), F),
        StateKind::PendingWorkspaceTest
    );
    // Taken at another Cargo.lock.
    assert_eq!(kind(&ev_with(&both, &both, &both, &[], '1', &g), F), StateKind::PendingWorkspaceTest);
    // No reaching test: only a full run clears it.
    assert_eq!(kind(&ev_with(&[], &both, &both, &[], '2', &g), F), StateKind::PendingWorkspaceTest);
    // Targeted but none ran.
    assert_eq!(kind(&ev_with(&both, &both, &[], &[], '2', &g), F), StateKind::PendingWorkspaceTest);
    let failing = ev_with(&both, &both, &["t::a"], &["t::b"], '2', &g);
    assert!(matches!(
        &failing.functions[&fid(F)].state,
        StampState::InheritedStale { cause: InheritedCause::LockTestFailed, blocked: true, .. }
    ));
    let mut changed = g.clone();
    changed.hashes_at_targeted_run.insert(fid(F), h('z'));
    assert_eq!(kind(&ev_with(&both, &both, &both, &[], '2', &changed), F), StateKind::PendingWorkspaceTest);
}

/// D6 time-bound stamps: the hash recomputed at the certified commit must
/// match, and the stamp must arrive after it; an agent-trailer commit never
/// counts.
#[test]
fn d6_time_bound_stamps() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])])];
    let refs: Vec<&FolderReviews> = revs.iter().collect();
    let key = ReviewKey { function: fid(F), by: M.into() };
    let state_with = |facts: StampFacts| {
        let mut g = git_for(&refs);
        g.stamps.insert(key.clone(), facts);
        eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked).functions[&fid(F)]
            .state
            .clone()
    };
    let good = git_for(&refs).stamps[&key].clone();
    let mut f = good.clone();
    f.hash_at_commit = Some(h('z'));
    assert_eq!(
        state_with(f),
        StampState::Unverified(UnverifiedReason::HashMismatchAtCommit { at_commit: Some(h('z')) })
    );
    let mut f = good.clone();
    f.added_in.as_mut().unwrap().after_certified = false;
    assert_eq!(state_with(f), StampState::Unverified(UnverifiedReason::NotAfterCertifiedCommit));
    let mut f = good.clone();
    f.added_in.as_mut().unwrap().agent_trailer = true;
    assert_eq!(state_with(f), StampState::Unverified(UnverifiedReason::AgentTrailer));
    // #838: a certified commit that is not in HEAD's history has its own
    // reason, and it is named before the trailer of the commit that now
    // holds the stamp (a squash commit's message is not the stamp's).
    let mut f = good.clone();
    f.added_in.as_mut().unwrap().certified_in_history = false;
    f.added_in.as_mut().unwrap().after_certified = false;
    assert_eq!(state_with(f.clone()), StampState::Unverified(UnverifiedReason::CertifiedCommitNotInHistory));
    f.added_in.as_mut().unwrap().agent_trailer = true;
    assert_eq!(state_with(f), StampState::Unverified(UnverifiedReason::CertifiedCommitNotInHistory));
    let mut f = good;
    f.added_in = None;
    assert_eq!(state_with(f), StampState::Unverified(UnverifiedReason::NotCommitted));
    let ev = eval(&revs, &idx, &root(), &GitFacts::default(), &ConceptAreas::new(), SignaturePolicy::NotChecked);
    assert_eq!(ev.functions[&fid(F)].state, StampState::Unverified(UnverifiedReason::NoGitFacts));
}

/// Methodology (GitHub #838, #1018): the time-bound fixture's good facts,
/// then the facts a squash leaves (the stamp arrived in the squash commit,
/// not after the certified commit, the squash message carrying the agent
/// trailer), with and without a carry-forward to a commit in history; and
/// the code changed with the anchor lost and no carry-forward.
///
/// Pass: carried forward, the stamp is valid even though it did not arrive
/// after the original commit and the squash message has the trailer, and
/// the review reports its hops and the #783 timing as not checkable
/// (squashed) when the original commit's time is unknown, checked when it
/// is; a trailer on a commit that is not a hop's (a rebased stamp commit)
/// still makes it unverified; without the record it is unverified, not in
/// history; with the code changed it is directly stale.
///
/// Result (2026-10-22): passes.
#[test]
fn carried_forward_stamps_are_judged_at_their_new_key() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let refs: Vec<&FolderReviews> = revs.iter().collect();
    let key = ReviewKey { function: fid(F), by: M.into() };
    let run = |facts: StampFacts, now: char| {
        let idx = [folder("x", D, &[("a.rs", vec![fun(F, now, &[], &[])])])];
        let mut g = git_for(&refs);
        g.stamps.insert(key.clone(), facts);
        let ev = eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked);
        ev.functions[&fid(F)].clone()
    };
    let mut squashed = git_for(&refs).stamps[&key].clone();
    let s1 = "5".repeat(40);
    {
        let a = squashed.added_in.as_mut().unwrap();
        a.commit = s1.clone();
        a.after_certified = false;
        a.agent_trailer = true;
    }
    squashed.reviewed_commit_time = None;
    let mut carried = squashed.clone();
    carried.carried_forward = Some(CarriedForward {
        key: s1.clone(),
        path: "x/a.rs::f".into(),
        hops: vec![("c".repeat(40), s1.clone())],
        stamp_arrived_in_hop: true,
    });
    let fr = run(carried.clone(), 'a');
    assert_eq!(fr.state, StampState::Valid);
    assert_eq!(fr.reviews[0].carried_forward.as_ref().map(|c| c.key.as_str()), Some(s1.as_str()));
    assert_eq!(fr.reviews[0].reviewed_commit_timing, ReviewedCommitTiming::NotCheckableSquashed);
    let mut timed = carried.clone();
    timed.reviewed_commit_time = Some(1);
    assert_eq!(run(timed, 'a').reviews[0].reviewed_commit_timing, ReviewedCommitTiming::Checked);

    let mut rebased = carried.clone();
    rebased.carried_forward.as_mut().unwrap().stamp_arrived_in_hop = false;
    assert_eq!(run(rebased, 'a').state, StampState::Unverified(UnverifiedReason::AgentTrailer));

    let mut lost = squashed;
    lost.added_in.as_mut().unwrap().certified_in_history = false;
    assert_eq!(run(lost.clone(), 'a').state, StampState::Unverified(UnverifiedReason::CertifiedCommitNotInHistory));
    assert_eq!(run(lost, 'b').state.kind(), StateKind::DirectlyStale);
}

/// Concern beats approval: an open needs-fix blocks a validly reviewed
/// function; once the code changes it shows as fixed, awaiting re-review.
#[test]
fn concern_beats_approval() {
    let nf = |hash: char| NeedsFixEntry {
        kovan: EntryMeta {
            id: "fix-1".into(),
            kind: "needs_fix".into(),
            origin: None,
            created: "c".into(),
            modified: "m".into(),
            target: Some(fid(F)),
        },
        needs_fix: NeedsFixBody {
            path: Some(F.into()),
            by: R.into(),
            date: "2026-10-07".into(),
            commit: SHA.into(),
            hash: h(hash),
            note: "guard missing".into(),
            status: FixStatus::Open,
            resolved_by: None,
            highlights: vec![],
        },
    };
    let mut fr = reviews_in("x", D, vec![review(F, M, 'a', &[])]);
    fr.doc.entries.push(ParsedEntry { heading: "n".into(), line: 2, entry: Entry::NeedsFix(nf('a')), body: String::new() });
    let ev = run(std::slice::from_ref(&fr), &[folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])])]);
    assert_eq!(kind(&ev, F), StateKind::NeedsFixOpen);
    assert_eq!(ev.functions[&fid(F)].rung, None);
    let ev = run(std::slice::from_ref(&fr), &[folder("x", D, &[("a.rs", vec![fun(F, 'b', &[], &[])])])]);
    assert_eq!(kind(&ev, F), StateKind::Fixed);
}

/// The rung is derived, never chosen (maintainer, #769, 2026-10-07). A
/// recorded rung 4 counts only when the V&V answers qualify, the V&V case
/// was written and verified by hand, and git shows no agent trailer on the
/// commits that added the reaching tests; anything else derives rung 3, so
/// a recorded 4 is invalid (shown, never counted; Leak Before Break). A
/// recorded 3 where 4 is derived is invalid too: the rung is not a choice.
#[test]
fn rung_is_derived_and_a_mismatch_is_invalid() {
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &["t::ok"])])])];
    let human = "add flash analytical test".to_string();
    let agent = "add test\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>".to_string();
    let eval = |r: &ReviewEntry, msgs: Option<&String>| {
        let revs = [reviews_in("x", D, vec![r.clone()])];
        let mut g = git_for(&[&revs[0]]);
        if let Some(m) = msgs {
            // Git facts as of the review commit (maintainer on #765).
            let key = ReviewKey { function: fid(F), by: M.into() };
            g.stamps.get_mut(&key).unwrap().tests_at_review = Some(TestsAtReview {
                reached_by: vec!["t::ok".into()],
                commit_messages: [("t::ok".to_string(), vec![m.clone()])].into(),
            });
        }
        eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked)
            .functions[&fid(F)]
            .clone()
    };
    let mut r4 = review(F, M, 'a', &[]);
    r4.review.rung = 4;
    r4.review.checklist.insert("vv_evidence".into(), "analytical_case".into());
    r4.review.checklist.insert("vv_case_author".into(), "human_wrote_and_verified".into());
    let f = eval(&r4, Some(&human));
    assert_eq!(f.state, StampState::Valid);
    assert_eq!(f.rung, Some(4));
    // #855 (2026-10-13): this review predates the questions of rung 4's two
    // axes. It keeps rung 4 and is flagged until stamped again.
    assert_eq!(f.flags.iter().map(FunctionFlag::kind).collect::<Vec<_>>(), [FlagKind::Rung4AxesNotRecorded]);
    let mut both = r4.clone();
    for (q, o) in [
        ("rung4_tests_pass", "all_pass"),
        ("rung4_test_catches_wrong_physics", "compared_with_tolerance"),
        ("rung4_tolerance_justified", "from_outside"),
        ("rung4_usable_without_source", "from_name_and_description"),
        ("rung4_wrong_quantity_by_accident", "no_named_and_unit_carrying"),
    ] {
        both.review.checklist.insert(q.into(), o.into());
    }
    let f = eval(&both, Some(&human));
    assert_eq!((f.state.clone(), f.rung), (StampState::Valid, Some(4)));
    assert!(f.flags.is_empty(), "{:?}", f.flags);
    // An axis that fails gives rung 3: a recorded 4 is then a mismatch,
    // and the same answers recorded at 3 are valid.
    let mut fails = both.clone();
    fails.review.checklist.insert("rung4_usable_without_source".into(), "had_to_read_code".into());
    let f = eval(&fails, Some(&human));
    assert_eq!(
        f.state,
        StampState::Invalid(InvalidReason::RungMismatch { recorded: 4, derived: 3, tests: TestAuthorship::Human })
    );
    fails.review.rung = 3;
    let f = eval(&fails, Some(&human));
    assert_eq!((f.state.clone(), f.rung), (StampState::Valid, Some(3)));
    // Git contradicts the human answer: invalid, not counted.
    let f = eval(&r4, Some(&agent));
    assert_eq!(
        f.state,
        StampState::Invalid(InvalidReason::RungMismatch { recorded: 4, derived: 3, tests: TestAuthorship::Agent })
    );
    assert_eq!(f.rung, None);
    // No commit facts for the reaching test: git cannot agree, so 3.
    assert_eq!(eval(&r4, None).state.kind(), StateKind::Invalid);
    // A half-done V&V case derives 3.
    let mut half = r4.clone();
    half.review.checklist.insert("vv_case_author".into(), "agent_wrote_or_cowrote".into());
    assert_eq!(eval(&half, Some(&human)).state.kind(), StateKind::Invalid);
    half.review.rung = 3;
    assert_eq!(eval(&half, Some(&human)).rung, Some(3));
    // #764's placeholder q8 opens nothing.
    let mut legacy = review(F, M, 'a', &[]);
    legacy.review.rung = 4;
    legacy.review.checklist.insert("q8".into(), "analytical_case".into());
    assert_eq!(eval(&legacy, Some(&human)).state.kind(), StateKind::Invalid);
    // Recording 3 where 4 is derived is also a mismatch.
    let mut low = r4.clone();
    low.review.rung = 3;
    assert!(matches!(
        eval(&low, Some(&human)).state,
        StampState::Invalid(InvalidReason::RungMismatch { recorded: 3, derived: 4, .. })
    ));
}

/// Methodology: the number-guard waiver in the engine (maintainer,
/// 2026-10-14). A review whose answers would give rung 4 (a qualifying V&V
/// case written by hand, both rung 4 axes answered well, git showing a human
/// wrote the reaching test) also answers `limits_and_guards =
/// guard_waived_research: <reason>`. Recorded at rung 4 it is invalid (a
/// rung mismatch, 4 recorded and 3 derived); recorded at rung 3 it is valid,
/// counts at rung 3, and the function carries one `RungCappedByWaiver` flag
/// naming the answer as written.
///
/// Result (2026-10-14): passes.
#[test]
fn a_waived_guard_caps_a_review_at_rung_3_and_flags_the_function() {
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &["t::ok"])])])];
    let eval = |r: &ReviewEntry| {
        let revs = [reviews_in("x", D, vec![r.clone()])];
        let mut g = git_for(&[&revs[0]]);
        let key = ReviewKey { function: fid(F), by: M.into() };
        g.stamps.get_mut(&key).unwrap().tests_at_review = Some(TestsAtReview {
            reached_by: vec!["t::ok".into()],
            commit_messages: [("t::ok".to_string(), vec!["add flash analytical test".to_string()])].into(),
        });
        eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked).functions[&fid(F)].clone()
    };
    let mut r = review(F, M, 'a', &[]);
    r.review.rung = 4;
    for (q, o) in [
        ("vv_evidence", "analytical_case"),
        ("vv_case_author", "human_wrote_and_verified"),
        ("rung4_tests_pass", "all_pass"),
        ("rung4_test_catches_wrong_physics", "compared_with_tolerance"),
        ("rung4_tolerance_justified", "from_outside"),
        ("rung4_usable_without_source", "from_name_and_description"),
        ("rung4_wrong_quantity_by_accident", "no_named_and_unit_carrying"),
    ] {
        r.review.checklist.insert(q.into(), o.into());
    }
    let f = eval(&r);
    assert_eq!((f.state.clone(), f.rung), (StampState::Valid, Some(4)));
    assert!(f.flags.is_empty(), "{:?}", f.flags);

    let waiver = "guard_waived_research: scoping study, inputs come from one deck";
    r.review.checklist.insert("limits_and_guards".into(), waiver.into());
    assert!(matches!(
        eval(&r).state,
        StampState::Invalid(InvalidReason::RungMismatch { recorded: 4, derived: 3, .. })
    ));
    r.review.rung = 3;
    let f = eval(&r);
    assert_eq!((f.state.clone(), f.rung), (StampState::Valid, Some(3)));
    assert_eq!(f.flags.iter().map(FunctionFlag::kind).collect::<Vec<_>>(), [FlagKind::RungCappedByWaiver]);
    assert!(
        matches!(&f.flags[0], FunctionFlag::RungCappedByWaiver { waived, .. } if waived == &[format!("limits_and_guards = {waiver}")]),
        "{:?}",
        f.flags
    );
}

/// The key history is append-only (#762 follow-up): against the previous
/// committed `kovan_root.toml`, a removed last entry, a changed entry, a
/// removed key and a removed reviewer each give a loud warning; appending
/// gives none.
#[test]
fn key_history_is_append_only_against_git() {
    use crate::review::root::{KeyEvent, KeyEventKind, ReviewerKey};
    let key = |events: Vec<KeyEvent>| ReviewerKey {
        id: "k1".into(),
        alg: "ed25519".into(),
        public: "AAAA".into(),
        created: "2026-10-07".into(),
        endorsed_by: None,
        reset: false,
        retired: false,
        retired_on: None,
        unretired: None,
        history: events,
    };
    let created = KeyEvent::unsigned(KeyEventKind::Created, "2026-10-07");
    let retired = KeyEvent::unsigned(KeyEventKind::Retired, "2026-11-01");
    let with = |events: Vec<KeyEvent>| {
        let mut r = root();
        r.reviewers[0].keys = vec![key(events)];
        r
    };
    let before = with(vec![created.clone(), retired.clone()]);
    assert!(history_append_only(&before, &before).is_empty());
    let mut appended = before.clone();
    appended.reviewers[0].keys[0]
        .history
        .push(KeyEvent::unsigned(KeyEventKind::Unretired, "2026-12-01"));
    assert!(history_append_only(&before, &appended).is_empty());
    let last_deleted = with(vec![created.clone()]);
    assert_eq!(
        history_append_only(&before, &last_deleted),
        vec![HistoryWarning::EntryRemoved { reviewer: M.into(), key: "k1".into(), index: 1 }]
    );
    let changed = with(vec![created.clone(), KeyEvent::unsigned(KeyEventKind::Retired, "2026-11-02")]);
    assert_eq!(
        history_append_only(&before, &changed),
        vec![HistoryWarning::EntryChanged { reviewer: M.into(), key: "k1".into(), index: 1 }]
    );
    let no_key = with(vec![]);
    let mut no_key = no_key;
    no_key.reviewers[0].keys.clear();
    assert_eq!(
        history_append_only(&before, &no_key),
        vec![HistoryWarning::KeyRemoved { reviewer: M.into(), key: "k1".into() }]
    );
    let mut gone = before.clone();
    gone.reviewers.remove(0);
    assert_eq!(history_append_only(&before, &gone), vec![HistoryWarning::ReviewerRemoved { reviewer: M.into() }]);
    // Wired into evaluate through the git facts.
    let revs = [reviews_in("x", D, vec![])];
    let idx = [folder("x", D, &[("a.rs", vec![])])];
    let mut g = git_for(&[&revs[0]]);
    g.previous_root = Some(before);
    let ev = eval(&revs, &idx, &last_deleted, &g, &ConceptAreas::new(), SignaturePolicy::NotChecked);
    assert_eq!(ev.history_warnings.len(), 1);
}

/// ~~Rung 5: a second valid review by someone who is neither the first
/// reviewer nor a code author, who answered `independence = someone_else`,
/// and who holds a qualification covering the function's concept area.~~
/// **CORRECTED 2026-10-08** (GitHub #809): that second review is no longer
/// rung 5. The same setup now stays at the reviews' own rung (3), and the
/// function's rung-5 report names why: no hand-written V&V case, no
/// organisations recorded, no separation attestation. Without the area, the
/// qualification or the independence those misses are added too.
/// Qualification is shown but not enforced below rung 5. The new rule's
/// scenarios are in `engine_ivv_tests.rs`.
///
/// Result (2026-10-08): passes.
#[test]
fn rung5_needs_independent_qualified_second_reviewer() {
    let mut second = review(F, R, 'a', &[]);
    second.review.checklist.insert("independence".into(), "someone_else".into());
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[]), second.clone()])];
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])])];
    let refs: Vec<&FolderReviews> = revs.iter().collect();
    let g = git_for(&refs);
    let mut rt = root();
    rt.reviewers[1].qualification = vec![Qualification::Record(QualificationRecord {
        area: "concept:thermal-hydraulics".into(),
        basis: QualificationBasis::SelfStudy,
        evidence: vec!["https://github.com/r/notes".into()],
        endorsed_by: None,
        self_declared: true,
    })];
    let areas: ConceptAreas = [(fid(F), ["concept:thermal-hydraulics/natural-circulation".to_string()].into())].into();
    let rung = |rt: &ReviewRoot, g: &GitFacts, a: &ConceptAreas| {
        eval(&revs, &idx, rt, g, a, SignaturePolicy::NotChecked).functions[&fid(F)].rung
    };
    // ~~Some(5)~~ CORRECTED 2026-10-08: a second review alone is not IV&V.
    assert_eq!(rung(&rt, &g, &areas), Some(3));
    let ev = eval(&revs, &idx, &rt, &g, &areas, SignaturePolicy::NotChecked);
    let ivv = &ev.functions[&fid(F)].independent_vv;
    assert_eq!(ivv.passed, None);
    let by_r = ivv.candidates.iter().find(|c| c.by == R).unwrap();
    assert_eq!(
        by_r.misses,
        vec![
            crate::review::ivv::Rung5Miss::NoHumanVvCase(vec![
                crate::review::ivv::VvCaseProblem::NoQualifyingEvidence,
                crate::review::ivv::VvCaseProblem::NotWrittenByHand,
                crate::review::ivv::VvCaseProblem::TestAuthorshipUnknown,
            ]),
            crate::review::ivv::Rung5Miss::ReviewerOrganisation(crate::review::ivv::OrganisationProblem::NotRecorded),
            crate::review::ivv::Rung5Miss::DevelopingOrganisation(crate::review::ivv::OrganisationProblem::NotRecorded),
            crate::review::ivv::Rung5Miss::NoAttestation,
        ]
    );
    // No attestation named: the misses are reasons, not a flag.
    assert!(ev.functions[&fid(F)].flags.is_empty());
    let shown = &ev.functions[&fid(F)].reviews.iter().find(|r| r.by == R).unwrap().qualifications;
    assert_eq!(shown, &vec!["thermal-hydraulics (self-study; self-declared)".to_string()]);
    assert_eq!(rung(&rt, &g, &ConceptAreas::new()), Some(3), "no known area");
    assert_eq!(rung(&root(), &g, &areas), Some(3), "not qualified");
    let mut authored = g.clone();
    authored.code_authors.insert(fid(F), [R.to_string()].into());
    assert_eq!(rung(&rt, &authored, &areas), Some(3), "the second reviewer wrote the code");
    // A self-check (or an unstated independence answer) is never the
    // independent review, though it still counts at its own rung.
    for who in [Some("self_check"), None] {
        let mut sc = second.clone();
        match who {
            Some(w) => {
                sc.review.checklist.insert("independence".into(), w.into());
            }
            None => {
                sc.review.checklist.remove("independence");
            }
        }
        let revs2 = [reviews_in("x", D, vec![review(F, M, 'a', &[]), sc])];
        let ev = eval(&revs2, &idx, &rt, &git_for(&[&revs2[0]]), &areas, SignaturePolicy::NotChecked);
        assert_eq!(ev.functions[&fid(F)].rung, Some(3), "{who:?}");
        assert_eq!(ev.functions[&fid(F)].state, StampState::Valid);
    }
    let single = [reviews_in("x", D, vec![review(F, R, 'a', &[])])];
    let ev = eval(&single, &idx, &rt, &git_for(&[&single[0]]), &areas, SignaturePolicy::NotChecked);
    assert_eq!(ev.functions[&fid(F)].rung, Some(3), "one reviewer is never rung 5");
}

/// A malformed entry is no review: the function shows "review unreadable"
/// and does not count; beside a valid review it changes nothing.
#[test]
fn malformed_entry_is_no_review() {
    let u = Unreadable {
        heading: "Broken".into(),
        line: 3,
        message: "bad hash".into(),
        kind: Some("review".into()),
        function: Some(fid(F)),
        by: Some(R.into()),
    };
    let mut fr = reviews_in("x", D, vec![]);
    fr.doc.unreadable.push(u.clone());
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])])];
    let ev = run(std::slice::from_ref(&fr), &idx);
    assert_eq!(kind(&ev, F), StateKind::Unreadable);
    assert!(!kind(&ev, F).counts());
    let mut fr2 = reviews_in("x", D, vec![review(F, M, 'a', &[])]);
    fr2.doc.unreadable.push(u);
    let ev = run(std::slice::from_ref(&fr2), &idx);
    assert_eq!(kind(&ev, F), StateKind::Valid);
    assert_eq!(ev.functions[&fid(F)].reviews.len(), 2);
}

/// Scope, registry and signature: a reviewer outside their scope, an
/// unregistered reviewer, a revoked one, and signature enforcement (which
/// cannot verify until #762) each stop a stamp counting.
#[test]
fn scope_registry_and_signature() {
    let other = "crates/y/src/a.rs::f";
    let revs = [reviews_in("y", "crates/y/src", vec![review(other, R, 'a', &[])])];
    let idx = [folder("y", "crates/y/src", &[("a.rs", vec![fun(other, 'a', &[], &[])])])];
    assert_eq!(kind(&run(&revs, &idx), other), StateKind::OutsideScope);

    let revs = [reviews_in("x", D, vec![review(F, "github:nobody", 'a', &[])])];
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])])];
    assert_eq!(
        run(&revs, &idx).functions[&fid(F)].state,
        StampState::Unverified(UnverifiedReason::UnknownReviewer)
    );

    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let g = git_for(&[&revs[0]]);
    let mut rt = root();
    rt.reviewers[0].revoked = Some(crate::review::root::Revocation {
        date: "2026-10-01".into(),
        compromised_from: None,
        by: M.into(),
        signature: None,
    });
    let ev = eval(&revs, &idx, &rt, &g, &ConceptAreas::new(), SignaturePolicy::NotChecked);
    assert_eq!(ev.functions[&fid(F)].state, StampState::Unverified(UnverifiedReason::Revoked));

    let ev = eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::Enforce);
    assert_eq!(
        ev.functions[&fid(F)].state,
        StampState::Unverified(UnverifiedReason::Signature(SigReason::NoSignature))
    );
}

/// The same text found twice (an identical copy): the review shows on
/// BOTH candidates, each moved (awaiting acknowledge, "which is the
/// original?") and flagged as duplicate code (maintainer on #765,
/// 2026-10-07; ~~shown on the first candidate only~~ CORRECTED).
#[test]
fn identical_copies_show_the_review_on_both() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let (g1, g2) = ("crates/x/src/a.rs::g1", "crates/x/src/a.rs::g2");
    let ev = run(&revs, &[folder("x", D, &[("a.rs", vec![fun(g1, 'a', &[], &[]), fun(g2, 'a', &[], &[])])])]);
    let mut want = vec![fid(g1), fid(g2)];
    want.sort();
    for (i, id) in want.iter().enumerate() {
        let f = &ev.functions[id];
        match &f.state {
            StampState::Moved { candidates, .. } => assert_eq!(candidates, &want),
            s => panic!("{s:?}"),
        }
        assert_eq!(f.reviews.len(), 1);
        assert_eq!(f.flags, vec![FunctionFlag::DuplicateCode { copies: vec![want[1 - i].clone()] }]);
        assert_eq!(f.flags[0].kind(), FlagKind::DuplicateCode);
    }
    assert!(ev.id_matches.is_empty());
}

/// The wizard gate is re-run on read (maintainer on #765, 2026-10-07): a
/// stamp whose answers it now blocks is invalid (shown, not counted): an
/// unanswered question, a blocking answer, a legacy key, and an upstream
/// fidelity question that applies because the folder is a port.
#[test]
fn a_blocked_gate_at_read_time_is_invalid() {
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])])];
    let state = |r: ReviewEntry| run(&[reviews_in("x", D, vec![r])], &idx).functions[&fid(F)].state.clone();
    assert_eq!(state(review(F, M, 'a', &[])), StampState::Valid);
    let mut missing = review(F, M, 'a', &[]);
    missing.review.checklist.remove("error_handling");
    assert_eq!(
        state(missing),
        StampState::Invalid(InvalidReason::GateBlocked(vec![GateReason::Unanswered("error_handling".into())]))
    );
    let mut blocking = review(F, M, 'a', &[]);
    blocking.review.checklist.insert("error_handling".into(), "falls_back_silently".into());
    assert_eq!(
        state(blocking),
        StampState::Invalid(InvalidReason::GateBlocked(vec![GateReason::Answer(crate::review::wizard::Choice {
            question: "error_handling".into(),
            option: "falls_back_silently".into(),
        })]))
    );
    let mut legacy = review(F, M, 'a', &[]);
    legacy.review.checklist.insert("q1".into(), "yes".into());
    assert!(matches!(state(legacy), StampState::Invalid(InvalidReason::GateBlocked(_))));
    // A port folder makes upstream_fidelity applicable.
    use crate::review::review_md::{UpstreamEntry, UpstreamTable};
    let mut fr = reviews_in("x", D, vec![review(F, M, 'a', &[])]);
    fr.doc.entries.push(ParsedEntry {
        heading: "u".into(),
        line: 9,
        entry: Entry::Upstream(UpstreamEntry {
            kovan: EntryMeta {
                id: "upstream".into(),
                kind: "upstream".into(),
                origin: None,
                created: "c".into(),
                modified: "m".into(),
                target: None,
            },
            upstream: UpstreamTable {
                is_port: true,
                repository: None,
                commit: Some(SHA.into()),
                tag: None,
                files: BTreeMap::new(),
                routines: BTreeMap::new(),
                confirmed_by: M.into(),
                date: "2026-10-07".into(),
            },
        }),
        body: String::new(),
    });
    let ev = run(std::slice::from_ref(&fr), &idx);
    assert_eq!(
        ev.functions[&fid(F)].state,
        StampState::Invalid(InvalidReason::GateBlocked(vec![GateReason::Unanswered("upstream_fidelity".into())]))
    );
    assert!(!StateKind::Invalid.counts());
}

/// "New test reaches reviewed function" (maintainer on #765, 2026-10-07):
/// a test reaching the function now that did not reach it at the review
/// commit is flagged and listed as an engine output; the stamp stays valid.
/// Without review-time facts nothing is flagged (no claim is made).
#[test]
fn new_reaching_test_is_flagged_and_does_not_void() {
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &["t::ok", "t::ok2"])])])];
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let mut g = git_for(&[&revs[0]]);
    assert!(eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked)
        .new_reaching_tests
        .is_empty());
    let key = ReviewKey { function: fid(F), by: M.into() };
    g.stamps.get_mut(&key).unwrap().tests_at_review = Some(TestsAtReview {
        reached_by: vec!["t::ok".into()],
        commit_messages: BTreeMap::new(),
    });
    let ev = eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked);
    let f = &ev.functions[&fid(F)];
    assert_eq!(f.state, StampState::Valid);
    let rid = revs[0].doc.reviews().next().unwrap().kovan.id.clone();
    assert_eq!(f.flags, vec![FunctionFlag::NewReachingTests { review: rid.clone(), tests: vec!["t::ok2".into()] }]);
    assert_eq!(
        ev.new_reaching_tests,
        vec![NewReachingTest { test: "t::ok2".into(), function: fid(F), review: rid }]
    );
}

/// The rung is judged from the tests that reached the function at the
/// review commit, not today's: a later agent-written test changes nothing.
#[test]
fn rung_uses_reach_at_the_review_commit() {
    let human = "add analytical test".to_string();
    let agent = "add test\n\nClaude-Session: https://claude.ai/code/s".to_string();
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &["t::ok", "t::ok2"])])])];
    let mut r4 = review(F, M, 'a', &[]);
    r4.review.rung = 4;
    r4.review.checklist.insert("vv_evidence".into(), "analytical_case".into());
    r4.review.checklist.insert("vv_case_author".into(), "human_wrote_and_verified".into());
    let revs = [reviews_in("x", D, vec![r4])];
    let mut g = git_for(&[&revs[0]]);
    g.stamps.get_mut(&ReviewKey { function: fid(F), by: M.into() }).unwrap().tests_at_review =
        Some(TestsAtReview {
            reached_by: vec!["t::ok".into()],
            commit_messages: [("t::ok".to_string(), vec![human])].into(),
        });
    let _ = agent; // t::ok2 (added later, by an agent) is not consulted
    let ev = eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked);
    assert_eq!(ev.functions[&fid(F)].state, StampState::Valid);
    assert_eq!(ev.functions[&fid(F)].rung, Some(4));
    assert_eq!(ev.new_reaching_tests.len(), 1);
}

/// A copy without git (crates.io) that carries a publish-time record (#773)
/// is reported as such, distinct from having no facts at all.
#[test]
fn publish_record_hook() {
    let revs = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])])];
    let mut g = GitFacts::default();
    g.publish_records.insert(
        ReviewKey { function: fid(F), by: M.into() },
        PublishRecord { published_from: SHA.into(), raw: "…".into() },
    );
    let ev = eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked);
    assert_eq!(ev.functions[&fid(F)].state, StampState::Unverified(UnverifiedReason::PublishRecordNotChecked));
}

/// Determinism: the same inputs in a different order give the same result.
#[test]
fn evaluation_is_order_independent() {
    let g = "crates/x/src/a.rs::g";
    let a = reviews_in("x", D, vec![review(F, M, 'a', &[(g, 'b')]), review(g, R, 'b', &[])]);
    let b = reviews_in("x", D, vec![review(g, R, 'b', &[]), review(F, M, 'a', &[(g, 'b')])]);
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[g], &[]), fun(g, 'b', &[], &[])])])];
    assert_eq!(run(&[a], &idx), run(&[b], &idx));
}

/// An upstream tag label is checked against what the tag resolves to now:
/// matching, moved, or unchecked when it could not be looked up (offline).
/// It never changes a function's state; the commit pin is the key.
#[test]
fn upstream_tag_moved_is_reported() {
    use crate::review::review_md::{UpstreamEntry, UpstreamTable};
    let repo = "https://github.com/CoolProp/CoolProp".to_string();
    let up = UpstreamEntry {
        kovan: EntryMeta {
            id: "upstream".into(),
            kind: "upstream".into(),
            origin: None,
            created: "c".into(),
            modified: "m".into(),
            target: None,
        },
        upstream: UpstreamTable {
            is_port: true,
            repository: Some(repo.clone()),
            commit: Some(SHA.into()),
            tag: Some("v6.4.1".into()),
            files: BTreeMap::new(),
            routines: BTreeMap::new(),
            confirmed_by: M.into(),
            date: "2026-10-07".into(),
        },
    };
    // The folder is a port, so the review answers upstream fidelity.
    let mut rv = review(F, M, 'a', &[]);
    rv.review.checklist.insert("upstream_fidelity".into(), "matches".into());
    let mut fr = reviews_in("x", D, vec![rv]);
    fr.doc.entries.push(ParsedEntry { heading: "u".into(), line: 9, entry: Entry::Upstream(up), body: String::new() });
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])])];
    let mut g = git_for(&[&fr]);
    let tags = |g: &GitFacts| {
        eval(std::slice::from_ref(&fr), &idx, &root(), g, &ConceptAreas::new(), SignaturePolicy::NotChecked)
            .upstream_tags
    };
    assert_eq!(tags(&g)[0].check, TagCheck::Unchecked);
    g.tag_commits.insert((repo.clone(), "v6.4.1".into()), SHA.into());
    assert_eq!(tags(&g)[0].check, TagCheck::Matches);
    g.tag_commits.insert((repo, "v6.4.1".into()), "fedcba9".into());
    let t = tags(&g);
    assert_eq!(t[0].check, TagCheck::Moved { now: "fedcba9".into() });
    let ev = eval(std::slice::from_ref(&fr), &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked);
    assert_eq!(kind(&ev, F), StateKind::Valid, "a moved tag does not touch stamps");
}

/// With signatures enforced (#762), a review signed by the registered
/// founder key counts; an unsigned one is unverified; a scoped reviewer's
/// signed review of a file outside its scope is outside scope. Real
/// generated keys, no mocks.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn enforced_signatures_map_onto_states() {
    use crate::review::signing::keystore;
    let pass = "correct horse battery staple";
    let (mf, mk) = keystore::generate(M, "k1", "2026-10-07", pass).unwrap();
    let (rf, rk) = keystore::generate(R, "r1", "2026-10-07", pass).unwrap();
    let mut rt = root();
    rt.reviewers.retain(|r| r.id == M || r.id == R);
    rt.code_review = Some(crate::review::root::CodeReviewSettings { rust_analyzer: None, founder: Some(M.into()), rust_analyzer_used: vec![], developing_organisation: vec![], roster_events: vec![], organisation_retirements: vec![], ..Default::default() });
    rt.reviewers[0].keys = vec![mf.reviewer_key()];
    rt.reviewers[1].keys = vec![rf.reviewer_key()];
    rt.reviewers[1].admitted = Some("2026-10-07".into());
    mk.admit(&mut rt.reviewers[1]).unwrap();

    let mut signed = review(F, M, 'a', &[]);
    mk.sign_review(&mut signed).unwrap();
    let unsigned = review(F, R, 'a', &[]);
    let other = "crates/y/src/a.rs::f";
    let mut outside = review(other, R, 'a', &[]);
    rk.sign_review(&mut outside).unwrap();
    let revs = [
        reviews_in("x", D, vec![signed, unsigned]),
        reviews_in("y", "crates/y/src", vec![outside]),
    ];
    let idx = [
        folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])]),
        folder("y", "crates/y/src", &[("a.rs", vec![fun(other, 'a', &[], &[])])]),
    ];
    let g = git_for(&[&revs[0], &revs[1]]);
    let ev = eval(&revs, &idx, &rt, &g, &ConceptAreas::new(), SignaturePolicy::Enforce);
    let f = &ev.functions[&fid(F)];
    assert_eq!(f.state, StampState::Valid);
    let by_r = f.reviews.iter().find(|r| r.by == R).unwrap();
    assert_eq!(by_r.state, StampState::Unverified(UnverifiedReason::Signature(SigReason::NoSignature)));
    assert_eq!(ev.functions[&fid(other)].state, StampState::OutsideScope);
}

/// `signed_at` plausibility (#783): signed before the reviewed commit,
/// after the commit that added the stamp, or on another day than `date`
/// raises one "implausible signing time" flag naming every problem; the
/// stamp stays valid (a flag, never a void). A v1 stamp (no `signed_at`)
/// and a plausible v2 stamp get no flag; git times not supplied are not
/// judged. Times: 2026-10-07T06:03:09Z = 1791352989.
#[test]
fn implausible_signed_at_is_flagged_and_does_not_void() {
    use crate::review::signed_at::SignedAtProblem;
    let t = 1_791_352_989;
    let at = "2026-10-07T14:03:09+08:00";
    let idx = [folder("x", D, &[("a.rs", vec![fun(F, 'a', &[], &[])])])];
    let flags_for = |signed_at: Option<&str>, reviewed: Option<i64>, added: Option<i64>| {
        let mut r = review(F, M, 'a', &[]);
        r.review.signed_at = signed_at.map(str::to_string);
        let revs = [reviews_in("x", D, vec![r])];
        let mut g = git_for(&[&revs[0]]);
        let facts = g.stamps.get_mut(&ReviewKey { function: fid(F), by: M.into() }).unwrap();
        facts.reviewed_commit_time = reviewed;
        if let Some(a) = facts.added_in.as_mut() {
            a.committer_time = added;
        }
        let ev = eval(&revs, &idx, &root(), &g, &ConceptAreas::new(), SignaturePolicy::NotChecked);
        let f = &ev.functions[&fid(F)];
        assert_eq!(f.state, StampState::Valid, "a timing flag never voids");
        let rid = revs[0].doc.reviews().next().map(|r| r.kovan.id.clone()).unwrap_or_default();
        (f.flags.clone(), rid)
    };
    // v1: no flag even against impossible times.
    assert!(flags_for(None, Some(t + 99_999), Some(t - 99_999)).0.is_empty());
    // Plausible v2.
    assert!(flags_for(Some(at), Some(t - 3600), Some(t + 3600)).0.is_empty());
    // Within the 5-minute skew.
    assert!(flags_for(Some(at), Some(t + 300), Some(t - 300)).0.is_empty());
    // Each rule, then all at once.
    let (f, rid) = flags_for(Some(at), Some(t + 3600), None);
    assert_eq!(
        f,
        vec![FunctionFlag::ImplausibleSignedAt {
            review: rid,
            problems: vec![SignedAtProblem::BeforeReviewedCommit { signed_at: at.into(), commit_time: t + 3600 }],
        }]
    );
    assert_eq!(f[0].kind(), FlagKind::ImplausibleSigningTime);
    assert_eq!(FlagKind::ImplausibleSigningTime.label(), "implausible signing time");
    assert!(FlagKind::ALL.contains(&FlagKind::ImplausibleSigningTime));
    let (f, _) = flags_for(Some(at), None, Some(t - 3600));
    assert!(matches!(&f[..], [FunctionFlag::ImplausibleSignedAt { problems, .. }]
        if matches!(problems[..], [SignedAtProblem::AfterStampCommit { .. }])));
    let (f, _) = flags_for(Some("2026-10-06T14:03:09+08:00"), None, None);
    assert!(matches!(&f[..], [FunctionFlag::ImplausibleSignedAt { problems, .. }]
        if matches!(problems[..], [SignedAtProblem::DateMismatch { .. }])));
    let (f, _) = flags_for(Some("2026-10-06T14:03:09+08:00"), Some(t), Some(t - 90_000));
    assert!(matches!(&f[..], [FunctionFlag::ImplausibleSignedAt { problems, .. }] if problems.len() == 3));
}

/// Methodology (#843): a function `f` that uses a struct `T` (its index
/// entry lists `T` under `uses`). (1) A review of `f` written before types
/// were indexed (it records no callee): ~~it stays valid~~ it is tentative
/// while `T` is unreviewed (GitHub #1106, 2026-11-01), `T` is listed as
/// blocking, and `T` changing does not make it stale. (2)
/// A review of `f` that recorded `T`'s hash, `T` reviewed and unchanged:
/// valid, nothing blocks. (3) The same with `T`'s hash changed (its
/// definition or a method): `T` is directly stale and `f` needs a
/// re-confirm naming `T`. A recorded use is never read as "callees resolve
/// differently".
///
/// Result (2026-10-13): passes.
#[test]
fn a_used_type_blocks_bottom_up_and_its_change_asks_for_reconfirm() {
    use crate::review::index::ItemShape;
    let t = "crates/x/src/a.rs::T";
    let ty = |hash: char| {
        let mut i = fun(t, hash, &[], &[]);
        i.item = ItemKind::Type;
        i.shape = Some(ItemShape::Struct);
        i
    };
    let user = || {
        let mut f = fun(F, 'a', &[], &["t::ok"]);
        f.uses = vec![fid(t)];
        f
    };
    let idx = |hash: char| [folder("x", D, &[("a.rs", vec![user(), ty(hash)])])];
    // (1) An older review, no callee recorded.
    let old = [reviews_in("x", D, vec![review(F, M, 'a', &[])])];
    for hash in ['b', 'c'] {
        let ev = run(&old, &idx(hash));
        // ~~valid~~ since 2026-11-01 (GitHub #1106) tentative: the unstamped
        // `T` underneath holds it.
        assert_eq!(ev.functions[&fid(F)].state, StampState::Tentative { waiting_on: vec![fid(t)] });
        assert_eq!(kind(&ev, t), StateKind::New);
        assert_eq!(ev.functions[&fid(F)].blocked_by, vec![fid(t)]);
    }
    // (2) Recorded and unchanged.
    // The struct's review carries the record answers (the gate is re-run
    // on read with the entry's shape).
    let mut t_review = review(t, M, 'b', &[]);
    t_review.review.checklist = [
        ("item_matches_description", "yes"),
        ("item_test_use", "used_and_checked"),
        ("item_holds_extra", "no"),
        ("item_impossible_values", "no_checked_when_built"),
        ("vv_evidence", "unit_tests_only"),
        ("vv_case_author", "agent_wrote_or_cowrote"),
        ("maintainability", "yes"),
        ("independence", "someone_else"),
        ("coding_standards", "yes"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let new = [reviews_in("x", D, vec![review(F, M, 'a', &[(t, 'b')]), t_review])];
    let ev = run(&new, &idx('b'));
    assert_eq!(kind(&ev, F), StateKind::Valid);
    assert_eq!(kind(&ev, t), StateKind::Valid);
    assert!(ev.functions[&fid(F)].blocked_by.is_empty());
    // (3) The type changed.
    let ev = run(&new, &idx('c'));
    assert_eq!(kind(&ev, t), StateKind::DirectlyStale);
    match &ev.functions[&fid(F)].state {
        StampState::InheritedStale { cause, .. } => assert_eq!(*cause, InheritedCause::Callees(vec![fid(t)])),
        s => panic!("{s:?}"),
    }
}

/// Methodology (GitHub #2061): [`TestsAtReview::authorship`] (each distinct
/// message scanned once, first trailer settles it) must give exactly what
/// [`TestsAtReview::authorship_reference`] (every message copied, then
/// classified) gives. Every combination of up to three reaching tests, each
/// with no entry, an empty list, or one or two messages drawn from a human
/// message, an agent message (`Co-Authored-By: Claude`), a session-only
/// trailer and a repeated human message, is compared: 11,155 cases
/// covering no tests, a test without messages before and after an agent
/// one, all-human, all-agent, mixed and duplicated messages.
///
/// Result (2026-12-06): all 11,155 cases agree.
#[test]
fn fast_authorship_agrees_with_the_reference_on_every_combination() {
    let human = "Fix the solver\n\nBody.".to_string();
    let agent = "Add a test\n\nCo-Authored-By: Claude <noreply@anthropic.com>".to_string();
    let session = "Tidy\n\nClaude-Session: https://example.org/s".to_string();
    let per_test: Vec<Option<Vec<String>>> = {
        let pool = [human.clone(), agent.clone(), session.clone(), human.clone()];
        let mut v: Vec<Option<Vec<String>>> = vec![None, Some(Vec::new())];
        for a in &pool {
            v.push(Some(vec![a.clone()]));
            for b in &pool {
                v.push(Some(vec![a.clone(), b.clone()]));
            }
        }
        v
    };
    let mut cases = 0usize;
    for n in 0..=3usize {
        let mut idx = vec![0usize; n];
        loop {
            let mut t = TestsAtReview::default();
            for (k, &i) in idx.iter().enumerate() {
                let name = format!("t{k}");
                t.reached_by.push(name.clone());
                if let Some(m) = &per_test[i] {
                    t.commit_messages.insert(name, m.clone());
                }
            }
            assert_eq!(t.authorship(), t.authorship_reference(), "{t:?}");
            cases += 1;
            // Next combination.
            let mut k = 0;
            while k < n {
                idx[k] += 1;
                if idx[k] < per_test.len() {
                    break;
                }
                idx[k] = 0;
                k += 1;
            }
            if k == n {
                break;
            }
        }
    }
    assert!(cases > 10_000, "{cases}");
}
