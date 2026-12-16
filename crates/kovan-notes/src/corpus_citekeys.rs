// SPDX-License-Identifier: AGPL-3.0-only
//! The citekey of every standard-corpus document, and its aliases,
//! hardcoded (maintainer, 2026-12-14: "I want all standard corpus papers
//! aliased properly so this problem doesn't re-occur. We will use citekeys
//! consistently and alias them to the id"; "This list ought to be
//! hardcoded").
//!
//! # The problem it ends
//!
//! A standard-corpus document had three names that nothing tied together:
//!
//! - its **corpus id** in [`crate::corpus::LITERATURE`] (`la-ur-17-20093`),
//!   which was also the citekey its notes paper was filed under;
//! - the citekey **kovan's ingest** gave the same PDF when it was ingested
//!   as a library paper before it joined the corpus (`2022laur1720093` in
//!   the maintainer's library, with every NJOY annotation and relation);
//! - nothing at all for a link made under one name and opened under the
//!   other, so the NJOY manual's annotations opened a paper whose PDF had
//!   moved into the corpus, and never the corpus PDF.
//!
//! # The decision
//!
//! - **Each document has one citekey**, made by the same rule kovan's ingest
//!   uses for every paper ([`kovan_literature::citekey_for`]:
//!   `<first author's family name><year><first content word of the
//!   title>`), applied to the entry's compiled title-page metadata, with
//!   kovan's `a`, `b`, … suffix for a clash in [`crate::corpus::LITERATURE`]
//!   order (as `zotero::import::choose_citekey` does). New notes papers are
//!   filed under it.
//! - **Its corpus id is an alias**, always (the `id` column).
//! - **The key ingest generates from its PDF is an alias** where it differs
//!   and names no other document (`aliases`). Those keys were measured on
//!   2026-12-14 by running [`kovan_literature::extract_metadata`] on every
//!   corpus PDF of `reactor-literature` at `c3d4699`, then the BibTeX key
//!   ingest takes from it. They are not citekeys themselves: they are
//!   often wrong (`2026title` for all three CFR parts, `2026college` for all
//!   eleven College Physics parts, `2000nureg1555nureg1555nureg1555nureg1555`),
//!   which is why the rule runs on the compiled metadata instead. A key
//!   shared by several documents is left out, since it cannot name one.
//! - **Existing files are left as they are** (maintainer, same day: "Leave
//!   files, resolve by alias"): a notes paper filed under a corpus id, or a
//!   library paper under an ingest key, keeps its name, and every lookup
//!   goes through [`resolve`].
//!
//! Changing a citekey here renames a document for every user: don't. If an
//! entry's metadata is corrected, keep its citekey and say so beside it;
//! [`tests::every_citekey_follows_kovans_rule`] lists the exceptions.

use crate::corpus::{CorpusLiterature, LITERATURE};

/// One standard-corpus document's names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CorpusCitekey {
    /// Its corpus id, [`CorpusLiterature::id`] (an alias).
    pub id: &'static str,
    /// Its citekey: the name notes papers, links and BibTeX use.
    pub citekey: &'static str,
    /// Other keys that name it: the ones ingest generates from its PDF.
    pub aliases: &'static [&'static str],
}

/// Every standard-corpus document's names, in [`LITERATURE`] order.
pub const CITEKEYS: &[CorpusCitekey] = &[
    CorpusCitekey { id: "wash-1400", citekey: "usnuclearregulatorycommission1975reactor", aliases: &["2008muffletwond"] },
    CorpusCitekey { id: "nureg-0800-4.2", citekey: "usnuclearregulatorycommission2007standard", aliases: &["orpuser2007nureg0800"] },
    CorpusCitekey { id: "nureg-km-0004", citekey: "meyer2013fuel", aliases: &["2026fuel"] },
    CorpusCitekey { id: "nureg-km-0006", citekey: "kaizer2013fundamental", aliases: &["hill2013nuregkm0006"] },
    CorpusCitekey { id: "nureg-2201", citekey: "siu2016probabilistic", aliases: &["siu2016nureg2201"] },
    CorpusCitekey { id: "nureg-cr-7041", citekey: "ade2012scaletriton", aliases: &[] },
    CorpusCitekey { id: "nureg-cr-7289", citekey: "bostelmann2022nuclear", aliases: &[] },
    CorpusCitekey { id: "hori2026physor", citekey: "hori2026burnup", aliases: &[] },
    CorpusCitekey { id: "bures2026physor", citekey: "bure2026design", aliases: &[] },
    CorpusCitekey { id: "acierno2026physor", citekey: "acierno2026preliminary", aliases: &[] },
    CorpusCitekey { id: "krpan2026physor", citekey: "krpan2026peek", aliases: &[] },
    CorpusCitekey { id: "epa-fgr-11", citekey: "eckerman1988limiting", aliases: &["division2017federal"] },
    CorpusCitekey { id: "epa-fgr-13", citekey: "eckerman1999cancer", aliases: &["usepa2019cancer"] },
    CorpusCitekey { id: "epa-fgr-15", citekey: "bellamy2025external", aliases: &["division2025federal"] },
    CorpusCitekey { id: "nureg-0800-toc-rev6", citekey: "usnuclearregulatorycommission2007standarda", aliases: &["usnrc2007nureg0800"] },
    CorpusCitekey { id: "nureg-1537-part1", citekey: "usnuclearregulatorycommission1996guidelines", aliases: &["2004nureg1537part11996"] },
    CorpusCitekey { id: "rg-1.232-rev0", citekey: "usnuclearregulatorycommission2018guidance", aliases: &["2018regulatory"] },
    CorpusCitekey { id: "ornl-tm-2018-976", citekey: "belles2018regulatory", aliases: &["bellesrjornlgov2018ornltm2018976"] },
    CorpusCitekey { id: "ornl-tm-11685", citekey: "wichner1991fission", aliases: &["rl2009nuregcr5647"] },
    CorpusCitekey { id: "ornl-tm-3144", citekey: "haubenreich1970fluorine", aliases: &["2011ftsistffl"] },
    CorpusCitekey { id: "nureg-1520-rev2", citekey: "usnuclearregulatorycommission2015standard", aliases: &["lyc12015nureg1520"] },
    CorpusCitekey { id: "nureg-1555", citekey: "usnuclearregulatorycommission1999standard", aliases: &["2000nureg1555nureg1555nureg1555nureg1555"] },
    CorpusCitekey { id: "nureg-0654-rev2", citekey: "usnuclearregulatorycommission2019criteria", aliases: &["fema2019criteria"] },
    CorpusCitekey { id: "jrc-eur-28712", citekey: "kugeler2017high", aliases: &[] },
    CorpusCitekey { id: "10cfr50", citekey: "usnuclearregulatorycommission2026cfr", aliases: &[] },
    CorpusCitekey { id: "10cfr52", citekey: "usnuclearregulatorycommission2026cfra", aliases: &[] },
    CorpusCitekey { id: "10cfr53", citekey: "usnuclearregulatorycommission2026cfrb", aliases: &[] },
    CorpusCitekey { id: "nureg-br-0167", citekey: "usnuclearregulatorycommission1993software", aliases: &["2005nuregbr0167"] },
    CorpusCitekey { id: "doe-g-414.1-4", citekey: "usdepartmentofenergy2005safety", aliases: &["dave2005doe"] },
    CorpusCitekey { id: "doe-std-1172-2003", citekey: "usdepartmentofenergy2003safety", aliases: &["2003doestd11722003"] },
    CorpusCitekey { id: "la-ur-17-20093", citekey: "macfarlane2019njoy", aliases: &["2022laur1720093"] },
    CorpusCitekey { id: "nureg-br-0500-rev4", citekey: "usnuclearregulatorycommission2018safety", aliases: &["2018nuregbr0500"] },
    CorpusCitekey { id: "nureg-0980-v1-n12", citekey: "usnuclearregulatorycommission2025nuclear", aliases: &["conversion2025nureg0980"] },
    CorpusCitekey { id: "nureg-2159-rev1", citekey: "pham2022acceptable", aliases: &["tnp2022nureg2159"] },
    CorpusCitekey { id: "nureg-1736", citekey: "zelac2001consolidated", aliases: &["1999nureg1736"] },
    CorpusCitekey { id: "nureg-1032", citekey: "baranowsky1988evaluation", aliases: &["2011nureg1032"] },
    CorpusCitekey { id: "nureg-br-0215-rev2", citekey: "usnuclearregulatorycommission2004public", aliases: &["2005nuregbr0215"] },
    CorpusCitekey { id: "rg-4.7-rev3", citekey: "usnuclearregulatorycommission2014general", aliases: &["2014regulatory"] },
    CorpusCitekey { id: "nureg-0396", citekey: "collins1978planning", aliases: &["2005nureg0396"] },
    CorpusCitekey { id: "rg-5.71-rev1", citekey: "usnuclearregulatorycommission2023cybersecurity", aliases: &["sturzebecher2023571"] },
    CorpusCitekey { id: "nureg-1757-v2-rev2", citekey: "barr2022consolidated", aliases: &["2022nureg1757"] },
    CorpusCitekey { id: "rg-1.164-rev1", citekey: "usnuclearregulatorycommission2024dedication", aliases: &["20241164"] },
    CorpusCitekey { id: "crs-r42853", citekey: "holt2024nuclear", aliases: &[] },
    CorpusCitekey { id: "crs-if10821", citekey: "holt2025priceanderson", aliases: &[] },
    CorpusCitekey { id: "gao-15-652", citekey: "usgovernmentaccountabilityoffice2015technology", aliases: &["usgovernmentaccountabilityoffice2015gao15652"] },
    CorpusCitekey { id: "doe-hdbk-1019-1-93", citekey: "usdepartmentofenergy1993doe", aliases: &["n1996doehdbk1019193"] },
    CorpusCitekey { id: "doe-hdbk-1019-2-93", citekey: "usdepartmentofenergy1993doea", aliases: &["1996doehdbk1019293"] },
    CorpusCitekey { id: "doe-hdbk-1012-1-92", citekey: "usdepartmentofenergy1992doe", aliases: &["1996doehdbk1012192"] },
    CorpusCitekey { id: "doe-hdbk-1012-2-92", citekey: "usdepartmentofenergy1992doea", aliases: &["1996doehdbk1012292"] },
    CorpusCitekey { id: "doe-hdbk-1012-3-92", citekey: "usdepartmentofenergy1992doeb", aliases: &["n1996doehdbk1012392"] },
    CorpusCitekey { id: "doe-hdbk-1017-1-93", citekey: "usdepartmentofenergy1993doeb", aliases: &["1996doehdbk1017193"] },
    CorpusCitekey { id: "doe-hdbk-1017-2-93", citekey: "usdepartmentofenergy1993doec", aliases: &["1996doehdbk1017293"] },
    CorpusCitekey { id: "doe-hdbk-1015-1-93", citekey: "usdepartmentofenergy1993doed", aliases: &["1996doehdbk1015192"] },
    CorpusCitekey { id: "doe-hdbk-1015-2-93", citekey: "usdepartmentofenergy1993doee", aliases: &["1996doehdbk1015292"] },
    CorpusCitekey { id: "doe-hdbk-1014-1-92", citekey: "usdepartmentofenergy1992doec", aliases: &["1996doehdbk1014192"] },
    CorpusCitekey { id: "doe-hdbk-1014-2-92", citekey: "usdepartmentofenergy1992doed", aliases: &["1996doehdbk1014292"] },
    CorpusCitekey { id: "nfwg-2020", citekey: "usdepartmentofenergy2020restoring", aliases: &["2020restoring"] },
    CorpusCitekey { id: "ornl-tm-2020-1522", citekey: "greenwood2020integrated", aliases: &["greenwood2020ornltm20201522"] },
    CorpusCitekey { id: "ornl-tm-2014-88", citekey: "holcomb2014small", aliases: &["asi2014microsoft"] },
    CorpusCitekey { id: "sand2011-2195", citekey: "pawlowski2011theory", aliases: &["pawlowski2011sand20112195"] },
    CorpusCitekey { id: "la-ur-06-7094", citekey: "brown2006monte", aliases: &["rogers2006jetform836ifd"] },
    CorpusCitekey { id: "la-ur-09-02377", citekey: "brown2009review", aliases: &["rogers2009jetform836ifd"] },
    CorpusCitekey { id: "kim-2022-fenrg-859622", citekey: "kim2022idtmcbased", aliases: &["kim2022fenrg2022859622"] },
    CorpusCitekey { id: "zhang-2023-fenrg-1101050", citekey: "zhang2023parallel", aliases: &["zhang2022fenrg20221101050"] },
    CorpusCitekey { id: "arxiv-2306.01924v2", citekey: "alkafri2023multiregionfoam", aliases: &[] },
    CorpusCitekey { id: "arxiv-1808.10736v2", citekey: "cardiff2018opensource", aliases: &["12018journal"] },
    CorpusCitekey { id: "arxiv-2301.00289v3", citekey: "wang2023stability", aliases: &["nuclearengineeringprogram2023microsoft"] },
    CorpusCitekey { id: "cosgrove-2020-pc-stability", citekey: "cosgrove2020stability", aliases: &[] },
    CorpusCitekey { id: "mcspaden-2025-music-benchmark", citekey: "mcspaden2025music", aliases: &["2025music"] },
    CorpusCitekey { id: "openstax-university-physics-1", citekey: "ling2016university", aliases: &[] },
    CorpusCitekey { id: "openstax-university-physics-2", citekey: "ling2016universitya", aliases: &[] },
    CorpusCitekey { id: "openstax-university-physics-3", citekey: "ling2016universityb", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part01", citekey: "urone2022college", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part02", citekey: "urone2022collegea", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part03", citekey: "urone2022collegeb", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part04", citekey: "urone2022collegec", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part05", citekey: "urone2022colleged", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part06", citekey: "urone2022collegee", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part07", citekey: "urone2022collegef", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part08", citekey: "urone2022collegeg", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part09", citekey: "urone2022collegeh", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part10", citekey: "urone2022collegei", aliases: &[] },
    CorpusCitekey { id: "openstax-college-physics-2e-part11", citekey: "urone2022collegej", aliases: &[] },
    CorpusCitekey { id: "openstax-chemistry-2e-part01", citekey: "flowers2019chemistry", aliases: &[] },
    CorpusCitekey { id: "openstax-chemistry-2e-part02", citekey: "flowers2019chemistrya", aliases: &[] },
    CorpusCitekey { id: "openstax-chemistry-2e-part03", citekey: "flowers2019chemistryb", aliases: &[] },
    CorpusCitekey { id: "openstax-chemistry-2e-part04", citekey: "flowers2019chemistryc", aliases: &[] },
    CorpusCitekey { id: "openstax-chemistry-2e-part05", citekey: "flowers2019chemistryd", aliases: &[] },
    CorpusCitekey { id: "openstax-chemistry-2e-part06", citekey: "flowers2019chemistrye", aliases: &[] },
    CorpusCitekey { id: "openstax-chemistry-2e-part07", citekey: "flowers2019chemistryf", aliases: &[] },
    CorpusCitekey { id: "openstax-chemistry-2e-part08", citekey: "flowers2019chemistryg", aliases: &[] },
    CorpusCitekey { id: "openstax-chemistry-2e-part09", citekey: "flowers2019chemistryh", aliases: &[] },
    CorpusCitekey { id: "openmc-docs-depletion", citekey: "openmccontributors2026openmc", aliases: &[] },
    CorpusCitekey { id: "openmc-docs-eigenvalue", citekey: "openmccontributors2026openmca", aliases: &[] },
    CorpusCitekey { id: "moose-docs-simple", citekey: "moosecontributorsbattelleenergyalliance2026moose", aliases: &[] },
    CorpusCitekey { id: "moose-docs-pimple", citekey: "moosecontributorsbattelleenergyalliance2026moosea", aliases: &[] },
    CorpusCitekey { id: "moose-docs-dynamics", citekey: "moosecontributorsbattelleenergyalliance2026mooseb", aliases: &[] },
    CorpusCitekey { id: "moose-docs-stress-divergence", citekey: "moosecontributorsbattelleenergyalliance2026moosec", aliases: &[] },
    CorpusCitekey { id: "moose-docs-fem-concepts", citekey: "moosecontributorsbattelleenergyalliance2026moosed", aliases: &[] },
    CorpusCitekey { id: "moose-docs-feproblembase", citekey: "moosecontributorsbattelleenergyalliance2026moosee", aliases: &[] },
    CorpusCitekey { id: "pflotran-docs-reactive-transport", citekey: "pflotrandevelopers2026pflotran", aliases: &[] },
    CorpusCitekey { id: "pflotran-docs-ufd-decay", citekey: "pflotrandevelopers2026pflotrana", aliases: &[] },
    CorpusCitekey { id: "nsa-csi-software-memory-safety", citekey: "usnationalsecurityagency2023software", aliases: &["2023uoo21993622"] },
    CorpusCitekey { id: "nsa-cisa-memory-safe-languages-2025", citekey: "usnationalsecurityagency2025memory", aliases: &["2025uoo17270925"] },
    CorpusCitekey { id: "cisa-case-for-memory-safe-roadmaps", citekey: "cybersecurityandinfrastructuresecurityagency2023case", aliases: &["certnz2023case"] },
    CorpusCitekey { id: "nasa-mco-mib-phase-1", citekey: "stephenson1999mars", aliases: &["environet1999microsoft"] },
    CorpusCitekey { id: "nasa-std-8739.8b", citekey: "nationalaeronauticsandspaceadministration2022nasastd87398b", aliases: &["2024nasastd87398b2022"] },
    CorpusCitekey { id: "npr-7150.2d", citekey: "nationalaeronauticsandspaceadministration2022npr", aliases: &["2023nodis"] },
    CorpusCitekey { id: "nasa-std-7009b", citekey: "nationalaeronauticsandspaceadministration2024nasastd7009b", aliases: &["2024office"] },
    CorpusCitekey { id: "nasa-hdbk-7009b", citekey: "nationalaeronauticsandspaceadministration2026nasahdbk7009b", aliases: &["2026approved"] },
    CorpusCitekey { id: "nasa-tm-103863", citekey: "bailey1993nas", aliases: &["1993nasa"] },
    CorpusCitekey { id: "nasa-tm-2001-210876", citekey: "hayhurst2001practical", aliases: &["2001nasa"] },
    CorpusCitekey { id: "btp-7-14-rev6", citekey: "usnuclearregulatorycommission2016guidance", aliases: &["2016nureg0800"] },
    CorpusCitekey { id: "rg-1.168-rev2", citekey: "usnuclearregulatorycommission2013verification", aliases: &["20131168"] },
    CorpusCitekey { id: "rg-1.169-rev1", citekey: "usnuclearregulatorycommission2013configuration", aliases: &[] },
    CorpusCitekey { id: "rg-1.170-rev1", citekey: "usnuclearregulatorycommission2013test", aliases: &[] },
    CorpusCitekey { id: "rg-1.171-rev1", citekey: "usnuclearregulatorycommission2013software", aliases: &[] },
    CorpusCitekey { id: "rg-1.172-rev1", citekey: "usnuclearregulatorycommission2013softwarea", aliases: &[] },
    CorpusCitekey { id: "rg-1.173-rev1", citekey: "usnuclearregulatorycommission2013developing", aliases: &[] },
    CorpusCitekey { id: "rg-1.152-rev4", citekey: "usnuclearregulatorycommission2023criteria", aliases: &["parks20231152"] },
    CorpusCitekey { id: "faa-ac-20-115d", citekey: "federalaviationadministration2017airborne", aliases: &[] },
    CorpusCitekey { id: "faa-order-8110.49a", citekey: "federalaviationadministration2018software", aliases: &["air6002018faa"] },
    CorpusCitekey { id: "faa-ac-00-69", citekey: "federalaviationadministration2017best", aliases: &[] },
    CorpusCitekey { id: "faa-ac-20-193", citekey: "federalaviationadministration2024use", aliases: &["air600allfaagov202420193"] },
    CorpusCitekey { id: "faa-ac-25.1309-1b", citekey: "federalaviationadministration2024system", aliases: &["faaair6272024advisory"] },
    CorpusCitekey { id: "nistir-8397", citekey: "black2021guidelines", aliases: &[] },
    CorpusCitekey { id: "arxiv-2505.01671v1", citekey: "keahey2025report", aliases: &[] },
    CorpusCitekey { id: "arxiv-2311.06995v1", citekey: "heroux2023scalable", aliases: &[] },
    CorpusCitekey { id: "kendrick-2019-unqa", citekey: "kendrick2019nuclear", aliases: &[] },
    CorpusCitekey { id: "iaea-ng-g-3.1-rev1", citekey: "internationalatomicenergyagency2015milestones", aliases: &[] },
    CorpusCitekey { id: "iaea-nutec-plastics", citekey: "internationalatomicenergyagency2026nutec", aliases: &[] },
];

/// The names of the corpus document with corpus id `id`.
pub fn names_of(id: &str) -> Option<&'static CorpusCitekey> {
    CITEKEYS.iter().find(|c| c.id == id)
}

/// The citekey of the corpus document with corpus id `id`.
pub fn citekey_of(id: &str) -> Option<&'static str> {
    names_of(id).map(|c| c.citekey)
}

/// Whether `key` is one of `names`' names: its citekey, its corpus id or
/// an alias.
fn is_named(names: &CorpusCitekey, key: &str) -> bool {
    names.citekey == key || names.id == key || names.aliases.contains(&key)
}

/// The standard-corpus document `key` names, by its citekey, its corpus id
/// or one of its aliases.
pub fn resolve(key: &str) -> Option<&'static CorpusLiterature> {
    let names = CITEKEYS.iter().find(|c| is_named(c, key))?;
    LITERATURE.iter().find(|l| l.id == names.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One row per corpus document, in the same order, so a document added
    /// to [`LITERATURE`] without a citekey fails here.
    #[test]
    fn every_corpus_document_has_one_row() {
        let ids: Vec<&str> = LITERATURE.iter().map(|l| l.id).collect();
        let rows: Vec<&str> = CITEKEYS.iter().map(|c| c.id).collect();
        assert_eq!(rows, ids);
    }

    /// Every name (citekey, corpus id, alias) names exactly one document,
    /// and every citekey is a valid kovan citekey.
    #[test]
    fn every_name_names_one_document() {
        let mut seen: std::collections::BTreeMap<&str, &str> = Default::default();
        for c in CITEKEYS {
            match crate::entity::CiteKey::parse(c.citekey) {
                Ok(_) => {}
                Err(e) => panic!("{}: citekey {} is not valid: {e}", c.id, c.citekey),
            }
            let mut names = vec![c.citekey, c.id];
            names.extend_from_slice(c.aliases);
            names.sort_unstable();
            names.dedup();
            for n in names {
                if let Some(other) = seen.insert(n, c.id) {
                    panic!("{n} names both {other} and {}", c.id);
                }
                assert_eq!(resolve(n).map(|l| l.id), Some(c.id));
            }
        }
    }

    /// The citekeys are kovan's ingest rule on the compiled metadata, with
    /// the clash suffix in [`LITERATURE`] order. `EXCEPTIONS` would list a
    /// citekey kept after its entry's metadata changed (none on
    /// 2026-12-14).
    #[test]
    fn every_citekey_follows_kovans_rule() {
        const EXCEPTIONS: &[&str] = &[];
        let mut taken: std::collections::BTreeSet<String> = Default::default();
        for (lit, row) in LITERATURE.iter().zip(CITEKEYS) {
            let authors: Vec<kovan_literature::Author> = lit
                .authors
                .iter()
                .map(|a| {
                    let (family, given) = match a.split_once(',') {
                        Some((f, g)) => (f.trim(), g.trim()),
                        None => (a.trim(), ""),
                    };
                    kovan_literature::Author {
                        family: family.to_string(),
                        given: given.to_string(),
                        affiliation: None,
                    }
                })
                .collect();
            let base = kovan_literature::citekey_for(&authors, lit.year.map(u32::from), lit.title);
            let key = match taken.contains(&base) {
                false => base.clone(),
                true => match ('a'..='z').map(|c| format!("{base}{c}")).find(|k| !taken.contains(k)) {
                    Some(k) => k,
                    None => panic!("{}: no free suffix for {base}", lit.id),
                },
            };
            taken.insert(key.clone());
            if !EXCEPTIONS.contains(&row.id) {
                assert_eq!(row.citekey, key, "{}", lit.id);
            }
        }
    }

    /// The maintainer's case: the NJOY2016 manual is `macfarlane2019njoy`,
    /// and both its corpus id and the key its PDF was ingested under name it.
    #[test]
    fn the_njoy_manual_resolves_from_all_three_names() {
        assert_eq!(citekey_of("la-ur-17-20093"), Some("macfarlane2019njoy"));
        for key in ["macfarlane2019njoy", "la-ur-17-20093", "2022laur1720093"] {
            assert_eq!(resolve(key).map(|l| l.id), Some("la-ur-17-20093"), "{key}");
        }
        assert!(resolve("not-a-corpus-key").is_none());
    }
}
