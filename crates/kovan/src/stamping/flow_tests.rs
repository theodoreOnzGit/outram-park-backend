//! Tests of the stamp dialog's state machine ([`super::flow`]) on the
//! throwaway git repository of [`super::tests`], with a temporary keystore
//! and a test passphrase. Nothing touches the real keystore, `~/.config/kovan`
//! or any `review.md` / `kovan_root.toml` of the real workspace.

use std::collections::BTreeMap;

use kovan_common::review::review_md::parse_review_md;
use kovan_common::review::signing::keystore::{generate, Keystore};
use kovan_common::review::signing::session::{KeySession, SessionClock, DEFAULT_AUTO_LOCK};
use kovan_common::review::state::StateKind;
use kovan_common::review::wizard::{Applicability, GateReason};

use super::flow::*;
use super::tests::{clean, founder_key, today, Repo, BY, DIR, LIB, PASS};
use super::*;

fn target(qual: &str) -> Target {
    Target {
        function: format!("{LIB}::{qual}"),
        name: qual.into(),
    }
}

fn context(answers: BTreeMap<String, String>) -> StampContext {
    StampContext {
        fn_id: "fn:00".into(),
        call_graph_id: format!("{LIB}::twice"),
        path: format!("{LIB}::twice"),
        review_md: format!("{DIR}/review.md"),
        applicability: Applicability::default(),
        answers,
        restamp: false,
        previous_comments: String::new(),
        hash: String::new(),
        tentative_on: Vec::new(),
            callees_from: None,
        no_concept: None,
        suggested_architecture: None,
        concept: None,
        concepts: Vec::new(),
    }
}

/// Replace the wizard's answers with `answers` (option and text), keeping
/// the context the flow prepared, and mark the function "no concept:
/// plumbing" (since 2026-10-10 a stamp needs a concept or a reason, #740
/// U3).
fn set_answers(f: &mut StampFlow, answers: &BTreeMap<String, String>) {
    let w = f.wizard.as_mut().expect("on the wizard");
    let ctx = StampContext {
        answers: answers.clone(),
        ..w.ctx.clone()
    };
    *w = WizardForm::new(ctx);
    w.choose_reason(Some("plumbing"));
}

/// The setup form refuses an empty or malformed reviewer id (the
/// registry's own check), an empty passphrase and a confirmation that
/// differs; a complete form has no problem.
#[test]
fn key_setup_form_is_checked() {
    let mut f = KeySetupForm::default();
    assert_eq!(f.problems().len(), 2);
    f.reviewer = "not an id".into();
    f.passphrase = "abc".into();
    f.confirm = "abd".into();
    let p = f.problems();
    assert!(p[0].starts_with("Reviewer id:"), "{p:?}");
    assert!(p[1].contains("differ"), "{p:?}");
    f.reviewer = "github:tester".into();
    f.confirm = "abc".into();
    assert!(f.problems().is_empty(), "{:?}", f.problems());
}

/// The wizard form: prefilled answers parse into option and text, only
/// applicable questions are answered, a text option without text blocks,
/// a prompting answer offers needs fix with a note, and the derived rung
/// is 3 for the clean set.
#[test]
fn wizard_form_answers_and_gate() {
    let mut a = clean();
    a.insert("upstream_fidelity".into(), "matches".into()); // not a port
    a.insert(
        "error_handling".into(),
        "panics_justified: the table is compiled in".into(),
    );
    let mut w = WizardForm::new(context(a));
    assert_eq!(
        w.texts.get("error_handling").map(String::as_str),
        Some("the table is compiled in")
    );
    let ans = w.answers();
    assert!(!ans.contains_key("upstream_fidelity"));
    assert_eq!(
        ans["error_handling"],
        "panics_justified: the table is compiled in"
    );
    assert_eq!(ans.len(), w.questions().len());
    let g = w.gate();
    assert!(g.stampable(), "{:?}", g.blocked_by);
    assert_eq!(g.rung.as_u8(), 3);

    w.texts.insert("error_handling".into(), "x".into());
    assert!(matches!(
        w.gate().blocked_by.as_slice(),
        [GateReason::Invalid(_)]
    ));
    w.texts.insert("error_handling".into(), "ok now".into());
    w.options
        .insert("doc_matches_behaviour".into(), "partly".into());
    let g = w.gate();
    assert!(g.stampable() && g.prompts.len() == 1);
    assert!(!w.needs_fix_note().is_empty());
    w.options.remove("test_reach");
    assert!(w
        .gate()
        .blocked_by
        .contains(&GateReason::Unanswered("test_reach".into())));
}

/// Hints and plain words.
#[test]
fn refusal_hints_and_registration_words() {
    assert!(refusal_hint("a.rs has changes not committed: …").contains("Commit or stash"));
    assert!(
        refusal_hint("x is not in any kovan.toml (run kovan-cli index)").contains("Index fresh")
    );
    assert!(
        refusal_hint("a.rs::f: the index hash is not the function's hash at HEAD")
            .contains("Index fresh")
    );
    assert!(describe_registration(&KeyRegistration::Founder).contains("founding"));
    assert!(describe_registration(&KeyRegistration::AwaitingAdmission).contains("admission"));
    assert!(describe_registration(&KeyRegistration::KeyAdded {
        needs_endorsement: true
    })
    .contains("endorsement"));
}

/// `register_key` gives trust on first use when `[code_review] founder`
/// already names the key's reviewer (what "Index fresh" writes from the
/// keystore), and not when it names someone else.
#[test]
fn register_key_honours_a_declared_founder() {
    let r = Repo::new();
    r.write(
        ROOT_FILE,
        "schema_version = 1\n\n[code_review]\nfounder = \"github:tester\"\n",
    );
    let (kf, _) = generate(BY, "k1", &today(), PASS).unwrap();
    assert_eq!(
        register_key(r.path(), &kf, None, &today()).unwrap(),
        KeyRegistration::Founder
    );
    let root = kovan_common::review::root::ReviewRoot::parse(&r.read(ROOT_FILE)).unwrap();
    assert_eq!(root.reviewer(BY).unwrap().keys.len(), 1);

    r.write(
        ROOT_FILE,
        "schema_version = 1\n\n[code_review]\nfounder = \"github:someone\"\n",
    );
    assert_eq!(
        register_key(r.path(), &kf, None, &today()).unwrap(),
        KeyRegistration::AwaitingAdmission
    );
}

/// Methodology: the whole dialog on the fixture with an empty temporary
/// keystore: open on `leaf` (no callees: since 2026-10-10 bottom-up is
/// enforced, so `twice` would be refused until `leaf` is stamped), set up a key (generate, save, register as
/// founder), get the wizard, answer, sign with a wrong passphrase (refused,
/// nothing written, answers kept), sign with the right one, refresh;
/// commit `review.md` as the maintainer would, refresh again. Then open it
/// again on the same function. Pass: SetupKey -> Wizard -> Done; the signed
/// checklist equals the answers; the state is unverified (not committed)
/// before the commit and valid at rung 3 after; the second opening is a
/// re-stamp prefilled with the previous answers.
///
/// Result (2026-10-10): passes.
#[test]
fn flow_sets_up_a_key_signs_and_turns_valid() {
    let r = Repo::new();
    let store = tempfile::tempdir().unwrap();
    let ks = Keystore::at(store.path());
    let mut f = StampFlow::new(
        r.path().to_path_buf(),
        ks.clone(),
        Purpose::Stamp,
        target("leaf"),
    );
    f.wait();
    assert_eq!(f.step, Step::SetupKey);
    assert!(!f.generate_key(), "an empty form is refused");
    f.setup.reviewer = BY.into();
    f.setup.name = "Test Reviewer".into();
    f.setup.passphrase = PASS.into();
    f.setup.confirm = PASS.into();
    assert!(f.generate_key());
    assert!(f.setup.passphrase.is_empty() && f.setup.confirm.is_empty());
    f.wait();
    assert_eq!(f.step, Step::Wizard, "{:?} {:?}", f.error, f.notices);
    assert!(
        f.notices.iter().any(|n| n.contains("founding")),
        "{:?}",
        f.notices
    );
    assert_eq!(ks.list().unwrap().len(), 1);
    assert!(f.key().unwrap().registered);
    r.commit("register key");

    // Since #1020 the passphrase just typed holds the new key for the
    // session; lock it to exercise the passphrase path below.
    assert!(f.unlocked(), "the generated key is held for the session");
    assert_eq!(super::key_panel::try_lock(f.session()), Some(true));
    assert!(!f.unlocked());
    set_answers(&mut f, &clean());
    assert!(!f.can_sign(), "no passphrase yet");
    f.wizard.as_mut().unwrap().passphrase = "wrong passphrase".into();
    assert!(f.sign());
    f.wait();
    assert_eq!(f.step, Step::Wizard);
    assert!(f.error.as_deref().unwrap().contains("Wrong passphrase"));
    assert!(!r.path().join(DIR).join(REVIEW_MD).exists());
    assert_eq!(
        f.wizard.as_ref().unwrap().answers(),
        clean(),
        "answers kept"
    );

    f.wizard.as_mut().unwrap().passphrase = PASS.into();
    f.wizard.as_mut().unwrap().comments = "Checked by hand.".into();
    assert!(f.sign());
    f.wait();
    let Step::Done(o) = &f.step else {
        panic!("{:?} {:?}", f.step, f.error)
    };
    assert_eq!(
        o,
        &Outcome {
            what: Purpose::Stamp,
            review_md: format!("{DIR}/{REVIEW_MD}"),
            replaced: false
        }
    );
    // What commit-and-push may commit (#771): the review.md and the root
    // the key registration wrote.
    assert_eq!(
        f.wrote,
        [format!("{DIR}/{REVIEW_MD}"), ROOT_FILE.to_string()].into()
    );
    let md = r.read(&format!("{DIR}/{REVIEW_MD}"));
    let doc = parse_review_md(&md);
    let entry = doc.reviews().next().unwrap();
    assert_eq!(entry.review.checklist, clean(), "signed = answered");
    assert!(entry.review.signature.is_some() && md.contains("Checked by hand."));
    // No refresh on its own any more (GitHub #1018): the write is handed
    // to the host's background refresher, and nothing is outstanding here.
    assert!(!f.busy() && f.take_states().is_none());
    let st = f.take_stamped().expect("the write is handed to the host");
    assert_eq!((st.function.as_str(), st.reviewer.as_str()), (format!("{LIB}::leaf").as_str(), BY));
    assert!(f.take_stamped().is_none(), "once");
    f.refresh();
    f.wait();
    assert!(f.take_states().is_some());
    let s = f.target_state.clone().expect("a state for leaf");
    assert_eq!(s.state, Some(StateKind::Unverified), "{}", s.reason);

    r.commit("stamp leaf");
    f.refresh();
    f.wait();
    let s = f.target_state.clone().unwrap();
    assert_eq!(
        (s.state, s.rung),
        (Some(StateKind::Valid), 3),
        "{}",
        s.reason
    );

    let mut again = StampFlow::new(r.path().to_path_buf(), ks, Purpose::Stamp, target("leaf"));
    again.wait();
    assert_eq!(again.step, Step::Wizard);
    let w = again.wizard.as_ref().unwrap();
    assert!(w.ctx.restamp);
    assert_eq!(w.answers(), clean());
    // The comments written last time are there to start from (maintainer,
    // 2026-10-13): a re-stamp replaces the entry and its comments together,
    // and the box used to start empty.
    assert_eq!(w.ctx.previous_comments, "Checked by hand.");
    assert_eq!(w.comments, "Checked by hand.");

    // A note typed in the review panel's sidebar is added after them.
    let ks = Keystore::at(store.path());
    let mut seeded = StampFlow::new(r.path().to_path_buf(), ks, Purpose::Stamp, target("leaf"));
    seeded.comments_seed = "Units re-checked.".into();
    seeded.wait();
    assert_eq!(seeded.wizard.as_ref().unwrap().comments, "Checked by hand.\n\nUnits re-checked.");
}

/// The comments box starts from the previous comments, then the sidebar
/// note; neither alone is changed, an empty pair gives an empty box, and a
/// sidebar note already in the previous comments is not repeated.
#[test]
fn the_comments_box_starts_from_what_was_written_before() {
    use super::flow::starting_comments as start;
    assert_eq!(start("", ""), "");
    assert_eq!(start("Checked by hand.\n", ""), "Checked by hand.");
    assert_eq!(start("", "  New note. "), "New note.");
    assert_eq!(start("Checked by hand.", "New note."), "Checked by hand.\n\nNew note.");
    assert_eq!(start("Checked by hand.\n\nNew note.", "New note."), "Checked by hand.\n\nNew note.");
}

/// Methodology: with a registered founder key, open Stamp on `leaf` (was
/// `twice` until bottom-up was enforced, 2026-10-10) while its file has an uncommitted edit, then revert and Try again, then take
/// "Mark as Needs fix instead?" and write the needs-fix. Pass: the
/// refusal is shown verbatim with the commit-or-stash hint, the retry
/// reaches the wizard, and the needs-fix is written (unsigned, as the
/// library defines it) and shows as open after the refresh.
///
/// Result (2026-10-10): passes.
#[test]
fn flow_refuses_a_dirty_file_then_writes_needs_fix() {
    let r = Repo::new();
    let store = tempfile::tempdir().unwrap();
    founder_key(&r, store.path());
    r.edit("leaf(x) + 1.0", "leaf(x) + 5.0");
    let mut f = StampFlow::new(
        r.path().to_path_buf(),
        Keystore::at(store.path()),
        Purpose::Stamp,
        target("leaf"),
    );
    f.wait();
    let Step::Refused { message, hint } = &f.step else {
        panic!("{:?}", f.step)
    };
    assert!(message.contains("not committed"), "{message}");
    assert!(hint.contains("Commit or stash"));
    r.git(&["checkout", "--", LIB]);
    f.prepare();
    f.wait();
    assert_eq!(f.step, Step::Wizard);

    let mut a = clean();
    a.insert("doc_matches_behaviour".into(), "partly".into());
    set_answers(&mut f, &a);
    assert_eq!(f.wizard.as_ref().unwrap().gate().prompts.len(), 1);
    f.switch_to_needs_fix();
    assert_eq!(
        (f.step.clone(), f.purpose),
        (Step::NeedsFixForm, Purpose::NeedsFix)
    );
    assert!(!f.note.is_empty());
    f.note = "the doc says twice but it adds one".into();
    assert!(f.write_needs_fix());
    f.wait();
    assert!(matches!(&f.step, Step::Done(o) if o.what == Purpose::NeedsFix));
    assert!(f.take_stamped().is_some());
    f.refresh();
    f.wait();
    let s = f.target_state.clone().unwrap();
    assert_eq!(s.state, Some(StateKind::NeedsFixOpen), "{}", s.reason);
}

/// No `kovan_root.toml`: the dialog stops at NoRoot before any key is
/// made. Several keys: the picker; an unregistered pick asks to register,
/// registering an unknown reviewer gives "awaiting admission" and the flow
/// goes on with the same key to the wizard.
#[test]
fn flow_without_root_and_with_several_keys() {
    let r = Repo::new();
    std::fs::remove_file(r.path().join(ROOT_FILE)).unwrap();
    let store = tempfile::tempdir().unwrap();
    let ks = Keystore::at(store.path());
    let mut f = StampFlow::new(
        r.path().to_path_buf(),
        ks.clone(),
        Purpose::Stamp,
        target("leaf"),
    );
    f.wait();
    assert_eq!(f.step, Step::NoRoot);
    assert!(ks.list().unwrap().is_empty());

    let r = Repo::new();
    founder_key(&r, store.path());
    let (kf, _) = generate("github:second", "s1", &today(), PASS).unwrap();
    ks.save(&kf).unwrap();
    let mut f = StampFlow::new(r.path().to_path_buf(), ks, Purpose::Stamp, target("leaf"));
    f.wait();
    assert_eq!(f.step, Step::PickKey);
    f.chosen = f
        .keys
        .iter()
        .position(|k| k.reviewer == "github:second")
        .unwrap();
    f.use_key();
    assert_eq!(f.step, Step::Register);
    assert!(f.register_chosen());
    f.wait();
    assert_eq!(f.step, Step::Wizard, "{:?}", f.error);
    assert_eq!(f.key().unwrap().reviewer, "github:second");
    assert!(
        f.notices.iter().any(|n| n.contains("admission")),
        "{:?}",
        f.notices
    );
}

/// Methodology (GitHub #1020): one key session shared by three stamp
/// dialogs, as the app shares it, on a manual clock. Stamp `leaf` with the
/// passphrase; commit; stamp `twice` with **no** passphrase typed; commit.
/// Then let the auto-lock pass and open a re-stamp of `leaf`; sign it with
/// the passphrase, and press Lock now.
///
/// Pass: the first dialog needs the passphrase, the second signs without
/// one and both stamps are valid at rung 3 against the registry; after the
/// auto-lock the third needs the passphrase again; after Lock now the
/// session holds nothing.
///
/// Result (2026-10-22): passes.
#[test]
fn one_unlock_signs_two_stamps_then_auto_lock_and_lock_now_ask_again() {
    let r = Repo::new();
    let store = tempfile::tempdir().unwrap();
    founder_key(&r, store.path());
    let clock = SessionClock::manual();
    let session = KeySession::shared(DEFAULT_AUTO_LOCK, clock.clone());
    let open = |qual: &str| {
        let mut f = StampFlow::new(r.path().to_path_buf(), Keystore::at(store.path()), Purpose::Stamp, target(qual))
            .with_session(session.clone());
        f.wait();
        assert_eq!(f.step, Step::Wizard, "{:?}", f.error);
        set_answers(&mut f, &clean());
        f
    };

    let mut first = open("leaf");
    assert!(!first.unlocked() && !first.can_sign(), "locked: the passphrase is asked");
    first.wizard.as_mut().unwrap().passphrase = PASS.into();
    assert!(first.sign());
    first.wait();
    assert!(matches!(first.step, Step::Done(_)), "{:?} {:?}", first.step, first.error);
    assert!(first.unlocked());
    r.commit("stamp leaf");

    clock.advance(std::time::Duration::from_secs(60));
    let mut second = open("twice");
    assert!(second.unlocked());
    assert!(second.wizard.as_ref().unwrap().passphrase.is_empty());
    assert!(second.can_sign(), "no passphrase needed while unlocked");
    assert!(second.sign());
    second.wait();
    assert!(matches!(second.step, Step::Done(_)), "{:?} {:?}", second.step, second.error);
    r.commit("stamp twice");
    for q in ["leaf", "twice"] {
        let s = r.state(q).unwrap();
        assert_eq!((s.state, s.rung), (Some(StateKind::Valid), 3), "{q}: {}", s.reason);
    }

    clock.advance(DEFAULT_AUTO_LOCK);
    let mut third = open("leaf");
    assert!(!third.unlocked() && !third.can_sign(), "auto-locked: asked again");
    third.wizard.as_mut().unwrap().passphrase = PASS.into();
    assert!(third.can_sign());
    assert!(third.sign());
    third.wait();
    assert!(matches!(third.step, Step::Done(_)), "{:?} {:?}", third.step, third.error);
    assert!(third.unlocked());
    assert_eq!(super::key_panel::try_lock(&session), Some(true), "Lock now");
    assert!(!third.unlocked());
    assert!(session.read().unwrap().status().is_none());
}
