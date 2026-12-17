// SPDX-License-Identifier: AGPL-3.0-only
//! [`NuclearData::summary`]: what a library holds, as tables that fit in
//! about [`SUMMARY_TARGET_LINES`] lines (maintainer request, 2026-12-03). New work,
//! not a port: OpenMC has no equivalent of a loaded-library summary.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::collections::BTreeMap;

use njoy_outram_park_fork::endf_library::SubLibrary;

use super::super::isotope::Isotope;
use super::{NuclearData, TapeLocation};

/// The line count [`NuclearData::summary`] is laid out to fit: a soft
/// target (maintainer, 2026-12-03: "40 is a soft limit"). A library with
/// more elements than fit gets more lines; nothing is ever cut.
pub const SUMMARY_TARGET_LINES: usize = 40;

/// Width the tables are laid out to.
const WIDTH: usize = 100;

impl NuclearData {
    /// **A summary of the library as tables, laid out for about
    /// [`SUMMARY_TARGET_LINES`] lines**: where it came from, the sub-libraries its folder holds (which
    /// one is used), the nuclides it can supply as an element table, and any
    /// nuclide left out because two tapes claim it.
    ///
    /// Each element cell reads `Z  El  n  A`: `n` nuclides, `A` the lightest
    /// to heaviest ground-state mass number (`233-238`), `+1m` for
    /// metastable states, `nat` for a natural-element evaluation. A span is
    /// not a promise that every mass number in it is present: compare `n`.
    /// [`Self::atomic_masses`] lists every nuclide.
    ///
    /// The sub-library table is only known for a library indexed as a whole
    /// ([`Self::from_folder`], [`Self::from_files`], [`Self::from_zip_bytes`]);
    /// the other ways in keep incident-neutron tapes only, and say so. Every
    /// element is shown, even past the target.
    pub fn summary(&self) -> String {
        let masses = self.atomic_masses();
        let usable: Vec<Isotope> = masses.isotopes().collect();
        let mut left_out: Vec<Isotope> = self
            .tapes
            .iter()
            .map(|t| t.isotope)
            .filter(|i| !usable.contains(i))
            .collect();
        left_out.sort();
        left_out.dedup();
        let usable_rows = element_rows(&usable);
        let left_rows = element_rows(&left_out);

        let source = match self.label.split_once(';') {
            Some((first, _)) => first,
            None => self.label.as_str(),
        };
        let mut head = wrap_words(&format!("NuclearData: {source}"), "  ");
        match &self.ace {
            Some(_) => head.push("  ACE tables, read as they are (nothing processed)".to_string()),
            None => head.extend(self.sub_library_table()),
        }
        head.push(String::new());
        head.push(format!(
            "Nuclides usable: {} in {} elements   (A: lightest-heaviest, +Nm metastable)",
            usable.len(),
            usable_rows.len()
        ));
        let mut tail = Vec::new();
        if !left_rows.is_empty() {
            tail.push(String::new());
            tail.push(format!(
                "Left out, two or more tapes claim each: {}",
                left_out.len()
            ));
            tail.extend(element_table(&left_rows));
        }
        let mut lines = head;
        lines.extend(element_table(&usable_rows));
        lines.extend(tail);
        lines.join("\n")
    }

    /// **Print [`Self::summary`] to standard output.** Prints nothing in a
    /// `no_std` build (the crate's rule: printing is a `#[cfg(feature =
    /// "std")]` statement, not a gated function).
    pub fn print_summary(&self) {
        #[cfg(feature = "std")]
        println!("{}", self.summary());
    }

    /// The layout line and the sub-library table of an indexed folder, or one
    /// line saying only incident-neutron tapes were kept.
    fn sub_library_table(&self) -> Vec<String> {
        let index = self.tapes.iter().find_map(|t| match &t.location {
            TapeLocation::Library(index, _) => Some(index.clone()),
            _ => None,
        });
        let index = match index {
            Some(index) => index,
            None => {
                return vec![format!(
                    "  {} incident-neutron tapes (other sub-libraries are ignored when read)",
                    self.tapes.len()
                )]
            }
        };
        let main = index.main_library();
        let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        for t in index.tapes() {
            let sub = sub_library_name(t.header.sub_library());
            *counts.entry((t.header.library(), sub)).or_insert(0) += 1;
        }
        let lib_w = counts
            .keys()
            .map(|(l, _)| l.chars().count())
            .max()
            .unwrap_or(0)
            .max("library".len());
        let sub_w = "thermal scattering".len();
        let mut lines = vec![
            format!(
                "  layout {:?} · {} files skipped (not ENDF)",
                index.layout(),
                index.skipped().len()
            ),
            String::new(),
            format!(
                "  {:<lib_w$}  {:<sub_w$}  {:>5}  used",
                "library", "sub-library", "tapes"
            ),
            format!("  {}  {}  {}  ────", rule(lib_w), rule(sub_w), rule(5)),
        ];
        for ((library, sub), n) in counts {
            let used = main.as_deref() == Some(library.as_str()) && sub == "incident-neutron";
            let mark = if used { "yes" } else { "" };
            lines.push(
                format!("  {library:<lib_w$}  {sub:<sub_w$}  {n:>5}  {mark}")
                    .trim_end()
                    .to_string(),
            );
        }
        lines
    }
}

/// A readable name for a sub-library (ENDF-102 Table 3).
fn sub_library_name(sub: SubLibrary) -> String {
    match sub {
        SubLibrary::IncidentNeutron => "incident-neutron".to_string(),
        SubLibrary::ThermalScattering => "thermal scattering".to_string(),
        SubLibrary::Other(nsub) => format!("NSUB {nsub}"),
        SubLibrary::Unknown => "unknown".to_string(),
    }
}

/// One row of an element table.
struct ElementRow {
    z: u8,
    symbol: &'static str,
    count: usize,
    span: String,
}

/// One [`ElementRow`] per element in `isotopes`, in Z order.
fn element_rows(isotopes: &[Isotope]) -> Vec<ElementRow> {
    let mut by_z: BTreeMap<u8, Vec<Isotope>> = BTreeMap::new();
    for i in isotopes {
        by_z.entry(i.z()).or_default().push(*i);
    }
    by_z.into_iter()
        .map(|(z, members)| ElementRow {
            z,
            symbol: members[0].element().symbol(),
            count: members.len(),
            span: mass_span(&members),
        })
        .collect()
}

/// `233-238`, `241-243 +1m`, `nat`, or `nat 12-13` for one element.
fn mass_span(members: &[Isotope]) -> String {
    let ground: Vec<u16> = members
        .iter()
        .filter(|i| i.metastable_state() == 0 && i.a() > 0)
        .map(|i| i.a())
        .collect();
    let natural = members.iter().any(|i| i.a() == 0);
    let metastable = members.iter().filter(|i| i.metastable_state() > 0).count();
    let mut parts: Vec<String> = Vec::new();
    if natural {
        parts.push("nat".to_string());
    }
    match (ground.iter().min(), ground.iter().max()) {
        (Some(lo), Some(hi)) if lo == hi => parts.push(format!("{lo}")),
        (Some(lo), Some(hi)) => parts.push(format!("{lo}-{hi}")),
        _ => {}
    }
    if metastable > 0 {
        parts.push(format!("+{metastable}m"));
    }
    parts.join(" ")
}

/// `rows` as side-by-side panels read top to bottom, as many columns as
/// [`WIDTH`] allows. Every row is shown.
fn element_table(rows: &[ElementRow]) -> Vec<String> {
    if rows.is_empty() {
        return Vec::new();
    }
    let a_w = rows
        .iter()
        .map(|r| r.span.chars().count())
        .max()
        .unwrap_or(1)
        .max(1);
    let cell = 3 + 2 + 2 + 2 + 3 + 2 + a_w;
    let cols = ((WIDTH + 3) / (cell + 3)).max(1).min(rows.len());
    let n_rows = rows.len().div_ceil(cols);
    let header = format!("{:>3}  {:<2}  {:>3}  {:<a_w$}", "Z", "El", "n", "A");
    let line = format!("{}  {}  {}  {}", rule(3), rule(2), rule(3), rule(a_w));
    let mut out = vec![
        format!("  {}", vec![header; cols].join(" │ ")).trim_end().to_string(),
        format!("  {}", vec![line; cols].join("─┼─")),
    ];
    for r in 0..n_rows {
        let cells: Vec<String> = (0..cols)
            .filter_map(|c| rows.get(c * n_rows + r))
            .map(|e| {
                format!(
                    "{:>3}  {:<2}  {:>3}  {:<a_w$}",
                    e.z, e.symbol, e.count, e.span
                )
            })
            .collect();
        out.push(format!("  {}", cells.join(" │ ")).trim_end().to_string());
    }
    out
}

/// `text` wrapped at spaces to [`WIDTH`], continuation lines indented.
fn wrap_words(text: &str, indent: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > WIDTH {
            lines.push(core::mem::replace(&mut line, String::from(indent)));
        }
        if !line.is_empty() && line != indent {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.trim().is_empty() {
        lines.push(line);
    }
    lines
}

fn rule(width: usize) -> String {
    "─".repeat(width)
}
