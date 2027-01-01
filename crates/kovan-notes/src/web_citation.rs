// SPDX-License-Identifier: AGPL-3.0-only
//! Web pages as citable sources without a PDF (GitHub #2156, maintainer
//! handover 2026-12-21: "A webpage must be citable even when no PDF is
//! available").
//!
//! A web citation is an ordinary paper whose `kovan.toml` has no PDF
//! (`kovan_core::entity::SourceRef::pdf` is `None`, the schema's "paper
//! catalogued from metadata alone"), a BibTeX entry in the library's
//! `literature.bib` built by [`crate::ingest::web_page_entry`] (#2144), and
//! a notes file that records where and when the page was read. So it
//! reaches concepts, literature reviews, Craft Report and the bibliography
//! export through the paths every paper does: **no persistent format
//! changes** and no second bibliography.
//!
//! - [`page_metadata`] reads what a page says about itself (#2158).
//! - [`save`] writes the citation after the researcher has checked it
//!   (#2157); [`find_duplicate`] is the check it makes first.
//!
//! Page content is untrusted: it is parsed as data, never run, and a field
//! the page does not give stays empty. Nothing here fetches anything; the
//! GUI fetches through `kovan::lookup_net` when the researcher asks.

use std::cell::RefCell;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use html5ever::tokenizer::states::RawKind;
use html5ever::TokenizerResult;
use kovan_literature::{parse_bib_entries, Author, BibEntry};

use crate::entity::{Access, CiteKey, EntityConfig, EntityFiles as _};
use crate::index::KnowledgeIndex;
use crate::ingest::{split_authors, web_page_entry, IngestError, WebPage, WebPageError};
use crate::root::KovanRoot;

/// What a page says about itself. Every field is empty when the page does
/// not give it: never guessed (handover §3: "Never fabricate missing
/// metadata").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PageMetadata {
    /// The work's title.
    pub title: String,
    /// Its authors, people or organisations, in page order.
    pub authors: Vec<String>,
    /// Its publisher, else the site's name.
    pub publisher: String,
    /// When it was published, as the page writes it (`2026-12-01`,
    /// `2026-12-01T09:00:00Z`, `2026`).
    pub published: String,
    /// Its DOI (`10.…`), without a resolver prefix.
    pub doi: String,
    /// Its canonical address, resolved against the page's own.
    pub canonical: String,
    /// The kind of work the page declares itself (JSON-LD `@type`, Open
    /// Graph `og:type`, `citation_*` tags), when it does.
    pub kind: Option<SourceType>,
    /// When the page says it was last changed, as it writes it.
    pub modified: String,
    /// The ISBN the page gives, if any.
    pub isbn: String,
    /// Where the page's own sources disagree: each a value that was **not**
    /// used and where it came from, for the researcher to judge.
    pub disagreements: Vec<String>,
}

/// What kind of work a web citation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SourceType {
    /// A web page.
    #[default]
    Webpage,
    /// A news article.
    NewsArticle,
    /// A report published online (agency, institution, company).
    OnlineReport,
    /// Technical documentation.
    Documentation,
    /// A journal article read on the web (it has `citation_*` tags).
    Article,
}

impl SourceType {
    /// Every kind, in the form's order.
    pub const ALL: [SourceType; 5] =
        [SourceType::Webpage, SourceType::NewsArticle, SourceType::OnlineReport, SourceType::Documentation, SourceType::Article];

    /// The name shown in the form.
    pub fn label(self) -> &'static str {
        match self {
            SourceType::Webpage => "Web page",
            SourceType::NewsArticle => "News article",
            SourceType::OnlineReport => "Online report",
            SourceType::Documentation => "Documentation",
            SourceType::Article => "Article",
        }
    }

    /// The biblatex `entrysubtype` it is written as (`None` for a plain
    /// web page).
    fn subtype(self) -> Option<&'static str> {
        match self {
            SourceType::Webpage => None,
            SourceType::NewsArticle => Some("newspaper"),
            SourceType::OnlineReport => Some("report"),
            SourceType::Documentation => Some("documentation"),
            SourceType::Article => Some("article"),
        }
    }
}

/// The most text kept from one `<title>` or JSON-LD script, and the most
/// `<meta>`/`<link>` tags kept: a page past these is cut, never slow.
const MAX_TEXT: usize = 1 << 20;
const MAX_TAGS: usize = 10_000;

/// What one tokenizer pass over a page keeps: `<meta>` values by name
/// (lowercased `name`, else `property`) in page order, `<link>` `rel`s
/// and `href`s, the first `<title>`'s text and each JSON-LD script's text.
#[derive(Default)]
struct Scan {
    metas: Vec<(String, String)>,
    links: Vec<(String, String)>,
    title: Option<String>,
    ld: Vec<String>,
    /// The element whose text is being collected: `title`, a JSON-LD
    /// `script` (true) or another raw-text element (false).
    open: Option<(String, bool)>,
}

/// The tokenizer's sink. A `RefCell`, as html5ever's sinks take `&self`.
struct ScanSink(RefCell<Scan>);

impl TokenSink for ScanSink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut s = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) if tag.kind == TagKind::StartTag => {
                let name = tag.name.to_string();
                let attr = |n: &str| tag.attrs.iter().find(|a| a.name.local.as_ref() == n).map(|a| a.value.to_string());
                match name.as_str() {
                    "meta" if s.metas.len() < MAX_TAGS => {
                        let key = attr("name").or_else(|| attr("property"));
                        if let (Some(k), Some(v)) = (key, attr("content")) {
                            let v = clean(&v);
                            if !v.is_empty() {
                                s.metas.push((k.trim().to_ascii_lowercase(), v));
                            }
                        }
                    }
                    "link" if s.links.len() < MAX_TAGS => {
                        if let (Some(rel), Some(href)) = (attr("rel"), attr("href")) {
                            s.links.push((rel, href));
                        }
                    }
                    // Raw-text elements: the tokenizer must read their
                    // contents as text, as the tree builder would tell it.
                    "title" | "textarea" if !tag.self_closing => {
                        let keep = name == "title" && s.title.is_none();
                        if keep {
                            s.title = Some(String::new());
                        }
                        s.open = Some((name, keep));
                        return TokenSinkResult::RawData(RawKind::Rcdata);
                    }
                    "script" if !tag.self_closing => {
                        let ld = attr("type").map(|t| t.trim().eq_ignore_ascii_case("application/ld+json")).unwrap_or(false);
                        if ld {
                            s.ld.push(String::new());
                        }
                        s.open = Some((name, ld));
                        return TokenSinkResult::RawData(RawKind::ScriptData);
                    }
                    "style" | "xmp" | "iframe" | "noembed" | "noframes" if !tag.self_closing => {
                        s.open = Some((name, false));
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    "plaintext" => return TokenSinkResult::Plaintext,
                    _ => {}
                }
            }
            Token::TagToken(tag) => {
                if s.open.as_ref().map(|(n, _)| *n == *tag.name).unwrap_or(false) {
                    s.open = None;
                }
            }
            Token::CharacterTokens(t) => {
                let Some((name, keep)) = s.open.clone() else { return TokenSinkResult::Continue };
                if !keep {
                    return TokenSinkResult::Continue;
                }
                let target = if name == "title" { s.title.as_mut() } else { s.ld.last_mut() };
                if let Some(buf) = target {
                    if buf.len() + t.len() <= MAX_TEXT {
                        buf.push_str(&t);
                    }
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// Tokenize `html` once (html5ever's tokenizer, the WHATWG algorithm, in
/// time linear in the input: no tree is built and no script runs).
fn scan(html: &str) -> Scan {
    let tok = Tokenizer::new(ScanSink(RefCell::new(Scan::default())), TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(html));
    // The sink never asks to stop for a script, so one feed reads it all.
    while let TokenizerResult::Script(()) = tok.feed(&input) {}
    tok.end();
    tok.sink.0.take()
}

/// `s` with its whitespace runs made single spaces, trimmed.
fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first value of the first of `names` the page gives.
fn first(metas: &[(String, String)], names: &[&str]) -> String {
    for n in names {
        if let Some((_, v)) = metas.iter().find(|(k, _)| k == n) {
            return v.clone();
        }
    }
    String::new()
}

/// Every value of `name`, in order.
fn all(metas: &[(String, String)], name: &str) -> Vec<String> {
    metas.iter().filter(|(k, _)| k == name).map(|(_, v)| v.clone()).collect()
}

/// A DOI in `s`: `10.` followed by a registrant and a suffix, with any
/// `doi:` or resolver prefix removed. Empty when `s` holds none.
pub fn doi_in(s: &str) -> String {
    let Some(at) = s.find("10.") else { return String::new() };
    let d = s[at..].trim().trim_end_matches(['.', ',', ';']);
    match d.split_once('/') {
        Some((reg, suffix))
            if reg.len() >= 7 && reg[3..7].chars().all(|c| c.is_ascii_digit()) && reg[3..].chars().all(|c| c.is_ascii_digit() || c == '.') && !suffix.is_empty() =>
        {
            d.split_whitespace().next().unwrap_or_default().to_string()
        }
        _ => String::new(),
    }
}

/// The JSON-LD objects in the page's `application/ld+json` scripts, flat
/// (`@graph` and arrays opened). A script that is not JSON is skipped.
fn json_ld(scripts: &[String]) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    for text in scripts {
        let value: serde_json::Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let mut stack = vec![value];
        while let Some(v) = stack.pop() {
            match v {
                serde_json::Value::Array(items) => stack.extend(items.into_iter().rev()),
                serde_json::Value::Object(mut o) => {
                    if let Some(g) = o.remove("@graph") {
                        stack.push(g);
                    }
                    out.push(serde_json::Value::Object(o));
                }
                _ => {}
            }
        }
    }
    out
}

/// A JSON-LD value as text: a string, or an object's `name`.
fn ld_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => clean(s),
        serde_json::Value::Object(o) => o.get("name").map(ld_text).unwrap_or_default(),
        _ => String::new(),
    }
}

/// The JSON-LD `@type`s of `o`.
fn ld_types(o: &serde_json::Value) -> Vec<String> {
    match o.get("@type") {
        Some(serde_json::Value::String(t)) => vec![t.clone()],
        Some(serde_json::Value::Array(ts)) => ts.iter().filter_map(|t| t.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    }
}

/// The JSON-LD object that describes the work: the first whose type is an
/// article, report or page.
fn ld_work(objects: &[serde_json::Value]) -> Option<&serde_json::Value> {
    objects.iter().find(|o| {
        ld_types(o).iter().any(|t| {
            t.ends_with("Article") || t == "Report" || t == "WebPage" || t == "TechArticle" || t == "ScholarlyArticle" || t == "CreativeWork"
        })
    })
}

/// What `html`, a page fetched from `page_url`, says about itself (#2158).
///
/// Sources, most specific first, field by field: Highwire `citation_*`
/// tags (what Google Scholar reads), Dublin Core `dc.*`, the page's
/// JSON-LD work (`headline`, `author`, `datePublished`, `publisher`),
/// Open Graph (`og:*`, `article:*`), then `<meta name=author>` and
/// `<title>`. Zotero's "Embedded Metadata" translator reads the same tag
/// families; this is not a port of it. One pass of html5ever's tokenizer
/// (the WHATWG algorithm) reads the tags, in time linear in the page: no
/// tree is built, so deep nesting costs nothing, and no script runs. Any
/// input gives a value.
pub fn page_metadata(html: &str, page_url: &str) -> PageMetadata {
    let page = scan(html);
    let m = page.metas;
    let ld = json_ld(&page.ld);
    let work = ld_work(&ld);
    let ld_field = |k: &str| work.and_then(|w| w.get(k)).map(ld_text).unwrap_or_default();
    let or = |a: String, b: String| if a.is_empty() { b } else { a };

    let title_tag = page.title.as_deref().map(clean).unwrap_or_default();
    let mut title = first(&m, &["citation_title", "dc.title"]);
    title = or(title, ld_field("headline"));
    title = or(title, ld_field("name"));
    title = or(title, first(&m, &["og:title", "twitter:title"]));
    title = or(title, title_tag);

    let mut authors = all(&m, "citation_author");
    if authors.is_empty() {
        authors = all(&m, "dc.creator");
    }
    if authors.is_empty() {
        if let Some(a) = work.and_then(|w| w.get("author")) {
            authors = match a {
                serde_json::Value::Array(xs) => xs.iter().map(ld_text).filter(|s| !s.is_empty()).collect(),
                other => vec![ld_text(other)].into_iter().filter(|s| !s.is_empty()).collect(),
            };
        }
    }
    if authors.is_empty() {
        authors = all(&m, "author");
    }

    let mut publisher = first(&m, &["citation_publisher", "dc.publisher"]);
    publisher = or(publisher, ld_field("publisher"));
    publisher = or(publisher, first(&m, &["citation_journal_title", "og:site_name"]));

    let mut published = first(&m, &["citation_publication_date", "citation_date", "citation_online_date", "dc.date"]);
    published = or(published, ld_field("datePublished"));
    published = or(published, first(&m, &["article:published_time", "date"]));

    let mut doi = doi_in(&first(&m, &["citation_doi", "dc.identifier", "prism.doi"]));
    if doi.is_empty() {
        doi = doi_in(&ld_field("identifier"));
    }

    let canonical_link = page
        .links
        .iter()
        .find(|(rel, _)| rel.split_whitespace().any(|t| t.eq_ignore_ascii_case("canonical")))
        .map(|(_, href)| href.clone())
        .unwrap_or_default();
    let canonical = or(canonical_link, first(&m, &["og:url"]));
    let canonical = if canonical.is_empty() || has_other_scheme(canonical.trim()) {
        String::new()
    } else {
        let resolved = kovan_literature::zotero::search::http::resolve_url(page_url, canonical.trim());
        if is_web_url(&resolved) { resolved } else { String::new() }
    };

    let types: Vec<String> = work.map(ld_types).unwrap_or_default();
    let kind = if !first(&m, &["citation_journal_title", "citation_doi"]).is_empty() {
        Some(SourceType::Article)
    } else if types.iter().any(|t| t == "NewsArticle" || t == "ReportageNewsArticle") {
        Some(SourceType::NewsArticle)
    } else if types.iter().any(|t| t == "Report") {
        Some(SourceType::OnlineReport)
    } else if types.iter().any(|t| t == "TechArticle") {
        Some(SourceType::Documentation)
    } else if first(&m, &["og:type"]) == "article" || types.iter().any(|t| t.ends_with("Article")) {
        Some(SourceType::NewsArticle)
    } else {
        None
    };

    let mut modified = first(&m, &["dc.date.modified", "dcterms.modified"]);
    modified = or(modified, ld_field("dateModified"));
    modified = or(modified, first(&m, &["article:modified_time", "og:updated_time", "last-modified"]));
    let mut isbn = first(&m, &["citation_isbn", "books:isbn"]);
    isbn = or(isbn, ld_field("isbn"));

    let mut disagreements = Vec::new();
    disagree(&mut disagreements, "Title", &title, plain, &[
        ("citation tags", first(&m, &["citation_title", "dc.title"])),
        ("JSON-LD", ld_field("headline")),
        ("Open Graph", first(&m, &["og:title"])),
    ]);
    disagree(&mut disagreements, "Publication date", &published, day, &[
        ("citation tags", first(&m, &["citation_publication_date", "citation_date", "citation_online_date", "dc.date"])),
        ("JSON-LD", ld_field("datePublished")),
        ("Open Graph", first(&m, &["article:published_time"])),
    ]);
    disagree(&mut disagreements, "DOI", &doi, plain, &[
        ("citation tags", doi_in(&first(&m, &["citation_doi", "dc.identifier", "prism.doi"]))),
        ("JSON-LD", doi_in(&ld_field("identifier"))),
    ]);

    PageMetadata { title, authors, publisher, published, doi, canonical, kind, modified, isbn, disagreements }
}

/// `s` for comparing text: whitespace and case aside.
fn plain(s: &str) -> String {
    clean(s).to_lowercase()
}

/// The day of a date, however its parts are separated. A date giving less
/// than a day is compared as it is.
fn day(s: &str) -> String {
    let d = s.trim().replace('/', "-");
    d.get(..10).unwrap_or(&d).to_string()
}

/// Note every source whose value for `field` differs from the one `used`.
fn disagree(out: &mut Vec<String>, field: &str, used: &str, form: fn(&str) -> String, sources: &[(&str, String)]) {
    for (source, value) in sources {
        let (a, b) = (form(used), form(value));
        // A date to the month or year agrees with a day inside it.
        let within = field == "Publication date" && (a.starts_with(&b) || b.starts_with(&a));
        if !value.is_empty() && a != b && !within {
            out.push(format!("{field}: {source} says \u{201c}{value}\u{201d}"));
        }
    }
}

/// Whether `href` names a scheme other than `http`/`https` (`javascript:`,
/// `data:`, `file:`): such a link is never resolved as a relative path.
fn has_other_scheme(href: &str) -> bool {
    match href.split_once(':') {
        Some((scheme, _)) => {
            !scheme.is_empty()
                && scheme.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)
                && scheme.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
                && !scheme.eq_ignore_ascii_case("http")
                && !scheme.eq_ignore_ascii_case("https")
        }
        None => false,
    }
}

/// Whether `url` is an `http://` or `https://` address with a host.
pub fn is_web_url(url: &str) -> bool {
    let u = url.trim();
    let rest = match u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")) {
        Some(r) => r,
        None => return false,
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A user name or password in an address is a credential: never stored.
    !host.is_empty() && !host.contains('@') && !u.contains(char::is_whitespace)
}

/// `url` in the form two addresses of one page share: no scheme, no
/// `www.`, no fragment, no trailing `/`, the host lowercased.
pub fn url_identity(url: &str) -> String {
    let u = url.trim();
    let u = u.strip_prefix("https://").or_else(|| u.strip_prefix("http://")).unwrap_or(u);
    let u = u.split('#').next().unwrap_or_default();
    let (host, path) = match u.find(['/', '?']) {
        Some(i) => (&u[..i], &u[i..]),
        None => (u, ""),
    };
    let host = host.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let path = path.trim_end_matches('/');
    format!("{host}{path}")
}

/// A web page as the researcher saves it (the Ingest Website form).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WebCitation {
    /// The address the researcher opened or pasted.
    pub original_url: String,
    /// The address it ended at after redirects (the original when it was
    /// not fetched).
    pub final_url: String,
    /// Title (required).
    pub title: String,
    /// Author or organisation; empty when unknown.
    pub author: String,
    /// Publisher or website; empty when unknown.
    pub publisher: String,
    /// Publication date as the page gives it; empty when unknown.
    pub published: String,
    /// When it was read, UTC, `YYYY-MM-DDTHH:MM:SSZ` (required).
    pub accessed: String,
    /// DOI; empty when none.
    pub doi: String,
    /// The citekey (required; a safe directory name).
    pub citekey: String,
    /// What kind of work it is.
    pub kind: SourceType,
    /// The researcher's notes, written into the paper's notes.
    pub notes: String,
    /// Open or Proprietary (`Access::Restricted`).
    pub access: Access,
    /// When the page says it was last changed; empty when unknown.
    pub modified: String,
    /// ISBN; empty when none.
    pub isbn: String,
    /// What else the page's sources say (and the address reached, when the
    /// canonical one differs): kept in the notes, never in the citation.
    pub also_stated: Vec<String>,
    /// The BibTeX entry the researcher pasted, if any
    /// ([`WebCitation::fill_from_bibtex`]): its entry type and the fields
    /// the form does not show (journal, volume, pages, …) are written too.
    pub imported: Option<BibEntry>,
}

/// A BibTeX value as plain text: grouping braces dropped, `\&` and the
/// like unescaped, whitespace runs made single spaces.
fn detex(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => {}
            '\\' if chars.peek().is_some_and(|n| "&%_#${}".contains(*n)) => out.extend(chars.next()),
            '~' => out.push(' '),
            other => out.push(other),
        }
    }
    clean(&out)
}

/// The fields a publisher is read from, best first.
const PUBLISHER_FIELDS: [&str; 6] = ["publisher", "organization", "institution", "school", "journal", "booktitle"];

impl WebCitation {
    /// Fill the form from `text`, a BibTeX citation the researcher pasted:
    /// its first entry. A field the entry states replaces the form's; one
    /// it does not state is left as it is, and nothing is guessed, except
    /// that an entry with a DOI and no address gets the DOI's
    /// `https://doi.org/` address. The access time stays the researcher's
    /// (BibTeX gives only a day, noted in `also_stated`).
    ///
    /// Returns what to tell the researcher: what was replaced or left out.
    ///
    /// # Errors
    ///
    /// The text holds no BibTeX entry; the form is unchanged.
    pub fn fill_from_bibtex(&mut self, text: &str) -> Result<String, String> {
        let entries = match parse_bib_entries(text) {
            Ok(e) => e,
            Err(e) => return Err(format!("that is not BibTeX: {e:?}")),
        };
        let count = entries.len();
        let Some(entry) = entries.into_iter().next() else {
            return Err("no BibTeX entry found: it starts like @article{key, …}".to_string());
        };
        let get = |k: &str| entry.fields.get(k).map(|v| detex(v)).unwrap_or_default();
        let first = |keys: &[&str]| keys.iter().map(|k| get(k)).find(|v| !v.is_empty()).unwrap_or_default();

        let mut replaced = Vec::new();
        let mut put = |name: &'static str, into: &mut String, value: String| {
            if !value.is_empty() {
                if !into.trim().is_empty() && *into != value {
                    replaced.push(name);
                }
                *into = value;
            }
        };
        let doi = doi_in(&get("doi"));
        let mut url = get("url");
        if url.is_empty() {
            url = entry.fields.get("howpublished").and_then(|h| h.trim().strip_prefix("\\url{")?.strip_suffix('}')).unwrap_or_default().to_string();
        }
        if url.is_empty() && !doi.is_empty() {
            url = format!("https://doi.org/{doi}");
        }
        // An address already in the form stands for an entry without one.
        if is_web_url(&url) {
            let same = url_identity(&url) == url_identity(&self.original_url);
            if !same {
                self.final_url.clear();
                put("Address", &mut self.original_url, url);
            }
        }
        put("Title", &mut self.title, get("title"));
        put("Author", &mut self.author, first(&["author", "editor"]));
        put("Publisher", &mut self.publisher, first(&PUBLISHER_FIELDS));
        put("Published", &mut self.published, first(&["date", "year"]));
        put("Last modified", &mut self.modified, get("lastmodified"));
        put("DOI", &mut self.doi, doi);
        put("ISBN", &mut self.isbn, get("isbn"));
        self.kind = match (entry.entry_type.as_str(), get("entrysubtype").as_str()) {
            (_, "newspaper") => SourceType::NewsArticle,
            ("article" | "inproceedings" | "conference", _) => SourceType::Article,
            ("report" | "techreport", _) | (_, "report") => SourceType::OnlineReport,
            ("manual", _) | (_, "documentation") => SourceType::Documentation,
            _ => SourceType::Webpage,
        };
        if CiteKey::parse(&entry.cite_key).is_ok() {
            self.citekey = entry.cite_key.clone();
        }
        let accessed = get("urldate");
        if !accessed.is_empty() {
            let note = format!("Access date in the pasted BibTeX: {accessed}");
            if !self.also_stated.contains(&note) {
                self.also_stated.push(note);
            }
        }

        let mut message = "Filled from the BibTeX. Check before saving.".to_string();
        if !replaced.is_empty() {
            message.push_str(&format!(" Replaced: {}.", replaced.join(", ")));
        }
        if count > 1 {
            message.push_str(&format!(" Only the first of {count} entries was used."));
        }
        if self.original_url.trim().is_empty() {
            message.push_str(" It gives no address: paste one.");
        }
        self.imported = Some(entry);
        Ok(message)
    }

    /// Put the pasted entry's type and other fields into `entry`. A field
    /// the form shows is the form's; the pasted spelling of a title or
    /// author (braces, escapes) is kept while the form still agrees.
    fn merge_imported(&self, entry: &mut BibEntry) {
        let Some(source) = &self.imported else { return };
        entry.entry_type = source.entry_type.clone();
        let publisher = self.publisher.trim();
        if PUBLISHER_FIELDS.iter().any(|k| source.fields.get(*k).is_some_and(|v| detex(v) == publisher)) {
            entry.fields.remove("organization");
        }
        for (name, value) in &source.fields {
            match name.as_str() {
                "url" | "urldate" | "doi" | "isbn" | "year" | "date" | "lastmodified" | "entrysubtype" => {}
                "title" if detex(value) == self.title.trim() => {
                    entry.fields.insert(name.clone(), value.clone());
                }
                "author" if detex(value) == self.author.trim() => {
                    entry.fields.insert(name.clone(), value.clone());
                }
                "title" | "author" => {}
                _ => {
                    entry.fields.insert(name.clone(), value.clone());
                }
            }
        }
    }

    /// A citation of `final_url` (reached from `original_url`), read at
    /// `accessed`, from what the page says (`meta`): the researcher checks
    /// and edits it before [`save`]. A Proprietary default, as the PDF
    /// ingest has (§41: unknown provenance never becomes Open silently).
    pub fn from_page(original_url: &str, final_url: &str, accessed: &str, meta: &PageMetadata) -> Self {
        let reached = final_url.trim();
        let mut also_stated = meta.disagreements.clone();
        let final_url = if meta.canonical.is_empty() {
            reached.to_string()
        } else {
            if url_identity(&meta.canonical) != url_identity(reached) {
                also_stated.push(format!("Address: the page was reached at {reached}, and names {} as canonical", meta.canonical));
            }
            meta.canonical.clone()
        };
        let mut c = WebCitation {
            original_url: original_url.trim().to_string(),
            final_url,
            title: meta.title.clone(),
            // A name with "and" in it is braced, or it would read as two.
            author: meta.authors.iter().map(|a| if a.contains(" and ") { format!("{{{a}}}") } else { a.clone() }).collect::<Vec<_>>().join(" and "),
            publisher: meta.publisher.clone(),
            published: meta.published.clone(),
            accessed: accessed.to_string(),
            doi: meta.doi.clone(),
            citekey: String::new(),
            kind: meta.kind.unwrap_or_default(),
            notes: String::new(),
            access: Access::Restricted,
            modified: meta.modified.clone(),
            isbn: meta.isbn.clone(),
            also_stated,
            imported: None,
        };
        c.citekey = c.suggested_citekey();
        c
    }

    /// The citekey kovan's rule gives (`kovan_literature::citekey_for`:
    /// first author's family name, year, first content word). The family
    /// name is the first author's (`Family, Given`, else the last word),
    /// else the publisher's first word.
    pub fn suggested_citekey(&self) -> String {
        let names = split_authors(&self.author);
        let first_author = names.first().map(|(n, _)| n.as_str()).unwrap_or_default();
        let family = if first_author.is_empty() {
            self.publisher.split_whitespace().next().unwrap_or_default()
        } else if let Some((family, _)) = first_author.split_once(',') {
            family.trim()
        } else {
            first_author.split_whitespace().last().unwrap_or_default()
        };
        let authors: Vec<Author> = if family.is_empty() {
            Vec::new()
        } else {
            vec![Author { family: family.to_string(), given: String::new(), affiliation: None }]
        };
        let key = kovan_literature::citekey_for(&authors, self.year(), &self.title);
        if key.is_empty() { "webpage".to_string() } else { key }
    }

    /// The publication year, when the date starts with four digits.
    fn year(&self) -> Option<u32> {
        let p = self.published.trim();
        match (p.get(..4), p.get(4..5)) {
            (Some(y), None) | (Some(y), Some("-")) | (Some(y), Some("/")) => y.parse().ok().filter(|y: &u32| (1000..=9999).contains(y)),
            _ => None,
        }
    }

    /// The access date, `YYYY-MM-DD`.
    fn accessed_date(&self) -> &str {
        self.accessed.get(..10).unwrap_or(&self.accessed)
    }

    /// The BibTeX entry: #2144's web page entry for the final URL, plus
    /// `doi`, `organization` (the publisher), `date` (the publication date
    /// as given) and `entrysubtype` (the kind), each only when known.
    ///
    /// # Errors
    ///
    /// The first field that cannot be cited ([`WebPageError`]).
    pub fn entry(&self) -> Result<BibEntry, WebPageError> {
        let page = WebPage {
            url: self.final_url.trim().to_string(),
            title: self.title.clone(),
            author: self.author.clone(),
            accessed: self.accessed_date().to_string(),
            year: self.year().map(|y| y.to_string()).unwrap_or_default(),
        };
        let mut entry = match web_page_entry(self.citekey.trim(), &page) {
            Ok(e) => e,
            Err(e) => return Err(e),
        };
        let mut put = |k: &str, v: &str| {
            if !v.trim().is_empty() {
                entry.fields.insert(k.to_string(), v.trim().to_string());
            }
        };
        put("doi", &self.doi);
        put("organization", &self.publisher);
        put("date", &self.published);
        put("isbn", &self.isbn);
        put("lastmodified", &self.modified);
        put("entrysubtype", self.kind.subtype().unwrap_or_default());
        self.merge_imported(&mut entry);
        Ok(entry)
    }

    /// The notes file's opening: the paper header artifact (as
    /// `EntityConfig::save_paper` writes it), a Source section with the
    /// addresses and the access time, and the researcher's notes.
    fn notes_file(&self) -> String {
        let now = crate::util::utc_now_iso8601();
        let mut s = format!(
            "# {id}\n\n```toml\n[kovan]\nid = \"{id}\"\nkind = \"paper\"\ncreated = \"{now}\"\nmodified = \"{now}\"\n```\n\n## Source\n\n",
            id = self.citekey.trim(),
        );
        s.push_str(&format!("- Web page: <{}>\n", self.final_url.trim()));
        if url_identity(&self.original_url) != url_identity(&self.final_url) && !self.original_url.trim().is_empty() {
            s.push_str(&format!("- Opened as: <{}>\n", self.original_url.trim()));
        }
        s.push_str(&format!("- Accessed: {}\n", self.accessed.trim()));
        if !self.modified.trim().is_empty() {
            s.push_str(&format!("- Last modified: {}\n", self.modified.trim()));
        }
        for other in &self.also_stated {
            s.push_str(&format!("- Also stated: {}\n", clean(other)));
        }
        s.push_str("\n## Summary\n\n");
        if !self.notes.trim().is_empty() {
            s.push_str(self.notes.trim());
            s.push('\n');
        }
        s
    }
}

/// Why a web citation was not saved; nothing was written.
#[derive(Debug)]
pub enum WebCitationError {
    /// A field cannot be cited.
    Invalid(WebPageError),
    /// The citekey is not a safe name.
    CiteKey(String),
    /// The access time is not `YYYY-MM-DDTHH:MM:SSZ`.
    Accessed,
    /// The library already cites this page (same address or DOI): its
    /// citekey.
    Duplicate(String),
    /// The library's files could not be read or written.
    Store(IngestError),
}

impl std::fmt::Display for WebCitationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(e) => write!(f, "{e}"),
            Self::CiteKey(m) => write!(f, "the citekey cannot be used: {m}"),
            Self::Accessed => write!(f, "the access time should read YYYY-MM-DDTHH:MM:SSZ"),
            Self::Duplicate(k) => write!(f, "this page is already in the library as {k}"),
            Self::Store(e) => write!(f, "{e}"),
        }
    }
}

/// The citekey of a paper in the library that cites the same page as
/// `c`: the same address (either of `c`'s, compared by [`url_identity`])
/// or the same DOI (any case).
///
/// # Errors
///
/// The bibliography cannot be read or is not BibTeX.
pub fn find_duplicate(root: &KovanRoot, c: &WebCitation) -> Result<Option<String>, IngestError> {
    let path = root.bibliography_path();
    if !path.is_file() {
        return Ok(None);
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(source) => return Err(IngestError::Io { path, source }),
    };
    let entries = match parse_bib_entries(&text) {
        Ok(e) => e,
        Err(e) => return Err(IngestError::Bib { path, message: format!("{e:?}") }),
    };
    let ours: Vec<String> =
        [&c.original_url, &c.final_url].iter().filter(|u| !u.trim().is_empty()).map(|u| url_identity(u)).collect();
    let doi = c.doi.trim().to_ascii_lowercase();
    for e in entries {
        let same_url = e.fields.get("url").map(|u| ours.contains(&url_identity(u))).unwrap_or(false);
        let same_doi = !doi.is_empty() && e.fields.get("doi").map(|d| d.trim().to_ascii_lowercase() == doi).unwrap_or(false);
        if same_url || same_doi {
            return Ok(Some(e.cite_key));
        }
    }
    Ok(None)
}

/// Whether `t` reads `YYYY-MM-DDTHH:MM:SSZ`.
fn is_timestamp(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() == 20
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        })
}

/// Save `c` in the library (#2157): refuse a page already cited and a
/// taken citekey, then append its BibTeX entry, create its paper folder
/// with a `kovan.toml` that has no PDF, and its notes file holding the
/// addresses, the access time and the researcher's notes. The citekey.
///
/// Open or Proprietary is the paper's access, as for a PDF; there is no
/// document to store in a corpus repository, and nothing of the page
/// (text, images) is kept: only its bibliographic data and the
/// researcher's own notes (handover §7).
///
/// # Errors
///
/// [`WebCitationError`]; nothing is written then.
pub fn save(root: &KovanRoot, c: &WebCitation) -> Result<String, WebCitationError> {
    if !is_timestamp(c.accessed.trim()) {
        return Err(WebCitationError::Accessed);
    }
    let bad = |u: &str| !u.trim().is_empty() && !is_web_url(u);
    if bad(&c.original_url) || bad(&c.final_url) {
        return Err(WebCitationError::Invalid(WebPageError::Url));
    }
    let key = match CiteKey::parse(c.citekey.trim()) {
        Ok(k) => k,
        Err(e) => return Err(WebCitationError::CiteKey(e.to_string())),
    };
    let entry = match c.entry() {
        Ok(e) => e,
        Err(e) => return Err(WebCitationError::Invalid(e)),
    };
    match find_duplicate(root, c) {
        Ok(Some(k)) => return Err(WebCitationError::Duplicate(k)),
        Ok(None) => {}
        Err(e) => return Err(WebCitationError::Store(e)),
    }
    if root.paper_dir(key.as_str()).join(crate::entity::ENTITY_MARKER).is_file() {
        return Err(WebCitationError::Store(IngestError::CiteKeyTaken { citekey: key.as_str().to_string() }));
    }
    let year = entry.fields.get("year").cloned();
    if let Err(e) = crate::ingest::append_bib_entry(root, entry) {
        return Err(WebCitationError::Store(e));
    }
    let dir = root.new_paper_dir(key.as_str(), year.as_deref());
    if let Err(source) = std::fs::create_dir_all(&dir) {
        return Err(WebCitationError::Store(IngestError::Io { path: dir, source }));
    }
    let notes = dir.join(format!("{}.md", key.as_str()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&notes)
        .and_then(|mut f| std::io::Write::write_all(&mut f, c.notes_file().as_bytes()));
    if let Err(source) = written {
        return Err(WebCitationError::Store(IngestError::Io { path: notes, source }));
    }
    let config = EntityConfig::paper(key.clone(), c.access);
    if let Err(e) = config.save_paper(&dir) {
        return Err(WebCitationError::Store(IngestError::Entity(e)));
    }
    // As the PDF ingest: best effort; the next load rebuilds it.
    let _ = KnowledgeIndex::rebuild(root).save_cache(root);
    Ok(key.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-21T10:30:00Z";

    fn root() -> (tempfile::TempDir, KovanRoot) {
        let d = tempfile::tempdir().expect("tempdir");
        let root = KovanRoot::create(d.path(), crate::root::RootConfig::new("t", "T"), false).expect("root");
        (d, root)
    }

    const ARTICLE: &str = r#"<!doctype html><html><head>
        <title>Site | Fallback title</title>
        <meta name="citation_title" content="  Decay heat   removal in HTR-10 ">
        <meta name="citation_author" content="Wu, Zongxin">
        <meta name="citation_author" content="Lin, Dengcai">
        <meta name="citation_publication_date" content="2002/10/01">
        <meta name="citation_doi" content="doi:10.1016/S0029-5493(02)00078-4">
        <meta name="citation_journal_title" content="Nuclear Engineering and Design">
        <meta property="og:title" content="OG title">
        <link rel="canonical" href="/article/pii/S0029549302000784">
        </head><body><script>document.title='x'</script></body></html>"#;

    /// #2158: `citation_*` tags win over Open Graph and `<title>`; the DOI
    /// loses its prefix; the canonical link resolves against the page.
    #[test]
    fn citation_tags_are_read_first() {
        let m = page_metadata(ARTICLE, "https://www.sciencedirect.com/science/article/abs/pii/S0029549302000784?via=ihub");
        assert_eq!(m.title, "Decay heat removal in HTR-10");
        assert_eq!(m.authors, vec!["Wu, Zongxin".to_string(), "Lin, Dengcai".to_string()]);
        assert_eq!(m.published, "2002/10/01");
        assert_eq!(m.doi, "10.1016/S0029-5493(02)00078-4");
        assert_eq!(m.publisher, "Nuclear Engineering and Design");
        assert_eq!(m.canonical, "https://www.sciencedirect.com/article/pii/S0029549302000784");
        assert_eq!(m.kind, Some(SourceType::Article));
    }

    /// #2158: JSON-LD (in an `@graph`) and Open Graph fill a news page;
    /// what no source gives stays empty.
    #[test]
    fn json_ld_and_open_graph_fill_a_news_page_and_nothing_is_invented() {
        let html = r#"<html><head><title>World Nuclear News</title>
            <meta property="og:site_name" content="World Nuclear News">
            <script type="application/ld+json">{"@context":"https://schema.org","@graph":[
              {"@type":"WebSite","name":"WNN"},
              {"@type":"NewsArticle","headline":"HTR-PM reaches full power","datePublished":"2026-12-01T09:00:00Z",
               "author":[{"@type":"Person","name":"A. Writer"}],"publisher":{"@type":"Organization","name":"WNN Ltd"}}]}</script>
            <script type="application/ld+json">{ not json</script></head></html>"#;
        let m = page_metadata(html, "https://world-nuclear-news.org/a");
        assert_eq!(m.title, "HTR-PM reaches full power");
        assert_eq!(m.authors, vec!["A. Writer".to_string()]);
        assert_eq!(m.published, "2026-12-01T09:00:00Z");
        assert_eq!(m.publisher, "WNN Ltd");
        assert_eq!(m.kind, Some(SourceType::NewsArticle));
        assert_eq!((m.doi.as_str(), m.canonical.as_str()), ("", ""), "not given, so empty");
        let bare = page_metadata("<p>no head at all", "https://example.org/");
        assert_eq!(bare, PageMetadata::default(), "a page that says nothing gives nothing");
        assert_eq!(page_metadata("<title>Only a title</title>", "https://e.org").title, "Only a title");
        let hostile = format!("<meta name='citation_title' content='{}'>{}", "x".repeat(100_000), "<div>".repeat(1_000_000));
        let t = std::time::Instant::now();
        assert_eq!(page_metadata(&hostile, "https://e.org").title.len(), 100_000, "large input, no panic");
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "a million nested tags in {:?}: linear, no tree", t.elapsed());
        let tricky = "<title>A <b>bold</b> &amp; title</title><script>var s='<meta name=\"citation_title\" content=\"fake\">'</script><textarea><meta name='dc.title' content='also fake'></textarea>";
        let m = page_metadata(tricky, "https://e.org");
        assert_eq!(m.title, "A <b>bold</b> & title", "a title's markup is its text; tags inside scripts and textareas are not tags");
        let js_canonical = r#"<link rel="canonical" href="javascript:alert(1)">"#;
        assert_eq!(page_metadata(js_canonical, "https://e.org").canonical, "", "only a web address is kept");
    }

    /// Addresses of one page compare equal; DOIs are found in their forms.
    #[test]
    fn urls_and_dois_normalise() {
        assert_eq!(url_identity("https://www.Example.org/a/#top"), url_identity("http://example.org/a"));
        assert_ne!(url_identity("https://example.org/a"), url_identity("https://example.org/b"));
        assert_eq!(doi_in("https://doi.org/10.1000/xyz123."), "10.1000/xyz123");
        assert_eq!(doi_in("no doi"), "");
        assert_eq!(doi_in("10.12/x"), "", "a registrant has four or more digits");
        assert!(is_web_url("https://e.org/x") && !is_web_url("file:///etc/passwd") && !is_web_url("https://") && !is_web_url("javascript:x"));
    }

    /// #2157: a web citation is saved without a PDF, reopens as a paper,
    /// is in the bibliography with its URL, access date and DOI, keeps its
    /// original and final address and access time in its notes; the same
    /// page (by address or DOI) and a taken citekey are refused with
    /// nothing written; a bad access time or address is refused.
    #[test]
    fn a_web_citation_is_saved_without_a_pdf_and_duplicates_are_refused() {
        let (_d, root) = root();
        let meta = page_metadata(ARTICLE, "https://www.sciencedirect.com/science/article/abs/pii/S0029549302000784");
        let mut c = WebCitation::from_page("https://doi.org/10.1016/S0029-5493(02)00078-4", "https://www.sciencedirect.com/science/article/abs/pii/S0029549302000784", NOW, &meta);
        assert_eq!(c.access, Access::Restricted, "Proprietary unless the researcher says Open");
        assert_eq!(c.citekey, "wu2002decay", "kovan's rule on the first author's family name");
        c.access = Access::Open;
        c.notes = "Read for the decay-heat leg.".into();
        let key = save(&root, &c).expect("saved");
        assert_eq!(key, c.citekey);
        let dir = root.paper_dir(&key);
        let toml = std::fs::read_to_string(dir.join(crate::entity::ENTITY_MARKER)).expect("kovan.toml");
        assert!(!toml.contains("pdf"), "no PDF: {toml}");
        assert!(toml.contains("open") || toml.contains("Open"), "{toml}");
        let notes = std::fs::read_to_string(dir.join(format!("{key}.md"))).expect("notes");
        assert!(notes.contains("- Web page: <https://www.sciencedirect.com/article/pii/S0029549302000784>"), "the canonical address: {notes}");
        assert!(notes.contains("- Opened as: <https://doi.org/10.1016/S0029-5493(02)00078-4>"));
        assert!(notes.contains("- Accessed: 2026-12-21T10:30:00Z") && notes.contains("Read for the decay-heat leg."));
        assert!(notes.contains("kind = \"paper\""), "a paper header artifact");
        let bib = std::fs::read_to_string(root.bibliography_path()).expect("bib");
        let e = parse_bib_entries(&bib).expect("bibtex").into_iter().find(|e| e.cite_key == key).expect("entry");
        assert_eq!(e.fields.get("urldate").map(String::as_str), Some("2026-12-21"));
        assert_eq!(e.fields.get("doi").map(String::as_str), Some("10.1016/S0029-5493(02)00078-4"));
        assert_eq!(e.fields.get("year").map(String::as_str), Some("2002"));
        assert_eq!(e.fields.get("entrysubtype").map(String::as_str), Some("article"));
        assert!(KnowledgeIndex::rebuild(&root).has_paper(&key), "indexed as a paper");
        // The same page again: by its address, then by its DOI alone.
        let before = std::fs::read_to_string(root.bibliography_path()).expect("bib");
        let mut again = c.clone();
        again.citekey = "other".into();
        assert!(matches!(save(&root, &again), Err(WebCitationError::Duplicate(k)) if k == key));
        let by_doi = WebCitation { original_url: "https://elsewhere.org/x".into(), final_url: "https://elsewhere.org/x".into(), citekey: "other".into(), ..c.clone() };
        assert!(matches!(save(&root, &by_doi), Err(WebCitationError::Duplicate(_))));
        let taken = WebCitation { original_url: "https://new.org/p".into(), final_url: "https://new.org/p".into(), doi: String::new(), ..c.clone() };
        assert!(matches!(save(&root, &taken), Err(WebCitationError::Store(IngestError::CiteKeyTaken { .. }))));
        let bad_time = WebCitation { accessed: "yesterday".into(), citekey: "x2".into(), ..taken.clone() };
        assert!(matches!(save(&root, &bad_time), Err(WebCitationError::Accessed)));
        let bad_url = WebCitation { final_url: "ftp://new.org/p".into(), original_url: String::new(), citekey: "x3".into(), ..taken.clone() };
        assert!(matches!(save(&root, &bad_url), Err(WebCitationError::Invalid(WebPageError::Url))));
        assert_eq!(std::fs::read_to_string(root.bibliography_path()).expect("bib"), before, "nothing written by a refusal");
    }

    /// Disagreeing sources are reported, not silently dropped; agreement and
    /// a coarser date are not disagreement; last-modified and ISBN are read;
    /// a canonical address other than the one reached is kept in the notes;
    /// an address carrying a password is refused.
    #[test]
    fn disagreements_are_kept_and_credentials_refused() {
        let html = r#"<head><meta name="citation_title" content="Right title">
            <meta name="citation_publication_date" content="2002/10">
            <meta name="citation_isbn" content="978-0-00-000000-2">
            <meta property="og:title" content="RIGHT  title">
            <meta property="article:published_time" content="2002-10-01T00:00:00Z">
            <meta property="article:modified_time" content="2026-01-02">
            <script type="application/ld+json">{"@type":"Article","headline":"Other title","datePublished":"1999-01-01"}</script>
            <link rel="canonical" href="https://example.org/canonical"></head>"#;
        let m = page_metadata(html, "https://example.org/reached");
        assert_eq!(m.title, "Right title");
        assert_eq!((m.modified.as_str(), m.isbn.as_str()), ("2026-01-02", "978-0-00-000000-2"));
        assert_eq!(m.disagreements.len(), 2, "{:?}", m.disagreements);
        assert!(m.disagreements[0].contains("Other title") && m.disagreements[1].contains("1999-01-01"));

        let (_d, root) = root();
        let mut c = WebCitation::from_page("https://example.org/reached", "https://example.org/reached", NOW, &m);
        c.citekey = "k2002".into();
        let key = save(&root, &c).expect("saved");
        let notes = std::fs::read_to_string(root.paper_markdown(&key)).expect("notes");
        assert!(notes.contains("Other title") && notes.contains("reached at https://example.org/reached"), "{notes}");
        assert!(notes.contains("- Last modified: 2026-01-02"));
        let bib = std::fs::read_to_string(root.bibliography_path()).expect("bib");
        assert!(bib.contains("978-0-00-000000-2") && bib.contains("lastmodified"), "{bib}");

        assert!(!is_web_url("https://user:secret@example.org/x"));
        assert!(is_web_url("https://example.org/a@b"));
        let creds = WebCitation { original_url: "https://u:p@e.org".into(), citekey: "x".into(), ..c.clone() };
        assert!(matches!(save(&root, &creds), Err(WebCitationError::Invalid(WebPageError::Url))));
    }

    /// Handover §3, manual ingestion: a pasted address with everything
    /// typed by hand (no page fetched) saves, citekey suggested from the
    /// organisation.
    #[test]
    fn a_hand_typed_citation_saves_without_fetching() {
        let (_d, root) = root();
        let mut c = WebCitation::from_page("https://www.iaea.org/topics/sr", "https://www.iaea.org/topics/sr", NOW, &PageMetadata::default());
        assert_eq!(c.title, "", "nothing invented");
        c.title = "Small modular reactors".into();
        c.publisher = "International Atomic Energy Agency".into();
        c.kind = SourceType::OnlineReport;
        c.citekey = c.suggested_citekey();
        assert_eq!(c.citekey, "internationalsmall", "the organisation's first word, no year given");
        let key = save(&root, &c).expect("saved");
        let bib = std::fs::read_to_string(root.bibliography_path()).expect("bib");
        let e = parse_bib_entries(&bib).expect("bibtex").into_iter().find(|e| e.cite_key == key).expect("entry");
        assert_eq!(e.fields.get("organization").map(String::as_str), Some("International Atomic Energy Agency"));
        assert_eq!(e.fields.get("year").map(String::as_str), Some("2026"), "#2144's rule: the access year when unpublished");
        assert!(e.fields.get("date").is_none() && e.fields.get("doi").is_none(), "unknown fields are absent");
    }

    /// A pasted journal entry fills the form and is saved with its type and
    /// its other fields; nothing the entry lacks is made up.
    #[test]
    fn a_pasted_bibtex_fills_the_form_and_keeps_its_fields() {
        let (_d, root) = root();
        let mut c = WebCitation { accessed: NOW.into(), title: "typed".into(), ..WebCitation::default() };
        assert!(c.fill_from_bibtex("not bibtex").is_err());
        assert_eq!(c.title, "typed");
        let message = c
            .fill_from_bibtex(
                "@article{wu2002decay,\n title = {Decay heat in {HTR-10} \\& more},\n author = {Wu, Zongxin and Lin, Dengcai},\n journal = {Nucl. Eng. Des.},\n volume = {218},\n pages = {181--187},\n year = 2002,\n doi = {10.1016/S0029-5493(02)00078-4}\n}",
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert!(message.contains("Replaced: Title"), "{message}");
        assert_eq!(c.title, "Decay heat in HTR-10 & more");
        assert_eq!((c.citekey.as_str(), c.published.as_str(), c.kind), ("wu2002decay", "2002", SourceType::Article));
        assert_eq!(c.original_url, "https://doi.org/10.1016/S0029-5493(02)00078-4");
        assert!(c.isbn.is_empty() && c.modified.is_empty());
        c.final_url = c.original_url.clone();
        save(&root, &c).unwrap_or_else(|e| panic!("{e}"));
        let text = std::fs::read_to_string(root.bibliography_path()).unwrap_or_else(|e| panic!("{e}"));
        let entry = parse_bib_entries(&text).unwrap_or_else(|e| panic!("{e:?}")).remove(0);
        assert_eq!(entry.entry_type, "article");
        for (k, v) in [("title", "Decay heat in {HTR-10} \\& more"), ("author", "Wu, Zongxin and Lin, Dengcai"), ("journal", "Nucl. Eng. Des."), ("volume", "218"), ("pages", "181--187"), ("year", "2002")] {
            assert_eq!(entry.fields.get(k).map(String::as_str), Some(v), "{k}");
        }
        assert!(!entry.fields.contains_key("organization"), "the journal is not also a publisher");
    }
}
