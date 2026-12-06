//! The **staleness engine** (GitHub #765): a pure function from the folders'
//! `review.md` entries, the current `kovan.toml` indexes, the reviewer
//! registry and git facts **passed in as data** to each function's stamp
//! state. No filesystem, no git, no clock: desktop kovan, web-kovan and CI
//! call it with the same inputs and get the same answer.
//!
//! # The rules (#739 D6 and the 2026-10-07 comments, #740 U4/U5)
//!
//! Each standing review is judged on its own, in this order; the first rule
//! that applies gives its state.
//!
//! 1. **Find the function.** By the review's stable id; failing that, by
//!    hash among current functions that no review claims by id (a rename or
//!    move whose id the index did not keep). One candidate: found, and the
//!    match is reported in [`Evaluation::id_matches`]. Several: moved, with
//!    the candidates, for the maintainer to say which is the original.
//!    None: **deleted** (a rename and edit in one commit lands here: the old
//!    review goes to history and the function itself is **new**).
//! 2. **Authenticity** ([`UnverifiedReason`]). The git facts for the stamp
//!    must exist; the commit that added it must not carry the agent
//!    attribution trailer; it must come after the commit it certifies; and
//!    the function's hash recomputed **at that certified commit** must equal
//!    the recorded hash (time-bound stamps). The reviewer must be registered
//!    in `kovan_root.toml`, and the stamp dated before any revocation (or
//!    compromise).
//!    **Carried forward** (GitHub #838, #1018; [`CarriedForward`]): when a
//!    squash, merge, rebase or cherry-pick took the certified commit out of
//!    `HEAD`'s history and verified carry-forward records
//!    ([`super::carry_forward`]) lead to a commit in it, that commit is the
//!    stamp's **effective key**: the caller gives the history and hash
//!    facts for it. The "added after the certified commit" rule is not
//!    applied (the rewrite destroyed that order by construction, and the
//!    signature names the original commit, which existed before signing);
//!    the agent-trailer rule is not applied when the stamp arrived in a
//!    hop's own commit (a squash message concatenates every commit's, so it
//!    says nothing about who stamped; agents cannot sign). The signed
//!    fields are untouched. A stamp whose certified commit is gone with no
//!    record, and whose code changed since, is **directly stale**: no
//!    record can exist for it and it needs a full review. With [`SignaturePolicy::Enforce`] the signature must
//!    verify against the registry (#762): a scope refusal there is **outside
//!    scope**, a revocation or compromise is unverified with that reason,
//!    anything else unverified with the signature's reason.
//! 3. **Scope.** A `reviewer` (not a `maintainer`) must have the function's
//!    file in scope, else **outside scope**. Reviewer and key state are
//!    read only through the #762 [`Registry`].
//! 3b. **Rung.** The recorded rung must equal the derived one (see
//!    **Rungs** below), else **invalid**: shown, never counted.
//! 4. **Own code.** Hash changed: **directly stale**. Same hash but the
//!    resolved callees differ from those recorded: also directly stale (a
//!    callee resolving differently, #739 decision 14).
//! 5. **Location.** Found somewhere other than the review's `path`:
//!    **moved**, carrying the reaching-test verdict for the acknowledge.
//! 6. **Callees.** A recorded callee's hash differs now (or it is gone):
//!    **inherited stale**, one level only. It always needs a human
//!    re-confirm; the re-confirm is **blocked** unless the reaching tests
//!    pass (or none reach it, which is the separate "untested" flag).
//! 7. **Doc.** Only `doc_hash` changed: **doc changed**.
//! 8. **Cargo.lock.** The review recorded a different lock: **pending
//!    workspace test**, until a full run at the current lock; then **valid**
//!    if no reaching test failed, else inherited stale (blocked).
//! 9. Otherwise **valid**.
//!
//! Per function, **a concern beats an approval**: an open needs-fix gives
//! **needs fix** while the hash is the one it was raised against and
//! **fixed** once the code changed, whatever the reviews say. Otherwise the
//! function is valid if any review is, else it takes the most actionable
//! review state ([`AGGREGATE_ORDER`]), else **new**. An unreadable entry is
//! no review: it only shows as **review unreadable** when nothing else
//! stands.
//!
//! **Novice reviewers need a second sign-off** (GitHub #1019, maintainer
//! 2026-10-22: "for some novice reviewers. People need to earn their
//! trust"). A valid stamp by a reviewer marked novice for the function's
//! file on the stamp's date ([`Registry`]'s roster events,
//! `ReviewerTrust::novice_at`) counts only beside a valid stamp by a
//! trusted reviewer or a maintainer; alone it is
//! [`StampState::AwaitingTrustedReviewer`] ("1 of 2: awaiting a trusted
//! reviewer"), first in [`AGGREGATE_ORDER`]. Everyone is trusted until
//! marked, so with no novice mark nothing changes. An agent justification
//! is never a sign-off ([`super::review_md`]).
//!
//! **Rungs.** A stamp's rung is **derived, never chosen** (maintainer,
//! #769, 2026-10-07; [`crate::review::wizard::derived_rung`]): 4 when the
//! V&V answers qualify, the V&V case was written and verified by hand, and
//! git shows no agent trailer on the commits that added the tests that
//! reached the function **at the review commit**, with git facts as of that
//! commit ([`StampFacts::tests_at_review`]; maintainer on #765, 2026-10-07).
//! ~~the tests reaching the function now (`GitFacts::test_commit_messages`)~~
//! **CORRECTED 2026-10-07**: today's reach would let a later test change a
//! past review's rung. Else 3. The engine recomputes it on read, and a
//! recorded `rung` that differs makes the review **invalid**: shown, never
//! counted (Leak Before Break).
//!
//! **The wizard gate is re-run on read** (maintainer on #765, 2026-10-07):
//! a stamp whose answers the gate now blocks (an unanswered applicable
//! question, a blocking answer, a legacy or unknown key) is **invalid**.
//! Applicability: a port when the folder's upstream says so; a physical
//! interface when the review answered `units_documented` (the index does
//! not record interfaces, so the reviewer's own judgement is taken).
//!
//! **Flags** ([`FunctionFlag`]) never void a stamp: a test that reaches the
//! function now but did not at the review commit ("new test reaches
//! reviewed function": flagged for review, and itself unreviewed code), and
//! identical copies of reviewed code ("duplicate code": the review shows on
//! **every** candidate; maintainer on #765, 2026-10-07), and an implausible
//! `signed_at` ("implausible signing time", GitHub #783: signed before the
//! reviewed commit, after the commit that added the stamp, or on another
//! day than `date`, each with 5 minutes' clock skew;
//! [`super::signed_at`]). The git times for the last come in as data
//! ([`StampFacts::reviewed_commit_time`], [`StampCommit::committer_time`]);
//! "the commit that introduced the stamp" is [`StampFacts::added_in`], the
//! same commit the authenticity rule checks. A stamp without `signed_at`
//! (~~a v1 stamp~~ v1 bytes were removed, #825) is never flagged.
//! ~~A review's rung 4 counts only when the wizard's gate opens it,
//! otherwise it counts as rung 3 and is flagged~~ **CORRECTED 2026-10-07**.
//! ~~A function is at **rung 5** when, besides its earliest valid review, a
//! valid review exists by a different reviewer who is not one of the code's
//! authors (from git), whose wizard answer to `independence` is
//! `someone_else` ([`ReviewReport::independent`]; maintainer on #769,
//! 2026-10-07: independence gates rung 5, not rung 4) **and** who holds a
//! qualification covering every concept
//! area of the function ([`ConceptAreas`]; maintainer, #739, 2026-10-07:
//! "only rung 5 enforces qualification").~~ **CORRECTED 2026-10-08**
//! (GitHub #809; maintainer decisions 2026-10-08) — rung 5 is
//! **independent verification and validation (IV&V)** in NUREG/BR-0167's
//! sense (§3.1 p. 6: "verification and validation by an organization that
//! is both technically and managerially separate from the organization
//! responsible for developing the software"). A function is at rung 5 when
//! a valid review is an **independent V&V case** (it derives rung 4 on its
//! own: a qualifying `vv_evidence`, written and verified by hand, git
//! agreeing) by a reviewer who is qualified in every concept area of the
//! function ([`ConceptAreas`]), is neither a code author nor the first
//! reviewer, answered `independence = someone_else`, whose registry
//! organisation differs from the developing organisation in force for the
//! function's crate, and whose review names a valid signed separation
//! attestation with a GitHub-issue audit record. A second review stamp
//! alone no longer reaches rung 5. The rules and every reason a candidate
//! misses are in [`super::ivv`]; the result is
//! [`FunctionReport::independent_vv`], and a review that names an
//! attestation but misses raises [`FunctionFlag::IndependentVvNotCounted`]
//! (Leak Before Break: never a silent downgrade). A function with no known
//! concept area cannot reach rung 5. Below rung 5 qualification is shown
//! ([`ReviewReport::qualifications`]) and never enforced; scope is.
//!
//! **Test evidence** is the folder's `[test_run]`, judged by #766's
//! [`reach_verdict`] (full suite only, current `Cargo.lock`, edited tests
//! never count as passes), plus the engine's own check that the function's
//! hash at the run's commit is its hash now ([`GitFacts::hashes_at_test_run`];
//! [`TestVerdict::ChangedSinceRun`] otherwise). ~~A run "the caller says is
//! current" counts~~ **CORRECTED 2026-10-07**: the check is per function.

use std::collections::{BTreeMap, BTreeSet};

use crate::artifact::relation::CodeTarget;

use super::evidence::verdict::{reach_verdict, ReachVerdict};
use super::index::{FolderIndex, FunctionIndex, Suite, TestRun};
use super::ivv::{judge_function, record_warnings, IndependentVv, RecordList, RecordWarning, Rung5Miss, VvCaseProblem};
use super::review_md::{DeletedFunction, FixStatus, ReviewDocument, ReviewEntry};
use super::root::ReviewRoot;
use super::signed_at::{plausibility, SignedAtProblem};
use super::signing::registry::Registry;
use super::signing::{verify_review, SignatureCheck, UnverifiedReason as SigReason};
use super::state::FlagKind;
use super::wizard::{stamp_gate, Applicability, GateReason, TestAuthorship};
use super::state::StateKind;
use super::types::{check_tag, TagCheck};


/// One folder's `review.md`, with where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderReviews {
    pub krate: String,
    /// Workspace-relative folder.
    pub dir: String,
    pub doc: ReviewDocument,
}

/// A standing review's key: one per reviewer per function.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReviewKey {
    pub function: String,
    pub by: String,
}

/// The commit that added a stamp to `review.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampCommit {
    pub commit: String,
    /// It is a strict descendant of the commit the stamp certifies.
    pub after_certified: bool,
    /// The commit the stamp certifies is an ancestor of `HEAD` (or `HEAD`).
    /// False after a squash merge or rebase replaced it, and in a shallow
    /// clone that does not hold it (GitHub #838).
    pub certified_in_history: bool,
    /// Its message carries `Co-Authored-By: Claude…` or `Claude-Session:`.
    pub agent_trailer: bool,
    /// Its committer time, seconds since the epoch (`git log -1
    /// --format=%ct`), for the `signed_at` plausibility flag (#783); `None`
    /// when not looked up (the check is skipped).
    pub committer_time: Option<i64>,
}

/// What git says about one stamp (computed by the caller).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampFacts {
    /// The function's `hash` recomputed at the certified commit; `None` when
    /// it could not be found there.
    pub hash_at_commit: Option<String>,
    /// `None` when the stamp is not committed yet.
    pub added_in: Option<StampCommit>,
    /// The committer time of the commit the stamp certifies (its
    /// `commit`), seconds since the epoch, for the `signed_at`
    /// plausibility flag (#783); `None` when not looked up.
    pub reviewed_commit_time: Option<i64>,
    /// The tests that reached the function at the certified commit, with
    /// git facts as of that commit; `None` when not computed (then git's
    /// view is unknown: rung 3, and no new-test flags).
    pub tests_at_review: Option<TestsAtReview>,
    /// Set when verified carry-forward records moved the stamp's key to a
    /// commit in `HEAD`'s history (GitHub #838, #1018). Then
    /// `added_in.certified_in_history` and `hash_at_commit` are about the
    /// effective key, while `reviewed_commit_time` stays the **original**
    /// commit's (`None` when it is not in this clone: the #783 check is
    /// then not checkable, never judged against the new commit's time).
    pub carried_forward: Option<CarriedForward>,
}

/// A stamp carried forward to a new key (GitHub #838, #1018;
/// [`super::carry_forward`]). Facts, built by the caller from verified
/// records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarriedForward {
    /// The effective key: the last verified hop's `to`.
    pub key: String,
    /// Where the function is at the key (`file.rs::qual`), from the last
    /// hop: where its hash, tests and permalink are read.
    pub path: String,
    /// Each verified hop, `(from, to)`, in order.
    pub hops: Vec<(String, String)>,
    /// The commit that added the stamp on this branch is one of the hops'
    /// `to` (a squash folded the stamp in): its message says nothing about
    /// who stamped.
    pub stamp_arrived_in_hop: bool,
}

/// Whether the #783 "signed before the reviewed commit" check could be run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReviewedCommitTiming {
    /// The reviewed commit's time was known and checked.
    Checked,
    /// Not looked up (no git facts, or an unreadable entry).
    #[default]
    NotLookedUp,
    /// The stamp was carried forward and its original commit is not in
    /// this clone: not checkable (squashed), neither passed nor failed.
    NotCheckableSquashed,
}

/// The tests reaching a function at its review commit (maintainer on #765,
/// 2026-10-07: "judge the rung from the tests that reached the function at
/// the review commit").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestsAtReview {
    /// Test ids (the call graph's reach at that commit).
    pub reached_by: Vec<String>,
    /// Test id -> the messages of the commits, up to the review commit, that
    /// added or changed it.
    pub commit_messages: BTreeMap<String, Vec<String>>,
}

impl TestsAtReview {
    /// Git's view of who wrote these tests: human when every one has commit
    /// facts and none carries the agent trailer.
    ///
    /// The same answer as [`TestsAtReview::authorship_reference`], without
    /// copying the messages (GitHub #2061): a function deep in the call
    /// graph is reached by many tests, which share most of their commits,
    /// so the reference copied and re-scanned the same messages many times
    /// over (about 4.4 ms a review on this workspace, twice per review,
    /// 2.2 s of a 3.0 s evaluation, 2026-12-06). Each distinct message is
    /// scanned once, and the first agent trailer settles it.
    pub fn authorship(&self) -> TestAuthorship {
        if self.reached_by.is_empty() {
            return TestAuthorship::Unknown;
        }
        // Unknown when any reaching test has no messages, whatever the
        // others say (as the reference, which returns at the first one).
        for t in &self.reached_by {
            match self.commit_messages.get(t) {
                Some(m) if !m.is_empty() => {}
                _ => return TestAuthorship::Unknown,
            }
        }
        // Not empty and every test has messages: agent when any carries
        // the trailer (agent or mixed in the reference), human when none.
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for t in &self.reached_by {
            let Some(messages) = self.commit_messages.get(t) else {
                return TestAuthorship::Unknown;
            };
            for m in messages {
                if seen.insert(m.as_str()) && super::types::agent_trailer(m).0 {
                    return TestAuthorship::Agent;
                }
            }
        }
        TestAuthorship::Human
    }

    /// [`TestsAtReview::authorship`] as first written: every message
    /// copied, then classified by [`TestAuthorship::from_messages`]. Kept as
    /// the reference the faster form is tested against (GitHub #2061).
    pub fn authorship_reference(&self) -> TestAuthorship {
        if self.reached_by.is_empty() {
            return TestAuthorship::Unknown;
        }
        let mut messages = Vec::new();
        for t in &self.reached_by {
            match self.commit_messages.get(t) {
                Some(m) if !m.is_empty() => messages.extend(m.iter().cloned()),
                _ => return TestAuthorship::Unknown,
            }
        }
        TestAuthorship::from_messages(&messages)
    }
}

/// A publish-time verification record (#773, not built yet): what a
/// crates.io copy carries instead of git history. Read into
/// [`GitFacts::publish_records`]; until #773 defines and checks it, a stamp
/// that has only a record is [`UnverifiedReason::PublishRecordNotChecked`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishRecord {
    /// The commit the package was published from.
    pub published_from: String,
    /// The record as stored, opaque until #773.
    pub raw: String,
}

/// Git, as data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitFacts {
    pub head: String,
    /// `sha256:` hash of the current `Cargo.lock`.
    pub cargo_lock: String,
    /// Added 2026-10-29 (#1048): lock hash -> crate -> dependency
    /// fingerprint ([`super::lock_scope::crate_fingerprints`]), for the
    /// current lock and each lock a review or test run recorded whose text
    /// git still holds. A lock missing here compares whole-file, as before.
    pub lock_fingerprints: BTreeMap<String, BTreeMap<String, String>>,
    /// Function id -> its hash at the `[test_run]` commit (#766: "the engine
    /// still checks that the function hash is unchanged since the evidence
    /// commit"). A function missing here is treated as changed: the run
    /// does not speak for it.
    pub hashes_at_test_run: BTreeMap<String, String>,
    /// The same at the `[targeted_run]` commit (GitHub #1052).
    pub hashes_at_targeted_run: BTreeMap<String, String>,
    pub stamps: BTreeMap<ReviewKey, StampFacts>,
    /// Function id -> the reviewer ids of the people who wrote its code.
    pub code_authors: BTreeMap<String, BTreeSet<String>>,
    /// Deleted function id -> the commit that deleted it.
    pub deleted_in: BTreeMap<String, String>,
    /// ~~`test_commit_messages`: test id -> commit messages, for today's
    /// reaching tests~~ **CORRECTED 2026-10-07**: replaced by
    /// [`StampFacts::tests_at_review`], as of the review commit.
    ///
    /// Publish-time verification records for copies without git (#773).
    pub publish_records: BTreeMap<ReviewKey, PublishRecord>,
    /// The previous committed `kovan_root.toml` (parsed), for the
    /// append-only check of key histories ([`HistoryWarning`]). `None` when
    /// there is no earlier commit of it.
    pub previous_root: Option<ReviewRoot>,
    /// (repository URL, tag) -> the commit the tag points at now, for the
    /// tags the caller could look up (local or vendored clone, `git
    /// ls-remote`). Offline, it is empty and tags show as unchecked.
    pub tag_commits: BTreeMap<(String, String), String>,
}

/// An upstream tag label, checked (#764, 2026-10-07: "a tag moved state").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpstreamTagReport {
    /// The folder whose `review.md` holds it.
    pub dir: String,
    /// The architecture entry it is on; `None` for the folder's upstream.
    pub architecture: Option<String>,
    pub repository: Option<String>,
    pub tag: String,
    pub commit: String,
    pub check: TagCheck,
}

/// Function id -> the concept-tree areas it implements (resolved by the
/// caller from the review's `implements` relations, #739 decision 21).
pub type ConceptAreas = BTreeMap<String, BTreeSet<String>>;

/// Whether signatures are required.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignaturePolicy {
    /// A stamp counts only with a signature that verifies against the
    /// `kovan_root.toml` registry (#762). The normal setting.
    Enforce,
    /// Signatures are not checked; every other authenticity rule (git
    /// facts, trailer, time-bound, registered and unrevoked reviewer) still
    /// applies. ~~`AwaitingCrypto`, until #762 lands~~ **CORRECTED
    /// 2026-10-07**: #762 has landed; this is for tools and tests that judge
    /// staleness alone, and its results must not be shown as reviewed.
    NotChecked,
}

/// Where a function is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Location {
    /// Workspace-relative file.
    pub file: String,
    /// `name` or `Type::name`.
    pub qual: String,
}

/// Why a stamp's authenticity does not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnverifiedReason {
    /// No git facts for the stamp (a copy without history, or not looked up).
    NoGitFacts,
    /// Not committed yet.
    NotCommitted,
    /// Added in a commit with the agent attribution trailer ("AI never
    /// stamps").
    AgentTrailer,
    /// The commit it certifies is not in `HEAD`'s history: a squash merge
    /// or rebase replaced it, or the clone is shallow (GitHub #838). The
    /// review itself may be sound; a squash is followed by a re-anchor, a
    /// shallow clone by a full fetch.
    CertifiedCommitNotInHistory,
    /// Added in, or before, the commit it certifies.
    NotAfterCertifiedCommit,
    /// The function at the certified commit does not hash to the recorded
    /// hash (an edit copied into a stamp, or the wrong commit).
    HashMismatchAtCommit { at_commit: Option<String> },
    /// `by` is not a `[[reviewer]]` of `kovan_root.toml`.
    UnknownReviewer,
    /// Dated on or after the reviewer's revocation.
    Revoked,
    /// Dated on or after the key's compromise date.
    Compromised,
    /// No git facts, but a publish-time record (#773) that this engine
    /// cannot check yet.
    PublishRecordNotChecked,
    Signature(SigReason),
}

/// Why a review does not count before its content is looked at.
enum Denial {
    Unverified(UnverifiedReason),
    OutsideScope,
}

/// The reaching-test verdict for one function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestVerdict {
    /// #766's verdict ([`reach_verdict`]), for a function whose hash is
    /// unchanged since the run.
    Reach(ReachVerdict),
    /// The function's hash at the run's commit differs from now, or is not
    /// known: the recorded run cannot speak for it (pending).
    ChangedSinceRun,
}

impl TestVerdict {
    /// Whether a re-confirm may be given: every counting reaching test
    /// passed, or no test reaches the function (the separate "untested"
    /// flag). Passing tests are necessary, never sufficient (#739 D6).
    pub fn allows_reconfirm(&self) -> bool {
        matches!(
            self,
            Self::Reach(ReachVerdict::Passed { .. } | ReachVerdict::NoReachingTests)
        )
    }
}

/// Why a review is directly stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaleWhy {
    CodeChanged { reviewed: String, now: String },
    /// Same code, but callees resolve differently.
    CalleesResolveDifferently { added: Vec<String>, removed: Vec<String> },
}

/// What made a review inherited-stale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InheritedCause {
    /// These callees' hashes changed (or they are gone).
    Callees(Vec<String>),
    /// A reaching test failed at the new `Cargo.lock`.
    LockTestFailed,
}

/// A state with its details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StampState {
    Valid,
    DirectlyStale(StaleWhy),
    DocChanged,
    InheritedStale {
        cause: InheritedCause,
        tests: TestVerdict,
        /// Re-confirm is disabled until the reaching tests pass.
        blocked: bool,
    },
    Moved {
        from: Option<Location>,
        to: Location,
        tests: TestVerdict,
        /// More than one identical candidate: which is the original?
        candidates: Vec<String>,
    },
    Deleted,
    New,
    NeedsFixOpen { entry: String, note: String },
    Fixed { entry: String, note: String },
    Unverified(UnverifiedReason),
    OutsideScope,
    Unreadable { message: String },
    PendingWorkspaceTest { reviewed_lock: String, current_lock: String },
    /// The entry reads but contradicts what can be derived: shown, never
    /// counted (Leak Before Break).
    Invalid(InvalidReason),
    /// A stamp that would be valid, by `novice`, a reviewer marked novice
    /// for this function on the stamp's date, with no valid stamp by a
    /// trusted reviewer or a maintainer beside it (GitHub #1019): "1 of 2,
    /// awaiting a trusted reviewer". Not counted until one stamps it.
    AwaitingTrustedReviewer { novice: String },
    /// A stamp that would be valid on a function something underneath
    /// which does not count yet (GitHub #1106): "tentative: waiting on
    /// stamps underneath". `waiting_on` are the function's own callees (or
    /// types and constants used) that do not count, and the members of its
    /// recursion group that do not. It becomes valid by itself once
    /// everything underneath counts.
    Tentative { waiting_on: Vec<String> },
}

/// Why a readable review is invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidReason {
    /// `[review] rung` is not the rung derived from the answers and git.
    RungMismatch {
        recorded: u8,
        derived: u8,
        tests: TestAuthorship,
    },
    /// The wizard gate, re-run on read, blocks the recorded answers.
    GateBlocked(Vec<GateReason>),
}

/// A flag on a function: shown, queued for a person, never voids a stamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FunctionFlag {
    /// Tests reaching the function now that did not reach it at a review's
    /// commit: flagged for review, and themselves unreviewed code.
    NewReachingTests { review: String, tests: Vec<String> },
    /// Identical code (same hash) found more than once: the review shows on
    /// every copy; `copies` are the other candidates.
    DuplicateCode { copies: Vec<String> },
    /// A review's `signed_at` is implausible against git or its own `date`
    /// (#783, [`super::signed_at::plausibility`]): tamper evidence, never a
    /// void.
    ImplausibleSignedAt { review: String, problems: Vec<SignedAtProblem> },
    /// A valid review names a separation attestation (it claims rung 5,
    /// IV&V) but misses it (GitHub #809): every reason is listed.
    IndependentVvNotCounted { review: String, misses: Vec<Rung5Miss> },
    /// A valid rung 4 review that predates the questions of rung 4's two
    /// axes, physical accuracy and usability (GitHub #855): it still counts
    /// at rung 4; stamping it again records them.
    Rung4AxesNotRecorded { review: String },
    /// A valid review waived a required check with a typed reason
    /// ([`super::wizard::Effect::FlagCapRung3`], 2026-10-14): it counts,
    /// capped at rung 3. `waived` are the answers as written, each
    /// `"<question> = <option>: <reason>"`.
    RungCappedByWaiver { review: String, waived: Vec<String> },
}

impl FunctionFlag {
    pub fn kind(&self) -> FlagKind {
        match self {
            Self::NewReachingTests { .. } => FlagKind::NewReachingTest,
            Self::DuplicateCode { .. } => FlagKind::DuplicateCode,
            Self::ImplausibleSignedAt { .. } => FlagKind::ImplausibleSigningTime,
            Self::IndependentVvNotCounted { .. } => FlagKind::IndependentVvNotCounted,
            Self::Rung4AxesNotRecorded { .. } => FlagKind::Rung4AxesNotRecorded,
            Self::RungCappedByWaiver { .. } => FlagKind::RungCappedByWaiver,
        }
    }
}

/// A test function that started reaching a reviewed function after its
/// review (an engine output, for the queue and for the test's own review).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct NewReachingTest {
    pub test: String,
    pub function: String,
    pub review: String,
}

impl StampState {
    pub fn kind(&self) -> StateKind {
        match self {
            Self::Valid => StateKind::Valid,
            Self::DirectlyStale(_) => StateKind::DirectlyStale,
            Self::DocChanged => StateKind::DocChanged,
            Self::InheritedStale { .. } => StateKind::InheritedStale,
            Self::Moved { .. } => StateKind::Moved,
            Self::Deleted => StateKind::Deleted,
            Self::New => StateKind::New,
            Self::NeedsFixOpen { .. } => StateKind::NeedsFixOpen,
            Self::Fixed { .. } => StateKind::Fixed,
            Self::Unverified(_) => StateKind::Unverified,
            Self::OutsideScope => StateKind::OutsideScope,
            Self::Unreadable { .. } => StateKind::Unreadable,
            Self::PendingWorkspaceTest { .. } => StateKind::PendingWorkspaceTest,
            Self::Invalid(_) => StateKind::Invalid,
            Self::AwaitingTrustedReviewer { .. } => StateKind::AwaitingTrustedReviewer,
            Self::Tentative { .. } => StateKind::Tentative,
        }
    }
}

/// When no review is valid, the function shows the first of these its
/// reviews have.
pub const AGGREGATE_ORDER: [StateKind; 13] = [
    StateKind::Tentative,
    StateKind::AwaitingTrustedReviewer,
    StateKind::DirectlyStale,
    StateKind::InheritedStale,
    StateKind::Moved,
    StateKind::DocChanged,
    StateKind::PendingWorkspaceTest,
    StateKind::Unverified,
    StateKind::Invalid,
    StateKind::OutsideScope,
    StateKind::Deleted,
    StateKind::Unreadable,
    StateKind::New,
];

/// One review, judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewReport {
    pub by: String,
    /// The `review.md` artifact id (`None` for an unreadable entry).
    pub artifact: Option<String>,
    pub date: Option<String>,
    pub state: StampState,
    /// The rung recorded (3 or 4); it counts only when it equals the
    /// derived rung (else the state is invalid).
    pub rung: Option<u8>,
    /// The reviewer's qualification labels, shown beside the stamp
    /// (self-declared ones say so).
    pub qualifications: Vec<String>,
    /// The wizard says the reviewer is independent of the code
    /// `independence = "someone_else"`): one of rung 5's conditions
    /// ([`super::ivv`]).
    pub independent: bool,
    /// Why this review is not a hand-written V&V case (empty: it derives
    /// rung 4); rung 5's first condition ([`super::ivv::vv_case_problems`]).
    pub vv_case: Vec<VvCaseProblem>,
    /// The separation attestation the review names, if any (GitHub #809).
    pub separation_attestation: Option<String>,
    /// The stamp's `signed_at` as written (`None` when the stamp
    /// carries none, or on an unreadable entry). Added 2026-10-10 (#770): it orders two reviews of
    /// the same date when both carry it ([`super::ivv::earliest_first`]).
    pub signed_at: Option<String>,
    /// The answers claim a hand-written validation case and do not answer
    /// the questions of rung 4's two axes (GitHub #855): a review written
    /// before those questions existed. It keeps its rung and is flagged.
    pub rung4_axes_unrecorded: bool,
    /// The checks the review waived with a typed reason (`flag_cap_rung3`,
    /// 2026-10-14), each `"<question> = <answer as written>"`: the review is
    /// capped at rung 3 and flagged.
    pub waived: Vec<String>,
    /// The stamp's carry-forward, when its key moved (GitHub #838, #1018).
    pub carried_forward: Option<CarriedForward>,
    /// Whether #783's reviewed-commit timing check ran (GitHub #1018).
    pub reviewed_commit_timing: ReviewedCommitTiming,
    /// The reviewer was marked novice for this function on the stamp's
    /// date (GitHub #1019); set on stamps that would be valid.
    pub novice: bool,
}

/// One function, judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionReport {
    pub id: String,
    /// Where it is now (`None` for a deleted function).
    pub location: Option<Location>,
    pub state: StampState,
    pub reviews: Vec<ReviewReport>,
    /// 3, 4 or 5 when valid.
    pub rung: Option<u8>,
    /// The standing "no test reaches this function" flag.
    pub untested: bool,
    /// Workspace callees whose own state does not count (bottom-up).
    pub blocked_by: Vec<String>,
    /// Flags that never void a stamp ([`FunctionFlag`]).
    pub flags: Vec<FunctionFlag>,
    /// Rung 5, IV&V (GitHub #809): the review that gives it, if any, and
    /// every valid review with the reasons it does not ([`super::ivv`]).
    pub independent_vv: IndependentVv,
}

/// Where a deleted function's history row goes (#739 D6).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum HistoryPlacement {
    /// The folder still exists: its `review.md` deleted-functions table.
    FolderReviewMd { dir: String },
    /// The folder is gone, the crate is not: the crate root `kovan.toml`.
    CrateIndex { krate: String, dir: String, deleted_folder: String },
    /// The crate is gone: `kovan_root.toml`.
    WorkspaceRoot { krate: String, dir: String },
}

/// A deleted function's history row and where it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    pub placement: HistoryPlacement,
    pub row: DeletedFunction,
}

/// A review id matched back to a current function by hash.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct IdMatch {
    pub review_function: String,
    pub current_id: String,
}

/// An unreadable entry that names no current function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanUnreadable {
    pub dir: String,
    pub heading: String,
    pub line: usize,
    pub message: String,
}

/// The engine's result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Evaluation {
    /// Every current function, by current id.
    pub functions: BTreeMap<String, FunctionReport>,
    /// Functions whose reviews remain but which are gone.
    pub deleted: Vec<FunctionReport>,
    pub history: Vec<HistoryRow>,
    pub id_matches: Vec<IdMatch>,
    pub orphan_unreadable: Vec<OrphanUnreadable>,
    /// Every upstream tag label with its check; informational only, the
    /// commit pin is what counts.
    pub upstream_tags: Vec<UpstreamTagReport>,
    /// Key-history entries that were committed before and are now gone or
    /// changed: loud warnings (append-only check against git).
    pub history_warnings: Vec<HistoryWarning>,
    /// Tests that started reaching a reviewed function after its review.
    pub new_reaching_tests: Vec<NewReachingTest>,
    /// Organisation records and separation attestations that do not
    /// verify, whether or not a review relies on them (GitHub #809;
    /// [`super::ivv::record_warnings`]).
    pub ivv_warnings: Vec<RecordWarning>,
}

/// A breach of the append-only key history (#762 follow-up, 2026-10-07):
/// the file alone cannot show that its LAST entry was deleted, so the
/// previous committed `kovan_root.toml` is compared. Loud; it does not by
/// itself change a stamp's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryWarning {
    /// A reviewer committed before is gone.
    ReviewerRemoved { reviewer: String },
    /// A key committed before is gone.
    KeyRemoved { reviewer: String, key: String },
    /// History entry `index` (0-based) of the key is gone.
    EntryRemoved { reviewer: String, key: String, index: usize },
    /// History entry `index` was changed.
    EntryChanged { reviewer: String, key: String, index: usize },
    /// Entry `index` of an append-only organisation or attestation list
    /// (GitHub #809) is gone.
    RecordRemoved { list: RecordList, index: usize },
    /// Entry `index` of such a list was changed.
    RecordChanged { list: RecordList, index: usize },
}

/// Append-only check of one list: every entry before must be there now,
/// unchanged, at the same position.
fn records_append_only<T: PartialEq>(
    previous: &[T],
    current: &[T],
    list: impl Fn() -> RecordList,
    out: &mut Vec<HistoryWarning>,
) {
    for (index, e) in previous.iter().enumerate() {
        match current.get(index) {
            None => out.push(HistoryWarning::RecordRemoved { list: list(), index }),
            Some(c) if c != e => out.push(HistoryWarning::RecordChanged { list: list(), index }),
            Some(_) => {}
        }
    }
}

/// Compare the previous committed root with the current one: every
/// reviewer, key and key-history entry present before must be present now,
/// unchanged, at the same position (appending is the only change allowed).
/// The same holds for the organisation records and separation attestations
/// (GitHub #809).
pub fn history_append_only(previous: &ReviewRoot, current: &ReviewRoot) -> Vec<HistoryWarning> {
    let mut out = Vec::new();
    let devs = |r: &ReviewRoot| {
        r.code_review.as_ref().map(|c| c.developing_organisation.clone()).unwrap_or_default()
    };
    records_append_only(&devs(previous), &devs(current), || RecordList::DevelopingOrganisation, &mut out);
    let roster = |r: &ReviewRoot| r.code_review.as_ref().map(|c| c.roster_events.clone()).unwrap_or_default();
    records_append_only(&roster(previous), &roster(current), || RecordList::RosterEvent, &mut out);
    let retired = |r: &ReviewRoot| r.code_review.as_ref().map(|c| c.organisation_retirements.clone()).unwrap_or_default();
    records_append_only(&retired(previous), &retired(current), || RecordList::OrganisationRetirement, &mut out);
    for pr in &previous.reviewers {
        let Some(cr) = current.reviewer(&pr.id) else {
            out.push(HistoryWarning::ReviewerRemoved { reviewer: pr.id.clone() });
            continue;
        };
        let reviewer = || pr.id.clone();
        records_append_only(&pr.organisations, &cr.organisations, || RecordList::ReviewerOrganisation { reviewer: reviewer() }, &mut out);
        records_append_only(&pr.separations, &cr.separations, || RecordList::SeparationAttestation { reviewer: reviewer() }, &mut out);
        for pk in &pr.keys {
            let Some(ck) = cr.keys.iter().find(|k| k.id == pk.id) else {
                out.push(HistoryWarning::KeyRemoved { reviewer: pr.id.clone(), key: pk.id.clone() });
                continue;
            };
            for (i, e) in pk.history.iter().enumerate() {
                let (reviewer, key) = (pr.id.clone(), pk.id.clone());
                match ck.history.get(i) {
                    None => out.push(HistoryWarning::EntryRemoved { reviewer, key, index: i }),
                    Some(c) if c != e => out.push(HistoryWarning::EntryChanged { reviewer, key, index: i }),
                    Some(_) => {}
                }
            }
        }
    }
    out
}

impl Evaluation {
    /// Moves awaiting acknowledge, grouped by (from folder, to folder), for
    /// a one-click batch acknowledge of a moved file or folder.
    pub fn move_batches(&self) -> BTreeMap<(String, String), Vec<String>> {
        let mut out: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for f in self.functions.values() {
            for r in &f.reviews {
                if let StampState::Moved { from, to, .. } = &r.state {
                    let from_dir = from.as_ref().map(|l| parent(&l.file)).unwrap_or_default();
                    out.entry((from_dir, parent(&to.file)))
                        .or_default()
                        .push(f.id.clone());
                }
            }
        }
        for v in out.values_mut() {
            v.sort();
            v.dedup();
        }
        out
    }
}

fn parent(file: &str) -> String {
    file.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default()
}

/// A current function and the folder it is in.
struct Current<'i> {
    index: &'i FolderIndex,
    file: String,
    f: &'i FunctionIndex,
}

impl Current<'_> {
    fn location(&self) -> Location {
        Location {
            file: self.index.file_path(&self.file),
            qual: self.f.qual.clone(),
        }
    }
}

/// The reaching-test verdict of `f` from its folder's `test_run`: #766's
/// [`reach_verdict`], unless a run exists and `f`'s hash at the run's commit
/// is not its hash now.
///
/// A run at another lock speaks for `krate` when its dependency closure is
/// the same in both (#1048, [`same_deps`]).
pub fn test_verdict(krate: &str, f: &FunctionIndex, run: Option<&TestRun>, git: &GitFacts) -> TestVerdict {
    let current = match run {
        Some(r) if same_deps(krate, &r.cargo_lock, git) => r.cargo_lock.as_str(),
        _ => git.cargo_lock.as_str(),
    };
    let v = reach_verdict(&f.reached_by, run, current);
    match v {
        ReachVerdict::NoReachingTests | ReachVerdict::Pending(_) => TestVerdict::Reach(v),
        _ if !unchanged_since_run(f, git) => TestVerdict::ChangedSinceRun,
        _ => TestVerdict::Reach(v),
    }
}

/// Whether `krate` resolves the same dependencies at the `recorded` lock as
/// at the current one (#1048): the same lock, or both locks' fingerprints
/// known and `krate`'s equal. Anything unknown is "not the same", so this
/// only ever relaxes a pending state that is provably unneeded.
pub fn same_deps(krate: &str, recorded: &str, git: &GitFacts) -> bool {
    if recorded == git.cargo_lock {
        return true;
    }
    let fp = |lock: &str| git.lock_fingerprints.get(lock).and_then(|m| m.get(krate));
    matches!((fp(recorded), fp(&git.cargo_lock)), (Some(a), Some(b)) if a == b)
}

fn unchanged_since_run(f: &FunctionIndex, git: &GitFacts) -> bool {
    git.hashes_at_test_run.get(&f.id) == Some(&f.hash)
}

fn authenticity(
    r: &ReviewEntry,
    git: &GitFacts,
    registry: &Registry,
    policy: SignaturePolicy,
) -> Option<Denial> {
    authenticity_git(r, git, registry)
        .map(Denial::Unverified)
        .or_else(|| (policy == SignaturePolicy::Enforce).then(|| signature(r, registry)).flatten())
}

/// The #762 signature check, mapped onto the engine's states.
fn signature(r: &ReviewEntry, registry: &Registry) -> Option<Denial> {
    match verify_review(r, registry) {
        SignatureCheck::Verified(_) => None,
        SignatureCheck::Unverified(why) => Some(match why {
            SigReason::OutsideScope { .. } => Denial::OutsideScope,
            SigReason::Revoked { .. } => Denial::Unverified(UnverifiedReason::Revoked),
            SigReason::Compromised { .. } => Denial::Unverified(UnverifiedReason::Compromised),
            SigReason::UnknownReviewer(_) => Denial::Unverified(UnverifiedReason::UnknownReviewer),
            other => Denial::Unverified(UnverifiedReason::Signature(other)),
        }),
    }
}

/// Git facts, then the reviewer's state, read only through the #762
/// [`Registry`] (registered, and not revoked or compromised at the stamp's
/// date).
fn authenticity_git(r: &ReviewEntry, git: &GitFacts, registry: &Registry) -> Option<UnverifiedReason> {
    let b = &r.review;
    let key = ReviewKey {
        function: r.function_id(),
        by: b.by.clone(),
    };
    let Some(facts) = git.stamps.get(&key) else {
        return Some(if git.publish_records.contains_key(&key) {
            UnverifiedReason::PublishRecordNotChecked
        } else {
            UnverifiedReason::NoGitFacts
        });
    };
    let Some(added) = &facts.added_in else {
        return Some(UnverifiedReason::NotCommitted);
    };
    // Before the trailer check (GitHub #838): after a squash the stamp is
    // "added in" the squash commit, whose message is not the stamp commit's,
    // so its trailer says nothing about who stamped. Either way the review
    // is unverified; only the reason differs.
    if !added.certified_in_history {
        return Some(UnverifiedReason::CertifiedCommitNotInHistory);
    }
    // Carried forward (#838, #1018; module doc, rule 2).
    let carried = facts.carried_forward.as_ref();
    if added.agent_trailer && !carried.is_some_and(|c| c.stamp_arrived_in_hop) {
        return Some(UnverifiedReason::AgentTrailer);
    }
    if !added.after_certified && carried.is_none() {
        return Some(UnverifiedReason::NotAfterCertifiedCommit);
    }
    if facts.hash_at_commit.as_deref() != Some(b.hash.as_str()) {
        return Some(UnverifiedReason::HashMismatchAtCommit {
            at_commit: facts.hash_at_commit.clone(),
        });
    }
    let Some(reviewer) = registry.reviewer(&b.by) else {
        return Some(UnverifiedReason::UnknownReviewer);
    };
    if let Some(cut) = reviewer.revocation.as_ref().and_then(|v| v.cutoff(&b.date)) {
        return Some(match cut {
            SigReason::Compromised { .. } => UnverifiedReason::Compromised,
            _ => UnverifiedReason::Revoked,
        });
    }
    None
}

/// Judge every review and function (module doc). Pure and deterministic.
///
/// `indexes` may hold the indexes or shared pointers to them
/// (`Arc<FolderIndex>`, what desktop kovan's workspace cache keeps; GitHub
/// #2060): any `Borrow<FolderIndex>`, so no caller copies them to call this.
pub fn evaluate<I: core::borrow::Borrow<FolderIndex>>(
    reviews: &[FolderReviews],
    indexes: &[I],
    root: &ReviewRoot,
    git: &GitFacts,
    concepts: &ConceptAreas,
    policy: SignaturePolicy,
) -> Evaluation {
    let mut current: BTreeMap<&str, Current> = BTreeMap::new();
    for idx in indexes {
        let idx: &FolderIndex = idx.borrow();
        for (file, f) in idx.functions() {
            current.insert(
                f.id.as_str(),
                Current {
                    index: idx,
                    file: file.to_string(),
                    f,
                },
            );
        }
    }
    let claimed: BTreeSet<String> = reviews
        .iter()
        .flat_map(|fr| fr.doc.reviews().map(|r| r.function_id()))
        .filter(|f| current.contains_key(f.as_str()))
        .collect();

    let registry = Registry::build(root);
    let mut ev = Evaluation::default();
    let mut per_fn: BTreeMap<String, Vec<ReviewReport>> = BTreeMap::new();
    let mut deleted: BTreeMap<String, (Vec<ReviewReport>, &FolderReviews, Vec<&ReviewEntry>)> =
        BTreeMap::new();
    let mut flags: BTreeMap<String, Vec<FunctionFlag>> = BTreeMap::new();

    for fr in reviews {
        for r in fr.doc.reviews() {
            let b = &r.review;
            let fid = r.function_id();
            let mut report = ReviewReport {
                by: b.by.clone(),
                artifact: Some(r.kovan.id.clone()),
                date: Some(b.date.clone()),
                state: StampState::Valid,
                rung: Some(b.rung),
                qualifications: qualification_labels(root, &b.by),
                independent: stamp_gate(&b.checklist, Applicability::default()).independent,
                rung4_axes_unrecorded: !stamp_gate(&b.checklist, Applicability::default()).rung4_unanswered.is_empty(),
                waived: stamp_gate(&b.checklist, Applicability::default())
                    .rung_capped
                    .iter()
                    .map(|c| format!("{} = {}", c.question, b.checklist.get(&c.question).map(String::as_str).unwrap_or(&c.option)))
                    .collect(),
                vv_case: Vec::new(),
                separation_attestation: b.separation_attestation.clone(),
                signed_at: b.signed_at.clone(),
                carried_forward: None,
                reviewed_commit_timing: ReviewedCommitTiming::NotLookedUp,
                novice: false,
            };
            let is_port = fr.doc.upstream().is_some_and(|u| u.is_port);
            // 1. Find the function.
            let (cur, mut candidates, matched) = match current.get(fid.as_str()) {
                Some(c) => (Some(c), Vec::new(), false),
                None => {
                    let cands: Vec<&Current> = current
                        .values()
                        .filter(|c| c.f.hash == b.hash && !claimed.contains(&c.f.id))
                        .collect();
                    match cands.len() {
                        0 => (None, Vec::new(), false),
                        1 => (Some(cands[0]), Vec::new(), true),
                        _ => (
                            Some(cands[0]),
                            cands.iter().map(|c| c.f.id.clone()).collect(),
                            true,
                        ),
                    }
                }
            };
            let Some(cur) = cur else {
                report.state = StampState::Deleted;
                let e = deleted
                    .entry(fid.clone())
                    .or_insert_with(|| (Vec::new(), fr, Vec::new()));
                e.0.push(report);
                e.2.push(r);
                continue;
            };
            if matched && candidates.is_empty() {
                ev.id_matches.push(IdMatch {
                    review_function: fid.clone(),
                    current_id: cur.f.id.clone(),
                });
            }
            candidates.sort();
            // Identical copies: the review shows on every candidate, each
            // flagged as duplicate code (maintainer on #765, 2026-10-07).
            let targets: Vec<&Current> = if candidates.is_empty() {
                vec![cur]
            } else {
                candidates.iter().filter_map(|c| current.get(c.as_str())).collect()
            };
            let stamp_facts = git.stamps.get(&ReviewKey { function: fid.clone(), by: b.by.clone() });
            report.carried_forward = stamp_facts.and_then(|f| f.carried_forward.clone());
            report.reviewed_commit_timing = match stamp_facts {
                Some(f) if f.reviewed_commit_time.is_some() => ReviewedCommitTiming::Checked,
                Some(f) if f.carried_forward.is_some() => ReviewedCommitTiming::NotCheckableSquashed,
                _ => ReviewedCommitTiming::NotLookedUp,
            };
            let at_review = stamp_facts.and_then(|f| f.tests_at_review.as_ref());
            // Once per review (#2061: it was worked out here and again in
            // `judge`).
            let tests_by = at_review.map(TestsAtReview::authorship).unwrap_or_default();
            report.vv_case = super::ivv::vv_case_problems(&b.checklist, tests_by);
            // #783: flags only, judged once per review.
            let timing = plausibility(
                b.signed_at.as_deref(),
                &b.date,
                stamp_facts.and_then(|f| f.reviewed_commit_time),
                stamp_facts.and_then(|f| f.added_in.as_ref()).and_then(|a| a.committer_time),
            );
            for t in targets {
                let here = t.location();
                let tests = test_verdict(&t.index.krate, t.f, t.index.test_run.as_ref(), git);
                let mut rep = report.clone();
                rep.state = judge(r, t, &here, &candidates, matched, tests, tests_by, &current, git, &registry, policy, is_port);
                if !candidates.is_empty() {
                    flags.entry(t.f.id.clone()).or_default().push(FunctionFlag::DuplicateCode {
                        copies: candidates.iter().filter(|c| **c != t.f.id).cloned().collect(),
                    });
                }
                if !timing.is_empty() {
                    flags.entry(t.f.id.clone()).or_default().push(FunctionFlag::ImplausibleSignedAt {
                        review: r.kovan.id.clone(),
                        problems: timing.clone(),
                    });
                }
                if let Some(at) = at_review {
                    let before: BTreeSet<&String> = at.reached_by.iter().collect();
                    let new: Vec<String> = t
                        .f
                        .reached_by
                        .iter()
                        .filter(|x| !before.contains(x))
                        .cloned()
                        .collect();
                    if !new.is_empty() {
                        for test in &new {
                            ev.new_reaching_tests.push(NewReachingTest {
                                test: test.clone(),
                                function: t.f.id.clone(),
                                review: r.kovan.id.clone(),
                            });
                        }
                        flags.entry(t.f.id.clone()).or_default().push(FunctionFlag::NewReachingTests {
                            review: r.kovan.id.clone(),
                            tests: new,
                        });
                    }
                }
                per_fn.entry(t.f.id.clone()).or_default().push(rep);
            }
        }
        // Unreadable entries are no review; attach them where they point.
        for u in &fr.doc.unreadable {
            let target = u.function.as_deref().and_then(|f| {
                if current.contains_key(f) {
                    Some(f.to_string())
                } else {
                    // A path (`file.rs::item`) or a first-version `code:` link.
                    let loc = CodeTarget::parse(f)
                        .map(|t| (t.file, t.item))
                        .or_else(|| f.split_once(".rs::").map(|(a, b)| (format!("{a}.rs"), b.to_string())));
                    loc.and_then(|(file, item)| {
                        current
                            .values()
                            .find(|c| c.location().file == file && c.f.qual == item)
                            .map(|c| c.f.id.clone())
                    })
                }
            });
            match target {
                Some(id) => per_fn.entry(id).or_default().push(ReviewReport {
                    by: u.by.clone().unwrap_or_default(),
                    artifact: None,
                    date: None,
                    state: StampState::Unreadable {
                        message: u.message.clone(),
                    },
                    rung: None,
                    qualifications: Vec::new(),
                    independent: false,
                    vv_case: Vec::new(),
                    separation_attestation: None,
                    signed_at: None,
                    rung4_axes_unrecorded: false,
                    waived: Vec::new(),
                    carried_forward: None,
                    reviewed_commit_timing: ReviewedCommitTiming::NotLookedUp,
                    novice: false,
                }),
                None => ev.orphan_unreadable.push(OrphanUnreadable {
                    dir: fr.dir.clone(),
                    heading: u.heading.clone(),
                    line: u.line,
                    message: u.message.clone(),
                }),
            }
        }
    }

    // Open needs-fix notes, by current function id.
    let mut fixes: BTreeMap<String, StampState> = BTreeMap::new();
    for fr in reviews {
        for n in fr.doc.needs_fixes() {
            let b = &n.needs_fix;
            if b.status != FixStatus::Open {
                continue;
            }
            let nid = n.function_id();
            let id = ev
                .id_matches
                .iter()
                .find(|m| m.review_function == nid)
                .map(|m| m.current_id.clone())
                .unwrap_or(nid);
            let Some(cur) = current.get(id.as_str()) else {
                continue;
            };
            let st = if cur.f.hash == b.hash {
                StampState::NeedsFixOpen {
                    entry: n.kovan.id.clone(),
                    note: b.note.clone(),
                }
            } else {
                StampState::Fixed {
                    entry: n.kovan.id.clone(),
                    note: b.note.clone(),
                }
            };
            // An open needs-fix on unchanged code outranks a fixed one.
            let keep = matches!(fixes.get(&id), Some(StampState::NeedsFixOpen { .. }));
            if !keep {
                fixes.insert(id, st);
            }
        }
    }

    for (id, cur) in &current {
        let mut reviews = per_fn.remove(*id).unwrap_or_default();
        reviews.sort_by(|a, b| (&a.by, &a.artifact).cmp(&(&b.by, &b.artifact)));
        second_sign_off(&mut reviews, &registry, &cur.location().file);
        let no_authors = BTreeSet::new();
        let authors = git.code_authors.get(*id).unwrap_or(&no_authors);
        let ivv = judge_function(id, &cur.index.krate, &reviews, authors, root, &registry, concepts, policy);
        let rung = function_rung(&reviews, &ivv);
        let mut fn_flags = flags.remove(*id).unwrap_or_default();
        for r in &reviews {
            if r.rung4_axes_unrecorded && r.rung == Some(4) && r.state.kind().counts() {
                fn_flags.push(FunctionFlag::Rung4AxesNotRecorded {
                    review: r.artifact.clone().unwrap_or_default(),
                });
            }
            if !r.waived.is_empty() && r.state.kind().counts() {
                fn_flags.push(FunctionFlag::RungCappedByWaiver {
                    review: r.artifact.clone().unwrap_or_default(),
                    waived: r.waived.clone(),
                });
            }
        }
        for c in &ivv.candidates {
            if c.attestation.is_some() && !c.misses.is_empty() {
                fn_flags.push(FunctionFlag::IndependentVvNotCounted {
                    review: c.review.clone().unwrap_or_default(),
                    misses: c.misses.clone(),
                });
            }
        }
        let state = match fixes.remove(*id) {
            Some(s) => s,
            None => aggregate(&reviews),
        };
        ev.functions.insert(
            id.to_string(),
            FunctionReport {
                id: id.to_string(),
                location: Some(cur.location()),
                rung: if state.kind().counts() { rung } else { None },
                state,
                reviews,
                untested: !cur.f.test && cur.f.reached_by.is_empty(),
                blocked_by: Vec::new(),
                flags: fn_flags,
                independent_vv: ivv,
            },
        );
    }
    tentative_stamps(&mut ev.functions, &current);
    // Bottom-up: callees whose state does not count.
    let counts: BTreeMap<String, bool> = ev
        .functions
        .iter()
        .map(|(k, v)| (k.clone(), v.state.kind().counts()))
        .collect();
    for (id, cur) in &current {
        // Callees and (#843) the types and constants it uses.
        let blocked: Vec<String> = cur
            .f
            .depends_on()
            .filter(|c| c.as_str() != *id && counts.get(*c) == Some(&false))
            .cloned()
            .collect();
        if let Some(f) = ev.functions.get_mut(*id) {
            f.blocked_by = blocked;
        }
    }

    for (function, (reports, fr, entries)) in deleted {
        let row = history_row(&function, &entries, git);
        ev.history.push(HistoryRow {
            placement: placement(fr, indexes),
            row,
        });
        ev.deleted.push(FunctionReport {
            id: function,
            location: None,
            state: StampState::Deleted,
            reviews: reports,
            rung: None,
            untested: false,
            blocked_by: Vec::new(),
            flags: Vec::new(),
            independent_vv: IndependentVv::default(),
        });
    }
    ev.upstream_tags = upstream_tags(reviews, git);
    ev.history_warnings = git
        .previous_root
        .as_ref()
        .map(|p| history_append_only(p, root))
        .unwrap_or_default();
    ev.ivv_warnings = record_warnings(root, &registry, policy);
    ev.id_matches.sort();
    ev.new_reaching_tests.sort();
    ev.new_reaching_tests.dedup();
    ev
}

fn upstream_tags(reviews: &[FolderReviews], git: &GitFacts) -> Vec<UpstreamTagReport> {
    let mut out = Vec::new();
    let mut push = |dir: &str, arch: Option<String>, repo: Option<&String>, tag: Option<&String>, commit: Option<&String>| {
        if let (Some(tag), Some(commit)) = (tag, commit) {
            let now = repo.and_then(|r| git.tag_commits.get(&(r.clone(), tag.clone())));
            out.push(UpstreamTagReport {
                dir: dir.to_string(),
                architecture: arch,
                repository: repo.cloned(),
                tag: tag.clone(),
                commit: commit.clone(),
                check: check_tag(commit, now.map(String::as_str)),
            });
        }
    };
    for fr in reviews {
        if let Some(u) = fr.doc.upstream() {
            push(&fr.dir, None, u.repository.as_ref(), u.tag.as_ref(), u.commit.as_ref());
        }
        for a in fr.doc.architectures() {
            let b = &a.architecture;
            if let Some(u) = &b.upstream {
                push(&fr.dir, Some(a.kovan.id.clone()), u.repository.as_ref(), b.upstream_tag.as_ref(), u.commit.as_ref());
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn judge(
    r: &ReviewEntry,
    cur: &Current,
    here: &Location,
    candidates: &[String],
    matched: bool,
    tests: TestVerdict,
    // Who wrote the tests at the review commit, worked out once by the
    // caller (#2061).
    tests_by: TestAuthorship,
    current: &BTreeMap<&str, Current>,
    git: &GitFacts,
    registry: &Registry,
    policy: SignaturePolicy,
    is_port: bool,
) -> StampState {
    let b = &r.review;
    // 2. Authenticity.
    match authenticity(r, git, registry, policy) {
        // #838, #1018: the anchor is gone with no carry-forward and the code
        // changed since: no record can exist for it and a re-anchor would be
        // refused, so it is what it is, changed since the review.
        Some(Denial::Unverified(UnverifiedReason::CertifiedCommitNotInHistory)) if cur.f.hash != b.hash => {
            return StampState::DirectlyStale(StaleWhy::CodeChanged {
                reviewed: b.hash.clone(),
                now: cur.f.hash.clone(),
            })
        }
        Some(Denial::Unverified(why)) => return StampState::Unverified(why),
        Some(Denial::OutsideScope) => return StampState::OutsideScope,
        None => {}
    }
    // 3. Scope, on the actual location (the registry's role and scope).
    // (As in force on the stamp's date, GitHub #1019.)
    if let Some(rv) = registry.reviewer(&b.by) {
        if !rv.may_stamp(&b.date, &here.file) {
            return StampState::OutsideScope;
        }
    }
    // 3b. The derived rung (Leak Before Break): a recorded rung that the
    // answers and git do not give is invalid, shown and never counted.
    // The gate and the rung are judged as of the review commit.
    let ctx = Applicability {
        is_port,
        physical_interface: b.checklist.contains_key("units_documented"),
        is_test: cur.f.test,
        tests: tests_by,
        shape: cur.f.shape,
        hand_written_vv: false,
    };
    let gate = stamp_gate(&b.checklist, ctx);
    if !gate.stampable() {
        return StampState::Invalid(InvalidReason::GateBlocked(gate.blocked_by));
    }
    let derived = gate.rung.as_u8();
    if b.rung != derived {
        return StampState::Invalid(InvalidReason::RungMismatch {
            recorded: b.rung,
            derived,
            tests: tests_by,
        });
    }
    // 4. Own code.
    if cur.f.hash != b.hash {
        return StampState::DirectlyStale(StaleWhy::CodeChanged {
            reviewed: b.hash.clone(),
            now: cur.f.hash.clone(),
        });
    }
    // The types and constants a review recorded (#843) are compared by
    // hash at step 6, not here: a review written before items were indexed
    // records none and keeps its state.
    let recorded: BTreeSet<&String> = b.callees.keys().filter(|k| !cur.f.uses.contains(*k)).collect();
    let now: BTreeSet<&String> = cur.f.callees.iter().collect();
    if recorded != now {
        return StampState::DirectlyStale(StaleWhy::CalleesResolveDifferently {
            added: now.difference(&recorded).map(|s| (*s).clone()).collect(),
            removed: recorded.difference(&now).map(|s| (*s).clone()).collect(),
        });
    }
    // 5. Location.
    let reviewed_at = r.path().and_then(|p| {
        p.split_once(".rs::").map(|(f, q)| Location {
            file: format!("{f}.rs"),
            qual: q.to_string(),
        })
    });
    let elsewhere = reviewed_at
        .as_ref()
        .is_some_and(|l| l.file != here.file || l.qual != here.qual);
    if matched || elsewhere || !candidates.is_empty() {
        return StampState::Moved {
            from: reviewed_at,
            to: here.clone(),
            tests,
            candidates: candidates.to_vec(),
        };
    }
    // 6. Callees (one level).
    let changed: Vec<String> = b
        .callees
        .iter()
        .filter(|(id, h)| current.get(id.as_str()).map(|c| &c.f.hash) != Some(*h))
        .map(|(id, _)| id.clone())
        .collect();
    if !changed.is_empty() {
        let blocked = !tests.allows_reconfirm();
        return StampState::InheritedStale {
            cause: InheritedCause::Callees(changed),
            tests,
            blocked,
        };
    }
    // 7. Doc.
    if cur.f.doc_hash != b.doc_hash {
        return StampState::DocChanged;
    }
    // 8. Cargo.lock: only a change in this crate's dependency closure
    // (#1048).
    if let Some(lock) = &b.cargo_lock {
        if !same_deps(&cur.index.krate, lock, git) {
            return match tests {
                TestVerdict::Reach(ReachVerdict::Failed { .. }) => StampState::InheritedStale {
                    cause: InheritedCause::LockTestFailed,
                    tests,
                    blocked: true,
                },
                _ if full_run_at_current_lock(&cur.index.krate, cur.index.test_run.as_ref(), git)
                    && unchanged_since_run(cur.f, git) =>
                {
                    StampState::Valid
                }
                // A targeted run of the pending stamps' reaching tests
                // (GitHub #1052) speaks for the function only when it ran
                // every one of them.
                _ => match targeted_verdict(&cur.index.krate, cur.f, cur.index.targeted_run.as_ref(), git) {
                    Some(ReachVerdict::Passed { .. }) => StampState::Valid,
                    Some(v @ ReachVerdict::Failed { .. }) => StampState::InheritedStale {
                        cause: InheritedCause::LockTestFailed,
                        tests: TestVerdict::Reach(v),
                        blocked: true,
                    },
                    _ => StampState::PendingWorkspaceTest {
                        reviewed_lock: lock.clone(),
                        current_lock: git.cargo_lock.clone(),
                    },
                },
            };
        }
    }
    StampState::Valid
}

/// The novice rule (GitHub #1019; maintainer: "People need to earn their
/// trust"): mark each would-be-valid stamp whose reviewer was a novice for
/// `file` on its date; when no valid stamp is by a trusted reviewer or a
/// maintainer, each novice stamp becomes
/// [`StampState::AwaitingTrustedReviewer`]. With a trusted one beside it
/// the novice's stamp stays valid (co-signed). No novice mark anywhere:
/// nothing changes.
fn second_sign_off(reviews: &mut [ReviewReport], registry: &Registry, file: &str) {
    for r in reviews.iter_mut().filter(|r| r.state.kind() == StateKind::Valid) {
        let date = r.date.clone().unwrap_or_default();
        r.novice = registry.reviewer(&r.by).is_some_and(|t| t.novice_at(&date, file));
    }
    let trusted = reviews.iter().any(|r| r.state.kind() == StateKind::Valid && !r.novice);
    if trusted {
        return;
    }
    for r in reviews.iter_mut().filter(|r| r.novice && r.state.kind() == StateKind::Valid) {
        r.state = StampState::AwaitingTrustedReviewer { novice: r.by.clone() };
    }
}

/// Tentative stamps (GitHub #1106, maintainer 2026-11-01: "stamps don't
/// become valid until everything underneath is stamped"). Over the
/// workspace's dependency graph (callees, and the types and constants used,
/// [`FunctionIndex::depends_on`]; ids not in the workspace are ignored),
/// one recursion group (strongly connected component) at a time, callees'
/// groups first: a group counts when every member is valid and every
/// dependency outside the group is settled: valid, or pending only a
/// workspace test (a pending callee does not hold its caller, maintainer
/// 2026-10-29, as in the review bar's `Review::holds`). A tentative one is
/// not settled. Each valid member of a group that
/// does not becomes [`StampState::Tentative`], with its rung cleared, and
/// so do its valid reviews. A callee left tentative does not count, so the
/// wait carries up to every caller.
fn tentative_stamps(functions: &mut BTreeMap<String, FunctionReport>, current: &BTreeMap<&str, Current>) {
    let deps: BTreeMap<&str, Vec<&str>> = current
        .iter()
        .map(|(id, cur)| {
            let mut d: Vec<&str> = cur
                .f
                .depends_on()
                .map(String::as_str)
                .filter(|c| c != id && current.contains_key(c))
                .collect();
            d.sort();
            d.dedup();
            (*id, d)
        })
        .collect();
    let mut counts: BTreeMap<String, bool> = functions
        .iter()
        .map(|(k, v)| {
            let kind = v.state.kind();
            (k.clone(), kind.counts() || kind == StateKind::PendingWorkspaceTest)
        })
        .collect();
    let counted = |counts: &BTreeMap<String, bool>, id: &str| counts.get(id).copied().unwrap_or(false);
    for group in recursion_groups(&deps) {
        let members: BTreeSet<&str> = group.iter().copied().collect();
        let waiting: Vec<(&str, Vec<String>)> = group
            .iter()
            .map(|m| {
                let mut w: Vec<String> = deps[m]
                    .iter()
                    .filter(|d| !counted(&counts, d))
                    .map(|d| d.to_string())
                    .collect();
                // A partner short of valid holds the whole group.
                w.extend(
                    members
                        .iter()
                        .filter(|p| *p != m && !deps[m].contains(p) && !counted(&counts, p))
                        .map(|p| p.to_string()),
                );
                w.sort();
                (*m, w)
            })
            .collect();
        let held: Vec<String> = waiting
            .iter()
            .filter(|(m, w)| !w.is_empty() || !counted(&counts, m))
            .map(|(m, _)| m.to_string())
            .collect();
        if held.is_empty() {
            continue;
        }
        for (m, mut w) in waiting {
            // Only a valid stamp becomes tentative; a pending one stays as
            // it is.
            if !functions.get(m).is_some_and(|f| f.state.kind().counts()) {
                counts.insert(m.to_string(), false);
                continue;
            }
            // Nothing of its own: it waits on the partners that are held.
            if w.is_empty() {
                w = held.iter().filter(|p| p.as_str() != m).cloned().collect();
            }
            let state = StampState::Tentative { waiting_on: w };
            if let Some(f) = functions.get_mut(m) {
                for r in f.reviews.iter_mut().filter(|r| r.state.kind().counts()) {
                    r.state = state.clone();
                }
                f.state = state;
                f.rung = None;
            }
            counts.insert(m.to_string(), false);
        }
    }
}

/// The strongly connected components of `deps` (Tarjan's algorithm, run
/// iteratively), each a recursion group, in an order where every group
/// comes after the groups it depends on.
fn recursion_groups<'a>(deps: &BTreeMap<&'a str, Vec<&'a str>>) -> Vec<Vec<&'a str>> {
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    let mut low: BTreeMap<&str, usize> = BTreeMap::new();
    let mut on_stack: BTreeSet<&str> = BTreeSet::new();
    let mut stack: Vec<&str> = Vec::new();
    let mut groups = Vec::new();
    let mut next = 0;
    for &root in deps.keys() {
        if index.contains_key(root) {
            continue;
        }
        // (node, position of the next dependency to visit)
        let mut work: Vec<(&str, usize)> = vec![(root, 0)];
        index.insert(root, next);
        low.insert(root, next);
        next += 1;
        stack.push(root);
        on_stack.insert(root);
        while let Some((v, i)) = work.pop() {
            let ds = &deps[v];
            if let Some(&w) = ds.get(i) {
                work.push((v, i + 1));
                if !index.contains_key(w) {
                    index.insert(w, next);
                    low.insert(w, next);
                    next += 1;
                    stack.push(w);
                    on_stack.insert(w);
                    work.push((w, 0));
                } else if on_stack.contains(w) {
                    let lw = index[w].min(low[v]);
                    low.insert(v, lw);
                }
                continue;
            }
            if low[v] == index[v] {
                let mut g = Vec::new();
                while let Some(w) = stack.pop() {
                    on_stack.remove(w);
                    g.push(w);
                    if w == v {
                        break;
                    }
                }
                g.sort();
                groups.push(g);
            }
            if let Some(&(parent, _)) = work.last() {
                let lp = low[parent].min(low[v]);
                low.insert(parent, lp);
            }
        }
    }
    groups
}

fn full_run_at_current_lock(krate: &str, run: Option<&TestRun>, git: &GitFacts) -> bool {
    run.is_some_and(|r| r.suite == Suite::Full && same_deps(krate, &r.cargo_lock, git))
}

/// What a `[targeted_run]` (GitHub #1052) says about `f`, or `None` when
/// it cannot speak for it: no such run, not targeted, another `Cargo.lock`,
/// no reaching test, a reaching test not among its targets, or `f` changed
/// since the run's commit. Otherwise [`reach_verdict`] over that run.
///
/// "Another `Cargo.lock`" is per crate, as for `[test_run]` (#1048,
/// [`same_deps`]): a run at a lock where `krate`'s dependencies are the same.
pub fn targeted_verdict(krate: &str, f: &FunctionIndex, run: Option<&TestRun>, git: &GitFacts) -> Option<ReachVerdict> {
    let run = run.filter(|r| r.suite == Suite::Targeted && same_deps(krate, &r.cargo_lock, git))?;
    let covered = !f.reached_by.is_empty() && f.reached_by.iter().all(|t| run.targets.contains(t));
    let unchanged = git.hashes_at_targeted_run.get(&f.id) == Some(&f.hash);
    (covered && unchanged).then(|| reach_verdict(&f.reached_by, Some(run), &run.cargo_lock))
}

fn aggregate(reviews: &[ReviewReport]) -> StampState {
    if let Some(v) = reviews.iter().find(|r| r.state.kind() == StateKind::Valid) {
        return v.state.clone();
    }
    for k in AGGREGATE_ORDER {
        if let Some(r) = reviews.iter().find(|r| r.state.kind() == k) {
            return r.state.clone();
        }
    }
    StampState::New
}

fn qualification_labels(root: &ReviewRoot, by: &str) -> Vec<String> {
    root.reviewer(by)
        .map(|r| r.qualification.iter().map(|q| q.label()).collect())
        .unwrap_or_default()
}

/// The function's rung: 5 when [`super::ivv::judge_function`] found an
/// IV&V review, else the highest rung among its valid reviews.
/// ~~5 when a later valid review is by an independent, qualified,
/// non-author reviewer~~ **CORRECTED 2026-10-08** (#809, module doc).
fn function_rung(reviews: &[ReviewReport], ivv: &IndependentVv) -> Option<u8> {
    let valid = reviews.iter().filter(|r| r.state.kind() == StateKind::Valid);
    let best = valid.filter_map(|r| r.rung).max()?;
    Some(if ivv.passed.is_some() { 5 } else { best })
}

fn history_row(function: &str, entries: &[&ReviewEntry], git: &GitFacts) -> DeletedFunction {
    let latest = entries
        .iter()
        .max_by(|a, b| (&a.review.date, &a.review.commit).cmp(&(&b.review.date, &b.review.commit)));
    let path = latest
        .and_then(|r| r.path())
        .unwrap_or_else(|| function.to_string());
    let mut reviewers: Vec<String> = entries.iter().map(|r| r.review.by.clone()).collect();
    reviewers.sort();
    reviewers.dedup();
    DeletedFunction {
        function: function.to_string(),
        path,
        deleted_commit: git.deleted_in.get(function).cloned(),
        branch: None,
        last_review_commit: latest.map(|r| r.review.commit.clone()).unwrap_or_default(),
        reviewers,
    }
}

fn placement<I: core::borrow::Borrow<FolderIndex>>(fr: &FolderReviews, indexes: &[I]) -> HistoryPlacement {
    if indexes.iter().any(|i| i.borrow().dir == fr.dir) {
        return HistoryPlacement::FolderReviewMd { dir: fr.dir.clone() };
    }
    let crate_folders: Vec<&FolderIndex> = indexes.iter().map(|i| i.borrow()).filter(|i| i.krate == fr.krate).collect();
    let root = crate_folders
        .iter()
        .find(|i| i.crate_root)
        .or_else(|| crate_folders.iter().min_by_key(|i| i.dir.len()));
    match root {
        Some(i) => HistoryPlacement::CrateIndex {
            krate: fr.krate.clone(),
            dir: i.dir.clone(),
            deleted_folder: fr.dir.clone(),
        },
        None => HistoryPlacement::WorkspaceRoot {
            krate: fr.krate.clone(),
            dir: fr.dir.clone(),
        },
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "engine_ivv_tests.rs"]
mod ivv_tests;
