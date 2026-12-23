// Ported from NJOY2016 `src/mathm.f90`
// (git commit ac5adf5f33d893e42f2eed7fb286b0d51c7580da):
//   - `erfc` l.447-634 (SLATEC `derfc`), `csevl` l.705-742,
//     `initds` l.1121-1150;
//   - `legndr` (as `legndr_kinematics`, moved 2026-12-18 from
//     `groupr/kinematics/shared.rs`); `legndr_groupr_matrix` is this port's
//     own textbook form from `groupr/matrix.rs`, not an upstream routine.
// Moved verbatim from `njoy-outram-park-fork/src/broadr/joint.rs` on
// 2026-12-18 (maintainer: "njoy math can live as njoy mod in petir"); only
// visibility changed and the first-call constants became a value.
// NJOY2016 is under a modified BSD 3-Clause (LANL/DOE) licence, GPL-compatible;
// this derivative file is distributed under AGPL-3.0-only as part of PETIR.
// This is a modified, non-LANL version, not endorsed by LANL/DOE. See
// LICENSE.njoy and NOTICE in this crate.

//! NJOY2016's `mathm.f90` special functions: SLATEC `derfc` with its
//! Chebyshev helpers `csevl` and `initds`, and the Legendre recursion in
//! two forms: [`legndr_kinematics`] (NJOY's `legndr`) and
//! [`legndr_groupr_matrix`] (GROUPR matrix's textbook form).
//!
//! Kept separate from [`crate::specfunc::erf`] (fdlibm) on purpose: NJOY's
//! BROADR, GROUPR and ACER call this routine, and code-to-code identity with
//! NJOY2016 needs its exact arithmetic.

use crate::mathf::RealMath;
use core::cmp::Ordering;
use alloc::vec::Vec;
// `sqrt` is `Real::sqrt` (libm, correctly rounded like the std `sqrt` the
// pre-move code called, so the same bits; every argument here is positive and
// finite). UFCS per gh:#1001; the `allow` is this crate's standard form.
#[allow(unused_imports)]
use crate::real::Real;


#[allow(clippy::excessive_precision, clippy::unreadable_literal)]
const ERFCS: [f64; 21] = [
    -0.49046121234691808039984544033376e-1,
    -0.14226120510371364237824741899631e+0,
    0.10035582187599795575754676712933e-1,
    -0.57687646997674847650827025509167e-3,
    0.27419931252196061034422160791471e-4,
    -0.11043175507344507604135381295905e-5,
    0.38488755420345036949961311498174e-7,
    -0.11808582533875466969631751801581e-8,
    0.32334215826050909646402930953354e-10,
    -0.79910159470045487581607374708595e-12,
    0.17990725113961455611967245486634e-13,
    -0.37186354878186926382316828209493e-15,
    0.71035990037142529711689908394666e-17,
    -0.12612455119155225832495424853333e-18,
    0.20916406941769294369170500266666e-20,
    -0.32539731029314072982364160000000e-22,
    0.47668672097976748332373333333333e-24,
    -0.65980120782851343155199999999999e-26,
    0.86550114699637626197333333333333e-28,
    -0.10788925177498064213333333333333e-29,
    0.12811883993017002666666666666666e-31,
];

#[allow(clippy::excessive_precision, clippy::unreadable_literal)]
const ERC2CS: [f64; 49] = [
    -0.6960134660230950112739150826197e-1,
    -0.4110133936262089348982212084666e-1,
    0.3914495866689626881561143705244e-2,
    -0.4906395650548979161280935450774e-3,
    0.7157479001377036380760894141825e-4,
    -0.1153071634131232833808232847912e-4,
    0.1994670590201997635052314867709e-5,
    -0.3642666471599222873936118430711e-6,
    0.6944372610005012589931277214633e-7,
    -0.1371220902104366019534605141210e-7,
    0.2788389661007137131963860348087e-8,
    -0.5814164724331161551864791050316e-9,
    0.1238920491752753181180168817950e-9,
    -0.2690639145306743432390424937889e-10,
    0.5942614350847910982444709683840e-11,
    -0.1332386735758119579287754420570e-11,
    0.3028046806177132017173697243304e-12,
    -0.6966648814941032588795867588954e-13,
    0.1620854541053922969812893227628e-13,
    -0.3809934465250491999876913057729e-14,
    0.9040487815978831149368971012975e-15,
    -0.2164006195089607347809812047003e-15,
    0.5222102233995854984607980244172e-16,
    -0.1269729602364555336372415527780e-16,
    0.3109145504276197583836227412951e-17,
    -0.7663762920320385524009566714811e-18,
    0.1900819251362745202536929733290e-18,
    -0.4742207279069039545225655999965e-19,
    0.1189649200076528382880683078451e-19,
    -0.3000035590325780256845271313066e-20,
    0.7602993453043246173019385277098e-21,
    -0.1935909447606872881569811049130e-21,
    0.4951399124773337881000042386773e-22,
    -0.1271807481336371879608621989888e-22,
    0.3280049600469513043315841652053e-23,
    -0.8492320176822896568924792422399e-24,
    0.2206917892807560223519879987199e-24,
    -0.5755617245696528498312819507199e-25,
    0.1506191533639234250354144051199e-25,
    -0.3954502959018796953104285695999e-26,
    0.1041529704151500979984645051733e-26,
    -0.2751487795278765079450178901333e-27,
    0.7290058205497557408997703680000e-28,
    -0.1936939645915947804077501098666e-28,
    0.5160357112051487298370054826666e-29,
    -0.1378419322193094099389644800000e-29,
    0.3691326793107069042251093333333e-30,
    -0.9909389590624365420653226666666e-31,
    0.2666491705195388413323946666666e-31,
];

#[allow(clippy::excessive_precision, clippy::unreadable_literal)]
const ERFCCS: [f64; 59] = [
    0.715179310202924774503697709496e-1,
    -0.265324343376067157558893386681e-1,
    0.171115397792085588332699194606e-2,
    -0.163751663458517884163746404749e-3,
    0.198712935005520364995974806758e-4,
    -0.284371241276655508750175183152e-5,
    0.460616130896313036969379968464e-6,
    -0.822775302587920842057766536366e-7,
    0.159214187277090112989358340826e-7,
    -0.329507136225284321486631665072e-8,
    0.722343976040055546581261153890e-9,
    -0.166485581339872959344695966886e-9,
    0.401039258823766482077671768814e-10,
    -0.100481621442573113272170176283e-10,
    0.260827591330033380859341009439e-11,
    -0.699111056040402486557697812476e-12,
    0.192949233326170708624205749803e-12,
    -0.547013118875433106490125085271e-13,
    0.158966330976269744839084032762e-13,
    -0.472689398019755483920369584290e-14,
    0.143587337678498478672873997840e-14,
    -0.444951056181735839417250062829e-15,
    0.140481088476823343737305537466e-15,
    -0.451381838776421089625963281623e-16,
    0.147452154104513307787018713262e-16,
    -0.489262140694577615436841552532e-17,
    0.164761214141064673895301522827e-17,
    -0.562681717632940809299928521323e-18,
    0.194744338223207851429197867821e-18,
    -0.682630564294842072956664144723e-19,
    0.242198888729864924018301125438e-19,
    -0.869341413350307042563800861857e-20,
    0.315518034622808557122363401262e-20,
    -0.115737232404960874261239486742e-20,
    0.428894716160565394623737097442e-21,
    -0.160503074205761685005737770964e-21,
    0.606329875745380264495069923027e-22,
    -0.231140425169795849098840801367e-22,
    0.888877854066188552554702955697e-23,
    -0.344726057665137652230718495566e-23,
    0.134786546020696506827582774181e-23,
    -0.531179407112502173645873201807e-24,
    0.210934105861978316828954734537e-24,
    -0.843836558792378911598133256738e-25,
    0.339998252494520890627359576337e-25,
    -0.137945238807324209002238377110e-25,
    0.563449031183325261513392634811e-26,
    -0.231649043447706544823427752700e-26,
    0.958446284460181015263158381226e-27,
    -0.399072288033010972624224850193e-27,
    0.167212922594447736017228709669e-27,
    -0.704599152276601385638803782587e-28,
    0.297976840286420635412357989444e-28,
    -0.126252246646061929722422632994e-28,
    0.539543870454248793985299653154e-29,
    -0.238099288253145918675346190062e-29,
    0.109905283010276157359726683750e-29,
    -0.486771374164496572732518677435e-30,
    0.152587726411035756763200828211e-30,
];

/// SLATEC `csevl` (`mathm.f90:705-742`): a Chebyshev series of `n` terms.
/// NaN if `cs` holds fewer than `n` coefficients.
pub fn csevl(x: f64, cs: &[f64], n: usize) -> f64 {
    let Some(terms) = cs.get(..n) else {
        return f64::NAN;
    };
    let (mut b0, mut b1, mut b2) = (0.0f64, 0.0f64, 0.0f64);
    let twox = 2.0 * x;
    for &c in terms.iter().rev() {
        b2 = b1;
        b1 = b0;
        b0 = twox * b1 - b2 + c;
    }
    let _ = b2;
    (b0 - b2) / 2.0
}

/// SLATEC `initds` (`mathm.f90:1121-1150`). The error sum adds each
/// coefficient **as a default (single-precision) real**, `abs(real(os(i)))`.
pub fn initds(os: &[f64], eta: f64) -> usize {
    let mut err = 0.0f64;
    let mut i = 0usize;
    for (index, &c) in os.iter().enumerate().rev() {
        // Upstream's `while err <= eta`: a NaN stops it too.
        if !matches!(err.partial_cmp(&eta), Some(Ordering::Less | Ordering::Equal)) {
            break;
        }
        i = index + 1;
        err += f64::from((c as f32).abs());
    }
    i
}

/// `derfc`'s first-call constants (the `save`d `nterf`, `nterfc`, `nterc2`,
/// `xsml`, `xmax`, `sqeps` of `mathm.f90:447-634`). PETIR is `no_std` and has
/// no once-cell, so a caller that calls [`erfc_with`] often computes these
/// once with [`ErfcConsts::compute`] and keeps them (njoy does, in a
/// `OnceLock`); [`erfc`] recomputes them on every call.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ErfcConsts {
    /// Terms of `erfcs` used (series for `|x| <= 1`).
    pub nterf: usize,
    /// Terms of `erfccs` used (series for `x^2 > 4`).
    pub nterfc: usize,
    /// Terms of `erc2cs` used (series for `1 < x^2 <= 4`).
    pub nterc2: usize,
    /// Below this `erfc` is 2.
    pub xsml: f64,
    /// Above this `erfc` underflows to 0.
    pub xmax: f64,
    /// Below this `|x|`, `erfc = 1 - 2x/sqrt(pi)`.
    pub sqeps: f64,
}

impl ErfcConsts {
    /// The constants exactly as `derfc` sets them on its first call.
    #[must_use]
    pub fn compute() -> Self {
        let d1mach1 = f64::MIN_POSITIVE; // tiny(one)
        let d1mach3 = 2.0f64.r_powi(-53); // two**(-digits(one))
        let eta = d1mach3 / 10.0;
        let txmax = Real::sqrt(-(SQRTPI * d1mach1).r_ln());
        ErfcConsts {
            nterf: initds(&ERFCS, eta),
            nterfc: initds(&ERFCCS, eta),
            nterc2: initds(&ERC2CS, eta),
            xsml: -Real::sqrt(-(SQRTPI * d1mach3).r_ln()),
            xmax: txmax - txmax.r_ln() / (2.0 * txmax) - 1.0 / 10.0,
            sqeps: Real::sqrt(2.0 * d1mach3),
        }
    }
}

#[allow(clippy::excessive_precision)]
/// `sqrtpi` as `derfc` declares it (`mathm.f90`), to its 33 digits.
pub const SQRTPI: f64 = 1.772_453_850_905_516_027_298_167_483_341_15;

/// SLATEC `derfc` as NJOY carries it (`mathm.f90:447-634`), with its
/// first-call constants passed in. Bit-identical to NJOY2016's routine as
/// ported in `njoy-outram-park-fork` (the same code, moved here 2026-12-18).
#[must_use]
pub fn erfc_with(x: f64, c: &ErfcConsts) -> f64 {
    if x <= c.xsml {
        return 2.0;
    }
    if x > c.xmax {
        return 0.0;
    }
    let mut y = x.abs();
    if y <= 1.0 {
        if y < c.sqeps {
            return 1.0 - 2.0 * x / SQRTPI;
        }
        return 1.0 - x * (1.0 + csevl(2.0 * x * x - 1.0, &ERFCS, c.nterf));
    }
    y *= y;
    let mut v = if y <= 4.0 {
        let xx = (8.0 / y - 5.0) / 3.0;
        (-y).r_exp() / x.abs() * (1.0 / 2.0 + csevl(xx, &ERC2CS, c.nterc2))
    } else {
        let xx = 8.0 / y - 1.0;
        (-y).r_exp() / x.abs() * (1.0 / 2.0 + csevl(xx, &ERFCCS, c.nterfc))
    };
    if x < 0.0 {
        v = 2.0 - v;
    }
    v
}

/// [`erfc_with`] with the constants computed on this call. Same bits; slower,
/// since `initds` runs each time. Keep an [`ErfcConsts`] for hot loops.
#[must_use]
pub fn erfc(x: f64) -> f64 {
    erfc_with(x, &ErfcConsts::compute())
}

/// Legendre polynomials `P_0(x) .. P_np(x)`, **GROUPR kinematics and ACER
/// form**: NJOY's own `legndr` (`mathm.f90`), `p[l] = P_l(x)` for
/// `l = 0 ..= np`. `x` is a direction cosine in `[-1, 1]` (dimensionless).
///
/// NJOY's difference form of `P_{i+1} = ((2i+1) x P_i - i P_{i-1}) / (i+1)`,
/// `g = x P_i`, `h = g - P_{i-1}`, `P_{i+1} = h + g - h/(i+1)`, matching its
/// round-off bit for bit. Moved 2026-12-18 from `njoy-outram-park-fork`'s
/// `groupr::kinematics::shared::legndr`, which calls this (as do ACER's
/// `acensd`, `acelf6`, `charged_coulomb` and GROUPR's `two_body`,
/// `charged_elastic` and the kinematics evaluators).
///
/// Not the same bits as [`legndr_groupr_matrix`]: see there.
#[must_use]
pub fn legndr_kinematics(x: f64, np: usize) -> Vec<f64> {
    let mut p = Vec::with_capacity(np + 1);
    p.push(1.0);
    if np >= 1 {
        p.push(x);
    }
    let (mut previous, mut current) = (1.0_f64, x);
    for i in 1..np {
        let g = x * current;
        let h = g - previous;
        let next = h + g - h / ((i + 1) as f64);
        p.push(next);
        previous = current;
        current = next;
    }
    p
}

/// Legendre polynomials `P_0(x) .. P_lmax(x)`, **GROUPR matrix form**: the
/// textbook recurrence `(l+1) P_{l+1} = (2l+1) x P_l - l P_{l-1}`, as
/// `njoy-outram-park-fork`'s `groupr::matrix` evaluates the lab-cosine
/// moments of its two-body feed (`getdis`, `groupr.f90:9522,9554`). Moved
/// 2026-12-18 from that module's private `legendre`, the same code.
///
/// **Not NJOY's arithmetic.** Upstream `getdis` calls `legndr`, which is
/// [`legndr_kinematics`]; this port wrote the textbook form instead, so the
/// two can differ in the last bits. Kept separate, not merged, so moving
/// it did not move any GROUPR matrix value; switching GROUPR to
/// [`legndr_kinematics`] is a measured change for its own issue.
#[must_use]
pub fn legndr_groupr_matrix(x: f64, lmax: usize) -> Vec<f64> {
    let mut p = Vec::with_capacity(lmax + 1);
    p.push(1.0);
    if lmax >= 1 {
        p.push(x);
    }
    let (mut previous, mut current) = (1.0_f64, x);
    for l in 1..lmax {
        let next = ((2 * l + 1) as f64 * x * current - l as f64 * previous) / (l + 1) as f64;
        p.push(next);
        previous = current;
        current = next;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// The subscript-free forms give the bits of the indexed ones they
    /// replaced (kept here, in test code, as the reference).
    #[test]
    fn subscript_free_forms_match_the_indexed_ones_bit_for_bit() {
        for &x in &[-1.0, -0.83, -0.2, 0.0, 0.17, 0.61, 0.999, 1.0] {
            for n in [0usize, 1, 2, 7, ERFCS.len()] {
                let (mut b0, mut b1, mut b2) = (0.0f64, 0.0f64, 0.0f64);
                for i in 1..=n {
                    b2 = b1;
                    b1 = b0;
                    b0 = 2.0 * x * b1 - b2 + ERFCS[n - i];
                }
                assert_eq!(csevl(x, &ERFCS, n).to_bits(), ((b0 - b2) / 2.0).to_bits(), "{x} {n}");
            }
            for order in [2usize, 3, 20, 64] {
                let mut kinematics = vec![1.0, x];
                let mut matrix = vec![1.0, x];
                for l in 1..order {
                    let g = x * kinematics[l];
                    let h = g - kinematics[l - 1];
                    kinematics.push(h + g - h / ((l + 1) as f64));
                    matrix.push(
                        ((2 * l + 1) as f64 * x * matrix[l] - l as f64 * matrix[l - 1])
                            / (l + 1) as f64,
                    );
                }
                let bits = |v: &[f64]| v.iter().map(|y| y.to_bits()).collect::<Vec<_>>();
                assert_eq!(bits(&legndr_kinematics(x, order)), bits(&kinematics), "{x} {order}");
                assert_eq!(bits(&legndr_groupr_matrix(x, order)), bits(&matrix), "{x} {order}");
            }
        }
        let d1mach3 = 2.0f64.r_powi(-53);
        for os in [&ERFCS[..], &ERFCCS[..], &ERC2CS[..], &[][..]] {
            for eta in [d1mach3 / 10.0, 1e-8, 1.0, -1.0, f64::NAN] {
                let (mut err, mut ii, mut i) = (0.0f64, 0usize, 0usize);
                while err <= eta && ii < os.len() {
                    ii += 1;
                    i = os.len() + 1 - ii;
                    err += f64::from((os[i - 1] as f32).abs());
                }
                assert_eq!(initds(os, eta), i, "{eta}");
            }
        }
        assert!(csevl(0.5, &ERFCS, ERFCS.len() + 1).is_nan());
    }

    /// Closed forms and symmetry: `erfc(0) = 1`, `erfc(-x) = 2 - erfc(x)`,
    /// and agreement with PETIR's fdlibm `erfc` to a few ulp over the
    /// ranges NJOY uses (both are under 1e-15 relative in the body).
    #[test]
    fn derfc_matches_closed_forms_and_fdlibm() {
        assert_eq!(erfc(0.0), 1.0);
        for &x in &[1e-9, 0.3, 0.9, 1.0, 1.7, 2.0, 3.5, 6.0, 12.0, 26.0] {
            let a = erfc(x);
            let b = crate::specfunc::erf::erfc(x);
            assert!(((a - b) / b).abs() < 5e-15, "x = {x}: {a} vs {b}");
            assert_eq!(erfc(-x), 2.0 - a, "x = {x}");
        }
        assert_eq!(erfc(30.0), 0.0);
        assert_eq!(erfc(-30.0), 2.0);
    }

    /// The constants are what `derfc` computes on its first call: term
    /// counts within the tables, and `xmax` past which `erfc` underflows.
    #[test]
    fn first_call_constants() {
        let c = ErfcConsts::compute();
        assert!(c.nterf <= ERFCS.len() && c.nterf > 10, "{c:?}");
        assert!(c.nterfc <= ERFCCS.len() && c.nterc2 <= ERC2CS.len(), "{c:?}");
        assert!(c.xmax > 26.0 && c.xmax < 27.5, "{c:?}");
        assert_eq!(c, ErfcConsts::compute());
    }

    /// Both Legendre forms against the closed forms `P_2 = (3x^2 - 1)/2`,
    /// `P_3 = (5x^3 - 3x)/2`, `P_4 = (35x^4 - 30x^2 + 3)/8`, the short
    /// cases `n = 0, 1`, and each other to round-off (they are different
    /// arithmetic, so equality of bits is not asserted).
    #[test]
    fn both_legendre_forms_match_closed_forms() {
        for f in [legndr_kinematics as fn(f64, usize) -> Vec<f64>, legndr_groupr_matrix] {
            assert_eq!(f(0.7, 0), vec![1.0]);
            assert_eq!(f(0.7, 1), vec![1.0, 0.7]);
            for &x in &[-1.0, -0.6, 0.0, 0.3, 0.95, 1.0] {
                let p = f(x, 4);
                let want = [
                    1.0,
                    x,
                    0.5 * (3.0 * x * x - 1.0),
                    0.5 * (5.0 * x * x * x - 3.0 * x),
                    (35.0 * x * x * x * x - 30.0 * x * x + 3.0) / 8.0,
                ];
                for (l, (&a, &b)) in p.iter().zip(want.iter()).enumerate() {
                    assert!((a - b).abs() < 1e-14, "x = {x}, l = {l}: {a} vs {b}");
                }
            }
        }
        for &x in &[-0.83, 0.17, 0.61] {
            let (a, b) = (legndr_kinematics(x, 20), legndr_groupr_matrix(x, 20));
            for l in 0..=20 {
                assert!((a[l] - b[l]).abs() < 1e-13, "x = {x}, l = {l}");
            }
        }
    }
}
