// SPDX-License-Identifier: AGPL-3.0-only

//! **Tally arithmetic** as `openmc.Tally` does it: `+ - * / **` between tallies
//! and with numbers, `summation`, `average` and `get_slice`
//! (`openmc/tallies.py`, OpenMC v0.16.0, MIT; gh:#2234).
//!
//! A [`DerivedTally`] holds OpenMC's `mean` and `std_dev` arrays, shaped
//! (filter bins, nuclides, scores), with what names each axis. Uncertainties
//! are propagated as upstream does, assuming independent operands.
//! Reductions add in NumPy's order, so the numbers are OpenMC's to the bit.
//!
//! Differences from Python: filter bins are sliced and summed by index, not by
//! value, and `sparse` (a storage choice that changes no number) is not
//! ported. A tensor product of filters is refused by OpenMC itself.

use core::ops::{Add, Div, Mul, Neg, Sub};

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::material::nuclide::Nuclide;
use crate::tally::filter::FilterKind;
use crate::tally::tally::Tally;

/// One filter axis of a [`DerivedTally`].
#[derive(Debug, Clone, PartialEq)]
pub struct DerivedFilter {
    /// What filter it is: two tallies share a filter when these are equal.
    pub key: String,
    /// Its number of bins.
    pub num_bins: usize,
}

/// The axis a tally filter makes.
fn derived_filter(f: &FilterKind) -> DerivedFilter {
    DerivedFilter { key: format!("{f:?}"), num_bins: f.n_bins() }
}

/// A tally's results, or what arithmetic on them gave.
#[derive(Debug, Clone, PartialEq)]
pub struct DerivedTally {
    /// The filters, outermost first.
    pub filters: Vec<DerivedFilter>,
    /// `Tally.nuclides`.
    pub nuclides: Vec<String>,
    /// `Tally.scores`.
    pub scores: Vec<String>,
    /// `Tally.mean`, row-major over (filter bins, nuclides, scores).
    pub mean: Vec<f64>,
    /// `Tally.std_dev`, as `mean`.
    pub std_dev: Vec<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl Op {
    fn symbol(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::Div => "/",
            Op::Pow => "^",
        }
    }
}

/// `np.nan_to_num` after the infinities are zeroed, as `hybrid_product` does.
fn finite(x: f64) -> f64 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}

/// `array ** scalar`, with NumPy's special exponents.
fn power(x: f64, p: f64) -> f64 {
    if p == 2.0 {
        x * x
    } else if p == 0.5 {
        x.sqrt()
    } else if p == -1.0 {
        1.0 / x
    } else if p == 1.0 {
        x
    } else {
        petir::real::powf(x, p)
    }
}

/// NumPy's `pairwise_sum` (`numpy/_core/src/umath/loops_utils.h.src`).
fn pairwise_sum(a: &[f64]) -> f64 {
    let n = a.len();
    if n < 8 {
        a.iter().fold(-0.0, |sum, &x| sum + x)
    } else if n <= 128 {
        let mut r = [a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7]];
        let blocks = n - n % 8;
        for chunk in a[8..blocks].chunks_exact(8) {
            for (r, &x) in r.iter_mut().zip(chunk) {
                *r += x;
            }
        }
        let sum = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        a[blocks..].iter().fold(sum, |sum, &x| sum + x)
    } else {
        let mut half = n / 2;
        half -= half % 8;
        pairwise_sum(&a[..half]) + pairwise_sum(&a[half..])
    }
}

/// `np.sum` over `picked` positions of an axis: `outer` blocks before it,
/// `len` positions long, `inner` values after it. A contiguous axis
/// (`inner == 1`) is summed pairwise, any other slice by slice, as NumPy does.
fn sum_axis(a: &[f64], (outer, len, inner): (usize, usize, usize), picked: &[usize]) -> Vec<f64> {
    let mut out = Vec::with_capacity(outer * inner);
    for o in 0..outer {
        let block = &a[o * len * inner..(o + 1) * len * inner];
        if inner == 1 {
            let taken: Vec<f64> = picked.iter().map(|&p| block[p]).collect();
            out.push(pairwise_sum(&taken));
        } else {
            for i in 0..inner {
                let mut values = picked.iter().map(|&p| block[p * inner + i]);
                let first = values.next().unwrap_or(0.0);
                out.push(values.fold(first, |sum, x| sum + x));
            }
        }
    }
    out
}

/// The values at `picked` positions of an axis.
fn take_axis(a: &[f64], (outer, len, inner): (usize, usize, usize), picked: &[usize]) -> Vec<f64> {
    let mut out = Vec::with_capacity(outer * picked.len() * inner);
    for o in 0..outer {
        for &p in picked {
            out.extend_from_slice(&a[(o * len + p) * inner..(o * len + p + 1) * inner]);
        }
    }
    out
}

/// Which axis a reduction or a slice is over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TallyAxis<'a> {
    /// The `i`-th filter.
    Filter(usize),
    /// The named nuclides.
    Nuclides(&'a [&'a str]),
    /// The named scores.
    Scores(&'a [&'a str]),
}

impl DerivedTally {
    /// The results of `tally` after `n_realizations` batches; `nuclides` is
    /// the list the run used.
    #[must_use]
    pub fn from_tally(tally: &Tally, nuclides: &[Nuclide], n_realizations: u64) -> DerivedTally {
        let mut filters = Vec::new();
        let mut names = vec![String::from("total")];
        for f in &tally.filters {
            match f {
                FilterKind::Nuclide(bins) => {
                    names = bins
                        .nuclides
                        .iter()
                        .map(|n| match n.and_then(|n| nuclides.get(n)) {
                            Some(nuclide) => nuclide.name.clone(),
                            None => String::from("total"),
                        })
                        .collect();
                }
                _ => filters.push(derived_filter(f)),
            }
        }
        let scores = tally
            .scores
            .iter()
            .map(|&s| match crate::pyapi::xml_export::score_name(s) {
                Ok(name) => name,
                Err(_) => format!("{s:?}"),
            })
            .collect();
        let n = n_realizations as f64;
        let mean: Vec<f64> = tally.bins.iter().map(|b| b.sum / n).collect();
        let std_dev = tally
            .bins
            .iter()
            .zip(&mean)
            .map(|(b, &m)| if m.abs() > 0.0 { ((b.sum_sq / n - m * m) / (n - 1.0)).sqrt() } else { 0.0 })
            .collect();
        DerivedTally { filters, nuclides: names, scores, mean, std_dev }
    }

    /// The number of filter bins (the flattened first axis).
    #[must_use]
    pub fn num_filter_bins(&self) -> usize {
        self.filters.iter().map(|f| f.num_bins).product()
    }

    /// `(mean, std_dev)` at filter bin `filter`, nuclide `nuclide`, score
    /// `score`.
    #[must_use]
    pub fn at(&self, filter: usize, nuclide: usize, score: usize) -> (f64, f64) {
        let i = (filter * self.nuclides.len() + nuclide) * self.scores.len() + score;
        (self.mean[i], self.std_dev[i])
    }

    /// `_align_tally_data`: this tally's and `other`'s values on the combined
    /// (filter bins, nuclides, scores) axes.
    fn align(&self, other: &DerivedTally) -> (DerivedTally, DerivedTally) {
        let mut filters = self.filters.clone();
        filters.extend(other.filters.iter().filter(|f| !self.filters.contains(f)).cloned());
        let entry_nuclides = self.nuclides == other.nuclides;
        let entry_scores = self.scores == other.scores;
        let spread = |t: &DerivedTally, is_self: bool| {
            let n_bins: usize = filters.iter().map(|f| f.num_bins).product();
            let nn = if entry_nuclides { self.nuclides.len() } else { self.nuclides.len() * other.nuclides.len() };
            let ns = if entry_scores { self.scores.len() } else { self.scores.len() * other.scores.len() };
            let mut mean = Vec::with_capacity(n_bins * nn * ns);
            let mut std_dev = Vec::with_capacity(n_bins * nn * ns);
            for bin in 0..n_bins {
                // This bin's digit on each combined filter, then `t`'s own
                // flat bin.
                let mut own = 0usize;
                let mut stride = n_bins;
                let digits: Vec<usize> = filters
                    .iter()
                    .map(|f| {
                        stride /= f.num_bins.max(1);
                        (bin / stride) % f.num_bins.max(1)
                    })
                    .collect();
                for f in &t.filters {
                    let d = filters.iter().position(|g| g == f).map_or(0, |p| digits[p]);
                    own = own * f.num_bins + d;
                }
                for n in 0..nn {
                    let tn = match (entry_nuclides, is_self) {
                        (true, _) => n,
                        (false, true) => n / other.nuclides.len(),
                        (false, false) => n % other.nuclides.len(),
                    };
                    for s in 0..ns {
                        let ts = match (entry_scores, is_self) {
                            (true, _) => s,
                            (false, true) => s / other.scores.len(),
                            (false, false) => s % other.scores.len(),
                        };
                        let (m, d) = t.at(own, tn, ts);
                        mean.push(m);
                        std_dev.push(d);
                    }
                }
            }
            (mean, std_dev)
        };
        let nuclides: Vec<String> = if entry_nuclides {
            self.nuclides.clone()
        } else {
            self.nuclides.iter().flat_map(|a| other.nuclides.iter().map(move |b| (a, b))).map(|(a, b)| format!("({a} @ {b})")).collect()
        };
        let scores: Vec<String> = if entry_scores {
            self.scores.clone()
        } else {
            self.scores.iter().flat_map(|a| other.scores.iter().map(move |b| (a, b))).map(|(a, b)| format!("({a} @ {b})")).collect()
        };
        let (mean, std_dev) = spread(self, true);
        let a = DerivedTally { filters: filters.clone(), nuclides: nuclides.clone(), scores: scores.clone(), mean, std_dev };
        let (mean, std_dev) = spread(other, false);
        (a, DerivedTally { filters: filters.clone(), nuclides, scores, mean, std_dev })
    }

    /// `hybrid_product` with its default products.
    fn hybrid(&self, other: &DerivedTally, op: Op) -> DerivedTally {
        let (a, b) = self.align(other);
        let mut out = a.clone();
        for i in 0..a.mean.len() {
            let (am, ad, bm, bd) = (a.mean[i], a.std_dev[i], b.mean[i], b.std_dev[i]);
            let (mean, std_dev) = match op {
                Op::Add => (am + bm, (ad * ad + bd * bd).sqrt()),
                Op::Sub => (am - bm, (ad * ad + bd * bd).sqrt()),
                Op::Mul | Op::Div => {
                    let (ra, rb) = (ad / am, bd / bm);
                    let mean = if op == Op::Mul { am * bm } else { am / bm };
                    (mean, mean.abs() * (ra * ra + rb * rb).sqrt())
                }
                Op::Pow => {
                    let first = (bm / am) * ad;
                    let second = petir::real::ln(am) * bd;
                    let mean = petir::real::powf(am, bm);
                    (mean, mean.abs() * (first * first + second * second).sqrt())
                }
            };
            out.mean[i] = finite(mean);
            out.std_dev[i] = finite(std_dev);
        }
        // `cross_score`: a sum or difference of one score keeps its name.
        out.scores = out
            .scores
            .iter()
            .map(|s| {
                if self.scores != other.scores {
                    s.replacen(" @ ", &format!(" {} ", op.symbol()), 1)
                } else if matches!(op, Op::Add | Op::Sub) {
                    s.clone()
                } else {
                    format!("({s} {} {s})", op.symbol())
                }
            })
            .collect();
        out.nuclides = out.nuclides.iter().map(|n| n.replacen(" @ ", &format!(" {} ", op.symbol()), 1)).collect();
        out
    }

    fn map(&self, f: impl Fn(f64, f64) -> (f64, f64)) -> DerivedTally {
        let mut out = self.clone();
        for (m, d) in out.mean.iter_mut().zip(out.std_dev.iter_mut()) {
            (*m, *d) = f(*m, *d);
        }
        out
    }

    /// `self ** power` for a number.
    #[must_use]
    pub fn powf(&self, exponent: f64) -> DerivedTally {
        self.map(|m, d| {
            let mean = power(m, exponent);
            (mean, (mean * exponent * (d / m)).abs())
        })
    }

    /// `self ** other` for a tally.
    #[must_use]
    pub fn pow(&self, other: &DerivedTally) -> DerivedTally {
        self.hybrid(other, Op::Pow)
    }

    /// `abs(self)`.
    #[must_use]
    pub fn abs(&self) -> DerivedTally {
        self.map(|m, d| (m.abs(), d))
    }

    /// The axis as (blocks before, its length, values after), and the
    /// positions `axis` and `filter_bins` pick on it.
    fn axis(&self, axis: TallyAxis<'_>, filter_bins: &[usize]) -> Result<((usize, usize, usize), Vec<usize>), String> {
        let (nf, nn, ns) = (self.num_filter_bins(), self.nuclides.len(), self.scores.len());
        let named = |all: &[String], wanted: &[&str]| -> Result<Vec<usize>, String> {
            wanted
                .iter()
                .map(|w| all.iter().position(|a| a == w).ok_or_else(|| format!("tally has no '{w}'")))
                .collect()
        };
        Ok(match axis {
            TallyAxis::Filter(i) => {
                let Some(filter) = self.filters.get(i) else {
                    return Err(format!("tally has no filter {i}"));
                };
                let outer = self.filters[..i].iter().map(|f| f.num_bins).product();
                let inner = self.filters[i + 1..].iter().map(|f| f.num_bins).product::<usize>() * nn * ns;
                let picked = if filter_bins.is_empty() { (0..filter.num_bins).collect() } else { filter_bins.to_vec() };
                if picked.iter().any(|&p| p >= filter.num_bins) {
                    return Err(format!("filter {i} has {} bins", filter.num_bins));
                }
                ((outer, filter.num_bins, inner), picked)
            }
            TallyAxis::Nuclides(wanted) => ((nf, nn, ns), named(&self.nuclides, wanted)?),
            TallyAxis::Scores(wanted) => ((nf * nn, ns, 1), named(&self.scores, wanted)?),
        })
    }

    fn reduced(&self, axis: TallyAxis<'_>, filter_bins: &[usize], average: bool) -> Result<DerivedTally, String> {
        let (shape, picked) = self.axis(axis, filter_bins)?;
        let squares: Vec<f64> = self.std_dev.iter().map(|d| d * d).collect();
        let count = picked.len() as f64;
        let mut mean = sum_axis(&self.mean, shape, &picked);
        let mut std_dev = sum_axis(&squares, shape, &picked);
        if average {
            mean.iter_mut().for_each(|m| *m /= count);
            std_dev.iter_mut().for_each(|d| *d = *d / count / count);
        }
        std_dev.iter_mut().for_each(|d| *d = d.sqrt());
        let mut out = DerivedTally { mean, std_dev, ..self.clone() };
        let op = if average { "avg" } else { "sum" };
        match axis {
            TallyAxis::Filter(i) => {
                out.filters[i] = DerivedFilter { key: format!("{op}({}, {picked:?})", self.filters[i].key), num_bins: 1 };
            }
            TallyAxis::Nuclides(wanted) => out.nuclides = vec![format!("{op}({})", wanted.join(", "))],
            TallyAxis::Scores(wanted) => out.scores = vec![format!("{op}({})", wanted.join(", "))],
        }
        Ok(out)
    }

    /// `Tally.diagonalize_filter(new_filter, filter_position)`: each run of
    /// `new_filter.num_bins` filter bins is laid along the diagonal of a
    /// square block, zero elsewhere. `filter_position` places the new filter
    /// as Python's `list.insert` does, so OpenMC's default of `-1` puts it
    /// before the last filter (its docstring says last).
    ///
    /// # Errors
    ///
    /// A filter the tally already has, or one whose bin count does not divide
    /// the tally's.
    pub fn diagonalize_filter(&self, new_filter: &FilterKind, filter_position: isize) -> Result<DerivedTally, String> {
        let added = derived_filter(new_filter);
        if self.filters.iter().any(|f| f.key == added.key) {
            return Err(format!("tally already has the filter {}", added.key));
        }
        let (bins, width) = (added.num_bins, added.num_bins.max(1));
        let total = self.num_filter_bins();
        if bins == 0 || total % width != 0 {
            return Err(format!("{total} filter bins do not divide into {bins}"));
        }
        let entry = self.nuclides.len() * self.scores.len();
        let diagonal = |values: &[f64]| {
            let mut out = vec![0.0; total * bins * entry];
            for row in 0..total {
                let to = (row / width * bins * bins + row % width * (bins + 1)) * entry;
                out[to..to + entry].copy_from_slice(&values[row * entry..(row + 1) * entry]);
            }
            out
        };
        let len = self.filters.len();
        let position = if filter_position < 0 {
            len.saturating_sub(filter_position.unsigned_abs())
        } else {
            len.min(filter_position.unsigned_abs())
        };
        let mut filters = self.filters.clone();
        filters.insert(position, added);
        Ok(DerivedTally {
            filters,
            nuclides: self.nuclides.clone(),
            scores: self.scores.clone(),
            mean: diagonal(&self.mean),
            std_dev: diagonal(&self.std_dev),
        })
    }

    /// `Tally.summation` over one axis; `filter_bins` picks bins of a filter
    /// axis (empty: all of them).
    ///
    /// # Errors
    ///
    /// A filter, bin, nuclide or score the tally does not have.
    pub fn summation(&self, axis: TallyAxis<'_>, filter_bins: &[usize]) -> Result<DerivedTally, String> {
        self.reduced(axis, filter_bins, false)
    }

    /// `Tally.average` over one axis, as [`Self::summation`].
    ///
    /// # Errors
    ///
    /// As [`Self::summation`].
    pub fn average(&self, axis: TallyAxis<'_>, filter_bins: &[usize]) -> Result<DerivedTally, String> {
        self.reduced(axis, filter_bins, true)
    }

    /// `Tally.get_slice` of one axis: the picked bins, in the order given for
    /// nuclides and scores and in ascending order for a filter.
    ///
    /// # Errors
    ///
    /// As [`Self::summation`].
    pub fn get_slice(&self, axis: TallyAxis<'_>, filter_bins: &[usize]) -> Result<DerivedTally, String> {
        let (shape, mut picked) = self.axis(axis, filter_bins)?;
        if matches!(axis, TallyAxis::Filter(_)) {
            picked.sort_unstable();
            picked.dedup();
        }
        let mut out = DerivedTally {
            mean: take_axis(&self.mean, shape, &picked),
            std_dev: take_axis(&self.std_dev, shape, &picked),
            ..self.clone()
        };
        match axis {
            TallyAxis::Filter(i) => {
                out.filters[i] = DerivedFilter { key: format!("slice({}, {picked:?})", self.filters[i].key), num_bins: picked.len() };
            }
            TallyAxis::Nuclides(_) => out.nuclides = picked.iter().map(|&p| self.nuclides[p].clone()).collect(),
            TallyAxis::Scores(_) => out.scores = picked.iter().map(|&p| self.scores[p].clone()).collect(),
        }
        Ok(out)
    }
}

impl Add<&DerivedTally> for &DerivedTally {
    type Output = DerivedTally;
    fn add(self, other: &DerivedTally) -> DerivedTally {
        self.hybrid(other, Op::Add)
    }
}

impl Sub<&DerivedTally> for &DerivedTally {
    type Output = DerivedTally;
    fn sub(self, other: &DerivedTally) -> DerivedTally {
        self.hybrid(other, Op::Sub)
    }
}

impl Mul<&DerivedTally> for &DerivedTally {
    type Output = DerivedTally;
    fn mul(self, other: &DerivedTally) -> DerivedTally {
        self.hybrid(other, Op::Mul)
    }
}

impl Div<&DerivedTally> for &DerivedTally {
    type Output = DerivedTally;
    fn div(self, other: &DerivedTally) -> DerivedTally {
        self.hybrid(other, Op::Div)
    }
}

impl Add<f64> for &DerivedTally {
    type Output = DerivedTally;
    fn add(self, x: f64) -> DerivedTally {
        self.map(|m, d| (m + x, d))
    }
}

impl Sub<f64> for &DerivedTally {
    type Output = DerivedTally;
    fn sub(self, x: f64) -> DerivedTally {
        self.map(|m, d| (m - x, d))
    }
}

impl Mul<f64> for &DerivedTally {
    type Output = DerivedTally;
    fn mul(self, x: f64) -> DerivedTally {
        self.map(|m, d| (m * x, d * x.abs()))
    }
}

impl Div<f64> for &DerivedTally {
    type Output = DerivedTally;
    fn div(self, x: f64) -> DerivedTally {
        self.map(|m, d| (m / x, d * (1.0 / x).abs()))
    }
}

impl Neg for &DerivedTally {
    type Output = DerivedTally;
    fn neg(self) -> DerivedTally {
        self * -1.0
    }
}
