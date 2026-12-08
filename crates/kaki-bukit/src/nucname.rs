// PROVENANCE
//   Upstream project: CYCLUS <https://github.com/cyclus/cyclus>, which vendors
//                     PyNE's nucname module as src/pyne.{h,cc}
//   Upstream file:    src/pyne.cc (namespace pyne::nucname: id, isnuclide,
//                     iselement, name, znum/anum/snum, zzaaam, zzzaaa,
//                     zzllaaam, mcnp, fluka, serpent, nist, cinder, alara,
//                     sza, groundstate, state_id_to_id, id_to_state_id and
//                     the *_to_id parsers; get_name_zz, get_fluka_zz) and the
//                     string helpers it calls (to_int, to_upper, capitalize,
//                     remove_substring, remove_characters, contains_substring,
//                     last_char)
//   Upstream commit:  d4faab7ce0566ccb8febfcf50915cdeedee59db0
//   Upstream licence: BSD-3-Clause (Cyclus); PyNE itself is BSD-2-Clause.
//   Copyright (c) 2010-2016, University of Wisconsin Computational Nuclear
//   Engineering Research Group; PyNE developers.
//
//   Independent Rust translation, (C) 2026 Theodore Ong and the outram-park
//   contributors, AGPL-3.0-only. Relicensing is ONE-WAY.

//! PyNE's nuclide-name converters, `pyne::nucname`, translated literally.
//!
//! [`Nuc`](crate::nuclide::Nuc) holds an id-form nuclide and only reads id
//! form. This module is the rest of `nucname`: every naming convention
//! upstream parses and prints, and the form-guessing [`id`] that accepts all
//! of them. It is a separate module so `Nuc`'s cheap, id-form-only
//! behaviour does not change.
//!
//! | form | example (U-235, Am-242m) | to | from |
//! |---|---|---|---|
//! | id | `922350000`, `952420001` | [`id`] | [`id`], [`id_str`] |
//! | name | `U235`, `Am242M` | [`name`] | [`id_str`] |
//! | zzaaam | `922350`, `952421` | [`zzaaam`] | [`zzaaam_to_id`] |
//! | zzzaaa | `92235` | [`zzzaaa`] | [`zzzaaa_to_id`] |
//! | zzllaaam | `92-U-235`, `95-Am-242m` | [`zzllaaam`] | [`zzllaaam_to_id`] |
//! | MCNP | `92235`, `95242` (Am-242m is the *ground* entry) | [`mcnp`] | [`mcnp_to_id`] |
//! | FLUKA | `URANIUM`, `235-U` | [`fluka`] | [`fluka_to_id`] |
//! | Serpent | `U-235`, `Am-242m` | [`serpent`] | [`serpent_to_id`] |
//! | NIST | `235U` | [`nist`] | [`nist_to_id`] |
//! | CINDER | `2350920` | [`cinder`] | [`cinder_to_id`] |
//! | ALARA | `u:235` | [`alara`] | [`alara_to_id`] |
//! | SZA | `92235`, `1095242` | [`sza`] | [`sza_to_id`] |
//! | state id | ENSDF level index | [`id_to_state_id`] | [`state_id_to_id`] |
//!
//! # What "literal" means here
//!
//! Every quirk of the compiled upstream is reproduced, because a converter
//! that is "fixed" disagrees with every input deck and output file written
//! by the real code. The ones a reader trips over:
//!
//! - pyne's element table has **no Nh, Mc, Ts or Og** (Z 113, 115, 117,
//!   118): every printer refuses those, and `id` only accepts their bare
//!   id form.
//! - The FLUKA table maps `LITHIUM` to **6291456**: upstream writes the
//!   literal `030000000`, which C++ reads as octal. `TRITIUM` is `10040000`
//!   (H-4) and `239-PU`, `99-TC`, `241-AM` map to the *element*.
//! - [`zzllaaam`] prints an `A` of `0` for an element in a metastable state
//!   (`92-U-0m`), because upstream tests `aaassss`, not `aaa`.
//! - `id("9X2")` is `90000000` (fluorine): a string that starts and ends
//!   with a digit is read with `atoi`, which stops at the `X`.
//! - The MCNP metastable form is decoded by a loop on a **binary32** ratio,
//!   reproduced in `f32`.
//!
//! # Errors: the four outcomes
//!
//! Upstream throws `NotANuclide` or `IndeterminateNuclideForm`, and where it
//! takes `last_char` or a `substr` of an empty string, `std::out_of_range`.
//! Those are [`NucnameError::NotANuclide`],
//! [`NucnameError::IndeterminateNuclideForm`] and
//! [`NucnameError::OutOfRange`]. The fourth, [`NucnameError::Overflow`], has
//! no upstream counterpart: upstream evaluates several `int` products
//! (`nuc * 10000`, `zzz * 10000000`) that overflow for large inputs, which
//! is undefined behaviour in C++. The port refuses those inputs rather than
//! inventing a value. `isnuclide` and `iselement` catch exactly the
//! exceptions upstream catches (`iselement` only `NotANuclide`), so the
//! others propagate as errors, as upstream's do.
//!
//! # Verification
//!
//! Compared against libcyclus built at the pinned commit, every function
//! here on thousands of random and hand-picked ints and strings:
//! `verification_and_validation/cyclus_kernel_differential/` (rows G1-G4),
//! `tests/cyclus_kernel_differential_nucname.rs`. Results in that README.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

/// How a `nucname` conversion failed. See the [module docs](self).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NucnameError {
    /// Upstream `pyne::nucname::NotANuclide`.
    NotANuclide,
    /// Upstream `pyne::nucname::IndeterminateNuclideForm`.
    IndeterminateNuclideForm,
    /// Upstream `std::out_of_range`, thrown by `std::string::substr` on an
    /// empty string (`last_char("")`).
    OutOfRange,
    /// The input drives upstream into a signed-`int` overflow (undefined
    /// behaviour in C++); refused here.
    Overflow,
}

/// `Result` of a `nucname` conversion.
pub type NucResult<T> = core::result::Result<T, NucnameError>;

// ------------------------------------------------------------ arithmetic

fn mul(a: i32, b: i32) -> NucResult<i32> {
    match a.checked_mul(b) {
        Some(v) => Ok(v),
        None => Err(NucnameError::Overflow),
    }
}

fn add(a: i32, b: i32) -> NucResult<i32> {
    match a.checked_add(b) {
        Some(v) => Ok(v),
        None => Err(NucnameError::Overflow),
    }
}

fn sub(a: i32, b: i32) -> NucResult<i32> {
    match a.checked_sub(b) {
        Some(v) => Ok(v),
        None => Err(NucnameError::Overflow),
    }
}

// ---------------------------------------------------------------- tables

/// pyne's element symbol for proton number `z` (`zz_name`), or `None`.
fn zz_name(z: i32) -> Option<&'static str> {
    NAME_ZZ.iter().find(|(_, v)| *v == z).map(|(k, _)| *k)
}

/// pyne's proton number for an element symbol (`name_zz`), or `None`.
fn name_zz(name: &[u8]) -> Option<i32> {
    NAME_ZZ.iter().find(|(k, _)| k.as_bytes() == name).map(|(_, v)| *v)
}

/// The FLUKA name upstream's `zz_fluka` holds for id `x`. `zz_fluka` is
/// `fluka_zz` inverted by iterating its keys in byte order, so where two
/// names shared an id the last one would win (none do at the pin).
fn zz_fluka(x: i32) -> Option<&'static str> {
    FLUKA_ZZ.iter().rev().find(|(_, v)| *v == x).map(|(k, _)| *k)
}

// ------------------------------------------------------- string helpers

const DIGITS: &[u8] = b"0123456789";
const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// `std::string::find(sub, from)`.
fn find_from(s: &[u8], sub: &[u8], from: usize) -> Option<usize> {
    if from > s.len() {
        return None;
    }
    if sub.is_empty() {
        return Some(from);
    }
    if sub.len() > s.len() {
        return None;
    }
    (from..=s.len() - sub.len()).find(|&i| &s[i..i + sub.len()] == sub)
}

/// `std::string::substr(pos, len)`; `pos` past the end throws
/// `std::out_of_range` upstream.
fn substr(s: &[u8], pos: usize, len: usize) -> NucResult<Vec<u8>> {
    if pos > s.len() {
        return Err(NucnameError::OutOfRange);
    }
    let end = if len > s.len() - pos { s.len() } else { pos + len };
    Ok(s[pos..end].to_vec())
}

/// `pyne::remove_substring`: erase the first occurrence until none is left.
/// `sub` is never empty at a call site (upstream would loop forever).
fn remove_substring(s: &[u8], sub: &[u8]) -> Vec<u8> {
    let mut s = s.to_vec();
    while let Some(n) = find_from(&s, sub, 0) {
        s.drain(n..n + sub.len());
    }
    s
}

/// `pyne::remove_characters`.
fn remove_characters(s: &[u8], chars: &[u8]) -> Vec<u8> {
    let mut s = s.to_vec();
    for c in chars {
        s = remove_substring(&s, core::slice::from_ref(c));
    }
    s
}

/// `pyne::contains_substring`. An empty `sub` is "contained" in any
/// non-empty `s` (upstream's `find` returns 0).
fn contains_substring(s: &[u8], sub: &[u8]) -> bool {
    match find_from(s, sub, 0) {
        Some(n) => n < s.len(),
        None => false,
    }
}

/// `pyne::last_char`: `s.substr(s.length() - 1, 1)`, which throws on an
/// empty string.
fn last_char(s: &[u8]) -> NucResult<Vec<u8>> {
    substr(s, s.len().wrapping_sub(1), 1)
}

fn to_upper(s: &[u8]) -> Vec<u8> {
    s.iter().map(u8::to_ascii_uppercase).collect()
}

fn to_lower(s: &[u8]) -> Vec<u8> {
    s.iter().map(u8::to_ascii_lowercase).collect()
}

/// `pyne::capitalize`.
fn capitalize(s: &[u8]) -> Vec<u8> {
    let mut o = to_lower(s);
    if let Some(c) = o.first_mut() {
        *c = c.to_ascii_uppercase();
    }
    o
}

/// `pyne::to_int`, which is C `atoi`, reproduced as glibc implements it:
/// `strtol` (leading white space, an optional sign, decimal digits,
/// saturating at the 64-bit `long` range) narrowed to `int` by truncation.
#[must_use]
pub fn atoi(s: &[u8]) -> i32 {
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let cap = i128::from(i64::MAX) + 1;
    let mut v: i128 = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        v = v * 10 + i128::from(s[i] - b'0');
        if v > cap {
            v = cap;
        }
        i += 1;
    }
    let l: i64 = if neg {
        if v >= cap {
            i64::MIN
        } else {
            -(v as i64)
        }
    } else if v >= cap {
        i64::MAX
    } else {
        v as i64
    };
    l as i32
}

fn push_int(o: &mut String, v: i32) {
    use core::fmt::Write;
    // Writing to a String cannot fail; the Err arm is unreachable.
    match write!(o, "{v}") {
        Ok(()) => {}
        Err(_) => {}
    }
}

fn push_bytes(o: &mut String, b: &[u8]) {
    for c in b {
        o.push(char::from(*c));
    }
}

// ------------------------------------------------------------- id forms

/// Any nuclide form as an id (`zzzaaammmm`). Upstream
/// `pyne::nucname::id(int)`.
///
/// Tries, in upstream's order: id form (with `Z <= A <= 7Z`), a natural
/// element id, a bare proton number below 1000, zzaaam, CINDER (`aaazzzm`),
/// a zzaaam natural element, then (below 10^6 only) MCNP including its
/// metastable form, an MCNP natural element, and a bare proton number.
///
/// # Errors
///
/// [`NucnameError::NotANuclide`] for a negative input,
/// [`NucnameError::IndeterminateNuclideForm`] when no form fits,
/// [`NucnameError::Overflow`] where upstream overflows.
pub fn id(nuc: i32) -> NucResult<i32> {
    if nuc < 0 {
        return Err(NucnameError::NotANuclide);
    }
    let mut zzz = nuc / 10_000_000;
    let mut aaassss = nuc % 10_000_000;
    let mut aaa = aaassss / 10_000;
    if 0 < zzz && zzz <= aaa && aaa <= zzz * 7 {
        return Ok(nuc);
    } else if aaassss == 0 && zz_name(zzz).is_some() {
        return Ok(nuc);
    } else if nuc < 1000 && zz_name(nuc).is_some() {
        return mul(nuc, 10_000_000);
    }

    // zzaaam.
    zzz = nuc / 10_000;
    aaassss = nuc % 10_000;
    aaa = aaassss / 10;
    if zzz <= aaa && aaa <= zzz * 7 {
        return add(add(mul(zzz, 10_000_000)?, mul(aaa, 10_000)?)?, nuc % 10);
    } else if aaa <= zzz && zzz <= aaa * 7 && zz_name(aaa).is_some() {
        // CINDER form (aaazzzm).
        return add(add(mul(aaa, 10_000_000)?, mul(zzz, 10_000)?)?, nuc % 10);
    } else if aaassss == 0 && zz_name(zzz).is_some() {
        return mul(zzz, 10_000_000);
    }

    if nuc >= 1_000_000 {
        return Err(NucnameError::IndeterminateNuclideForm);
    }

    // MCNP form, zzaaa.
    zzz = nuc / 1000;
    aaa = nuc % 1000;
    if zzz <= aaa {
        return mcnp_body(nuc, aaa);
    } else if aaa == 0 && zz_name(zzz).is_some() {
        return mul(zzz, 10_000_000);
    }
    if zz_name(nuc).is_some() {
        return mul(nuc, 10_000_000);
    }
    Err(NucnameError::IndeterminateNuclideForm)
}

/// The MCNP branch that upstream writes out twice, in `id(int)` and
/// `mcnp_to_id(int)`, for `zzz <= aaa`.
fn mcnp_body(nuc: i32, aaa: i32) -> NucResult<i32> {
    if aaa - 400 < 0 {
        if nuc == 95242 {
            return add(mul(nuc, 10_000)?, 1); // special case MCNP Am-242m
        }
        return mul(nuc, 10_000);
    }
    if nuc == 95642 {
        return Ok((95642 - 400) * 10_000); // special case MCNP Am-242
    }
    let mut n = add(mul(sub(nuc, 400)?, 10_000)?, 1)?;
    // Upstream: while (3.0 < (float((nuc / 10000) % 1000) / float(nuc / 10000000)))
    // The division is in binary32; the comparison promotes it to double.
    while 3.0 < f64::from(((n / 10_000) % 1000) as f32 / (n / 10_000_000) as f32) {
        n = sub(n, 999_999)?;
    }
    Ok(n)
}

/// `true` if `nuc`, read in any form, is a nuclide (not an element).
/// Upstream `pyne::nucname::isnuclide(int)`. Contrast
/// [`Nuc::is_nuclide`](crate::nuclide::Nuc::is_nuclide), which reads id form
/// only.
///
/// # Errors
///
/// [`NucnameError::Overflow`] only; the two upstream exceptions are caught
/// and answered `false`, as upstream does.
pub fn isnuclide(nuc: i32) -> NucResult<bool> {
    let n = match id(nuc) {
        Ok(n) => n,
        Err(NucnameError::NotANuclide | NucnameError::IndeterminateNuclideForm) => {
            return Ok(false)
        }
        Err(e) => return Err(e),
    };
    if n <= 10_000_000 {
        return Ok(false);
    }
    let zzz = n / 10_000_000;
    let aaa = (n % 10_000_000) / 10_000;
    Ok(aaa != 0 && aaa >= zzz)
}

/// `true` if `nuc`, read in any form, is a natural element. Upstream
/// `pyne::nucname::iselement(int)`.
///
/// # Errors
///
/// Upstream catches only `NotANuclide`, so
/// [`NucnameError::IndeterminateNuclideForm`] propagates, as does
/// [`NucnameError::Overflow`].
pub fn iselement(nuc: i32) -> NucResult<bool> {
    let n = match id(nuc) {
        Ok(n) => n,
        Err(NucnameError::NotANuclide) => return Ok(false),
        Err(e) => return Err(e),
    };
    if n < 10_000_000 {
        return Ok(false);
    }
    // Upstream calls znum(n) and anum(n), which run id() again.
    let zzz = znum(n)?;
    let aaa = anum(n)?;
    Ok(zzz > 0 && aaa == 0)
}

/// Proton number of any form. Upstream `znum(int)`: `id(nuc) / 10^7`.
///
/// # Errors
///
/// As [`id`].
pub fn znum(nuc: i32) -> NucResult<i32> {
    Ok(id(nuc)? / 10_000_000)
}

/// Mass number of any form. Upstream `anum(int)`.
///
/// # Errors
///
/// As [`id`].
pub fn anum(nuc: i32) -> NucResult<i32> {
    Ok((id(nuc)? / 10_000) % 1000)
}

/// Metastable state of any form. Upstream `snum(int)`.
///
/// # Errors
///
/// As [`id`].
pub fn snum(nuc: i32) -> NucResult<i32> {
    Ok(id(nuc)? % 10_000)
}

/// The id with its state removed. Upstream `groundstate(int)`.
///
/// # Errors
///
/// As [`id`].
pub fn groundstate(nuc: i32) -> NucResult<i32> {
    Ok((id(nuc)? / 10_000) * 10_000)
}

// ---------------------------------------------------------------- name

/// Symbol, mass number and `M` for any metastable state: `U235`, `Am242M`,
/// `U`. Upstream `name(int)`.
///
/// # Errors
///
/// As [`id`], and [`NucnameError::NotANuclide`] for a proton number pyne's
/// table lacks.
pub fn name(nuc: i32) -> NucResult<String> {
    let nucid = id(nuc)?;
    let zzz = nucid / 10_000_000;
    let ssss = nucid % 10_000;
    let aaa = (nucid % 10_000_000) / 10_000;
    let Some(ll) = zz_name(zzz) else {
        return Err(NucnameError::NotANuclide);
    };
    let mut o = String::from(ll);
    if 0 < aaa {
        push_int(&mut o, aaa);
    }
    if 0 < ssss {
        o.push('M');
    }
    Ok(o)
}

// ------------------------------------------------------ zzaaam, zzzaaa

/// zzaaam form (state capped at 9). Upstream `zzaaam(int)`.
///
/// # Errors
///
/// As [`id`].
pub fn zzaaam(nuc: i32) -> NucResult<i32> {
    let nucid = id(nuc)?;
    let zzzaaa = nucid / 10_000;
    let mut ssss = nucid % 10_000;
    if 10 <= ssss {
        ssss = 9;
    }
    add(mul(zzzaaa, 10)?, ssss)
}

/// Upstream `zzaaam_to_id(int)`: `(nuc / 10) * 10000 + nuc % 10`, unchecked.
///
/// # Errors
///
/// [`NucnameError::Overflow`] where upstream overflows.
pub fn zzaaam_to_id(nuc: i32) -> NucResult<i32> {
    add(mul(nuc / 10, 10_000)?, nuc % 10)
}

/// zzzaaa form (state dropped). Upstream `zzzaaa(int)`.
///
/// # Errors
///
/// As [`id`].
pub fn zzzaaa(nuc: i32) -> NucResult<i32> {
    Ok(id(nuc)? / 10_000)
}

/// Upstream `zzzaaa_to_id(int)`: `nuc * 10000`, unchecked.
///
/// # Errors
///
/// [`NucnameError::Overflow`] where upstream overflows.
pub fn zzzaaa_to_id(nuc: i32) -> NucResult<i32> {
    mul(nuc, 10_000)
}

// ------------------------------------------------------------ zzllaaam

/// `92-U-235`, `95-Am-242m`, `92-U-`. Upstream `zzllaaam(int)`.
///
/// # Errors
///
/// As [`name`].
pub fn zzllaaam(nuc: i32) -> NucResult<String> {
    let nucid = id(nuc)?;
    let ssss = nucid % 10_000;
    let aaassss = nucid % 10_000_000;
    let zzz = nucid / 10_000_000;
    let aaa = aaassss / 10_000;
    let Some(ll) = zz_name(zzz) else {
        return Err(NucnameError::NotANuclide);
    };
    let mut o = String::new();
    push_int(&mut o, zzz);
    o.push('-');
    o.push_str(ll);
    o.push('-');
    if 0 < aaassss {
        push_int(&mut o, aaa);
    }
    if 0 < ssss {
        o.push('m');
    }
    Ok(o)
}

/// The tail upstream repeats in `zzllaaam_to_id` and `serpent_to_id`, once
/// `nucstr` is upper case without dashes.
fn name_like_to_id(nucstr: &[u8]) -> NucResult<i32> {
    let nuclen = nucstr.len();
    let anum_str = remove_characters(nucstr, ALPHABET);
    if anum_str.is_empty() || contains_substring(nucstr, b"NAT") {
        let elem = capitalize(&remove_substring(nucstr, b"NAT"));
        if let Some(z) = name_zz(&elem) {
            return mul(10_000_000, z);
        }
    }
    let anum = atoi(&anum_str);
    let end_char = last_char(nucstr)?;
    let nucid = if end_char == b"M" {
        add(mul(10_000, anum)?, 1)?
    } else if contains_substring(DIGITS, &end_char) {
        mul(10_000, anum)?
    } else {
        return Err(NucnameError::NotANuclide);
    };
    let head = substr(nucstr, 0, nuclen.wrapping_sub(1))?;
    match name_zz(&capitalize(&remove_characters(&head, DIGITS))) {
        Some(z) => add(mul(10_000_000, z)?, nucid),
        None => Err(NucnameError::NotANuclide),
    }
}

/// Parses `92-U-235m`. Upstream `zzllaaam_to_id(std::string)`: the first
/// two characters are dropped unread, then every dash.
///
/// # Errors
///
/// [`NucnameError::NotANuclide`], [`NucnameError::OutOfRange`] (nothing left
/// after the two characters), [`NucnameError::Overflow`].
pub fn zzllaaam_to_id(nuc: &str) -> NucResult<i32> {
    if nuc.is_empty() {
        return Err(NucnameError::NotANuclide);
    }
    let mut nucstr = to_upper(nuc.as_bytes());
    let cut = if nucstr.len() < 2 { nucstr.len() } else { 2 };
    nucstr.drain(0..cut);
    let nucstr = remove_substring(&remove_substring(&nucstr, b"-"), b"-");
    name_like_to_id(&nucstr)
}

// ---------------------------------------------------------------- mcnp

/// MCNP ZAID form. Upstream `mcnp(int)`, including its Am-242 swap (the
/// ground state is written as a metastable one and vice versa).
///
/// # Errors
///
/// As [`id`].
pub fn mcnp(nuc: i32) -> NucResult<i32> {
    let nuc = id(nuc)?;
    let mut ssss = nuc % 10_000;
    let mut newnuc = nuc / 10_000;
    if newnuc == 95242 && ssss < 2 {
        ssss = (ssss + 1) % 2;
    }
    if 0 != ssss && ssss < 10 {
        newnuc = add(newnuc, 300 + ssss * 100)?;
    }
    Ok(newnuc)
}

/// Upstream `mcnp_to_id(int)`.
///
/// # Errors
///
/// [`NucnameError::NotANuclide`] when `nuc / 1000 == 0`,
/// [`NucnameError::IndeterminateNuclideForm`], [`NucnameError::Overflow`].
pub fn mcnp_to_id(nuc: i32) -> NucResult<i32> {
    let zzz = nuc / 1000;
    let aaa = nuc % 1000;
    if zzz == 0 {
        Err(NucnameError::NotANuclide)
    } else if zzz <= aaa {
        mcnp_body(nuc, aaa)
    } else if aaa == 0 {
        mul(zzz, 10_000_000)
    } else {
        Err(NucnameError::IndeterminateNuclideForm)
    }
}

// --------------------------------------------------------------- fluka

/// The FLUKA material name. Upstream `fluka(int)`.
///
/// # Errors
///
/// As [`id`]; [`NucnameError::NotANuclide`] where FLUKA has no name.
pub fn fluka(nuc: i32) -> NucResult<String> {
    let x = id(nuc)?;
    match zz_fluka(x) {
        Some(n) => Ok(String::from(n)),
        None => Err(NucnameError::NotANuclide),
    }
}

/// Upstream `fluka_to_id(std::string)`: an exact, case-sensitive lookup.
///
/// # Errors
///
/// [`NucnameError::NotANuclide`] for a name not in the table.
pub fn fluka_to_id(name: &str) -> NucResult<i32> {
    match FLUKA_ZZ.iter().find(|(k, _)| *k == name) {
        Some((_, v)) => Ok(*v),
        None => Err(NucnameError::NotANuclide),
    }
}

// ------------------------------------------------------------- serpent

/// `U-235`, `Am-242m`, `U-nat`. Upstream `serpent(int)`.
///
/// # Errors
///
/// As [`name`].
pub fn serpent(nuc: i32) -> NucResult<String> {
    let nucid = id(nuc)?;
    let ssss = nucid % 10_000;
    let aaassss = nucid % 10_000_000;
    let zzz = nucid / 10_000_000;
    let aaa = aaassss / 10_000;
    let Some(ll) = zz_name(zzz) else {
        return Err(NucnameError::NotANuclide);
    };
    let mut o = String::new();
    push_bytes(&mut o, &capitalize(ll.as_bytes()));
    o.push('-');
    if 0 < aaassss {
        push_int(&mut o, aaa);
    } else if 0 == aaassss {
        o.push_str("nat");
    }
    if 0 < ssss {
        o.push('m');
    }
    Ok(o)
}

/// Upstream `serpent_to_id(std::string)`.
///
/// # Errors
///
/// As [`zzllaaam_to_id`].
pub fn serpent_to_id(nuc: &str) -> NucResult<i32> {
    if nuc.is_empty() {
        return Err(NucnameError::NotANuclide);
    }
    let nucstr = remove_substring(&to_upper(nuc.as_bytes()), b"-");
    name_like_to_id(&nucstr)
}

// ---------------------------------------------------------- nist, alara

/// `235U` (no state). Upstream `nist(int)`.
///
/// # Errors
///
/// As [`name`].
pub fn nist(nuc: i32) -> NucResult<String> {
    let nucid = id(nuc)?;
    let zzz = nucid / 10_000_000;
    let aaassss = nucid % 10_000_000;
    let aaa = aaassss / 10_000;
    let Some(ll) = zz_name(zzz) else {
        return Err(NucnameError::NotANuclide);
    };
    let mut o = String::new();
    if 0 < aaassss {
        push_int(&mut o, aaa);
    }
    push_bytes(&mut o, &capitalize(ll.as_bytes()));
    Ok(o)
}

/// The tail upstream repeats in `nist_to_id` and `alara_to_id`.
fn nist_like_to_id(nuc: &[u8]) -> NucResult<i32> {
    let anum_str = remove_characters(nuc, ALPHABET);
    if anum_str.is_empty() {
        if let Some(z) = name_zz(&capitalize(nuc)) {
            return mul(10_000_000, z);
        }
    }
    let nucid = mul(atoi(&anum_str), 10_000)?;
    match name_zz(&capitalize(&remove_characters(nuc, DIGITS))) {
        Some(z) => add(mul(10_000_000, z)?, nucid),
        None => Err(NucnameError::NotANuclide),
    }
}

/// Upstream `nist_to_id(std::string)`.
///
/// # Errors
///
/// [`NucnameError::NotANuclide`], [`NucnameError::Overflow`].
pub fn nist_to_id(nuc: &str) -> NucResult<i32> {
    if nuc.is_empty() {
        return Err(NucnameError::NotANuclide);
    }
    nist_like_to_id(&to_upper(nuc.as_bytes()))
}

/// `u:235`, `u` (no state). Upstream `alara(int)`.
///
/// # Errors
///
/// As [`name`].
pub fn alara(nuc: i32) -> NucResult<String> {
    let nucid = id(nuc)?;
    let zzz = nucid / 10_000_000;
    let aaassss = nucid % 10_000_000;
    let aaa = aaassss / 10_000;
    let Some(ll) = zz_name(zzz) else {
        return Err(NucnameError::NotANuclide);
    };
    let mut o = String::new();
    push_bytes(&mut o, &to_lower(ll.as_bytes()));
    if 0 < aaassss {
        o.push(':');
        push_int(&mut o, aaa);
    }
    Ok(o)
}

/// Upstream `alara_to_id(std::string)`: colons removed, then as NIST.
///
/// # Errors
///
/// As [`nist_to_id`].
pub fn alara_to_id(nuc: &str) -> NucResult<i32> {
    if nuc.is_empty() {
        return Err(NucnameError::NotANuclide);
    }
    nist_like_to_id(&to_upper(&remove_characters(nuc.as_bytes(), b":")))
}

// -------------------------------------------------------------- cinder

/// CINDER `aaazzzm` (state capped at 9). Upstream `cinder(int)`.
///
/// # Errors
///
/// As [`id`].
pub fn cinder(nuc: i32) -> NucResult<i32> {
    let nucid = id(nuc)?;
    let zzz = nucid / 10_000_000;
    let mut ssss = nucid % 10_000;
    let aaa = (nucid % 10_000_000) / 10_000;
    if 10 <= ssss {
        ssss = 9;
    }
    add(add(mul(aaa, 10_000)?, mul(zzz, 10)?)?, ssss)
}

/// Upstream `cinder_to_id(int)`, unchecked.
///
/// # Errors
///
/// [`NucnameError::Overflow`] where upstream overflows.
pub fn cinder_to_id(nuc: i32) -> NucResult<i32> {
    let ssss = nuc % 10;
    let aaazzz = nuc / 10;
    let zzz = aaazzz % 1000;
    let aaa = aaazzz / 1000;
    add(add(mul(zzz, 10_000_000)?, mul(aaa, 10_000)?)?, ssss)
}

// ----------------------------------------------------------------- sza

/// SZA `sssZZZAAA`. Upstream `sza(int)`.
///
/// # Errors
///
/// As [`id`], and [`NucnameError::Overflow`].
pub fn sza(nuc: i32) -> NucResult<i32> {
    let nucid = id(nuc)?;
    let zzzaaa = nucid / 10_000;
    let sss = nucid % 10_000;
    add(mul(sss, 1_000_000)?, zzzaaa)
}

/// Upstream `sza_to_id(int)`, unchecked (upstream only warns above state 5).
///
/// # Errors
///
/// [`NucnameError::Overflow`] where upstream overflows.
pub fn sza_to_id(nuc: i32) -> NucResult<i32> {
    let sss = nuc / 1_000_000;
    let zzzaaa = nuc % 1_000_000;
    add(mul(zzzaaa, 10_000)?, sss)
}

// ------------------------------------------------------- string inputs

/// Any nuclide string as an id. Upstream `pyne::nucname::id(std::string)`.
///
/// A string of length >= 5 with two dashes is zzllaaam (after checking its
/// proton number against its symbol); otherwise the dashes are removed and
/// the string is an integer (it starts and ends with a digit, read with
/// [`atoi`]), NIST-like `242AM` (starts with a digit), or name-like
/// `AM242M` / `U` (starts with a letter). Case-insensitive.
///
/// # Errors
///
/// [`NucnameError::NotANuclide`], [`NucnameError::IndeterminateNuclideForm`],
/// [`NucnameError::OutOfRange`] (e.g. `"-"`), [`NucnameError::Overflow`].
pub fn id_str(nuc: &str) -> NucResult<i32> {
    let b = nuc.as_bytes();
    if b.is_empty() {
        return Err(NucnameError::NotANuclide);
    }
    let dash1 = find_from(b, b"-", 0);
    let dash2 = match dash1 {
        Some(d) => find_from(b, b"-", d + 1),
        None => None,
    };
    if let (true, Some(d1), Some(d2)) = (b.len() >= 5, dash1, dash2) {
        let zz = substr(b, 0, d1)?;
        // Upstream passes dash2 as the substr *length*, not the end.
        let ll = substr(b, d1 + 1, d2)?;
        let ll_str = match core::str::from_utf8(&ll) {
            Ok(s) => s,
            Err(_) => return Err(NucnameError::NotANuclide),
        };
        // znum(ll) = id(ll) / 10^7.
        if id_str(ll_str)? / 10_000_000 != atoi(&zz) {
            return Err(NucnameError::NotANuclide);
        }
        return zzllaaam_to_id(nuc);
    }

    let nucstr = remove_substring(&to_upper(b), b"-");
    let nuclen = nucstr.len();
    if contains_substring(DIGITS, &substr(&nucstr, 0, 1)?) {
        if contains_substring(DIGITS, &substr(&nucstr, nuclen.wrapping_sub(1), nuclen)?) {
            // An integer living in a string.
            id(atoi(&nucstr))
        } else {
            // NIST-like, 242AM: no metastable flag is read.
            let newnuc = mul(atoi(&remove_characters(&nucstr, ALPHABET)), 10_000)?;
            match name_zz(&capitalize(&remove_characters(&nucstr, DIGITS))) {
                Some(z) => add(mul(10_000_000, z)?, newnuc),
                None => Err(NucnameError::NotANuclide),
            }
        }
    } else if contains_substring(ALPHABET, &substr(&nucstr, 0, 1)?) {
        let anum_str = remove_characters(&nucstr, ALPHABET);
        if anum_str.is_empty() {
            if let Some(z) = name_zz(&capitalize(&nucstr)) {
                return mul(10_000_000, z);
            }
        }
        let anum = atoi(&anum_str);
        if anum < 0 {
            return Err(NucnameError::NotANuclide);
        }
        let end_char = last_char(&nucstr)?;
        let newnuc = if end_char == b"M" {
            add(mul(10_000, anum)?, 1)?
        } else if contains_substring(DIGITS, &end_char) {
            mul(10_000, anum)?
        } else {
            return Err(NucnameError::NotANuclide);
        };
        let head = substr(&nucstr, 0, nuclen.wrapping_sub(1))?;
        match name_zz(&capitalize(&remove_characters(&head, DIGITS))) {
            Some(z) => add(mul(10_000_000, z)?, newnuc),
            None => Err(NucnameError::NotANuclide),
        }
    } else {
        Err(NucnameError::NotANuclide)
    }
}

/// Upstream `isnuclide(std::string)`: catches the two `nucname` exceptions,
/// so [`NucnameError::OutOfRange`] still propagates.
///
/// # Errors
///
/// [`NucnameError::OutOfRange`], [`NucnameError::Overflow`].
pub fn isnuclide_str(nuc: &str) -> NucResult<bool> {
    match id_str(nuc) {
        Ok(n) => isnuclide(n),
        Err(NucnameError::NotANuclide | NucnameError::IndeterminateNuclideForm) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Upstream `iselement(std::string)`: catches only `NotANuclide`.
///
/// # Errors
///
/// The other three [`NucnameError`]s.
pub fn iselement_str(nuc: &str) -> NucResult<bool> {
    match id_str(nuc) {
        Ok(n) => iselement(n),
        Err(NucnameError::NotANuclide) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Upstream `name(std::string)`: `name(id(nuc))`.
///
/// # Errors
///
/// As [`id_str`] and [`name`].
pub fn name_str(nuc: &str) -> NucResult<String> {
    name(id_str(nuc)?)
}

/// Upstream's string overloads of the integer `*_to_id` converters
/// (`zzaaam_to_id`, `zzzaaa_to_id`, `mcnp_to_id`, `cinder_to_id`,
/// `sza_to_id`): the string is read with [`atoi`] first.
///
/// # Errors
///
/// As `f`.
pub fn int_to_id_str(nuc: &str, f: fn(i32) -> NucResult<i32>) -> NucResult<i32> {
    f(atoi(nuc.as_bytes()))
}

// --------------------------------------------------------------- state ids

/// pyne's map from decay-data state ids to metastable indices
/// (`state_id_map`, built from `map_nuc_ids` and `map_metastable`).
///
/// **Caller-supplied**: the 922-entry table is ENSDF-derived
/// nuclear-structure data, which this crate does not ship (`AGENTS.md`).
/// The kernel differential exports pyne's table from libcyclus and builds
/// this from it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateIdMap {
    map: BTreeMap<i32, i32>,
}

impl StateIdMap {
    /// A map from `(state id, metastable index)` pairs; a repeated state id
    /// keeps its last index, as upstream's `state_id_map[k] = v` loop does.
    #[must_use]
    pub fn from_pairs(pairs: &[(i32, i32)]) -> Self {
        let mut map = BTreeMap::new();
        for (k, v) in pairs {
            map.insert(*k, *v);
        }
        Self { map }
    }

    /// Number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// `true` if there are no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// A state id (decay data) to an id. Upstream `state_id_to_id`, with the
/// map passed in. Upstream loads its own table on first use; here `map` is
/// that table.
///
/// # Errors
///
/// [`NucnameError::IndeterminateNuclideForm`] for an excited state id the
/// map lacks; [`NucnameError::Overflow`] where upstream overflows.
pub fn state_id_to_id(state: i32, map: &StateIdMap) -> NucResult<i32> {
    let zzzaaa = (state / 10_000) * 10_000;
    let state_number = state % 10_000;
    if state_number == 0 {
        return Ok(state);
    }
    match map.map.get(&state) {
        Some(m) => add(zzzaaa, *m),
        None => Err(NucnameError::IndeterminateNuclideForm),
    }
}

/// An id to its state id. Upstream `id_to_state_id`: the first map entry
/// keyed in `[nuc_id, nuc_id + 10000]` whose metastable index equals the
/// id's state.
///
/// # Errors
///
/// [`NucnameError::IndeterminateNuclideForm`] when none matches (upstream
/// first dereferences the `end()` iterator of a `std::map` there, which is
/// undefined but unobservable in the compiled reference);
/// [`NucnameError::Overflow`] where `nuc_id + 10000` overflows (upstream
/// then walks the map without end).
pub fn id_to_state_id(nuc_id: i32, map: &StateIdMap) -> NucResult<i32> {
    let state = nuc_id % 10_000;
    if state == 0 {
        return Ok(nuc_id);
    }
    let hi = add(nuc_id, 10_000)?;
    for (k, v) in map.map.range(nuc_id..=hi) {
        if *v == state {
            return Ok(*k);
        }
    }
    Err(NucnameError::IndeterminateNuclideForm)
}

// ------------------------------------------------------------ the tables

/// pyne's `name_zz` (`get_name_zz`), in `std::map` (byte) order. 114
/// symbols: no Nh (113), Mc (115), Ts (117) or Og (118). Element symbols,
/// not nuclear data.
const NAME_ZZ: [(&str, i32); 114] = [
    ("Ac", 89),
    ("Ag", 47),
    ("Al", 13),
    ("Am", 95),
    ("Ar", 18),
    ("As", 33),
    ("At", 85),
    ("Au", 79),
    ("B", 5),
    ("Ba", 56),
    ("Be", 4),
    ("Bh", 107),
    ("Bi", 83),
    ("Bk", 97),
    ("Br", 35),
    ("C", 6),
    ("Ca", 20),
    ("Cd", 48),
    ("Ce", 58),
    ("Cf", 98),
    ("Cl", 17),
    ("Cm", 96),
    ("Cn", 112),
    ("Co", 27),
    ("Cr", 24),
    ("Cs", 55),
    ("Cu", 29),
    ("Db", 105),
    ("Ds", 110),
    ("Dy", 66),
    ("Er", 68),
    ("Es", 99),
    ("Eu", 63),
    ("F", 9),
    ("Fe", 26),
    ("Fl", 114),
    ("Fm", 100),
    ("Fr", 87),
    ("Ga", 31),
    ("Gd", 64),
    ("Ge", 32),
    ("H", 1),
    ("He", 2),
    ("Hf", 72),
    ("Hg", 80),
    ("Ho", 67),
    ("Hs", 108),
    ("I", 53),
    ("In", 49),
    ("Ir", 77),
    ("K", 19),
    ("Kr", 36),
    ("La", 57),
    ("Li", 3),
    ("Lr", 103),
    ("Lu", 71),
    ("Lv", 116),
    ("Md", 101),
    ("Mg", 12),
    ("Mn", 25),
    ("Mo", 42),
    ("Mt", 109),
    ("N", 7),
    ("Na", 11),
    ("Nb", 41),
    ("Nd", 60),
    ("Ne", 10),
    ("Ni", 28),
    ("No", 102),
    ("Np", 93),
    ("O", 8),
    ("Os", 76),
    ("P", 15),
    ("Pa", 91),
    ("Pb", 82),
    ("Pd", 46),
    ("Pm", 61),
    ("Po", 84),
    ("Pr", 59),
    ("Pt", 78),
    ("Pu", 94),
    ("Ra", 88),
    ("Rb", 37),
    ("Re", 75),
    ("Rf", 104),
    ("Rg", 111),
    ("Rh", 45),
    ("Rn", 86),
    ("Ru", 44),
    ("S", 16),
    ("Sb", 51),
    ("Sc", 21),
    ("Se", 34),
    ("Sg", 106),
    ("Si", 14),
    ("Sm", 62),
    ("Sn", 50),
    ("Sr", 38),
    ("Ta", 73),
    ("Tb", 65),
    ("Tc", 43),
    ("Te", 52),
    ("Th", 90),
    ("Ti", 22),
    ("Tl", 81),
    ("Tm", 69),
    ("U", 92),
    ("V", 23),
    ("W", 74),
    ("Xe", 54),
    ("Y", 39),
    ("Yb", 70),
    ("Zn", 30),
    ("Zr", 40),
];

/// pyne's `fluka_zz` (`get_fluka_zz`), in byte order, values as the
/// compiled upstream holds them: `LITHIUM` is the octal literal
/// `030000000` = 6291456. FLUKA material names, not nuclear data.
const FLUKA_ZZ: [(&str, i32); 142] = [
    ("124-XE", 541240000),
    ("126-XE", 541260000),
    ("128-XE", 541280000),
    ("129-I", 531290000),
    ("130-XE", 541300000),
    ("131-XE", 541310000),
    ("132-XE", 541320000),
    ("134-XE", 541340000),
    ("135-CS", 551350000),
    ("135-XE", 541350000),
    ("136-XE", 541360000),
    ("137-CS", 551370000),
    ("230-TH", 902300000),
    ("232-TH", 902320000),
    ("233-U", 922330000),
    ("234-U", 922340000),
    ("235-U", 922350000),
    ("238-U", 922380000),
    ("239-PU", 940000000),
    ("241-AM", 950000000),
    ("90-SR", 380900000),
    ("99-TC", 430000000),
    ("ACTINIUM", 890000000),
    ("ALUMINUM", 130000000),
    ("ANTIMONY", 510000000),
    ("ARGON", 180000000),
    ("ARSENIC", 330000000),
    ("ASTATINE", 850000000),
    ("BARIUM", 560000000),
    ("BERKELIU", 970000000),
    ("BERYLLIU", 40000000),
    ("BISMUTH", 830000000),
    ("BOHRIUM", 1070000000),
    ("BORON", 50000000),
    ("BORON-10", 50100000),
    ("BORON-11", 50110000),
    ("BROMINE", 350000000),
    ("CADMIUM", 480000000),
    ("CALCIUM", 200000000),
    ("CALIFORN", 980000000),
    ("CARBON", 60000000),
    ("CERIUM", 580000000),
    ("CESIUM", 550000000),
    ("CHLORINE", 170000000),
    ("CHROMIUM", 240000000),
    ("COBALT", 270000000),
    ("COPERNIC", 1120000000),
    ("COPPER", 290000000),
    ("CURIUM", 960000000),
    ("DARMSTAD", 1100000000),
    ("DEUTERIU", 10020000),
    ("DUBNIUM", 1050000000),
    ("DYSPROSI", 660000000),
    ("EINSTEIN", 990000000),
    ("ERBIUM", 680000000),
    ("EUROPIUM", 630000000),
    ("FERMIUM", 1000000000),
    ("FLUORINE", 90000000),
    ("FRANCIUM", 870000000),
    ("GADOLINI", 640000000),
    ("GALLIUM", 310000000),
    ("GERMANIU", 320000000),
    ("GOLD", 790000000),
    ("HAFNIUM", 720000000),
    ("HASSIUM", 1080000000),
    ("HELIUM", 20000000),
    ("HELIUM-3", 20030000),
    ("HELIUM-4", 20040000),
    ("HOLMIUM", 670000000),
    ("HYDROG-1", 10010000),
    ("HYDROGEN", 10000000),
    ("INDIUM", 490000000),
    ("IODINE", 530000000),
    ("IRIDIUM", 770000000),
    ("IRON", 260000000),
    ("KRYPTON", 360000000),
    ("LANTHANU", 570000000),
    ("LAWRENCI", 1030000000),
    ("LEAD", 820000000),
    ("LITHIU-6", 30060000),
    ("LITHIU-7", 30070000),
    ("LITHIUM", 6291456),
    ("LUTETIUM", 710000000),
    ("MAGNESIU", 120000000),
    ("MANGANES", 250000000),
    ("MEITNERI", 1090000000),
    ("MENDELEV", 1010000000),
    ("MERCURY", 800000000),
    ("MOLYBDEN", 420000000),
    ("NEODYMIU", 600000000),
    ("NEON", 100000000),
    ("NEPTUNIU", 930000000),
    ("NICKEL", 280000000),
    ("NIOBIUM", 410000000),
    ("NITROGEN", 70000000),
    ("NOBELIUM", 1020000000),
    ("OSMIUM", 760000000),
    ("OXYGEN", 80000000),
    ("PALLADIU", 460000000),
    ("PHOSPHO", 150000000),
    ("PLATINUM", 780000000),
    ("POLONIUM", 840000000),
    ("POTASSIU", 190000000),
    ("PRASEODY", 590000000),
    ("PROMETHI", 610000000),
    ("PROTACTI", 910000000),
    ("RADIUM", 880000000),
    ("RADON", 860000000),
    ("RHENIUM", 750000000),
    ("RHODIUM", 450000000),
    ("ROENTGEN", 1110000000),
    ("RUBIDIUM", 370000000),
    ("RUTHENIU", 440000000),
    ("RUTHERFO", 1040000000),
    ("SAMARIUM", 620000000),
    ("SCANDIUM", 210000000),
    ("SEABORGI", 1060000000),
    ("SELENIUM", 340000000),
    ("SILICON", 140000000),
    ("SILVER", 470000000),
    ("SODIUM", 110000000),
    ("STRONTIU", 380000000),
    ("SULFUR", 160000000),
    ("TANTALUM", 730000000),
    ("TELLURIU", 520000000),
    ("TERBIUM", 650000000),
    ("THALLIUM", 810000000),
    ("THORIUM", 900000000),
    ("THULIUM", 690000000),
    ("TIN", 500000000),
    ("TITANIUM", 220000000),
    ("TRITIUM", 10040000),
    ("TUNGSTEN", 740000000),
    ("UNUNHEXI", 1160000000),
    ("UNUNQUAD", 1140000000),
    ("URANIUM", 920000000),
    ("VANADIUM", 230000000),
    ("XENON", 540000000),
    ("YTTERBIU", 700000000),
    ("YTTRIUM", 390000000),
    ("ZINC", 300000000),
    ("ZIRCONIU", 400000000),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn ok<T>(r: NucResult<T>) -> T {
        match r {
            Ok(v) => v,
            Err(e) => panic!("unexpected {e:?}"),
        }
    }

    #[test]
    fn id_reads_every_integer_form() {
        assert_eq!(ok(id(922350000)), 922350000);
        assert_eq!(ok(id(922350)), 922350000); // zzaaam
        assert_eq!(ok(id(92235)), 922350000); // MCNP
        assert_eq!(ok(id(95242)), 952420001); // MCNP Am-242m
        assert_eq!(ok(id(95642)), 952420000); // MCNP Am-242
        assert_eq!(ok(id(2350920)), 922350000); // CINDER
        assert_eq!(ok(id(92)), 920000000); // bare Z
        assert_eq!(id(-1), Err(NucnameError::NotANuclide));
        assert_eq!(id(1_000_001), Err(NucnameError::IndeterminateNuclideForm));
    }

    #[test]
    fn printers_follow_pyne() {
        assert_eq!(ok(name(952420001)), "Am242M");
        assert_eq!(ok(zzllaaam(952420001)), "95-Am-242m");
        assert_eq!(ok(serpent(920000000)), "U-nat");
        assert_eq!(ok(nist(922350000)), "235U");
        assert_eq!(ok(alara(922350000)), "u:235");
        assert_eq!(ok(cinder(922350000)), 2350920);
        assert_eq!(ok(mcnp(952420000)), 95642);
        assert_eq!(ok(sza(952420001)), 1095242);
        assert_eq!(ok(fluka(920000000)), "URANIUM");
        assert_eq!(ok(fluka_to_id("LITHIUM")), 6291456);
        // Nh is not in pyne's table: id() itself finds no form.
        assert_eq!(name(1130000000), Err(NucnameError::IndeterminateNuclideForm));
    }

    #[test]
    fn strings_parse_and_fail_as_upstream() {
        assert_eq!(ok(id_str("92-U-235m")), 922350001);
        assert_eq!(ok(id_str("u-235")), 922350000);
        assert_eq!(ok(id_str("242Am")), 952420000);
        assert_eq!(ok(id_str("9X2")), 90000000);
        assert_eq!(id_str("-"), Err(NucnameError::OutOfRange));
        assert_eq!(zzllaaam_to_id("AB"), Err(NucnameError::OutOfRange));
        assert_eq!(ok(alara_to_id("u:235")), 922350000);
        assert!(!ok(isnuclide_str("U")));
        assert!(ok(iselement_str("U")));
        assert_eq!(atoi(b"  -12x"), -12);
        assert_eq!(ok(int_to_id_str("922350", zzaaam_to_id)), 922350000);
    }

    #[test]
    fn overflow_is_refused() {
        assert_eq!(cinder_to_id(999_999_999), Err(NucnameError::Overflow));
        assert_eq!(zzzaaa_to_id(i32::MAX), Err(NucnameError::Overflow));
    }

    #[test]
    fn state_ids_use_the_supplied_map() {
        let m = StateIdMap::from_pairs(&[(952420002, 1)]);
        assert_eq!(m.len(), 1);
        assert!(!m.is_empty());
        assert_eq!(ok(state_id_to_id(952420002, &m)), 952420001);
        assert_eq!(ok(id_to_state_id(952420001, &m)), 952420002);
        assert_eq!(ok(state_id_to_id(952420000, &m)), 952420000);
        assert_eq!(
            id_to_state_id(952420003, &m),
            Err(NucnameError::IndeterminateNuclideForm)
        );
        assert_eq!(ok(groundstate(952420001)), 952420000);
    }
}
