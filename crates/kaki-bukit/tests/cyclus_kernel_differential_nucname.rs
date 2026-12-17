// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Kernel differential, second pass: `kaki_bukit::nucname` against
//! `pyne::nucname` in libcyclus built at the pinned commit (cyclus `d4faab7`).
//!
//! # Methodology
//!
//! `verification_and_validation/cyclus_kernel_differential/harness_gaps.cc`
//! (seed 20261202) calls every `pyne::nucname` converter on 3278 ints and
//! 2126 strings and prints each outcome: the value, or the exception class
//! (`E1` NotANuclide, `E2` IndeterminateNuclideForm, `E3` another
//! `std::exception`, i.e. `std::out_of_range`). Ints: 47 hand-picked edges,
//! 600 random id-form values (some with `A` outside `[Z, 7Z]`, some with
//! states up to 12), 300 each in zzaaam, MCNP (half metastable), CINDER and
//! SZA form, every int 0..=130, 1000 log-uniform ints over `[1, 2^31)` (10 %
//! negated), and 300 drawn from and around the keys of pyne's state map.
//! Strings: 69 hand-picked (empty, dashes only, `9X2`, `" 92235"`, Nh/Og,
//! every FLUKA quirk), 900 renderings of random nuclides in the name,
//! Serpent, zzllaaam, NIST, ALARA, zzaaam and id conventions (mixed case),
//! every FLUKA key in upper and lower case, and 900 random strings over
//! `AaBbCcHhMmNnTtUuXx0123456789-:*+ ` of length 0-10. Predictions: rows
//! G1-G4 of `PREDICTIONS.md`, committed before the run.
//!
//! Pass criterion: for every (input, function), the port's value or error
//! class equals upstream's. Inputs where upstream evaluates a signed-`int`
//! overflow (undefined behaviour, so no reference) are those where the port
//! returns `NucnameError::Overflow`; they are counted and not compared.
//!
//! # Results (2026-12-01)
//!
//! Recorded in the README beside the fixture (rows G1-G4) and printed with
//! `--nocapture`: every compared outcome agrees.

mod kernel_diff;

use kaki_bukit::nucname::{self as nn, NucResult, NucnameError, StateIdMap};
use kernel_diff::{gaps, hexstr, int};

/// One outcome as the harness prints it.
fn token_int(r: NucResult<i32>) -> Option<String> {
    match r {
        Ok(v) => Some(v.to_string()),
        Err(e) => err_token(e),
    }
}

fn token_bool(r: NucResult<bool>) -> Option<String> {
    match r {
        Ok(v) => Some(if v { "1".to_string() } else { "0".to_string() }),
        Err(e) => err_token(e),
    }
}

fn token_str(r: NucResult<String>) -> Option<String> {
    match r {
        Ok(v) => {
            let mut s = String::from("X");
            for b in v.bytes() {
                s.push_str(&format!("{b:02x}"));
            }
            Some(s)
        }
        Err(e) => err_token(e),
    }
}

/// `None` for an overflow: upstream's value there is not a reference.
fn err_token(e: NucnameError) -> Option<String> {
    match e {
        NucnameError::NotANuclide => Some("E1".to_string()),
        NucnameError::IndeterminateNuclideForm => Some("E2".to_string()),
        NucnameError::OutOfRange => Some("E3".to_string()),
        NucnameError::Overflow => None,
    }
}

fn state_map() -> StateIdMap {
    let pairs: Vec<(i32, i32)> = gaps("STMAP")
        .iter()
        .map(|f| (int(f[0]) as i32, int(f[1]) as i32))
        .collect();
    StateIdMap::from_pairs(&pairs)
}

#[derive(Default)]
struct Tally {
    compared: usize,
    agree: usize,
    overflow: usize,
    mismatches: Vec<String>,
}

impl Tally {
    fn check(&mut self, what: &str, input: &str, port: Option<String>, cyclus: &str) {
        match port {
            None => self.overflow += 1,
            Some(p) => {
                self.compared += 1;
                if p == cyclus {
                    self.agree += 1;
                } else if self.mismatches.len() < 40 {
                    self.mismatches.push(format!("{what}({input}): port {p} cyclus {cyclus}"));
                }
            }
        }
    }
}

/// G1, G2, G4: every int converter on 3278 ints.
#[test]
fn g1_int_converters_match_pyne() {
    let map = state_map();
    assert_eq!(map.len(), 922, "pyne's state map has 922 entries");
    let mut t = Tally::default();
    let recs = gaps("NUCI");
    assert_eq!(recs.len(), 3278);
    for f in &recs {
        let n = int(f[0]) as i32;
        let i = f[0];
        t.check("id", i, token_int(nn::id(n)), f[1]);
        t.check("zzaaam", i, token_int(nn::zzaaam(n)), f[2]);
        t.check("zzzaaa", i, token_int(nn::zzzaaa(n)), f[3]);
        t.check("zzllaaam", i, token_str(nn::zzllaaam(n)), f[4]);
        t.check("mcnp", i, token_int(nn::mcnp(n)), f[5]);
        t.check("serpent", i, token_str(nn::serpent(n)), f[6]);
        t.check("nist", i, token_str(nn::nist(n)), f[7]);
        t.check("cinder", i, token_int(nn::cinder(n)), f[8]);
        t.check("fluka", i, token_str(nn::fluka(n)), f[9]);
        t.check("alara", i, token_str(nn::alara(n)), f[10]);
        t.check("sza", i, token_int(nn::sza(n)), f[11]);
        t.check("groundstate", i, token_int(nn::groundstate(n)), f[12]);
        t.check("name", i, token_str(nn::name(n)), f[13]);
        t.check("isnuclide", i, token_bool(nn::isnuclide(n)), f[14]);
        t.check("iselement", i, token_bool(nn::iselement(n)), f[15]);
        t.check("zzaaam_to_id", i, token_int(nn::zzaaam_to_id(n)), f[16]);
        t.check("zzzaaa_to_id", i, token_int(nn::zzzaaa_to_id(n)), f[17]);
        t.check("mcnp_to_id", i, token_int(nn::mcnp_to_id(n)), f[18]);
        t.check("cinder_to_id", i, token_int(nn::cinder_to_id(n)), f[19]);
        t.check("sza_to_id", i, token_int(nn::sza_to_id(n)), f[20]);
        t.check("state_id_to_id", i, token_int(nn::state_id_to_id(n, &map)), f[21]);
        if f[22] == "U" {
            // Not run upstream (nuc_id + 10000 overflows): the port must
            // refuse it.
            assert_eq!(nn::id_to_state_id(n, &map), Err(NucnameError::Overflow));
            t.overflow += 1;
        } else {
            t.check("id_to_state_id", i, token_int(nn::id_to_state_id(n, &map)), f[22]);
        }
        t.check("znum", i, token_int(nn::znum(n)), f[23]);
        t.check("anum", i, token_int(nn::anum(n)), f[24]);
        t.check("snum", i, token_int(nn::snum(n)), f[25]);
    }
    eprintln!(
        "nucname int: compared={} agree={} overflow(not compared)={}",
        t.compared, t.agree, t.overflow
    );
    assert!(t.mismatches.is_empty(), "{:#?}", t.mismatches);
}

/// G3: every string converter on 2126 strings.
#[test]
fn g3_string_converters_match_pyne() {
    let mut t = Tally::default();
    let recs = gaps("NUCS");
    assert_eq!(recs.len(), 2126);
    for f in &recs {
        let s = hexstr(f[0]);
        let i = format!("{s:?}");
        t.check("id", &i, token_int(nn::id_str(&s)), f[1]);
        t.check("isnuclide", &i, token_bool(nn::isnuclide_str(&s)), f[2]);
        t.check("iselement", &i, token_bool(nn::iselement_str(&s)), f[3]);
        t.check("name", &i, token_str(nn::name_str(&s)), f[4]);
        t.check("zzllaaam_to_id", &i, token_int(nn::zzllaaam_to_id(&s)), f[5]);
        t.check("serpent_to_id", &i, token_int(nn::serpent_to_id(&s)), f[6]);
        t.check("nist_to_id", &i, token_int(nn::nist_to_id(&s)), f[7]);
        t.check("alara_to_id", &i, token_int(nn::alara_to_id(&s)), f[8]);
        t.check("fluka_to_id", &i, token_int(nn::fluka_to_id(&s)), f[9]);
        t.check("zzaaam_to_id", &i, token_int(nn::int_to_id_str(&s, nn::zzaaam_to_id)), f[10]);
        t.check("zzzaaa_to_id", &i, token_int(nn::int_to_id_str(&s, nn::zzzaaa_to_id)), f[11]);
        t.check("mcnp_to_id", &i, token_int(nn::int_to_id_str(&s, nn::mcnp_to_id)), f[12]);
        t.check("cinder_to_id", &i, token_int(nn::int_to_id_str(&s, nn::cinder_to_id)), f[13]);
        t.check("sza_to_id", &i, token_int(nn::int_to_id_str(&s, nn::sza_to_id)), f[14]);
    }
    eprintln!(
        "nucname str: compared={} agree={} overflow(not compared)={}",
        t.compared, t.agree, t.overflow
    );
    assert!(t.mismatches.is_empty(), "{:#?}", t.mismatches);
}
