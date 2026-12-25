// SPDX-License-Identifier: AGPL-3.0-only

//! **Tally products and sums on labelled results** — `Tally.hybrid_product`
//! and `Tally.summation` of OpenMC's `openmc/tallies.py` (v0.16.0, MIT).
//! [`crate::tally::arithmetic`] has element-by-element arithmetic on one flat
//! array; this adds the alignment over filters, nuclides and scores.
//!
//! The data is row-major as in a state point: the filters (the first
//! slowest), then nuclides, then scores. Filters are matched by label. The
//! filter product is entrywise only, as upstream's is by default: a filter
//! one operand lacks is added to it by repeating its data.
//!
//! Not ported: derived filters, sparse tallies, the `+ - / ^` operators.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::tally::tally::Tally;
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use petir::mathf::RealMath;

/// How two nuclide or score axes combine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    /// Matching names are multiplied; a name one side lacks counts as zero.
    Entrywise,
    /// Every pair of names.
    Tensor,
}

/// A tally's mean and standard deviation with their axes named.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelledTally {
    /// `(label, bins)`, the first filter slowest.
    pub filters: Vec<(String, usize)>,
    pub nuclides: Vec<String>,
    pub scores: Vec<String>,
    pub mean: Vec<f64>,
    pub std_dev: Vec<f64>,
}

/// Which axis a sum collapses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Filter number `i`.
    Filter(usize),
    Nuclides,
    Scores,
}

impl LabelledTally {
    /// The mean and standard deviation of `tally`'s sums over `n` batches, as
    /// a state point reader gives them. `None` when the labels' sizes do not
    /// multiply to the tally's bin count.
    #[must_use]
    pub fn from_tally(tally: &Tally, n: u64, filters: &[(&str, usize)], nuclides: &[&str], scores: &[&str]) -> Option<LabelledTally> {
        let size = filters.iter().map(|f| f.1).product::<usize>() * nuclides.len() * scores.len();
        if size != tally.bins.len() {
            return None;
        }
        let n = n as f64;
        let mean: Vec<f64> = tally.bins.iter().map(|b| b.sum / n).collect();
        let std_dev = tally
            .bins
            .iter()
            .zip(&mean)
            .map(|(b, &m)| if m.abs() > 0.0 { ((b.sum_sq / n - m * m) / (n - 1.0)).sqrt() } else { 0.0 })
            .collect();
        Some(LabelledTally {
            filters: filters.iter().map(|&(l, k)| (l.to_string(), k)).collect(),
            nuclides: nuclides.iter().map(|s| s.to_string()).collect(),
            scores: scores.iter().map(|s| s.to_string()).collect(),
            mean,
            std_dev,
        })
    }

    /// `(mean, std_dev)` at the given filter bins (matched by label; a filter
    /// this tally lacks is ignored), nuclide and score; zeros when the name is
    /// absent.
    fn at(&self, filters: &[(String, usize)], bins: &[usize], nuclide: &str, score: &str) -> (f64, f64) {
        let mut index = 0;
        for (label, size) in &self.filters {
            let bin = filters.iter().position(|f| &f.0 == label).map_or(0, |i| bins[i]);
            index = index * size + bin;
        }
        let n = self.nuclides.iter().position(|x| x == nuclide);
        let s = self.scores.iter().position(|x| x == score);
        match (n, s) {
            (Some(n), Some(s)) => {
                let i = (index * self.nuclides.len() + n) * self.scores.len() + s;
                (self.mean[i], self.std_dev[i])
            }
            _ => (0.0, 0.0),
        }
    }

    /// `hybrid_product(other, '*', 'entrywise', nuclides, scores)`, with
    /// upstream's error propagation and its zeros for infinities and NaNs.
    #[must_use]
    pub fn multiply(&self, other: &LabelledTally, nuclides: Product, scores: Product) -> LabelledTally {
        let mut filters = self.filters.clone();
        for f in &other.filters {
            if !filters.iter().any(|g| g.0 == f.0) {
                filters.push(f.clone());
            }
        }
        // (name in the result, name in self, name in other)
        let axis = |a: &[String], b: &[String], how: Product| -> Vec<(String, String, String)> {
            match how {
                Product::Tensor => a
                    .iter()
                    .flat_map(|x| b.iter().map(move |y| (format!("({x} * {y})"), x.clone(), y.clone())))
                    .collect(),
                Product::Entrywise => a
                    .iter()
                    .chain(b.iter().filter(|y| !a.contains(y)))
                    .map(|x| (x.clone(), x.clone(), x.clone()))
                    .collect(),
            }
        };
        let ns = axis(&self.nuclides, &other.nuclides, nuclides);
        let ss = axis(&self.scores, &other.scores, scores);
        let cells: usize = filters.iter().map(|f| f.1).product();
        let mut mean = Vec::with_capacity(cells * ns.len() * ss.len());
        let mut std_dev = Vec::with_capacity(mean.capacity());
        let mut bins = vec![0; filters.len()];
        for cell in 0..cells {
            let mut rest = cell;
            for (i, f) in filters.iter().enumerate().rev() {
                bins[i] = rest % f.1;
                rest /= f.1;
            }
            for (_, na, nb) in &ns {
                for (_, sa, sb) in &ss {
                    let (ma, ea) = self.at(&filters, &bins, na, sa);
                    let (mb, eb) = other.at(&filters, &bins, nb, sb);
                    let (ra, rb) = (ea / ma, eb / mb);
                    let m = ma * mb;
                    let e = m.abs() * (ra * ra + rb * rb).sqrt();
                    mean.push(if m.is_finite() { m } else { 0.0 });
                    std_dev.push(if e.is_finite() { e } else { 0.0 });
                }
            }
        }
        LabelledTally {
            filters,
            nuclides: ns.into_iter().map(|x| x.0).collect(),
            scores: ss.into_iter().map(|x| x.0).collect(),
            mean,
            std_dev,
        }
    }

    /// `summation` over one whole axis: means added, standard deviations
    /// added in quadrature. The axis stays, with one entry. `None` when the
    /// filter number is out of range.
    #[must_use]
    pub fn sum(&self, axis: Axis) -> Option<LabelledTally> {
        let mut sizes: Vec<usize> = self.filters.iter().map(|f| f.1).collect();
        sizes.push(self.nuclides.len());
        sizes.push(self.scores.len());
        let k = match axis {
            Axis::Filter(i) if i < self.filters.len() => i,
            Axis::Filter(_) => return None,
            Axis::Nuclides => self.filters.len(),
            Axis::Scores => self.filters.len() + 1,
        };
        let outer: usize = sizes[..k].iter().product();
        let inner: usize = sizes[k + 1..].iter().product();
        let mut mean = vec![0.0; outer * inner];
        let mut square = vec![0.0; outer * inner];
        for o in 0..outer {
            for j in 0..sizes[k] {
                for i in 0..inner {
                    let from = (o * sizes[k] + j) * inner + i;
                    let to = o * inner + i;
                    mean[to] += self.mean[from];
                    square[to] += self.std_dev[from] * self.std_dev[from];
                }
            }
        }
        let mut out = self.clone();
        match axis {
            Axis::Filter(i) => out.filters[i].1 = 1,
            Axis::Nuclides => out.nuclides = vec![format!("sum({})", self.nuclides.join(", "))],
            Axis::Scores => out.scores = vec![format!("sum({})", self.scores.join(", "))],
        }
        out.mean = mean;
        out.std_dev = square.into_iter().map(|v| v.sqrt()).collect();
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tally(filter: &str, nuclides: &[&str], mean: &[f64], std_dev: &[f64]) -> LabelledTally {
        LabelledTally {
            filters: vec![(filter.to_string(), 2)],
            nuclides: nuclides.iter().map(|s| s.to_string()).collect(),
            scores: vec!["total".to_string()],
            mean: mean.to_vec(),
            std_dev: std_dev.to_vec(),
        }
    }

    #[test]
    fn products_align_filters_and_nuclides_and_sums_add_in_quadrature() {
        let a = tally("energy", &["U235"], &[2.0, 3.0], &[0.0, 0.3]);
        let b = tally("mesh", &["U238", "U235"], &[10.0, 20.0, 30.0, 40.0], &[0.0; 4]);
        let p = a.multiply(&b, Product::Entrywise, Product::Entrywise);
        assert_eq!(p.filters.len(), 2);
        assert_eq!(p.nuclides, ["U235", "U238"]);
        // energy 0 / mesh 0: U235 2 * 20, U238 0 * 10.
        assert_eq!(p.mean, [40.0, 0.0, 80.0, 0.0, 60.0, 0.0, 120.0, 0.0]);
        let s = match a.sum(Axis::Filter(0)) {
            Some(s) => s,
            None => panic!("filter 0 exists"),
        };
        assert_eq!((s.mean[0], s.std_dev[0]), (5.0, 0.3));
        assert_eq!(a.sum(Axis::Filter(1)), None);
    }
}
