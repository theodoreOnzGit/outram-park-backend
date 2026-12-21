//! The top bar's major tabs and the tabs under each.
//!
//! ~~Three major tabs, 2026-10-12: Mindmap (Home, Wiki, Repository
//! management, Digitiser, Table Digitiser, PDF Reader, Kvim Editor,
//! Bibliography), Code Map, Code Review (PDF Reader, Bibliography).~~
//! **CHANGED 2026-12-16 (#2103, the maintainer's KOVAN 2027 navigation;
//! #2091 closed as its duplicate):**
//!
//! ```text
//!  top row:    [ Consolidate Knowledge ] [ Read Literature ] [ Craft Report ] [ Code Map ] [ Code Review ]
//!  second row:  Open library,             Graph Digitiser,    Home,            Go to Code   PDF Reader,
//!               Repository management     Table Digitiser,    Peer Review,     Review       Bibliography
//!                                         Kvim Editor         Bibliography
//! ```
//!
//! - **Consolidate Knowledge** is the mindmap (renamed), opening on the 19
//!   IAEA infrastructure areas, kovan's home screen.
//! - **Read Literature** opens on the PDF reader; the digitisers and Kvim
//!   sit under it.
//! - **Craft Report** ~~opens on its stage list; the stages not built yet say
//!   "coming soon" (maintainer, 2026-12-16)~~ (CHANGED 2026-12-16, #2125):
//!   **Home | Peer Review | Bibliography**. Home is the All Reports page
//!   (an open report stays open behind it); Peer Review holds Give and
//!   Respond to Peer Review. **ADDED 2026-12-21** (maintainer): a
//!   **Current paper** button between Home and Peer Review shows the open
//!   report, greyed out when none is open. It is drawn by the top bar
//!   (`DigitiseApp::top_bar`), not listed in [`Group::sub_tabs`]: it is the
//!   same page as Home, with the report showing instead of the list.
//! - The global **Home** and **Wiki** tabs are gone. Home's page stays as
//!   "Open library" (open or create a folder; its recent-folders list is
//!   deprecated, maintainer 2026-12-16: "too much info"). The Wiki is
//!   deprecated: no tab; a page already open on it (an old bookmark, Back)
//!   still shows, under Consolidate Knowledge.
//!
//! A major tab's own page is the one it is named after. Clicking ANOTHER
//! major tab returns to the page last shown under it ([`LastPages`], #858),
//! so a PDF left open is still there after a visit to Code Review. Clicking
//! the major tab already selected goes to its own page. The PDF Reader and
//! the Bibliography are each under two major tabs: they are the same pages,
//! and the major tab they were opened from stays selected.
//!
//! Pages also change outside the bar (opening a paper, Back and Forward), so
//! the selected major tab is reconciled each frame with [`Group::after`]:
//! kept when the page is one of its own, else the page's own major tab.

use super::View;

/// A major tab of the top row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Group {
    /// ~~Mindmap~~ renamed 2026-12-16 (#2103).
    #[default]
    ConsolidateKnowledge,
    ReadLiterature,
    CraftReport,
    CodeMap,
    CodeReview,
}

impl Group {
    pub(super) const ALL: [Group; 5] =
        [Group::ConsolidateKnowledge, Group::ReadLiterature, Group::CraftReport, Group::CodeMap, Group::CodeReview];

    pub(super) fn label(self) -> &'static str {
        match self {
            Group::ConsolidateKnowledge => "Consolidate Knowledge",
            Group::ReadLiterature => "Read Literature",
            Group::CraftReport => "Craft Report",
            Group::CodeMap => "Code Map",
            Group::CodeReview => "Code Review",
        }
    }

    /// The page the major tab is named after.
    pub(super) fn main(self) -> View {
        match self {
            Group::ConsolidateKnowledge => View::Mindmap,
            Group::ReadLiterature => View::PdfReader,
            Group::CraftReport => View::CraftReport,
            Group::CodeMap => View::CodeMap,
            Group::CodeReview => View::CodeReview,
        }
    }

    /// The tabs of the second row, in order, with their labels.
    pub(super) fn sub_tabs(self) -> &'static [(View, &'static str)] {
        match self {
            Group::ConsolidateKnowledge => &[
                // Home's page: open or create a folder (#2103).
                (View::Home, "Open library"),
                // "Repository management" since 2026-10-12 (maintainer).
                (View::AdvancedGit, "Repository management"),
            ],
            Group::ReadLiterature => &[
                (View::Digitiser, "Graph Digitiser"),
                (View::TableDigitiser, "Table Digitiser"),
                (View::KvimEditor, "Kvim Editor"),
            ],
            // #2125 (maintainer, 2026-12-16): Home | Peer Review |
            // Bibliography, in that order. Home is the All Reports page.
            Group::CraftReport => &[
                (View::CraftReport, "Home"),
                (View::PeerReview, "Peer Review"),
                (View::Bibliography, "Bibliography"),
            ],
            // Its second row is one button, "Go to Code Review".
            Group::CodeMap => &[],
            Group::CodeReview => &[
                (View::PdfReader, "PDF Reader"),
                (View::Bibliography, "Bibliography"),
            ],
        }
    }

    /// Whether `view` is shown under this major tab.
    pub(super) fn holds(self, view: View) -> bool {
        self.main() == view
            || self.sub_tabs().iter().any(|(v, _)| *v == view)
            // The form between cropping a figure and digitising it.
            || (self == Group::ReadLiterature && view == View::PlotSetup)
            // Reached from the Code Map's "Open Codegen" button, not a
            // sub-tab: the #2103 layout is kept (gh:#2179).
            || (self == Group::CodeMap && view == View::Codegen)
            // The deprecated Wiki: no tab, but a page open on it belongs here.
            || (self == Group::ConsolidateKnowledge && view == View::Wiki)
    }

    /// Whether the second row offers "Back to code review": under Code
    /// Review, on any page but the review itself (its PDF Reader or
    /// Bibliography), which otherwise has no tab of its own to click back
    /// to (maintainer, 2026-10-13).
    pub(super) fn offers_back_to_code_review(self, view: View) -> bool {
        self == Group::CodeReview && view != View::CodeReview
    }

    /// The major tab selected once the app shows `view`: this one when it
    /// holds the page, else the first that does.
    pub(super) fn after(self, view: View) -> Group {
        if self.holds(view) {
            self
        } else {
            Group::ALL.into_iter().find(|g| g.holds(view)).unwrap_or(self)
        }
    }
}

/// The page last shown under each major tab (#858).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LastPages([View; 5]);

impl Default for LastPages {
    /// Before a major tab has been visited, its page is its own.
    fn default() -> Self {
        LastPages(Group::ALL.map(Group::main))
    }
}

impl LastPages {
    fn slot(group: Group) -> usize {
        match group {
            Group::ConsolidateKnowledge => 0,
            Group::ReadLiterature => 1,
            Group::CraftReport => 2,
            Group::CodeMap => 3,
            Group::CodeReview => 4,
        }
    }

    /// Record that `view` is showing under `group`. Called every frame; a
    /// page `group` does not hold is ignored, never remembered under it.
    pub(super) fn note(&mut self, group: Group, view: View) {
        if group.holds(view) {
            self.0[Self::slot(group)] = view;
        }
    }

    /// The page to show when major tab `clicked` is clicked while `current`
    /// is selected: `clicked`'s own page when it is the one already
    /// selected, else the page last shown under it.
    pub(super) fn on_click(&self, current: Group, clicked: Group) -> View {
        if clicked == current {
            clicked.main()
        } else {
            self.0[Self::slot(clicked)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Methodology (#858): the maintainer's case, step by step. A PDF is
    /// open under Read Literature; Code Review is clicked; Read Literature
    /// is clicked again. Pass: the return lands on the page left there (a
    /// digitiser), a second click goes to the tab's own page; a tab never
    /// visited opens on its own page; Code Review remembers its own last
    /// page separately; a page a tab does not hold is never remembered
    /// under it.
    ///
    /// Result (2026-12-16, re-run for the #2103 layout): as stated.
    #[test]
    fn a_major_tab_returns_to_its_last_page() {
        let mut last = LastPages::default();
        for g in Group::ALL {
            assert_eq!(last.on_click(Group::CodeMap, g), g.main(), "{g:?} not visited yet");
        }
        last.note(Group::ReadLiterature, View::Digitiser);
        assert_eq!(last.on_click(Group::ReadLiterature, Group::CodeReview), View::CodeReview);
        last.note(Group::CodeReview, View::CodeReview);
        assert_eq!(last.on_click(Group::CodeReview, Group::ReadLiterature), View::Digitiser, "still there");
        assert_eq!(last.on_click(Group::ReadLiterature, Group::ReadLiterature), View::PdfReader, "a second click reaches the reader");
        last.note(Group::CodeReview, View::Bibliography);
        last.note(Group::ConsolidateKnowledge, View::AdvancedGit);
        assert_eq!(last.on_click(Group::ConsolidateKnowledge, Group::CodeReview), View::Bibliography);
        assert_eq!(last.on_click(Group::CodeReview, Group::ConsolidateKnowledge), View::AdvancedGit);
        // Code Map does not hold the reader: noting it there changes nothing.
        last.note(Group::CodeMap, View::PdfReader);
        assert_eq!(last.on_click(Group::ConsolidateKnowledge, Group::CodeMap), View::CodeMap);
    }

    const EVERY_VIEW: [View; 15] = [
        View::Home,
        View::Wiki,
        View::Digitiser,
        View::PdfReader,
        View::KvimEditor,
        View::Bibliography,
        View::TableDigitiser,
        View::PlotSetup,
        View::Mindmap,
        View::AdvancedGit,
        View::CodeMap,
        View::CodeReview,
        View::Codegen,
        View::CraftReport,
        View::PeerReview,
    ];

    /// The layout the maintainer asked for (#2103, 2026-12-16): five major
    /// tabs in order; their second rows; no Home or Wiki tab; every page
    /// under some major tab, so none is unreachable (the Wiki only as a
    /// page already open).
    #[test]
    fn the_major_tabs_hold_the_pages_asked_for() {
        let labels = |g: Group| g.sub_tabs().iter().map(|(_, l)| *l).collect::<Vec<_>>();
        assert_eq!(
            Group::ALL.map(Group::label),
            ["Consolidate Knowledge", "Read Literature", "Craft Report", "Code Map", "Code Review"]
        );
        assert_eq!(labels(Group::ConsolidateKnowledge), ["Open library", "Repository management"]);
        assert_eq!(labels(Group::ReadLiterature), ["Graph Digitiser", "Table Digitiser", "Kvim Editor"]);
        // ~~["Bibliography"]~~ CHANGED 2026-12-16 (#2125).
        assert_eq!(labels(Group::CraftReport), ["Home", "Peer Review", "Bibliography"]);
        assert!(labels(Group::CodeMap).is_empty());
        assert_eq!(labels(Group::CodeReview), ["PDF Reader", "Bibliography"]);
        assert_eq!(Group::ReadLiterature.main(), View::PdfReader, "the reader is Read Literature's own page");
        for g in Group::ALL {
            // No global Home or Wiki tab; Craft Report's own Home is its
            // All Reports page (#2125).
            assert!(!labels(g).iter().any(|l| *l == "Wiki"), "{g:?}");
            assert!(g == Group::CraftReport || !labels(g).contains(&"Home"), "{g:?}");
        }
        for v in EVERY_VIEW {
            assert!(Group::ALL.iter().any(|g| g.holds(v)), "{v:?} is under no major tab");
        }
    }

    /// "Back to code review" shows on the PDF Reader and the Bibliography
    /// under Code Review, and nowhere else.
    #[test]
    fn back_to_code_review_is_offered_only_away_from_it() {
        assert!(Group::CodeReview.offers_back_to_code_review(View::PdfReader));
        assert!(Group::CodeReview.offers_back_to_code_review(View::Bibliography));
        assert!(!Group::CodeReview.offers_back_to_code_review(View::CodeReview));
        assert!(!Group::ReadLiterature.offers_back_to_code_review(View::PdfReader));
        assert!(!Group::CodeMap.offers_back_to_code_review(View::CodeMap));
    }

    /// A page shared by two major tabs keeps the one it was opened from; a
    /// page the selected tab does not hold moves to its own.
    #[test]
    fn the_major_tab_follows_the_page() {
        assert_eq!(Group::CodeReview.after(View::PdfReader), Group::CodeReview);
        assert_eq!(Group::ReadLiterature.after(View::PdfReader), Group::ReadLiterature);
        assert_eq!(Group::CodeMap.after(View::PdfReader), Group::ReadLiterature);
        assert_eq!(Group::CodeReview.after(View::Wiki), Group::ConsolidateKnowledge);
        assert_eq!(Group::ConsolidateKnowledge.after(View::CodeReview), Group::CodeReview);
        assert_eq!(Group::CodeReview.after(View::CodeMap), Group::CodeMap);
        assert_eq!(Group::CodeMap.after(View::PlotSetup), Group::ReadLiterature);
        assert_eq!(Group::CodeReview.after(View::Bibliography), Group::CodeReview);
        assert_eq!(Group::ReadLiterature.after(View::Bibliography), Group::CraftReport);
        assert_eq!(Group::ReadLiterature.after(View::Mindmap), Group::ConsolidateKnowledge);
    }
}
