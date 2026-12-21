// SPDX-License-Identifier: AGPL-3.0-only
//! Craft Report: a report's narrative, evidence, results and peer review
//! (epic #2115; #2105–#2111, #2113, #2116–#2118).
//!
//! # Storage: the existing artifact schema, unchanged (#2105 decision)
//!
//! A report is one Markdown document, `report.md`, of ordinary artifacts
//! (`kind = "note"`, the schema of `crate::artifact::literature`). Nothing
//! new is added to the schema: what is specific to a report sits in a
//! `[report]` table, which the artifact schema already keeps as written in
//! [`ExtraKeys`] (the slot a code review's `[review]` uses). So every
//! existing reader parses a report, and an old build reads it as notes.
//!
//! - The first artifact is the report itself (`role = "report"`, level 1),
//!   carrying the title as its heading and the preset.
//! - A **narrative node** is an artifact too. Every item is a `#` block,
//!   as the schema requires (only a level-1 heading starts an artifact; a
//!   deeper heading is part of a body), and a subnode names its parent by
//!   id in `[report] parent`. Document order is narrative order (a parent
//!   before its subtree), and a node's identity is its artifact id, never
//!   its position or its heading, so renaming or reordering keeps every
//!   reference (#2105). [`Item::level`] is the depth this gives: 1 for the
//!   header, 2 for a main node, 3 for its subnodes, and so on.
//! - **Evidence** is the artifact schema's own `[[relation]]` anchors: a
//!   target node id and a relation kind (`supports`, `contradicts`,
//!   `verified_against`, `validates`, `related_to`). A target in this same
//!   document (a dataset, a node, a reviewer comment) is written `#<id>`.
//! - A **dataset** (stage 1) is an artifact naming its CSV file, which stays
//!   the authoritative data (`data/<name>.csv` beside `report.md`), and its
//!   persistent preview settings.
//! - A **reviewer comment** and a **revision task** (stage 5, #2117) are
//!   artifacts too; a comment's body is the reviewer's text and is never
//!   edited.
//! - **Give Peer Review** (#2118) uses the same document shape in its own,
//!   isolated folder: one `kind = "annotation"` artifact per comment, its PDF
//!   page in the standard `[source]` anchor and the manuscript page and line
//!   in `[report]`.
//!
//! Every change is planned here, as a [`ReportCommand`] through
//! [`crate::command::apply`], and returned as a change set: the one write
//! path (`kovan-core` AGENTS.md). Nothing here reads a clock or a random
//! source: times come in the command, and new ids count up from the
//! largest one the document holds.
//!
//! **No AI and no prose generation.** Wizards only ask questions; every
//! claim, headline and response is the researcher's own text (#2107,
//! #2111, #2116, #2117).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};

use crate::artifact::literature::{
    parse_document, render_artifact_block, Artifact, ArtifactKind, ArtifactMeta, ArtifactToml, ExtraKeys,
    SourceAnchor,
};
use crate::artifact::relation::{RelationKind, RelationRecord, Relations};
use crate::classification::Classification;
use crate::workspace::DocKey;

/// The report document's file name inside its folder.
pub const REPORT_DOC: &str = "report.md";
/// The Give Peer Review document's file name inside its review folder.
pub const PEER_REVIEW_DOC: &str = "review.md";
/// The id of a document's header artifact.
pub const HEADER_ID: &str = "report";

/// The communication preset a report was created with (#2105: only these
/// three). Each has its own narrative wizard over the same node model
/// (#2116).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// Scientific Journal: #2107's wizard.
    #[default]
    ScientificJournal,
    /// Business / Management Report: #2116's seven-question stakeholder
    /// wizard and five-node scaffold.
    BusinessManagement,
    /// Research Funding / Progress Report.
    FundingProgress,
}

impl Preset {
    /// Every preset, in the order the entry screen offers them.
    pub const ALL: [Preset; 3] = [Preset::ScientificJournal, Preset::BusinessManagement, Preset::FundingProgress];

    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Self::ScientificJournal => "Scientific Journal",
            Self::BusinessManagement => "Business / Management Report",
            Self::FundingProgress => "Research Funding / Progress Report",
        }
    }
}

/// Which part of the report a node belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "snake_case")]
pub enum Section {
    /// The linear narrative (stages 2a, 2b, 3).
    #[default]
    Narrative,
    /// Context the stakeholder wizard asks for that is not a storyline
    /// node: the assignment and the audience (#2116 questions 1 and 2).
    Brief,
    /// The introduction funnel (#2111).
    Introduction,
    /// The conclusion (#2111).
    Conclusion,
    /// The abstract or executive summary (#2111): one node, written last.
    Abstract,
    /// A Scientific Journal report's Results and discussion column (#2135,
    /// maintainer 2026-12-16; additive: reports written before it load
    /// unchanged). Stored as `section = "results_discussion"`.
    ResultsDiscussion,
    /// A Scientific Journal report's Methods and methodology column
    /// (#2135), finalised once the results are. Stored as
    /// `section = "methods"`.
    Methods,
}

impl Section {
    /// Every section, in the order a guide lists them: the paper's order
    /// (#2135: Methods before Results and discussion).
    pub const ALL: [Section; 7] = [
        Section::Brief,
        Section::Introduction,
        Section::Narrative,
        Section::Methods,
        Section::ResultsDiscussion,
        Section::Conclusion,
        Section::Abstract,
    ];

    /// The columns of a `preset` report's Craft Narrative stage, in order
    /// (#2135): a Scientific Journal writes its introduction and literature
    /// review, then its results and discussion, then its methods; the
    /// other presets have one storyline.
    pub fn narrative_columns(preset: Preset) -> &'static [Section] {
        match preset {
            Preset::ScientificJournal => &[Section::Narrative, Section::ResultsDiscussion, Section::Methods],
            Preset::BusinessManagement | Preset::FundingProgress => &[Section::Narrative],
        }
    }

    /// The storylines of a `preset` report's Craft Narrative stage, one row
    /// each, in the paper's order (#2135, maintainer 2026-12-16: "it is in
    /// paper order"): introduction and literature review, methods, then
    /// results and discussion. The wizards keep the writing order of
    /// [`Self::narrative_columns`].
    pub fn storyline_rows(preset: Preset) -> &'static [Section] {
        match preset {
            Preset::ScientificJournal => &[Section::Narrative, Section::Methods, Section::ResultsDiscussion],
            Preset::BusinessManagement | Preset::FundingProgress => &[Section::Narrative],
        }
    }

    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Self::Narrative => "Narrative",
            Self::Brief => "Brief",
            Self::Introduction => "Introduction",
            Self::Conclusion => "Conclusion",
            Self::Abstract => "Abstract",
            Self::ResultsDiscussion => "Results and discussion",
            Self::Methods => "Methods and methodology",
        }
    }
}

/// Whether a subnode argues for or against its parent (#2108).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "snake_case")]
pub enum Stance {
    /// An argument for the parent claim.
    Supporting,
    /// A counterargument.
    Refuting,
}

/// What an artifact of a report document is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The document header.
    Report,
    /// A narrative node or subnode.
    #[default]
    Node,
    /// A stage 1 dataset.
    Dataset,
    /// A reviewer's comment (stage 5).
    ReviewComment,
    /// A revision task (stage 5).
    RevisionTask,
    /// The header of a Give Peer Review folder.
    PeerReview,
    /// One comment of a review the researcher gives (#2118).
    ReviewNote,
}

/// How a dataset is previewed (#2106).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "snake_case")]
pub enum PreviewMode {
    /// A graph of the series.
    #[default]
    Graph,
    /// The table itself.
    Table,
}

/// A graph's axis scales (#2106).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    /// Linear on both axes.
    #[default]
    Linear,
    /// Logarithmic x.
    SemilogX,
    /// Logarithmic y.
    SemilogY,
    /// Logarithmic on both.
    LogLog,
}

impl Scale {
    /// Every scale, in menu order.
    pub const ALL: [Scale; 4] = [Scale::Linear, Scale::SemilogX, Scale::SemilogY, Scale::LogLog];

    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::SemilogX => "semi-log x",
            Self::SemilogY => "semi-log y",
            Self::LogLog => "log-log",
        }
    }

    /// Whether (x, y) are logarithmic.
    pub fn logs(self) -> (bool, bool) {
        match self {
            Self::Linear => (false, false),
            Self::SemilogX => (true, false),
            Self::SemilogY => (false, true),
            Self::LogLog => (true, true),
        }
    }
}

/// A dataset's persistent, reproducible preview settings (#2106). The CSV
/// is the data; these only say how to look at it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct Preview {
    /// Graph or table.
    #[serde(default)]
    pub mode: PreviewMode,
    /// The axes' scales.
    #[serde(default)]
    pub scale: Scale,
    /// The graph title.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// The x axis label, with its unit.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub x_label: String,
    /// The y axis label, with its unit.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub y_label: String,
    /// The column plotted along x (0-based).
    #[serde(default)]
    pub x_column: usize,
    /// The columns plotted as series. ~~Empty means every other column.~~
    /// **CHANGED 2026-12-17 (#2136, maintainer: "Begin with no
    /// automatically generated series"):** empty means none chosen yet, and
    /// Kovan plots nothing until the researcher picks a column or adds a
    /// series. The stored form is unchanged; only how Kovan shows it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub y_columns: Vec<usize>,
    /// The data series, each with its own columns and rows, as in a
    /// spreadsheet chart (#2136, schema addition approved by the
    /// maintainer 2026-12-16: "Has to be like libre office where I can
    /// have multiple data series"). When empty, [`Self::x_column`] and
    /// [`Self::y_columns`] say what is plotted, as before; a preview saved
    /// without series is written byte for byte as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series: Vec<Series>,
}

/// One data series of a preview (#2136): its points are the rows in
/// [`Self::first_row`]..=[`Self::last_row`] (1-based data rows, header
/// not counted; open ends mean the first or last row) whose
/// [`Self::group_column`] holds [`Self::group_value`], if one is set,
/// taking x from [`Self::x_column`] and y from [`Self::y_column`]. That
/// covers paired columns (`t1,T1,t2,T2`), stacked blocks (row ranges) and
/// long tables (a label column).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct Series {
    /// The legend name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The column of x values (0-based).
    #[serde(default)]
    pub x_column: usize,
    /// The column of y values (0-based).
    #[serde(default)]
    pub y_column: usize,
    /// The first data row, 1-based; `None` from the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_row: Option<usize>,
    /// The last data row, 1-based, inclusive; `None` to the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_row: Option<usize>,
    /// A column whose value picks the rows (a long table's label column).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_column: Option<usize>,
    /// The value [`Self::group_column`] must hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_value: Option<String>,
}

impl Series {
    /// The rows of `rows` this series takes, in file order (see the type).
    pub fn rows<'a>(&self, rows: &'a [Vec<String>]) -> Vec<&'a Vec<String>> {
        let first = self.first_row.unwrap_or(1).max(1);
        let last = self.last_row.unwrap_or(rows.len());
        rows.iter()
            .enumerate()
            .filter(|(i, _)| *i + 1 >= first && *i + 1 <= last)
            .map(|(_, r)| r)
            .filter(|r| match (self.group_column, &self.group_value) {
                (Some(c), Some(v)) => r.get(c).map(|cell| cell == v).unwrap_or(false),
                _ => true,
            })
            .collect()
    }

    /// The series' numeric points `(x, y)`, in file order; a row whose x
    /// or y is not a number ([`csv_number`]) is left out.
    pub fn points(&self, rows: &[Vec<String>]) -> Vec<(f64, f64)> {
        self.rows(rows)
            .into_iter()
            .filter_map(|r| {
                let x = r.get(self.x_column).and_then(|c| csv_number(c))?;
                let y = r.get(self.y_column).and_then(|c| csv_number(c))?;
                Some((x, y))
            })
            .collect()
    }
}

/// One series per value of `group_column`, in order of first appearance,
/// each named after its value: a long table's runs (#2136).
pub fn series_by_group(rows: &[Vec<String>], x_column: usize, y_column: usize, group_column: usize) -> Vec<Series> {
    let mut values: Vec<String> = Vec::new();
    for r in rows {
        if let Some(v) = r.get(group_column) {
            if !values.contains(v) {
                values.push(v.clone());
            }
        }
    }
    values
        .into_iter()
        .map(|v| Series {
            name: v.clone(),
            x_column,
            y_column,
            group_column: Some(group_column),
            group_value: Some(v),
            ..Series::default()
        })
        .collect()
}

/// One series per block of rows in which x keeps rising, a new block
/// starting where x falls back: stacked runs in one pair of columns
/// (#2136). Blocks are named `<y header> 1`, `2`, …; rows without a
/// numeric x stay in the block they sit in.
pub fn series_by_restart(header: &[String], rows: &[Vec<String>], x_column: usize, y_column: usize) -> Vec<Series> {
    let mut starts: Vec<usize> = Vec::new();
    let mut last: Option<f64> = None;
    for (i, r) in rows.iter().enumerate() {
        let Some(x) = r.get(x_column).and_then(|c| csv_number(c)) else { continue };
        match last {
            Some(prev) if x < prev => starts.push(i),
            None => starts.push(i),
            Some(_) => {}
        }
        last = Some(x);
    }
    let y_name = header.get(y_column).cloned().unwrap_or_default();
    let n = starts.len();
    starts
        .iter()
        .enumerate()
        .map(|(k, &start)| Series {
            name: format!("{y_name} {}", k + 1),
            x_column,
            y_column,
            first_row: Some(start + 1),
            last_row: if k + 1 < n { Some(starts[k + 1]) } else { None },
            ..Series::default()
        })
        .collect()
}

/// The researcher's scientific assessment of a reviewer comment (#2117).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "snake_case")]
pub enum Assessment {
    Valid,
    Questionable,
    Unjustified,
    NeedsInvestigation,
}

impl Assessment {
    /// Every assessment, in menu order.
    pub const ALL: [Assessment; 4] =
        [Assessment::Valid, Assessment::Questionable, Assessment::Unjustified, Assessment::NeedsInvestigation];

    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Questionable => "questionable",
            Self::Unjustified => "unjustified",
            Self::NeedsInvestigation => "needs investigation",
        }
    }
}

/// The proposed response to a reviewer comment (#2117).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "snake_case")]
pub enum ResponseKind {
    Accept,
    Clarify,
    Investigate,
    Revise,
    Rebut,
}

impl ResponseKind {
    /// Every response, in menu order.
    pub const ALL: [ResponseKind; 5] =
        [ResponseKind::Accept, ResponseKind::Clarify, ResponseKind::Investigate, ResponseKind::Revise, ResponseKind::Rebut];

    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Clarify => "clarify",
            Self::Investigate => "investigate",
            Self::Revise => "revise",
            Self::Rebut => "rebut",
        }
    }
}

/// The work a reviewer comment needs (#2117).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "serde")]
#[serde(rename_all = "snake_case")]
pub enum Work {
    ManuscriptEditing,
    LiteratureReview,
    Calculations,
    Experiments,
    Other,
}

impl Work {
    /// Every kind of work, in menu order.
    pub const ALL: [Work; 5] =
        [Work::ManuscriptEditing, Work::LiteratureReview, Work::Calculations, Work::Experiments, Work::Other];

    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Self::ManuscriptEditing => "manuscript editing",
            Self::LiteratureReview => "literature review",
            Self::Calculations => "more calculations",
            Self::Experiments => "experiments",
            Self::Other => "other",
        }
    }
}

/// The researcher's triage of one reviewer comment (#2117 §9.2).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct Triage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assessment: Option<Assessment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<ResponseKind>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub work: Vec<Work>,
    /// Optional effort estimate, free text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub effort: String,
}

/// The `[report]` table of one artifact. Every field but `role` is
/// optional, so each role writes only what it has.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(crate = "serde")]
pub struct ReportFields {
    pub role: Role,
    /// A subnode's parent node, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<Section>,
    /// A scaffold node's slot in its preset's scaffold, which is how a
    /// wizard question finds the node it fills (#2107: the wizard and the
    /// map edit the same nodes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stance: Option<Stance>,
    /// A dataset's CSV, relative to the report folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    /// A reviewer comment's review round (1 for the first).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reviewer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triage: Option<Triage>,
    /// The author's response to a reviewer comment.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub response: String,
    /// The manuscript changes made for a reviewer comment.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub changes: String,
    /// Whether a revision task is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
    /// Give Peer Review: the manuscript's own page number, typed by hand.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manuscript_page: String,
    /// Give Peer Review: the manuscript's line number, typed by hand.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manuscript_line: String,
    /// The central concept this node was stored as (#2109, #2112):
    /// `collection:<path>` in the library's `topics/`. The concept is then
    /// authoritative; the node shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concept: Option<String>,
    /// Existing central concepts this node refers to (#2109 "Link to
    /// Existing Concept Map"): mutable references, never copies.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub concepts: Vec<String>,
    /// The researcher meant to explain a concept again here (#2112), so no
    /// redundancy hint is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminder: Option<bool>,
    /// The header of a report whose map was saved to the concept map
    /// (#2109). Irreversible in kovan: there is no command that clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<bool>,
}

/// One wizard question and the node it fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Question {
    /// The question, verbatim.
    pub text: &'static str,
    /// The section of the node it fills.
    pub section: Section,
    /// The scaffold slot of that node.
    pub slot: u32,
    /// The stance its answers take under that node, if any.
    pub stance: Option<Stance>,
}

const fn q(text: &'static str, section: Section, slot: u32, stance: Option<Stance>) -> Question {
    Question { text, section, slot, stance }
}

/// #2107: the Scientific Journal wizard, one question per main node.
const JOURNAL_WIZARD: [Question; 5] = [
    q("I believe my work is interesting / important because…", Section::Narrative, 0, None),
    q("People have previously tried or been doing the following…", Section::Narrative, 1, None),
    q("They have encountered these problems or open questions…", Section::Narrative, 2, None),
    q("I am trying this new approach or opportunity…", Section::Narrative, 3, None),
    q("My approach is similar to what others have tried…", Section::Narrative, 4, None),
];
const JOURNAL_SCAFFOLD: [&str; 5] = [
    "Why this work matters",
    "What others have tried",
    "Problems and open questions",
    "Our approach",
    "How it relates to others' work",
];

/// #2116: the stakeholder wizard. Question 3 is kept verbatim. Questions 1
/// and 2 are context (the Brief); 6 and 7 are the arguments for and against
/// under "Evidence & Risks". The mapping of questions to the five nodes is
/// this module's reading of #2116 and can be changed here alone.
const STAKEHOLDER_WIZARD: [Question; 7] = [
    q("What is the nature of this (probably last-minute) assignment?", Section::Brief, 0, None),
    q("We are presenting to…", Section::Brief, 1, None),
    q("What are their pain points or headaches?", Section::Narrative, 0, None),
    q("After this presentation, I want them to understand, decide or do…", Section::Narrative, 4, None),
    q("We are addressing their concerns by…", Section::Narrative, 2, None),
    q("We can substantiate this with…", Section::Narrative, 3, Some(Stance::Supporting)),
    q("What concerns or limitations should we acknowledge?", Section::Narrative, 3, Some(Stance::Refuting)),
];
const STAKEHOLDER_SCAFFOLD: [&str; 5] =
    ["The Problem", "The Opportunity", "Our Contribution", "Evidence & Risks", "Next Steps"];
const BRIEF_SCAFFOLD: [&str; 2] = ["The assignment", "The audience"];

/// Funding / Progress: the stakeholder shape, kept to objectives,
/// deliverables, outcomes and impact (#2116 §6).
const FUNDING_WIZARD: [Question; 5] = [
    q("What are the objectives of this work?", Section::Narrative, 0, None),
    q("What has been delivered so far?", Section::Narrative, 1, None),
    q("What outcomes have been achieved?", Section::Narrative, 2, None),
    q("What impact does this have, and for whom?", Section::Narrative, 3, None),
    q("What comes next, and what is needed?", Section::Narrative, 4, None),
];
const FUNDING_SCAFFOLD: [&str; 5] = ["Objectives", "Deliverables", "Outcomes", "Impact", "Next Steps"];

/// #2111: the introduction funnel.
const INTRODUCTION_WIZARD: [Question; 5] = [
    q("What is the broader scientific or practical problem?", Section::Introduction, 0, None),
    q("What has the field done to address it?", Section::Introduction, 1, None),
    q("What knowledge gap remains?", Section::Introduction, 2, None),
    q("What does this paper set out to investigate?", Section::Introduction, 3, None),
    q("A one-line roadmap of the paper's major sections.", Section::Introduction, 4, None),
];
const INTRODUCTION_SCAFFOLD: [&str; 5] = ["The problem", "What the field has done", "The gap", "This paper", "Roadmap"];

/// #2111: the conclusion.
const CONCLUSION_WIZARD: [Question; 7] = [
    q("What was the aim of the paper?", Section::Conclusion, 0, None),
    q("What did we set out to demonstrate or investigate?", Section::Conclusion, 1, None),
    q("What were the results?", Section::Conclusion, 2, None),
    q("How does the paper advance knowledge in the field?", Section::Conclusion, 3, None),
    q("What limitations or threats to validity remain?", Section::Conclusion, 4, None),
    q("What future work is needed?", Section::Conclusion, 5, None),
    q("Other relevant conclusions.", Section::Conclusion, 6, None),
];
const CONCLUSION_SCAFFOLD: [&str; 7] =
    ["Aim", "What we set out to show", "Results", "Advance", "Limitations", "Future work", "Other conclusions"];

/// #2135: a Scientific Journal's Results and discussion column, verbatim
/// (maintainer, 2026-12-16).
const RESULTS_WIZARD: [Question; 5] = [
    q("What are the interesting findings of your paper?", Section::ResultsDiscussion, 0, None),
    q("Why is it important in the bigger picture?", Section::ResultsDiscussion, 1, None),
    q("Where do your results apply?", Section::ResultsDiscussion, 2, None),
    q("Where are your results inapplicable or need improvement?", Section::ResultsDiscussion, 3, None),
    q("What are some next steps to address the bigger questions, or weaknesses in your study?", Section::ResultsDiscussion, 4, None),
];
const RESULTS_SCAFFOLD: [&str; 5] =
    ["Interesting findings", "The bigger picture", "Where the results apply", "Limits and improvements", "Next steps"];

/// #2135: a Scientific Journal's Methods and methodology column, verbatim.
const METHODS_WIZARD: [Question; 4] = [
    q("What are steps someone can take to repeat your experiments?", Section::Methods, 0, None),
    q("What are good things about your method?", Section::Methods, 1, None),
    q("To what extent did you use certain tools? Eg. AI", Section::Methods, 2, None),
    q("What are weaknesses and limitations about your method?", Section::Methods, 3, None),
];
const METHODS_SCAFFOLD: [&str; 4] =
    ["Steps to repeat the work", "Strengths of the method", "Tools used (e.g. AI)", "Weaknesses and limitations"];

/// The wizard questions for `section` of a `preset` report. The Brief's
/// questions are the stakeholder wizard's first two, so they come with
/// [`Section::Narrative`] for that preset and none for the others.
pub fn wizard(preset: Preset, section: Section) -> &'static [Question] {
    match (section, preset) {
        (Section::Narrative, Preset::ScientificJournal) => &JOURNAL_WIZARD,
        (Section::Narrative, Preset::BusinessManagement) => &STAKEHOLDER_WIZARD,
        (Section::Narrative, Preset::FundingProgress) => &FUNDING_WIZARD,
        (Section::Introduction, _) => &INTRODUCTION_WIZARD,
        (Section::Conclusion, _) => &CONCLUSION_WIZARD,
        (Section::ResultsDiscussion, Preset::ScientificJournal) => &RESULTS_WIZARD,
        (Section::Methods, Preset::ScientificJournal) => &METHODS_WIZARD,
        (Section::Brief | Section::Abstract | Section::ResultsDiscussion | Section::Methods, _) => &[],
    }
}

/// The main node titles a `preset` report's `section` starts with, by slot.
pub fn scaffold(preset: Preset, section: Section) -> &'static [&'static str] {
    match (section, preset) {
        (Section::Narrative, Preset::ScientificJournal) => &JOURNAL_SCAFFOLD,
        (Section::Narrative, Preset::BusinessManagement) => &STAKEHOLDER_SCAFFOLD,
        (Section::Narrative, Preset::FundingProgress) => &FUNDING_SCAFFOLD,
        (Section::Brief, Preset::BusinessManagement) => &BRIEF_SCAFFOLD,
        (Section::Brief, _) => &[],
        (Section::Introduction, _) => &INTRODUCTION_SCAFFOLD,
        (Section::Conclusion, _) => &CONCLUSION_SCAFFOLD,
        (Section::Abstract, _) => &["Abstract"],
        (Section::ResultsDiscussion, Preset::ScientificJournal) => &RESULTS_SCAFFOLD,
        (Section::Methods, Preset::ScientificJournal) => &METHODS_SCAFFOLD,
        (Section::ResultsDiscussion | Section::Methods, _) => &[],
    }
}

/// The relation kinds a researcher assigns to evidence (#2108 step 8, with
/// `related_to` for whole-paper relevance).
pub const EVIDENCE_KINDS: [RelationKind; 5] = [
    RelationKind::Supports,
    RelationKind::Contradicts,
    RelationKind::VerifiedAgainst,
    RelationKind::Validates,
    RelationKind::RelatedTo,
];

/// One artifact of a report document, read.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Its stable id.
    pub id: String,
    /// Its heading level: 1 for the header, 2 for a main node, deeper for
    /// subnodes.
    pub level: u8,
    /// Its heading: a node's claim or headline, a comment's label.
    pub heading: String,
    /// Its body: a node's supporting message, a comment's original text.
    pub body: String,
    /// Its `[report]` table.
    pub fields: ReportFields,
    /// Its `[[relation]]` anchors: (target, kind).
    pub links: Vec<(String, RelationKind)>,
    /// When it was last changed.
    pub modified: String,
}

/// A report document, read: its items in document order.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The document header.
    pub header: Item,
    /// Every other item, in document order.
    pub items: Vec<Item>,
}

/// Why a report command was refused. Nothing changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportError {
    /// The document has an artifact it cannot read, or a heading that is not
    /// an artifact, so rewriting it could lose text. Fix it by hand first.
    Unreadable(String),
    /// The document's first artifact is not a report header.
    NoHeader,
    /// The document already exists (create never overwrites).
    Exists,
    /// No item with this id.
    NoItem(String),
    /// The move would put a node inside itself.
    BadMove(String),
    /// A reviewer's comment is kept exactly as imported (#2117 §9.1).
    OriginalComment(String),
    /// A file name that is not a plain name.
    BadName(String),
    /// TOML could not be written.
    Render(String),
    /// Only a written equation (a `.tex` dataset) can be edited.
    NotAnEquation(String),
}

impl core::fmt::Display for ReportError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Unreadable(m) => write!(f, "the report document cannot be rewritten safely: {m}"),
            Self::NoHeader => write!(f, "the document is not a report (no report header)"),
            Self::Exists => write!(f, "a report document is already there"),
            Self::NoItem(id) => write!(f, "no item {id} in the report"),
            Self::BadMove(m) => write!(f, "{m}"),
            Self::OriginalComment(id) => write!(f, "reviewer comment {id} is kept exactly as imported"),
            Self::BadName(n) => write!(f, "{n:?} is not a plain file name"),
            Self::Render(m) => write!(f, "{m}"),
            Self::NotAnEquation(m) => write!(f, "{m} is not a written equation (a .tex file)"),
        }
    }
}

/// A change to a report or Give Peer Review document. `doc` is the
/// document; every other file a command writes is beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportCommand {
    /// Create a report document (#2105). `extra` are further new files
    /// planned by the adapter (the folder's `kovan.toml`), written in the
    /// same change set.
    Create { doc: DocKey, title: String, preset: Preset, extra: Vec<(DocKey, String)>, now: String },
    /// Create a Give Peer Review document (#2118).
    CreatePeerReview { doc: DocKey, title: String, extra: Vec<(DocKey, String)>, now: String },
    /// Rename the report (its heading only; the folder keeps its name).
    Retitle { doc: DocKey, title: String, now: String },
    /// Add the scaffold's main nodes `section` is missing, by slot.
    Scaffold { doc: DocKey, section: Section, now: String },
    /// Add one parent node of the report's template (`scaffold(preset,
    /// section)[slot]`), empty, at its template position among the main
    /// nodes; nothing when a main node already holds that slot. Subnodes
    /// and every other node are left exactly as they are: the researcher
    /// drags content into the new node (maintainer, 2026-12-16).
    AddTemplateNode { doc: DocKey, section: Section, slot: u32, now: String },
    /// Add a node: a main node of `section` when `parent` is `None`, else
    /// the last child of `parent`.
    AddNode {
        doc: DocKey,
        parent: Option<String>,
        section: Section,
        heading: String,
        body: String,
        stance: Option<Stance>,
        now: String,
    },
    /// Edit a node's heading, body or stance; `None` leaves it.
    EditNode {
        doc: DocKey,
        id: String,
        heading: Option<String>,
        body: Option<String>,
        stance: Option<Option<Stance>>,
        now: String,
    },
    /// Move a node with its whole subtree (#2107 drag and drop): under
    /// `parent` (a main node of `section` when `None`) at sibling `index`.
    MoveNode { doc: DocKey, id: String, parent: Option<String>, section: Section, index: usize, now: String },
    /// Delete an item with its subtree, and every `#id` link to it.
    Delete { doc: DocKey, id: String },
    /// Link item `from` to `target` with `kind` (evidence, a task's
    /// comment, a comment's affected node). Linking again changes the kind.
    Link { doc: DocKey, from: String, target: String, kind: RelationKind, now: String },
    /// Remove item `from`'s link to `target`.
    Unlink { doc: DocKey, from: String, target: String, now: String },
    /// Move a link from one item to another (#2108: dragging changes the
    /// claim association, not the evidence).
    MoveLink { doc: DocKey, from: String, to: String, target: String, now: String },
    /// Add a dataset (#2106): `data/<file>` written with `csv`.
    AddDataset { doc: DocKey, name: String, file: String, csv: String, now: String },
    /// Add a written equation (maintainer, 2026-12-21: "Write equation"):
    /// `data/<file>`, a `.tex` file, written as a standalone LaTeX document
    /// around `body` ([`equation_tex`]), and a dataset item naming it. The
    /// file never overwrites one already there.
    AddEquation { doc: DocKey, name: String, file: String, body: String, now: String },
    /// Replace equation `id`'s `.tex` file with the standalone document
    /// around `body`. Only a dataset whose file is a `.tex` is accepted: a
    /// CSV or PNG result stays exactly as it was imported.
    EditEquation { doc: DocKey, id: String, body: String, now: String },
    /// Add an image result (#2136, maintainer 2026-12-16: "It should be a
    /// report artifact"): `data/<file>` written with `bytes`, unchanged,
    /// and a dataset item naming it, with no graph preview. The file never
    /// overwrites one already there.
    AddImage { doc: DocKey, name: String, file: String, bytes: Vec<u8>, now: String },
    /// Change a dataset's preview settings.
    SetPreview { doc: DocKey, id: String, preview: Preview, now: String },
    /// Add a reviewer comment, kept verbatim (#2117).
    AddComment { doc: DocKey, round: u32, reviewer: String, text: String, now: String },
    /// Triage a reviewer comment.
    TriageComment { doc: DocKey, id: String, triage: Triage, now: String },
    /// Record the response and manuscript changes for a comment.
    Respond { doc: DocKey, id: String, response: String, changes: String, now: String },
    /// Add a revision task addressing `comments`.
    AddTask { doc: DocKey, text: String, comments: Vec<String>, now: String },
    /// Mark a task done or not.
    SetTaskDone { doc: DocKey, id: String, done: bool, now: String },
    /// Add a Give Peer Review comment (#2118).
    AddReviewNote {
        doc: DocKey,
        pdf_page: u32,
        manuscript_page: String,
        manuscript_line: String,
        text: String,
        now: String,
    },
    /// Edit a Give Peer Review comment.
    EditReviewNote { doc: DocKey, id: String, manuscript_page: String, manuscript_line: String, text: String, now: String },
    /// Record that nodes were stored as central concepts (#2109 Save to
    /// Concept Map, #2112 Store Concept): `(node id, concept)` pairs, the
    /// concepts' new `kovan.toml` files in `extra`, written in the same
    /// change set; `whole_map` marks the report saved.
    StoreConcepts { doc: DocKey, stored: Vec<(String, String)>, whole_map: bool, extra: Vec<(DocKey, String)>, now: String },
    /// Refer a node to an existing central concept (#2109).
    LinkConcept { doc: DocKey, id: String, concept: String, now: String },
    /// Remove a node's reference to a central concept.
    UnlinkConcept { doc: DocKey, id: String, concept: String, now: String },
    /// Mark a node's explanation an intentional reminder, or not (#2112).
    SetReminder { doc: DocKey, id: String, reminder: bool, now: String },
}

impl ReportCommand {
    /// The document the command changes.
    pub fn doc(&self) -> &DocKey {
        match self {
            Self::Create { doc, .. }
            | Self::CreatePeerReview { doc, .. }
            | Self::Retitle { doc, .. }
            | Self::Scaffold { doc, .. }
            | Self::AddTemplateNode { doc, .. }
            | Self::AddNode { doc, .. }
            | Self::EditNode { doc, .. }
            | Self::MoveNode { doc, .. }
            | Self::Delete { doc, .. }
            | Self::Link { doc, .. }
            | Self::Unlink { doc, .. }
            | Self::MoveLink { doc, .. }
            | Self::AddDataset { doc, .. }
            | Self::AddImage { doc, .. }
            | Self::AddEquation { doc, .. }
            | Self::EditEquation { doc, .. }
            | Self::SetPreview { doc, .. }
            | Self::AddComment { doc, .. }
            | Self::TriageComment { doc, .. }
            | Self::Respond { doc, .. }
            | Self::AddTask { doc, .. }
            | Self::SetTaskDone { doc, .. }
            | Self::AddReviewNote { doc, .. }
            | Self::EditReviewNote { doc, .. }
            | Self::StoreConcepts { doc, .. }
            | Self::LinkConcept { doc, .. }
            | Self::UnlinkConcept { doc, .. }
            | Self::SetReminder { doc, .. } => doc,
        }
    }
}

/// What a report command produced: the new document text, any further new
/// files, and the id of the item it added, if one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// The document's new text.
    pub text: String,
    /// Further files to create, beside the document.
    pub extra: Vec<(DocKey, String)>,
    /// Further binary files to create, beside the document (#2136).
    pub binaries: Vec<(DocKey, Vec<u8>)>,
    /// Files beside the document to replace; each must exist already
    /// ([`ReportCommand::EditEquation`], 2026-12-21).
    pub replaced: Vec<(DocKey, String)>,
    /// The id of the item added.
    pub added: Option<String>,
}

/// The `[report]` table of `toml`, or the default (a plain node).
fn fields_of(toml: &ArtifactToml) -> ReportFields {
    match toml.extra.0.get("report") {
        Some(v) => match v.clone().try_into::<ReportFields>() {
            Ok(f) => f,
            Err(_) => ReportFields::default(),
        },
        None => ReportFields::default(),
    }
}

fn set_fields(toml: &mut ArtifactToml, fields: &ReportFields) -> Result<(), ReportError> {
    match toml_nostd::Value::try_from(fields) {
        Ok(v) => {
            toml.extra.0.insert("report".to_string(), v);
            Ok(())
        }
        Err(e) => Err(ReportError::Render(e.to_string())),
    }
}

fn links_of(toml: &ArtifactToml) -> Vec<(String, RelationKind)> {
    match &toml.relation {
        Some(r) => r.records().iter().map(|r| (r.target.clone(), r.kind)).collect(),
        None => Vec::new(),
    }
}

fn item_of(a: &Artifact) -> Item {
    Item {
        id: a.id().to_string(),
        level: a.level,
        heading: a.heading.clone(),
        body: a.body.trim().to_string(),
        fields: fields_of(&a.toml),
        links: links_of(&a.toml),
        modified: a.toml.kovan.modified.clone(),
    }
}

/// The number of level-1 `#` headings outside fenced blocks: the only
/// headings that start an artifact.
fn heading_count(md: &str) -> usize {
    let mut in_fence = false;
    let mut count = 0;
    for line in md.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
        } else if !in_fence && t.starts_with('#') {
            let hashes = t.chars().take_while(|c| *c == '#').count();
            if hashes == 1 && t[hashes..].starts_with(' ') {
                count += 1;
            }
        }
    }
    count
}

/// The document's text before its first heading.
fn preamble(md: &str) -> String {
    let mut in_fence = false;
    let mut out = String::new();
    for line in md.lines() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            in_fence = !in_fence;
        } else if !in_fence && t.starts_with('#') {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

/// The artifacts of `md`, refusing a document a rewrite could lose text of.
fn artifacts_of(md: &str) -> Result<Vec<Artifact>, ReportError> {
    let parsed = parse_document(md);
    if let Some(p) = parsed.problems.first() {
        return Err(ReportError::Unreadable(format!("{p:?}")));
    }
    if heading_count(md) != parsed.artifacts.len() {
        return Err(ReportError::Unreadable("a heading is not an artifact".to_string()));
    }
    let mut all = parsed.artifacts;
    match all.first() {
        Some(a) if matches!(fields_of(&a.toml).role, Role::Report | Role::PeerReview) => {}
        Some(_) | None => return Err(ReportError::NoHeader),
    }
    // Depth from the parent chain; a parent must come before its child.
    all[0].level = 1;
    for i in 1..all.len() {
        let depth = match fields_of(&all[i].toml).parent {
            Some(pid) => match all[1..i].iter().find(|p| p.id() == pid) {
                Some(p) => p.level.saturating_add(1),
                None => {
                    return Err(ReportError::Unreadable(format!(
                        "{}'s parent {pid} is not before it",
                        all[i].id()
                    )))
                }
            },
            None => 2,
        };
        all[i].level = depth;
    }
    Ok(all)
}

/// Read a report (or Give Peer Review) document.
///
/// # Errors
///
/// [`ReportError::Unreadable`] or [`ReportError::NoHeader`].
pub fn read(md: &str) -> Result<Report, ReportError> {
    match artifacts_of(md) {
        Ok(all) => {
            let mut items: Vec<Item> = all.iter().map(item_of).collect();
            let header = items.remove(0);
            Ok(Report { header, items })
        }
        Err(e) => Err(e),
    }
}

/// Write the document: every item a `#` block, its depth written back as
/// its parent's id (the nearest earlier item one level up).
fn render(pre: &str, all: &[Artifact]) -> Result<String, ReportError> {
    let mut all = all.to_vec();
    for i in 1..all.len() {
        let level = all[i].level;
        let parent = if level <= 2 {
            None
        } else {
            all[1..i].iter().rev().find(|p| p.level < level).map(|p| p.id().to_string())
        };
        if let Err(e) = with_fields(&mut all[i], |f| f.parent = parent) {
            return Err(e);
        }
    }
    let mut out = String::new();
    if !pre.is_empty() {
        out.push_str(pre);
        out.push_str("\n\n");
    }
    for (i, a) in all.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match render_artifact_block(1, &a.heading, &a.toml, &a.body) {
            Ok(block) => out.push_str(&block),
            Err(e) => return Err(ReportError::Render(e)),
        }
    }
    Ok(out)
}

fn new_artifact(id: String, kind: ArtifactKind, level: u8, heading: &str, body: &str, now: &str) -> Artifact {
    Artifact {
        heading: one_line(heading),
        level,
        line: 0,
        toml: ArtifactToml {
            kovan: ArtifactMeta {
                id,
                kind,
                created: now.to_string(),
                modified: now.to_string(),
                reviewed: None,
                origin: None,
                extra: ExtraKeys::default(),
            },
            source: None,
            classification: Classification::default(),
            extraction: None,
            relation: None,
            connections: Vec::new(),
            extra: ExtraKeys::default(),
        },
        body: body.trim().to_string(),
    }
}

/// A heading is one line: newlines become spaces, and an empty one reads
/// "(untitled)" so the heading still parses.
fn one_line(s: &str) -> String {
    let joined: Vec<&str> = s.split_whitespace().collect();
    let line = joined.join(" ");
    if line.is_empty() {
        "(untitled)".to_string()
    } else {
        line
    }
}

/// The next free id with `prefix`: one more than the largest `prefix<n>`.
fn next_id(all: &[Artifact], prefix: &str) -> String {
    let mut max = 0u64;
    for a in all {
        if let Some(rest) = a.id().strip_prefix(prefix) {
            if let Ok(n) = rest.parse::<u64>() {
                max = max.max(n);
            }
        }
    }
    format!("{prefix}{}", max + 1)
}

fn index_of(all: &[Artifact], id: &str) -> Result<usize, ReportError> {
    match all.iter().position(|a| a.id() == id) {
        Some(i) if i > 0 => Ok(i),
        Some(_) | None => Err(ReportError::NoItem(id.to_string())),
    }
}

/// The end (exclusive) of the subtree starting at `i`.
fn subtree_end(all: &[Artifact], i: usize) -> usize {
    let level = all[i].level;
    let mut j = i + 1;
    while j < all.len() && all[j].level > level {
        j += 1;
    }
    j
}

fn section_of(a: &Artifact) -> Section {
    fields_of(&a.toml).section.unwrap_or_default()
}

/// Where a new last child of `parent` (or main node of `section`) goes.
fn insertion_point(all: &[Artifact], parent: Option<usize>, section: Section) -> usize {
    match parent {
        Some(p) => subtree_end(all, p),
        None => {
            // After the last main node of the section, else after the last
            // node of the document's last node section before the datasets
            // and review items, else at the end.
            let mut last = None;
            for (i, a) in all.iter().enumerate().skip(1) {
                if a.level == 2 && fields_of(&a.toml).role == Role::Node && section_of(a) == section {
                    last = Some(i);
                }
            }
            match last {
                Some(i) => subtree_end(all, i),
                None => all.len(),
            }
        }
    }
}

fn touch(a: &mut Artifact, now: &str) {
    a.toml.kovan.modified = now.to_string();
}

fn node(id: String, level: u8, section: Section, heading: &str, body: &str, stance: Option<Stance>, slot: Option<u32>, now: &str) -> Result<Artifact, ReportError> {
    let mut a = new_artifact(id, ArtifactKind::Note, level, heading, body, now);
    let fields = ReportFields { role: Role::Node, section: Some(section), slot, stance, ..ReportFields::default() };
    match set_fields(&mut a.toml, &fields) {
        Ok(()) => Ok(a),
        Err(e) => Err(e),
    }
}

/// A plain file name: no separator, no `..`, not empty.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':']) && !name.starts_with('.')
}

/// Whether `file` names a written equation: a `.tex` file (any case).
pub fn is_equation_file(file: &str) -> bool {
    file.rsplit('.').next().map(|e| e.eq_ignore_ascii_case("tex")).unwrap_or(false) && file.contains('.')
}

/// The first line of every equation file KOVAN writes.
const EQUATION_HEAD: &str = "% Written in KOVAN (Craft Report, Dump Results). Compiles on its own: pdflatex <file>.tex\n";

/// The preamble around an equation's body: a `standalone` page as wide as
/// the text (`varwidth`), with `amsmath` and `amssymb` for the maths a
/// derivation uses (maintainer, 2026-12-21: "it should be as a .tex file
/// which should compile using standard LaTeX standalone").
const EQUATION_BEGIN: &str = "\\documentclass[varwidth=40em,border=10pt]{standalone}\n\\usepackage{amsmath}\n\\usepackage{amssymb}\n\\begin{document}\n";

/// The line that ends an equation file.
const EQUATION_END: &str = "\\end{document}\n";

/// The `.tex` file for an equation whose body (prose, `$…$` and `$$…$$`)
/// is `body`: [`EQUATION_HEAD`], the standalone preamble, the body as
/// written, and `\end{document}`. [`equation_body`] takes it back.
pub fn equation_tex(body: &str) -> String {
    let mut out = String::from(EQUATION_HEAD);
    out.push_str(EQUATION_BEGIN);
    out.push_str(body.trim_end_matches('\n'));
    out.push('\n');
    out.push_str(EQUATION_END);
    out
}

/// The body of equation file `tex`: what lies between `\begin{document}`
/// and `\end{document}` (the editor shows only that). A file without
/// them, written by hand, is all body.
pub fn equation_body(tex: &str) -> String {
    let begin = "\\begin{document}";
    let end = "\\end{document}";
    let Some(b) = tex.find(begin) else {
        return tex.to_string();
    };
    let rest = &tex[b + begin.len()..];
    let rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix('\n')).unwrap_or(rest);
    let body = match rest.rfind(end) {
        Some(e) => &rest[..e],
        None => rest,
    };
    body.trim_end_matches(['\n', '\r']).to_string()
}

/// `doc`'s sibling `rel`, as a document key.
fn beside(doc: &DocKey, rel: &str) -> DocKey {
    match doc {
        DocKey::File(path) => match path.rfind('/') {
            Some(i) => DocKey::File(format!("{}/{rel}", &path[..i])),
            None => DocKey::File(rel.to_string()),
        },
        DocKey::Mindmap | DocKey::Paper(_) | DocKey::Connections => DocKey::File(rel.to_string()),
    }
}

fn with_fields<F: FnOnce(&mut ReportFields)>(a: &mut Artifact, f: F) -> Result<(), ReportError> {
    let mut fields = fields_of(&a.toml);
    f(&mut fields);
    set_fields(&mut a.toml, &fields)
}

fn add_link(a: &mut Artifact, target: &str, kind: RelationKind) {
    let record = RelationRecord {
        source: String::new(),
        target: target.to_string(),
        kind,
        page: None,
        quote: None,
        commit: None,
    };
    let mut records: Vec<RelationRecord> = match &a.toml.relation {
        Some(r) => r.records().to_vec(),
        None => Vec::new(),
    };
    match records.iter_mut().find(|r| r.target == target) {
        Some(r) => r.kind = kind,
        None => records.push(record),
    }
    a.toml.relation = Some(Relations::Many(records));
}

fn remove_link(a: &mut Artifact, target: &str) -> bool {
    let mut records: Vec<RelationRecord> = match &a.toml.relation {
        Some(r) => r.records().to_vec(),
        None => return false,
    };
    let before = records.len();
    records.retain(|r| r.target != target);
    let removed = records.len() != before;
    a.toml.relation = if records.is_empty() { None } else { Some(Relations::Many(records)) };
    removed
}

/// Plan `command` against `current` (the document's text, `None` when it
/// does not exist yet).
///
/// # Errors
///
/// A [`ReportError`]; nothing is planned.
pub fn plan(current: Option<&str>, command: &ReportCommand) -> Result<Planned, ReportError> {
    let (pre, mut all) = match (current, command) {
        (Some(_), ReportCommand::Create { .. } | ReportCommand::CreatePeerReview { .. }) => {
            return Err(ReportError::Exists)
        }
        (None, ReportCommand::Create { title, preset, extra, now, .. }) => {
            let mut h = new_artifact(HEADER_ID.to_string(), ArtifactKind::Note, 1, title, "", now);
            let fields = ReportFields { role: Role::Report, preset: Some(*preset), ..ReportFields::default() };
            if let Err(e) = set_fields(&mut h.toml, &fields) {
                return Err(e);
            }
            return match render("", &[h]) {
                Ok(text) => Ok(Planned { text, extra: extra.clone(), binaries: Vec::new(), replaced: Vec::new(), added: None }),
                Err(e) => Err(e),
            };
        }
        (None, ReportCommand::CreatePeerReview { title, extra, now, .. }) => {
            let body = "Confidential: a manuscript under review. Never ingest it, share it or send it to an external \
                        service.";
            let mut h = new_artifact(HEADER_ID.to_string(), ArtifactKind::Note, 1, title, body, now);
            let fields = ReportFields { role: Role::PeerReview, ..ReportFields::default() };
            if let Err(e) = set_fields(&mut h.toml, &fields) {
                return Err(e);
            }
            return match render("", &[h]) {
                Ok(text) => Ok(Planned { text, extra: extra.clone(), binaries: Vec::new(), replaced: Vec::new(), added: None }),
                Err(e) => Err(e),
            };
        }
        (None, _) => return Err(ReportError::NoHeader),
        (Some(md), _) => match artifacts_of(md) {
            Ok(all) => (preamble(md), all),
            Err(e) => return Err(e),
        },
    };
    let mut extra = Vec::new();
    let mut binaries: Vec<(DocKey, Vec<u8>)> = Vec::new();
    let mut replaced: Vec<(DocKey, String)> = Vec::new();
    let mut added = None;
    match command {
        ReportCommand::Create { .. } | ReportCommand::CreatePeerReview { .. } => return Err(ReportError::Exists),
        ReportCommand::Retitle { title, now, .. } => {
            all[0].heading = one_line(title);
            touch(&mut all[0], now);
        }
        ReportCommand::Scaffold { section, now, .. } => {
            let preset = fields_of(&all[0].toml).preset.unwrap_or_default();
            for (slot, title) in scaffold(preset, *section).iter().enumerate() {
                let slot = slot as u32;
                let present = all.iter().any(|a| {
                    let f = fields_of(&a.toml);
                    f.role == Role::Node && f.section.unwrap_or_default() == *section && f.slot == Some(slot)
                });
                if !present {
                    let id = next_id(&all, "n");
                    let at = insertion_point(&all, None, *section);
                    match node(id, 2, *section, title, "", None, Some(slot), now) {
                        Ok(a) => all.insert(at, a),
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        ReportCommand::AddTemplateNode { section, slot, now, .. } => {
            let preset = fields_of(&all[0].toml).preset.unwrap_or_default();
            let Some(title) = scaffold(preset, *section).get(*slot as usize) else {
                return Err(ReportError::NoItem(format!("template node {slot} of {section:?}")));
            };
            // The section's main nodes, in order, with their slots.
            let roots: Vec<(usize, Option<u32>)> = all
                .iter()
                .enumerate()
                .skip(1)
                .filter(|(_, a)| a.level == 2 && fields_of(&a.toml).role == Role::Node && section_of(a) == *section)
                .map(|(i, a)| (i, fields_of(&a.toml).slot))
                .collect();
            if roots.iter().any(|(_, s)| *s == Some(*slot)) {
                return Err(ReportError::Exists);
            }
            // After the last main node of an earlier slot; else before the
            // first of a later slot; else after the section's last node.
            let after = roots.iter().rev().find(|(_, s)| matches!(s, Some(x) if x < slot));
            let before = roots.iter().find(|(_, s)| matches!(s, Some(x) if x > slot));
            let at = match (after, before) {
                (Some((i, _)), _) => subtree_end(&all, *i),
                (None, Some((i, _))) => *i,
                (None, None) => insertion_point(&all, None, *section),
            };
            let id = next_id(&all, "n");
            match node(id.clone(), 2, *section, title, "", None, Some(*slot), now) {
                Ok(a) => all.insert(at, a),
                Err(e) => return Err(e),
            }
            added = Some(id);
        }
        ReportCommand::AddNode { parent, section, heading, body, stance, now, .. } => {
            let (p, level, section) = match parent {
                Some(pid) => match index_of(&all, pid) {
                    Ok(p) => (Some(p), all[p].level.saturating_add(1), section_of(&all[p])),
                    Err(e) => return Err(e),
                },
                None => (None, 2, *section),
            };
            let id = next_id(&all, "n");
            let at = insertion_point(&all, p, section);
            match node(id.clone(), level, section, heading, body, *stance, None, now) {
                Ok(a) => all.insert(at, a),
                Err(e) => return Err(e),
            }
            added = Some(id);
        }
        ReportCommand::EditNode { id, heading, body, stance, now, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            if fields_of(&all[i].toml).role == Role::ReviewComment && body.is_some() {
                return Err(ReportError::OriginalComment(id.clone()));
            }
            if let Some(h) = heading {
                all[i].heading = one_line(h);
            }
            if let Some(b) = body {
                all[i].body = b.trim().to_string();
            }
            if let Some(s) = stance {
                let s = *s;
                if let Err(e) = with_fields(&mut all[i], |f| f.stance = s) {
                    return Err(e);
                }
            }
            touch(&mut all[i], now);
        }
        ReportCommand::MoveNode { id, parent, section, index, now, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            if fields_of(&all[i].toml).role != Role::Node {
                return Err(ReportError::BadMove(format!("{id} is not a narrative node")));
            }
            let end = subtree_end(&all, i);
            if let Some(pid) = parent {
                if all[i..end].iter().any(|a| a.id() == pid) {
                    return Err(ReportError::BadMove(format!("{id} cannot move inside itself")));
                }
                if let Err(e) = index_of(&all, pid) {
                    return Err(e);
                }
            }
            let mut moved: Vec<Artifact> = all.drain(i..end).collect();
            let (p, new_level, section) = match parent {
                Some(pid) => match index_of(&all, pid) {
                    Ok(p) => (Some(p), all[p].level.saturating_add(1), section_of(&all[p])),
                    Err(e) => return Err(e),
                },
                None => (None, 2, *section),
            };
            let old_level = moved[0].level;
            for a in moved.iter_mut() {
                a.level = (a.level as i32 - old_level as i32 + new_level as i32) as u8;
                if let Err(e) = with_fields(a, |f| f.section = Some(section)) {
                    return Err(e);
                }
            }
            touch(&mut moved[0], now);
            // The new parent's direct children (or the section's main nodes).
            let siblings: Vec<usize> = match p {
                Some(p) => {
                    let end = subtree_end(&all, p);
                    (p + 1..end).filter(|&k| all[k].level == new_level).collect()
                }
                None => (1..all.len())
                    .filter(|&k| {
                        all[k].level == 2
                            && fields_of(&all[k].toml).role == Role::Node
                            && section_of(&all[k]) == section
                    })
                    .collect(),
            };
            let at = match siblings.get(*index) {
                Some(&k) => k,
                None => insertion_point(&all, p, section),
            };
            for (n, a) in moved.into_iter().enumerate() {
                all.insert(at + n, a);
            }
        }
        ReportCommand::Delete { id, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            let end = subtree_end(&all, i);
            let gone: Vec<String> = all.drain(i..end).map(|a| format!("#{}", a.id())).collect();
            for a in all.iter_mut() {
                for g in &gone {
                    remove_link(a, g);
                }
            }
        }
        ReportCommand::Link { from, target, kind, now, .. } => {
            let i = match index_of(&all, from) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            add_link(&mut all[i], target, *kind);
            touch(&mut all[i], now);
        }
        ReportCommand::Unlink { from, target, now, .. } => {
            let i = match index_of(&all, from) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            remove_link(&mut all[i], target);
            touch(&mut all[i], now);
        }
        ReportCommand::MoveLink { from, to, target, now, .. } => {
            let (i, j) = match (index_of(&all, from), index_of(&all, to)) {
                (Ok(i), Ok(j)) => (i, j),
                (Err(e), _) | (_, Err(e)) => return Err(e),
            };
            let kind = all[i].toml.relation.as_ref().and_then(|r| {
                r.records().iter().find(|r| r.target == *target).map(|r| r.kind)
            });
            match kind {
                Some(kind) => {
                    remove_link(&mut all[i], target);
                    add_link(&mut all[j], target, kind);
                    touch(&mut all[i], now);
                    touch(&mut all[j], now);
                }
                None => return Err(ReportError::NoItem(format!("{from} → {target}"))),
            }
        }
        ReportCommand::AddDataset { doc, name, file, csv, now } => {
            if !plain_name(file) {
                return Err(ReportError::BadName(file.clone()));
            }
            let rel = format!("data/{file}");
            let id = next_id(&all, "d");
            let mut a = new_artifact(id.clone(), ArtifactKind::Note, 2, name, "", now);
            let fields = ReportFields {
                role: Role::Dataset,
                file: Some(rel.clone()),
                preview: Some(Preview::default()),
                ..ReportFields::default()
            };
            if let Err(e) = set_fields(&mut a.toml, &fields) {
                return Err(e);
            }
            all.push(a);
            extra.push((beside(doc, &rel), csv.clone()));
            added = Some(id);
        }
        ReportCommand::AddEquation { doc, name, file, body, now } => {
            if !plain_name(file) || !is_equation_file(file) {
                return Err(ReportError::BadName(file.clone()));
            }
            let rel = format!("data/{file}");
            let id = next_id(&all, "d");
            let mut a = new_artifact(id.clone(), ArtifactKind::Note, 2, name, "", now);
            let fields = ReportFields { role: Role::Dataset, file: Some(rel.clone()), ..ReportFields::default() };
            if let Err(e) = set_fields(&mut a.toml, &fields) {
                return Err(e);
            }
            all.push(a);
            extra.push((beside(doc, &rel), equation_tex(body)));
            added = Some(id);
        }
        ReportCommand::EditEquation { doc, id, body, now } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            let f = fields_of(&all[i].toml);
            let rel = match (f.role, f.file) {
                (Role::Dataset, Some(rel)) if is_equation_file(&rel) => rel,
                (_, file) => return Err(ReportError::NotAnEquation(file.unwrap_or_else(|| id.clone()))),
            };
            replaced.push((beside(doc, &rel), equation_tex(body)));
            touch(&mut all[i], now);
        }
        ReportCommand::AddImage { doc, name, file, bytes, now } => {
            if !plain_name(file) {
                return Err(ReportError::BadName(file.clone()));
            }
            let rel = format!("data/{file}");
            let id = next_id(&all, "d");
            let mut a = new_artifact(id.clone(), ArtifactKind::Note, 2, name, "", now);
            let fields = ReportFields { role: Role::Dataset, file: Some(rel.clone()), ..ReportFields::default() };
            if let Err(e) = set_fields(&mut a.toml, &fields) {
                return Err(e);
            }
            all.push(a);
            binaries.push((beside(doc, &rel), bytes.clone()));
            added = Some(id);
        }
        ReportCommand::SetPreview { id, preview, now, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            let p = preview.clone();
            if let Err(e) = with_fields(&mut all[i], |f| f.preview = Some(p)) {
                return Err(e);
            }
            touch(&mut all[i], now);
        }
        ReportCommand::AddComment { round, reviewer, text, now, .. } => {
            let id = next_id(&all, "c");
            let n = all.iter().filter(|a| fields_of(&a.toml).role == Role::ReviewComment).count() + 1;
            let label = if reviewer.is_empty() { format!("Comment {n}") } else { format!("{reviewer}: comment {n}") };
            let mut a = new_artifact(id.clone(), ArtifactKind::Note, 2, &label, text, now);
            // The reviewer's text exactly, not trimmed.
            a.body = text.clone();
            let fields = ReportFields {
                role: Role::ReviewComment,
                round: Some(*round),
                reviewer: reviewer.clone(),
                ..ReportFields::default()
            };
            if let Err(e) = set_fields(&mut a.toml, &fields) {
                return Err(e);
            }
            all.push(a);
            added = Some(id);
        }
        ReportCommand::TriageComment { id, triage, now, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            let t = triage.clone();
            if let Err(e) = with_fields(&mut all[i], |f| f.triage = Some(t)) {
                return Err(e);
            }
            touch(&mut all[i], now);
        }
        ReportCommand::Respond { id, response, changes, now, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            let (r, c) = (response.clone(), changes.clone());
            if let Err(e) = with_fields(&mut all[i], |f| {
                f.response = r;
                f.changes = c;
            }) {
                return Err(e);
            }
            touch(&mut all[i], now);
        }
        ReportCommand::AddTask { text, comments, now, .. } => {
            for c in comments {
                if let Err(e) = index_of(&all, c) {
                    return Err(e);
                }
            }
            let id = next_id(&all, "t");
            let mut a = new_artifact(id.clone(), ArtifactKind::Note, 2, text, "", now);
            let fields = ReportFields { role: Role::RevisionTask, done: Some(false), ..ReportFields::default() };
            if let Err(e) = set_fields(&mut a.toml, &fields) {
                return Err(e);
            }
            for c in comments {
                add_link(&mut a, &format!("#{c}"), RelationKind::RelatedTo);
            }
            all.push(a);
            added = Some(id);
        }
        ReportCommand::SetTaskDone { id, done, now, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            let d = *done;
            if let Err(e) = with_fields(&mut all[i], |f| f.done = Some(d)) {
                return Err(e);
            }
            touch(&mut all[i], now);
        }
        ReportCommand::AddReviewNote { pdf_page, manuscript_page, manuscript_line, text, now, .. } => {
            let id = next_id(&all, "r");
            let n = all.iter().filter(|a| fields_of(&a.toml).role == Role::ReviewNote).count() + 1;
            let mut a = new_artifact(id.clone(), ArtifactKind::Annotation, 2, &format!("Comment {n}"), text, now);
            a.toml.source = Some(SourceAnchor { page: Some((*pdf_page).max(1)), pages: None, region: None });
            let fields = ReportFields {
                role: Role::ReviewNote,
                manuscript_page: manuscript_page.trim().to_string(),
                manuscript_line: manuscript_line.trim().to_string(),
                ..ReportFields::default()
            };
            if let Err(e) = set_fields(&mut a.toml, &fields) {
                return Err(e);
            }
            all.push(a);
            added = Some(id);
        }
        ReportCommand::EditReviewNote { id, manuscript_page, manuscript_line, text, now, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            let (p, l) = (manuscript_page.trim().to_string(), manuscript_line.trim().to_string());
            if let Err(e) = with_fields(&mut all[i], |f| {
                f.manuscript_page = p;
                f.manuscript_line = l;
            }) {
                return Err(e);
            }
            all[i].body = text.trim().to_string();
            touch(&mut all[i], now);
        }
        ReportCommand::StoreConcepts { stored, whole_map, extra: files, now, .. } => {
            for (id, concept) in stored {
                let i = match index_of(&all, id) {
                    Ok(i) => i,
                    Err(e) => return Err(e),
                };
                let c = concept.clone();
                if let Err(e) = with_fields(&mut all[i], |f| f.concept = Some(c)) {
                    return Err(e);
                }
                touch(&mut all[i], now);
            }
            if *whole_map {
                if let Err(e) = with_fields(&mut all[0], |f| f.saved = Some(true)) {
                    return Err(e);
                }
                touch(&mut all[0], now);
            }
            extra.extend(files.iter().cloned());
        }
        ReportCommand::LinkConcept { id, concept, now, .. } | ReportCommand::UnlinkConcept { id, concept, now, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            let add = matches!(command, ReportCommand::LinkConcept { .. });
            let c = concept.clone();
            if let Err(e) = with_fields(&mut all[i], |f| {
                f.concepts.retain(|x| *x != c);
                if add {
                    f.concepts.push(c);
                }
            }) {
                return Err(e);
            }
            touch(&mut all[i], now);
        }
        ReportCommand::SetReminder { id, reminder, now, .. } => {
            let i = match index_of(&all, id) {
                Ok(i) => i,
                Err(e) => return Err(e),
            };
            let r = *reminder;
            if let Err(e) = with_fields(&mut all[i], |f| f.reminder = if r { Some(true) } else { None }) {
                return Err(e);
            }
            touch(&mut all[i], now);
        }
    }
    match render(&pre, &all) {
        Ok(text) => Ok(Planned { text, extra, binaries, replaced, added }),
        Err(e) => Err(e),
    }
}

impl Report {
    /// The report's preset.
    pub fn preset(&self) -> Preset {
        self.header.fields.preset.unwrap_or_default()
    }

    /// The report's title.
    pub fn title(&self) -> &str {
        &self.header.heading
    }

    /// The item with `id`.
    pub fn get(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }

    /// The main nodes of `section`, in order.
    pub fn roots(&self, section: Section) -> Vec<&Item> {
        self.items
            .iter()
            .filter(|i| {
                i.level == 2 && i.fields.role == Role::Node && i.fields.section.unwrap_or_default() == section
            })
            .collect()
    }

    /// The direct children of `id`, in order.
    pub fn children(&self, id: &str) -> Vec<&Item> {
        let Some(i) = self.index(id) else {
            return Vec::new();
        };
        let level = self.items[i].level;
        self.items[i + 1..]
            .iter()
            .take_while(|c| c.level > level)
            .filter(|c| c.level == level + 1)
            .collect()
    }

    /// The parent of `id`, if it is a subnode.
    pub fn parent(&self, id: &str) -> Option<&Item> {
        match self.index(id) {
            Some(i) => {
                let level = self.items[i].level;
                self.items[..i].iter().rev().find(|p| p.level < level)
            }
            None => None,
        }
    }

    /// The node a wizard question fills, if it exists yet.
    pub fn wizard_node(&self, question: &Question) -> Option<&Item> {
        self.roots(question.section).into_iter().find(|n| n.fields.slot == Some(question.slot))
    }

    /// The template's parent nodes `section` has no main node for, as
    /// `(slot, heading)` in template order: what the wizard offers to add
    /// back (maintainer, 2026-12-16). A template node moved under another
    /// node no longer counts as a parent.
    pub fn missing_template_nodes(&self, section: Section) -> Vec<(u32, &'static str)> {
        let roots = self.roots(section);
        scaffold(self.preset(), section)
            .iter()
            .enumerate()
            .map(|(k, t)| (k as u32, *t))
            .filter(|(k, _)| !roots.iter().any(|n| n.fields.slot == Some(*k)))
            .collect()
    }

    /// A wizard question's answers: the node's children of its stance.
    pub fn answers(&self, question: &Question) -> Vec<&Item> {
        match self.wizard_node(question) {
            Some(n) => self.children(&n.id).into_iter().filter(|c| c.fields.stance == question.stance).collect(),
            None => Vec::new(),
        }
    }

    /// Items of `role`, in order.
    pub fn of_role(&self, role: Role) -> Vec<&Item> {
        self.items.iter().filter(|i| i.fields.role == role).collect()
    }

    /// The items that link to `target` (`#id` for one in this document).
    pub fn linked_to(&self, target: &str) -> Vec<&Item> {
        self.items.iter().filter(|i| i.links.iter().any(|(t, _)| t == target)).collect()
    }

    /// The node ids in this document, ranked for linking evidence from
    /// `selected` (#2108 step 7: the current node first), then the rest of
    /// the narrative in order.
    pub fn ranked_nodes(&self, selected: Option<&str>) -> Vec<&Item> {
        let mut out: Vec<&Item> = Vec::new();
        if let Some(s) = selected.and_then(|s| self.get(s)) {
            out.push(s);
        }
        for i in &self.items {
            if i.fields.role == Role::Node && Some(i.id.as_str()) != selected {
                out.push(i);
            }
        }
        out
    }
}

fn link_line(out: &mut String, indent: &str, report: &Report, target: &str, kind: RelationKind) {
    let label = match target.strip_prefix('#').and_then(|id| report.get(id)) {
        Some(i) => i.heading.clone(),
        None => target.to_string(),
    };
    out.push_str(&format!("{indent}- *{}*: {label}\n", kind.label()));
}

fn guide_tree(out: &mut String, report: &Report, item: &Item, depth: usize) {
    let indent = "  ".repeat(depth);
    let mark = match item.fields.stance {
        Some(Stance::Supporting) => "(+) ",
        Some(Stance::Refuting) => "(−) ",
        None => "",
    };
    out.push_str(&format!("{indent}- {mark}{}\n", item.heading));
    if !item.body.is_empty() {
        for line in item.body.lines() {
            out.push_str(&format!("{indent}  {line}\n"));
        }
    }
    for (t, k) in &item.links {
        link_line(out, &format!("{indent}  "), report, t, *k);
    }
    for c in report.children(&item.id) {
        guide_tree(out, report, c, depth + 1);
    }
}

/// The Research Narrative Guide (#2113), or for a Business / Management
/// Report the Presentation Brief (#2116 §7): the report's scaffold as
/// Markdown, to keep beside an external writing tool. Only the
/// researcher's own text; nothing is written for them.
pub fn guide(report: &Report) -> String {
    let kind = match report.preset() {
        Preset::BusinessManagement => "Presentation Brief",
        Preset::ScientificJournal | Preset::FundingProgress => "Research Narrative Guide",
    };
    let mut out = format!("# {kind}: {}\n\n*{}*\n", report.title(), report.preset().label());
    for section in Section::ALL {
        let roots = report.roots(section);
        if roots.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {}\n\n", section.label()));
        if section == Section::Narrative {
            out.push_str("Headlines, in order:\n\n");
            for (n, r) in roots.iter().enumerate() {
                out.push_str(&format!("{}. {}\n", n + 1, r.heading));
            }
            out.push('\n');
        }
        for r in roots {
            out.push_str(&format!("### {}\n\n", r.heading));
            if !r.body.is_empty() {
                out.push_str(&r.body);
                out.push_str("\n\n");
            }
            for (t, k) in &r.links {
                link_line(&mut out, "", report, t, *k);
            }
            for c in report.children(&r.id) {
                guide_tree(&mut out, report, c, 0);
            }
            out.push('\n');
        }
    }
    let risks: Vec<&Item> =
        report.items.iter().filter(|i| i.fields.stance == Some(Stance::Refuting)).collect();
    if !risks.is_empty() {
        out.push_str("\n## Risks, limitations and counterarguments\n\n");
        for r in risks {
            out.push_str(&format!("- {}\n", r.heading));
        }
    }
    let data = report.of_role(Role::Dataset);
    if !data.is_empty() {
        out.push_str("\n## Results (datasets)\n\n");
        for d in data {
            let file = d.fields.file.clone().unwrap_or_default();
            out.push_str(&format!("- {} (`{file}`)\n", d.heading));
        }
    }
    out
}

/// The point-by-point response to reviewers (#2117 §9.5): every comment
/// verbatim, quoted, with the author's assessment, response, changes,
/// tasks and affected nodes. Only the researcher's own text.
pub fn point_by_point(report: &Report) -> String {
    let mut out = format!("# Response to reviewers: {}\n", report.title());
    for (n, c) in report.of_role(Role::ReviewComment).into_iter().enumerate() {
        let who = if c.fields.reviewer.is_empty() { String::new() } else { format!(" ({})", c.fields.reviewer) };
        let round = c.fields.round.unwrap_or(1);
        out.push_str(&format!("\n## Comment {}.{}{who}\n\n", round, n + 1));
        for line in c.body.trim().lines() {
            out.push_str(&format!("> {line}\n"));
        }
        out.push('\n');
        if let Some(t) = &c.fields.triage {
            if let Some(a) = t.assessment {
                out.push_str(&format!("**Assessment:** {}\n\n", a.label()));
            }
        }
        if !c.fields.response.is_empty() {
            out.push_str(&format!("**Response:** {}\n\n", c.fields.response.trim()));
        }
        if !c.fields.changes.is_empty() {
            out.push_str(&format!("**Changes to the manuscript:** {}\n\n", c.fields.changes.trim()));
        }
        let tasks = report.linked_to(&format!("#{}", c.id));
        for t in tasks.iter().filter(|t| t.fields.role == Role::RevisionTask) {
            let mark = if t.fields.done == Some(true) { "x" } else { " " };
            out.push_str(&format!("- [{mark}] {}\n", t.heading));
        }
        let affected: Vec<String> = c
            .links
            .iter()
            .filter_map(|(t, _)| t.strip_prefix('#').and_then(|id| report.get(id)).map(|i| i.heading.clone()))
            .collect();
        if !affected.is_empty() {
            out.push_str(&format!("\nAffects: {}\n", affected.join("; ")));
        }
    }
    out
}

/// Give Peer Review's numbered comments (#2118 §10.4), with the PDF page
/// and the manuscript page and line, ready for a journal's review form.
pub fn numbered_review(report: &Report) -> String {
    let mut out = format!("Review of: {}\n", report.title());
    for (n, r) in report.of_role(Role::ReviewNote).into_iter().enumerate() {
        let mut place = Vec::new();
        if !r.fields.manuscript_page.is_empty() {
            place.push(format!("page {}", r.fields.manuscript_page));
        }
        if !r.fields.manuscript_line.is_empty() {
            place.push(format!("line {}", r.fields.manuscript_line));
        }
        let place = if place.is_empty() { String::new() } else { format!(" ({})", place.join(", ")) };
        out.push_str(&format!("\n{}.{place}\n{}\n", n + 1, r.body.trim()));
    }
    out
}

/// A hint about a concept a node refers to (#2112): subtle and
/// non-blocking, a suggestion never acted on by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hint {
    /// The concept was introduced earlier, in node `first`.
    IntroducedIn { concept: String, first: String },
    /// This node explains the concept at length again, as `first` already
    /// does: possibly redundant (not shown for an intentional reminder).
    PossiblyRedundant { concept: String, first: String },
}

/// How many words make an explanation, for a redundancy hint.
pub const EXPLANATION_WORDS: usize = 25;

/// The concepts a node refers to: its own stored concept and its links.
pub fn concepts_of(item: &Item) -> Vec<String> {
    let mut out: Vec<String> = item.fields.concept.iter().cloned().collect();
    for c in &item.fields.concepts {
        if !out.contains(c) {
            out.push(c.clone());
        }
    }
    out
}

/// Every node in reading order: Brief, Introduction, Narrative,
/// ~~Conclusion~~ Methods, Results and discussion (#2135, the paper's
/// order), Conclusion, Abstract, each in document order.
pub fn reading_order(report: &Report) -> Vec<&Item> {
    let mut out = Vec::new();
    for section in Section::ALL {
        for i in &report.items {
            if i.fields.role == Role::Node && i.fields.section.unwrap_or_default() == section {
                out.push(i);
            }
        }
    }
    out
}

/// The hints for node `id` (#2112): for each concept it refers to that an
/// earlier node (in [`reading_order`]) already refers to, where it was
/// introduced, and whether this is a second long explanation.
pub fn hints(report: &Report, id: &str) -> Vec<Hint> {
    let order = reading_order(report);
    let Some(pos) = order.iter().position(|i| i.id == id) else {
        return Vec::new();
    };
    let me = order[pos];
    let words = |i: &Item| i.body.split_whitespace().count();
    let mut out = Vec::new();
    for c in concepts_of(me) {
        if let Some(first) = order[..pos].iter().find(|i| concepts_of(i).contains(&c)) {
            out.push(Hint::IntroducedIn { concept: c.clone(), first: first.id.clone() });
            if words(me) >= EXPLANATION_WORDS && words(first) >= EXPLANATION_WORDS && me.fields.reminder != Some(true) {
                out.push(Hint::PossiblyRedundant { concept: c.clone(), first: first.id.clone() });
            }
        }
    }
    out
}

/// The archive folder name for a pre-revision archive (#2117 §9.3),
/// `archive_version_<name>_<YYYYMMDD>`, with `_2`, `_3`, … when `taken`
/// already holds that name, so an archive is never overwritten.
pub fn archive_name(name: &str, yyyymmdd: &str, taken: &[String]) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let base = format!("archive_version_{clean}_{yyyymmdd}");
    if !taken.iter().any(|t| *t == base) {
        return base;
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}_{n}");
        if !taken.iter().any(|t| *t == candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// A folder name for a report from its working title: lower case, words
/// joined by `-`, ASCII letters and digits only, never empty.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "report".to_string()
    } else {
        out
    }
}

/// Parse a CSV for the preview: the header row and the data rows, every
/// cell a string exactly as written apart from its quotes and the spaces
/// around it (#2106: no transformation of the data; the file itself is
/// never changed).
///
/// ~~Quoted cells are unquoted; no other processing.~~ **CHANGED
/// 2026-12-16 (#2136**, maintainer: "the dump data (csv) isn't quite
/// working yet"): what real files hold is read too: a UTF-8 byte-order
/// mark; `;` or tab as the delimiter, chosen from the header line (the one
/// of `,`, `;`, tab that occurs most outside quotes, `,` on a tie); quoted
/// cells holding the delimiter, `""` for a quote, or a line break; `\r\n`
/// line ends; and `#` comment lines before the header, as simulation codes
/// write. Blank lines are skipped.
pub fn csv_table(csv: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let text = csv.strip_prefix('\u{feff}').unwrap_or(csv);
    let mut records = csv_records(text, csv_delimiter(text)).into_iter().filter(|r| !(r.len() == 1 && r[0].is_empty()));
    let mut header = Vec::new();
    for r in records.by_ref() {
        if r.first().map(|c| c.starts_with('#')).unwrap_or(false) {
            continue;
        }
        header = r;
        break;
    }
    (header, records.collect())
}

/// The delimiter of `text`, from its first line that is not blank or a
/// `#` comment: see [`csv_table`].
fn csv_delimiter(text: &str) -> char {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("");
    let mut counts = [(',', 0usize), (';', 0), ('\t', 0)];
    let mut quoted = false;
    for c in line.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if !quoted {
            for (d, n) in counts.iter_mut() {
                if c == *d {
                    *n += 1;
                }
            }
        }
    }
    let mut best = counts[0];
    for c in counts {
        if c.1 > best.1 {
            best = c;
        }
    }
    best.0
}

/// Split `text` into records of cells at `delim`, honouring quotes.
fn csv_records(text: &str, delim: char) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut record: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        if c == '"' && cell.trim().is_empty() {
            cell.clear();
            quoted = true;
        } else if c == delim {
            record.push(cell.trim().to_string());
            cell.clear();
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            record.push(cell.trim().to_string());
            cell.clear();
            records.push(core::mem::take(&mut record));
        } else {
            cell.push(c);
        }
    }
    if !cell.is_empty() || !record.is_empty() {
        record.push(cell.trim().to_string());
        records.push(record);
    }
    records
}

/// A preview cell as a number, or `None` (#2136): `1.5`, `-2e-3`, `inf`,
/// and a decimal comma (`1,5`) as a `;`- or tab-delimited file from a
/// European locale writes it. The cell's text is not changed.
pub fn csv_number(cell: &str) -> Option<f64> {
    let t = cell.trim();
    match t.parse::<f64>() {
        Ok(v) => Some(v),
        Err(_) if t.matches(',').count() == 1 && !t.contains('.') => t.replace(',', ".").parse::<f64>().ok(),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-16T00:00:00Z";

    fn doc() -> DocKey {
        DocKey::File("reports/tuas/report.md".to_string())
    }

    fn run(text: Option<&str>, c: ReportCommand) -> Planned {
        match plan(text, &c) {
            Ok(p) => p,
            Err(e) => panic!("{c:?}: {e}"),
        }
    }

    fn created(preset: Preset) -> String {
        run(
            None,
            ReportCommand::Create { doc: doc(), title: "TUAS validation".into(), preset, extra: Vec::new(), now: NOW.into() },
        )
        .text
    }

    /// #2135 (schema change approved by the maintainer, 2026-12-16): a
    /// Scientific Journal report has three narrative columns. A report
    /// written before the change (the fixture: created and scaffolded by
    /// the code of 2026-12-16, before the new sections) reads unchanged,
    /// its narrative is column 1, and the new columns are empty; scaffolding
    /// them adds the maintainer's questions' nodes as
    /// `section = "results_discussion"` / `"methods"`, which read back, sit
    /// in reading order after the narrative, and leave the old nodes'
    /// bytes as they were. The other presets keep one storyline.
    #[test]
    fn a_journal_has_three_narrative_columns_and_old_reports_load_unchanged() {
        let old = include_str!("../../tests/fixtures/report_before_2135.md");
        let r = read(old).expect("an old report reads");
        assert_eq!(r.roots(Section::Narrative).len(), 5);
        assert!(r.roots(Section::ResultsDiscussion).is_empty() && r.roots(Section::Methods).is_empty());
        assert!(parse_document(old).problems.is_empty());
        assert_eq!(Section::narrative_columns(Preset::ScientificJournal), &[Section::Narrative, Section::ResultsDiscussion, Section::Methods]);
        assert_eq!(Section::narrative_columns(Preset::BusinessManagement), &[Section::Narrative]);
        assert_eq!(Section::narrative_columns(Preset::FundingProgress), &[Section::Narrative]);
        assert_eq!(wizard(Preset::ScientificJournal, Section::ResultsDiscussion).len(), 5);
        assert_eq!(wizard(Preset::ScientificJournal, Section::Methods).len(), 4);
        assert!(wizard(Preset::BusinessManagement, Section::Methods).is_empty());
        assert_eq!(wizard(Preset::ScientificJournal, Section::Methods)[2].text, "To what extent did you use certain tools? Eg. AI");
        let mut t = old.to_string();
        for s in [Section::ResultsDiscussion, Section::Methods] {
            t = run(Some(&t), ReportCommand::Scaffold { doc: doc(), section: s, now: NOW.into() }).text;
        }
        assert!(t.contains("section = \"results_discussion\"") && t.contains("section = \"methods\""));
        assert!(t.starts_with(old.trim_end()), "the old nodes' bytes are unchanged; the new ones follow");
        let r = read(&t).expect("reads");
        let heads = |s: Section| r.roots(s).iter().map(|n| n.heading.clone()).collect::<Vec<_>>();
        assert_eq!(heads(Section::ResultsDiscussion), RESULTS_SCAFFOLD.to_vec());
        assert_eq!(heads(Section::Methods), METHODS_SCAFFOLD.to_vec());
        for q in wizard(Preset::ScientificJournal, Section::ResultsDiscussion) {
            assert!(r.wizard_node(q).is_some(), "{}", q.text);
        }
        let order: Vec<Section> = reading_order(&r).iter().map(|i| i.fields.section.unwrap_or_default()).collect();
        // The paper's order: narrative, methods, then results and discussion.
        let first_methods = order.iter().position(|s| *s == Section::Methods).expect("methods");
        assert!(order[..first_methods].iter().all(|s| *s == Section::Narrative));
        assert_eq!(order.last(), Some(&Section::ResultsDiscussion));
        assert_eq!(Section::storyline_rows(Preset::ScientificJournal), &[Section::Narrative, Section::Methods, Section::ResultsDiscussion]);
        assert_eq!(Section::storyline_rows(Preset::FundingProgress), &[Section::Narrative]);
        let g = guide(&r);
        assert!(g.find("## Methods and methodology") < g.find("## Results and discussion"), "guide in paper order");
        assert!(guide(&r).contains("## Results and discussion") && guide(&r).contains("## Methods and methodology"));
    }

    #[test]
    fn a_report_is_created_scaffolded_and_read_back() {
        let t = created(Preset::ScientificJournal);
        let r = read(&t).expect("reads");
        assert_eq!((r.title(), r.preset()), ("TUAS validation", Preset::ScientificJournal));
        let t = run(Some(&t), ReportCommand::Scaffold { doc: doc(), section: Section::Narrative, now: NOW.into() }).text;
        // Scaffolding again adds nothing.
        let again = run(Some(&t), ReportCommand::Scaffold { doc: doc(), section: Section::Narrative, now: NOW.into() }).text;
        assert_eq!(t, again);
        let r = read(&t).expect("reads");
        let roots: Vec<&str> = r.roots(Section::Narrative).iter().map(|n| n.heading.as_str()).collect();
        assert_eq!(roots, JOURNAL_SCAFFOLD.to_vec());
        // Every item parses as an ordinary artifact.
        assert!(parse_document(&t).problems.is_empty());
        assert!(matches!(plan(Some(&t), &ReportCommand::Create {
            doc: doc(), title: "x".into(), preset: Preset::ScientificJournal, extra: Vec::new(), now: NOW.into()
        }), Err(ReportError::Exists)));
    }

    #[test]
    fn wizard_answers_are_the_nodes_children_and_ids_survive_reordering() {
        let mut t = created(Preset::ScientificJournal);
        t = run(Some(&t), ReportCommand::Scaffold { doc: doc(), section: Section::Narrative, now: NOW.into() }).text;
        let r = read(&t).unwrap();
        let q0 = wizard(Preset::ScientificJournal, Section::Narrative)[0];
        let n0 = r.wizard_node(&q0).unwrap().id.clone();
        let add = |t: &str, parent: &str, h: &str| {
            run(Some(t), ReportCommand::AddNode {
                doc: doc(), parent: Some(parent.into()), section: Section::Narrative,
                heading: h.into(), body: String::new(), stance: None, now: NOW.into(),
            })
        };
        let p = add(&t, &n0, "It closes a validation gap");
        let a1 = p.added.unwrap();
        t = p.text;
        t = add(&t, &a1, "a deeper point").text;
        let r = read(&t).unwrap();
        assert_eq!(r.answers(&q0).iter().map(|a| a.heading.as_str()).collect::<Vec<_>>(), ["It closes a validation gap"]);
        // Move the first main node (with its subtree) to the end.
        t = run(Some(&t), ReportCommand::MoveNode {
            doc: doc(), id: n0.clone(), parent: None, section: Section::Narrative, index: 99, now: NOW.into(),
        }).text;
        let r = read(&t).unwrap();
        let roots = r.roots(Section::Narrative);
        assert_eq!(roots.last().unwrap().id, n0);
        assert_eq!(r.children(&n0)[0].id, a1, "the subtree moved with it");
        assert_eq!(r.children(&a1).len(), 1);
        assert_eq!(r.answers(&q0).len(), 1, "the wizard still finds its answers");
        // Move the answer under another main node: its level follows.
        let other = roots[0].id.clone();
        t = run(Some(&t), ReportCommand::MoveNode {
            doc: doc(), id: a1.clone(), parent: Some(other.clone()), section: Section::Narrative, index: 0, now: NOW.into(),
        }).text;
        let r = read(&t).unwrap();
        assert_eq!(r.parent(&a1).unwrap().id, other);
        assert_eq!(r.get(&a1).unwrap().level, 3);
        // A node cannot move inside itself.
        assert!(matches!(plan(Some(&t), &ReportCommand::MoveNode {
            doc: doc(), id: other.clone(), parent: Some(a1.clone()), section: Section::Narrative, index: 0, now: NOW.into(),
        }), Err(ReportError::BadMove(_))));
    }

    #[test]
    fn evidence_links_move_between_claims_and_deletion_drops_local_links() {
        let mut t = created(Preset::ScientificJournal);
        t = run(Some(&t), ReportCommand::Scaffold { doc: doc(), section: Section::Narrative, now: NOW.into() }).text;
        let r = read(&t).unwrap();
        let (a, b) = (r.roots(Section::Narrative)[0].id.clone(), r.roots(Section::Narrative)[1].id.clone());
        let ev = "artifact:wang2018#fig-2";
        t = run(Some(&t), ReportCommand::Link { doc: doc(), from: a.clone(), target: ev.into(), kind: RelationKind::Supports, now: NOW.into() }).text;
        t = run(Some(&t), ReportCommand::MoveLink { doc: doc(), from: a.clone(), to: b.clone(), target: ev.into(), now: NOW.into() }).text;
        let r = read(&t).unwrap();
        assert!(r.get(&a).unwrap().links.is_empty());
        assert_eq!(r.get(&b).unwrap().links, vec![(ev.to_string(), RelationKind::Supports)]);
        // A dataset, linked as a result, then deleted.
        let p = run(Some(&t), ReportCommand::AddDataset {
            doc: doc(), name: "Loop flow".into(), file: "flow.csv".into(), csv: "t,m\n0,1\n".into(), now: NOW.into(),
        });
        assert_eq!(p.extra, vec![(DocKey::File("reports/tuas/data/flow.csv".into()), "t,m\n0,1\n".into())]);
        let d = p.added.unwrap();
        t = run(Some(&p.text), ReportCommand::Link { doc: doc(), from: a.clone(), target: format!("#{d}"), kind: RelationKind::Validates, now: NOW.into() }).text;
        assert_eq!(read(&t).unwrap().linked_to(&format!("#{d}")).len(), 1);
        t = run(Some(&t), ReportCommand::Delete { doc: doc(), id: d.clone() }).text;
        assert!(read(&t).unwrap().get(&a).unwrap().links.is_empty());
        assert!(matches!(plan(Some(&t), &ReportCommand::AddDataset {
            doc: doc(), name: "x".into(), file: "../x.csv".into(), csv: String::new(), now: NOW.into(),
        }), Err(ReportError::BadName(_))));
    }

    /// Maintainer, 2026-12-21: a written equation is a `.tex` dataset that
    /// compiles on its own; editing it replaces that file, and only that
    /// kind of dataset can be edited.
    #[test]
    fn an_equation_is_a_standalone_tex_dataset_and_edits_replace_its_file() {
        let t = created(Preset::ScientificJournal);
        let body = "The energy balance:\n\n$$\\dot m c_p \\Delta T = Q$$\n\nso $\\Delta T = Q / (\\dot m c_p)$.";
        let p = run(Some(&t), ReportCommand::AddEquation {
            doc: doc(), name: "Energy balance".into(), file: "energy-balance.tex".into(), body: body.into(), now: NOW.into(),
        });
        let key = DocKey::File("reports/tuas/data/energy-balance.tex".into());
        assert_eq!(p.extra.len(), 1);
        assert_eq!(p.extra[0].0, key);
        let tex = &p.extra[0].1;
        assert!(tex.contains("\\documentclass[varwidth=40em,border=10pt]{standalone}"), "{tex}");
        assert!(tex.contains("\\begin{document}\n") && tex.ends_with("\\end{document}\n"), "{tex}");
        assert_eq!(equation_body(tex), body, "the body comes back as written");
        assert_eq!(equation_body("$x$"), "$x$", "a hand-written file without a preamble is all body");
        let id = p.added.clone().expect("an item");
        let r = read(&p.text).unwrap();
        assert_eq!(r.get(&id).unwrap().fields.role, Role::Dataset);
        assert_eq!(r.get(&id).unwrap().fields.file.as_deref(), Some("data/energy-balance.tex"));
        let e = run(Some(&p.text), ReportCommand::EditEquation { doc: doc(), id: id.clone(), body: "$$a=b$$".into(), now: NOW.into() });
        assert!(e.extra.is_empty());
        assert_eq!(e.replaced, vec![(key, equation_tex("$$a=b$$"))]);
        // A CSV result is never rewritten, and only .tex files are equations.
        let c = run(Some(&e.text), ReportCommand::AddDataset { doc: doc(), name: "x".into(), file: "x.csv".into(), csv: "a\n".into(), now: NOW.into() });
        let csv = c.added.unwrap();
        assert!(matches!(plan(Some(&c.text), &ReportCommand::EditEquation { doc: doc(), id: csv, body: "x".into(), now: NOW.into() }), Err(ReportError::NotAnEquation(_))));
        assert!(matches!(plan(Some(&c.text), &ReportCommand::AddEquation { doc: doc(), name: "x".into(), file: "x.csv".into(), body: "x".into(), now: NOW.into() }), Err(ReportError::BadName(_))));
        assert!(is_equation_file("a.TEX") && !is_equation_file("tex") && !is_equation_file("a.csv"));
    }

    #[test]
    fn the_stakeholder_wizard_keeps_question_three_and_fills_evidence_and_risks() {
        let qs = wizard(Preset::BusinessManagement, Section::Narrative);
        assert_eq!(qs.len(), 7);
        assert_eq!(qs[2].text, "What are their pain points or headaches?");
        assert_eq!(scaffold(Preset::BusinessManagement, Section::Narrative), STAKEHOLDER_SCAFFOLD);
        let mut t = created(Preset::BusinessManagement);
        for s in [Section::Brief, Section::Narrative] {
            t = run(Some(&t), ReportCommand::Scaffold { doc: doc(), section: s, now: NOW.into() }).text;
        }
        let r = read(&t).unwrap();
        let risks = qs[6];
        let node = r.wizard_node(&risks).unwrap().id.clone();
        assert_eq!(r.get(&node).unwrap().heading, "Evidence & Risks");
        t = run(Some(&t), ReportCommand::AddNode {
            doc: doc(), parent: Some(node.clone()), section: Section::Narrative, heading: "Only two loops tested".into(),
            body: String::new(), stance: Some(Stance::Refuting), now: NOW.into(),
        }).text;
        let r = read(&t).unwrap();
        assert_eq!(r.answers(&risks).len(), 1);
        assert!(r.answers(&qs[5]).is_empty(), "a risk is not substantiation");
        let g = guide(&r);
        assert!(g.starts_with("# Presentation Brief: TUAS validation"), "{g}");
        assert!(g.contains("1. The Problem\n") && g.contains("(−) Only two loops tested"), "{g}");
    }

    #[test]
    fn reviewer_comments_stay_verbatim_and_feed_the_point_by_point_response() {
        let mut t = created(Preset::ScientificJournal);
        let text = "The mesh study is missing.\n  Please add one.";
        let p = run(Some(&t), ReportCommand::AddComment { doc: doc(), round: 1, reviewer: "R2".into(), text: text.into(), now: NOW.into() });
        let c = p.added.unwrap();
        t = p.text;
        assert!(t.contains(text), "kept exactly");
        assert!(matches!(plan(Some(&t), &ReportCommand::EditNode {
            doc: doc(), id: c.clone(), heading: None, body: Some("softer".into()), stance: None, now: NOW.into(),
        }), Err(ReportError::OriginalComment(_))));
        t = run(Some(&t), ReportCommand::TriageComment { doc: doc(), id: c.clone(), triage: Triage {
            assessment: Some(Assessment::Valid), response: Some(ResponseKind::Revise), work: vec![Work::Calculations], effort: "2 days".into(),
        }, now: NOW.into() }).text;
        let p = run(Some(&t), ReportCommand::AddTask { doc: doc(), text: "Run a mesh study".into(), comments: vec![c.clone()], now: NOW.into() });
        let task = p.added.unwrap();
        t = run(Some(&p.text), ReportCommand::SetTaskDone { doc: doc(), id: task, done: true, now: NOW.into() }).text;
        t = run(Some(&t), ReportCommand::Respond { doc: doc(), id: c.clone(), response: "Added in §3.2.".into(), changes: "New Table 4.".into(), now: NOW.into() }).text;
        let out = point_by_point(&read(&t).unwrap());
        assert!(out.contains("## Comment 1.1 (R2)"), "{out}");
        assert!(out.contains("> The mesh study is missing."), "{out}");
        assert!(out.contains("**Assessment:** valid") && out.contains("- [x] Run a mesh study"), "{out}");
        assert!(out.contains("**Response:** Added in §3.2."), "{out}");
    }

    #[test]
    fn a_given_review_is_numbered_with_its_places() {
        let mut t = run(None, ReportCommand::CreatePeerReview { doc: doc(), title: "Manuscript JNE-1234".into(), extra: Vec::new(), now: NOW.into() }).text;
        t = run(Some(&t), ReportCommand::AddReviewNote {
            doc: doc(), pdf_page: 3, manuscript_page: "12".into(), manuscript_line: "140".into(), text: "Define Ri.".into(), now: NOW.into(),
        }).text;
        t = run(Some(&t), ReportCommand::AddReviewNote {
            doc: doc(), pdf_page: 5, manuscript_page: String::new(), manuscript_line: String::new(), text: "Nice figure.".into(), now: NOW.into(),
        }).text;
        let r = read(&t).unwrap();
        let notes = r.of_role(Role::ReviewNote);
        assert_eq!(notes.len(), 2);
        // The PDF page is the standard annotation anchor.
        let parsed = parse_document(&t);
        assert_eq!(parsed.get(&notes[0].id).unwrap().toml.source.as_ref().unwrap().page, Some(3));
        assert_eq!(parsed.get(&notes[0].id).unwrap().kind(), ArtifactKind::Annotation);
        assert_eq!(numbered_review(&r), "Review of: Manuscript JNE-1234\n\n1. (page 12, line 140)\nDefine Ri.\n\n2.\nNice figure.\n");
    }

    /// #2109/#2112: stored and linked concepts survive reordering; a later
    /// reference is told where the concept was introduced, and a second
    /// long explanation is flagged unless it is a reminder.
    #[test]
    fn concepts_are_stored_linked_and_hinted() {
        let mut t = created(Preset::ScientificJournal);
        t = run(Some(&t), ReportCommand::Scaffold { doc: doc(), section: Section::Narrative, now: NOW.into() }).text;
        let r = read(&t).unwrap();
        let (a, b) = (r.roots(Section::Narrative)[0].id.clone(), r.roots(Section::Narrative)[2].id.clone());
        let concept = "collection:reports/tuas/why".to_string();
        let p = run(Some(&t), ReportCommand::StoreConcepts {
            doc: doc(), stored: vec![(a.clone(), concept.clone())], whole_map: true,
            extra: vec![(DocKey::File("topics/reports/tuas/why/kovan.toml".into()), "x".into())], now: NOW.into(),
        });
        assert_eq!(p.extra.len(), 1, "the concept's file goes in the same change set");
        t = run(Some(&p.text), ReportCommand::LinkConcept { doc: doc(), id: b.clone(), concept: concept.clone(), now: NOW.into() }).text;
        let r = read(&t).unwrap();
        assert_eq!(r.header.fields.saved, Some(true));
        assert_eq!(hints(&r, &b), vec![Hint::IntroducedIn { concept: concept.clone(), first: a.clone() }]);
        assert!(hints(&r, &a).is_empty(), "the first use is the introduction");
        let long = "word ".repeat(EXPLANATION_WORDS);
        for id in [&a, &b] {
            t = run(Some(&t), ReportCommand::EditNode { doc: doc(), id: id.clone(), heading: None, body: Some(long.clone()), stance: None, now: NOW.into() }).text;
        }
        assert!(hints(&read(&t).unwrap(), &b).contains(&Hint::PossiblyRedundant { concept: concept.clone(), first: a.clone() }));
        t = run(Some(&t), ReportCommand::SetReminder { doc: doc(), id: b.clone(), reminder: true, now: NOW.into() }).text;
        assert_eq!(hints(&read(&t).unwrap(), &b).len(), 1, "a reminder is not redundant");
        // Reordering keeps the references; now b comes first.
        t = run(Some(&t), ReportCommand::MoveNode { doc: doc(), id: b.clone(), parent: None, section: Section::Narrative, index: 0, now: NOW.into() }).text;
        let r = read(&t).unwrap();
        assert_eq!(hints(&r, &a), vec![Hint::IntroducedIn { concept: concept.clone(), first: b.clone() }, Hint::PossiblyRedundant { concept: concept.clone(), first: b.clone() }]);
        t = run(Some(&t), ReportCommand::UnlinkConcept { doc: doc(), id: b.clone(), concept: concept.clone(), now: NOW.into() }).text;
        assert!(hints(&read(&t).unwrap(), &a).is_empty());
    }

    /// Add this node (maintainer, 2026-12-16): a missing template parent
    /// comes back empty at its template position (beginning, middle, end),
    /// never twice, and every other node, subnodes included, is unchanged.
    #[test]
    fn a_missing_template_node_is_added_back_in_place_and_nothing_else_moves() {
        let mut t = created(Preset::ScientificJournal);
        t = run(Some(&t), ReportCommand::Scaffold { doc: doc(), section: Section::Narrative, now: NOW.into() }).text;
        let r = read(&t).unwrap();
        let roots: Vec<String> = r.roots(Section::Narrative).iter().map(|n| n.id.clone()).collect();
        assert!(r.missing_template_nodes(Section::Narrative).is_empty());
        // Content under the middle node, then the first, middle and last
        // template nodes dragged under the second.
        t = run(Some(&t), ReportCommand::AddNode { doc: doc(), parent: Some(roots[2].clone()), section: Section::Narrative, heading: "my finding".into(), body: "my words".into(), stance: None, now: NOW.into() }).text;
        for k in [0usize, 2, 4] {
            t = run(Some(&t), ReportCommand::MoveNode { doc: doc(), id: roots[k].clone(), parent: Some(roots[1].clone()), section: Section::Narrative, index: 0, now: NOW.into() }).text;
        }
        let before = read(&t).unwrap();
        let missing: Vec<u32> = before.missing_template_nodes(Section::Narrative).iter().map(|(k, _)| *k).collect();
        assert_eq!(missing, vec![0, 2, 4]);
        for slot in [2u32, 4, 0] {
            let p = run(Some(&t), ReportCommand::AddTemplateNode { doc: doc(), section: Section::Narrative, slot, now: NOW.into() });
            assert!(p.added.is_some());
            t = p.text;
        }
        let r = read(&t).unwrap();
        let slots: Vec<Option<u32>> = r.roots(Section::Narrative).iter().map(|n| n.fields.slot).collect();
        assert_eq!(slots, vec![Some(0), Some(1), Some(2), Some(3), Some(4)], "template order: beginning, middle, end");
        let headings: Vec<&str> = r.roots(Section::Narrative).iter().map(|n| n.heading.as_str()).collect();
        assert_eq!(headings, JOURNAL_SCAFFOLD.to_vec());
        for n in r.roots(Section::Narrative) {
            if [0, 2, 4].contains(&n.fields.slot.unwrap_or(9)) {
                assert!(n.body.is_empty() && r.children(&n.id).is_empty(), "added empty, with no subnodes");
            }
        }
        // Every earlier node is unchanged: same text, same parent.
        for old in &before.items {
            let new = r.get(&old.id).expect("kept");
            assert_eq!((&new.heading, &new.body, new.fields.slot), (&old.heading, &old.body, old.fields.slot));
            assert_eq!(r.parent(&old.id).map(|p| p.id.clone()), before.parent(&old.id).map(|p| p.id.clone()));
        }
        assert!(r.missing_template_nodes(Section::Narrative).is_empty());
        assert!(matches!(
            plan(Some(&t), &ReportCommand::AddTemplateNode { doc: doc(), section: Section::Narrative, slot: 1, now: NOW.into() }),
            Err(ReportError::Exists)
        ), "never a second parent for a slot");
        assert!(plan(Some(&t), &ReportCommand::AddTemplateNode { doc: doc(), section: Section::Narrative, slot: 99, now: NOW.into() }).is_err());
    }

    #[test]
    fn archive_names_never_collide_and_slugs_are_plain() {
        let taken = vec!["archive_version_TUAS_20261215".to_string()];
        assert_eq!(archive_name("TUAS", "20261215", &[]), "archive_version_TUAS_20261215");
        assert_eq!(archive_name("TUAS", "20261215", &taken), "archive_version_TUAS_20261215_2");
        assert_eq!(slug("TUAS: validation (v2)!"), "tuas-validation-v2");
        assert_eq!(slug("!!"), "report");
    }

    #[test]
    fn a_document_with_text_a_rewrite_would_lose_is_refused() {
        let t = created(Preset::ScientificJournal);
        let hand = format!("{t}\n# A plain heading\n\nnotes\n");
        // A deeper heading is body text, kept as written.
        let body = format!("{t}\n## Notes inside the header\n");
        let kept = run(Some(&body), ReportCommand::Retitle { doc: doc(), title: "x".into(), now: NOW.into() }).text;
        assert!(kept.contains("## Notes inside the header"), "{kept}");
        assert!(matches!(plan(Some(&hand), &ReportCommand::Retitle { doc: doc(), title: "x".into(), now: NOW.into() }), Err(ReportError::Unreadable(_))));
        assert!(matches!(read("# Not a report\n"), Err(_)));
    }

    #[test]
    fn a_csv_is_split_without_changing_its_values() {
        let (h, rows) = csv_table("\"t (s)\",m\n0,1.5\n1,x\n");
        assert_eq!(h, ["t (s)", "m"]);
        assert_eq!(rows, vec![vec!["0".to_string(), "1.5".into()], vec!["1".into(), "x".into()]]);
    }

    /// #2136: a preview's series take paired columns, row ranges or a
    /// label column; the two splitters find stacked runs and long-table
    /// groups; a preview saved before series existed reads and writes the
    /// same (the field is skipped when empty).
    #[test]
    fn series_take_their_own_columns_and_rows() {
        let (h, rows) = csv_table("t1,T1,t2,T2,run\n0,10,0,20,a\n1,11,5,25,a\n2,12,,,b\n0,13,,,b\n1,14,,,b\n");
        let paired = Series { name: "second".into(), x_column: 2, y_column: 3, ..Series::default() };
        assert_eq!(paired.points(&rows), vec![(0.0, 20.0), (5.0, 25.0)], "blank cells are left out");
        let ranged = Series { x_column: 0, y_column: 1, first_row: Some(2), last_row: Some(3), ..Series::default() };
        assert_eq!(ranged.points(&rows), vec![(1.0, 11.0), (2.0, 12.0)]);
        let groups = series_by_group(&rows, 0, 1, 4);
        assert_eq!(groups.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(groups[1].points(&rows), vec![(2.0, 12.0), (0.0, 13.0), (1.0, 14.0)]);
        let blocks = series_by_restart(&h, &rows, 0, 1);
        assert_eq!(blocks.iter().map(|s| (s.first_row, s.last_row)).collect::<Vec<_>>(), [(Some(1), Some(3)), (Some(4), None)]);
        assert_eq!(blocks[0].name, "T1 1");
        assert_eq!(blocks[1].points(&rows), vec![(0.0, 13.0), (1.0, 14.0)]);
        // Old previews: no series field, read and written unchanged.
        let old = Preview { title: "Loop".into(), x_column: 1, y_columns: vec![2], ..Preview::default() };
        let text = toml::to_string(&old).expect("toml");
        assert!(!text.contains("series"), "{text}");
        assert_eq!(toml::from_str::<Preview>(&text).expect("read"), old);
        let new = Preview { series: groups, ..old.clone() };
        assert_eq!(toml::from_str::<Preview>(&toml::to_string(&new).expect("toml")).expect("read"), new);
    }

    /// #2136: CSVs as instruments, spreadsheets and simulation codes write
    /// them: a BOM and CRLF (Excel), `;` with decimal commas (a European
    /// locale), tabs, quoted cells holding the delimiter, a quote or a line
    /// break, and `#` comment lines before the header.
    #[test]
    fn real_world_csvs_are_read() {
        let (h, rows) = csv_table("\u{feff}time (s),\"T, inlet (K)\"\r\n0,300.5\r\n1,301\r\n");
        assert_eq!(h, ["time (s)", "T, inlet (K)"]);
        assert_eq!(rows, vec![vec!["0".to_string(), "300.5".into()], vec!["1".into(), "301".into()]]);
        let (h, rows) = csv_table("t;m\n0;1,5\n1;2,25\n");
        assert_eq!(h, ["t", "m"]);
        assert_eq!(rows[0], ["0", "1,5"], "the cell is kept as written");
        assert_eq!(csv_number(&rows[0][1]), Some(1.5));
        assert_eq!(csv_number("-2e-3"), Some(-0.002));
        assert_eq!(csv_number("1,000.5"), None, "a thousands separator is not guessed at");
        assert_eq!(csv_number("x"), None);
        let (h, rows) = csv_table("# TUAS loop run 3\n# columns: t, m\n\nt\tm\n0\t1\n");
        assert_eq!(h, ["t", "m"]);
        assert_eq!(rows, vec![vec!["0".to_string(), "1".into()]]);
        let (_, rows) = csv_table("a,b\n\"say \"\"hi\"\"\",\"two\nlines\"\n");
        assert_eq!(rows, vec![vec!["say \"hi\"".to_string(), "two\nlines".into()]]);
        let (h, rows) = csv_table("");
        assert!(h.is_empty() && rows.is_empty());
    }
}
