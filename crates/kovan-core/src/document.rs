//! One authored text file held in memory: its buffer, whether the buffer
//! has unsaved changes, and the **revision** of the bytes last read from or
//! written to storage (GitHub #2119, PR 5 of the hexagonal refactor).
//!
//! The revision is the SHA-256 of those bytes. An adapter that persists the
//! buffer first asks [`Document::check_base`] whether what storage holds now
//! is still that revision; if it is not, someone else changed the file and
//! writing would overwrite a change this document never saw (GitHub #777).
//! The same revision is the `base_revision` of a future `ChangeSet` entry
//! (design doc §4), so the desktop's stale check and the core's agree.
//!
//! No I/O here: `kovan::session::PaperSession` reads and writes the file
//! and wraps a [`Document`] for everything else.

use alloc::string::String;
use core::fmt;
use sha2::{Digest, Sha256};

/// The SHA-256 of a file's bytes, as one revision of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision(pub [u8; 32]);

impl Revision {
    /// The revision of `bytes`.
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }
}

impl fmt::Display for Revision {
    /// Lower-case hex, 64 characters.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for b in self.0 {
            match write!(f, "{b:02x}") {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// Storage no longer holds the revision a [`Document`] was based on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stale {
    /// The revision the document was read or last written at.
    pub base: Revision,
    /// What storage holds now.
    pub current: Revision,
}

/// One text file's buffer and the revision it is based on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    text: String,
    dirty: bool,
    base: Revision,
}

impl Document {
    /// A document just read from storage: clean, based on `text`'s revision.
    pub fn loaded(text: String) -> Self {
        let base = Revision::of(text.as_bytes());
        Self {
            text,
            dirty: false,
            base,
        }
    }

    /// The buffer, authoritative while the document is open.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the buffer differs from what was last read or written.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// The revision of the bytes last read or written.
    pub fn base(&self) -> Revision {
        self.base
    }

    /// Replace the buffer. Marks dirty only on an actual change.
    pub fn set_text(&mut self, text: String) {
        if text != self.text {
            self.text = text;
            self.dirty = true;
        }
    }

    /// Append a block at the end: trailing whitespace trimmed, one blank
    /// line before the block when the buffer is not empty, one newline
    /// after it. Always marks dirty (as `PaperSession::append_block` did).
    pub fn append_block(&mut self, block: &str) {
        let trimmed_len = self.text.trim_end().len();
        self.text.truncate(trimmed_len);
        if !self.text.is_empty() {
            self.text.push_str("\n\n");
        }
        self.text.push_str(block.trim_end());
        self.text.push('\n');
        self.dirty = true;
    }

    /// Whether writing now is safe: `current` is what storage holds
    /// (`None` when the file is gone, which is always safe: there is
    /// nothing left to lose).
    pub fn check_base(&self, current: Option<&[u8]>) -> Result<(), Stale> {
        match current {
            None => Ok(()),
            Some(bytes) => {
                let current = Revision::of(bytes);
                if current == self.base {
                    Ok(())
                } else {
                    Err(Stale {
                        base: self.base,
                        current,
                    })
                }
            }
        }
    }

    /// Record that the buffer was written: clean, based on its revision.
    pub fn mark_saved(&mut self) {
        self.base = Revision::of(self.text.as_bytes());
        self.dirty = false;
    }

    /// Replace the buffer with `text` just read from storage, dropping
    /// unsaved edits.
    pub fn reload(&mut self, text: String) {
        *self = Self::loaded(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    /// Methodology: the revision of a known input against its published
    /// SHA-256 (FIPS 180-2 example "abc").
    ///
    /// Result (2026-12-15): passes.
    #[test]
    fn a_revision_is_the_sha256_of_the_bytes() {
        assert_eq!(
            Revision::of(b"abc").to_string(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// Methodology: the life of one document. Loaded clean; an unchanged
    /// set stays clean; an edit marks dirty; storage still at the base is
    /// safe to write, storage changed behind it is stale, a missing file is
    /// safe; saving rebases on the buffer; reloading drops the edit.
    ///
    /// Result (2026-12-15): passes.
    #[test]
    fn a_document_tracks_dirt_and_refuses_a_stale_base() {
        let mut d = Document::loaded("# A\n".to_string());
        assert!(!d.is_dirty());
        d.set_text("# A\n".to_string());
        assert!(!d.is_dirty());
        d.set_text("# A\n\nedit\n".to_string());
        assert!(d.is_dirty());
        assert_eq!(d.check_base(Some(b"# A\n")), Ok(()));
        let stale = d.check_base(Some(b"# A\n\nsomeone else\n"));
        assert_eq!(stale.map_err(|s| s.base), Err(Revision::of(b"# A\n")));
        assert_eq!(d.check_base(None), Ok(()));
        d.mark_saved();
        assert!(!d.is_dirty());
        assert_eq!(d.base(), Revision::of(b"# A\n\nedit\n"));
        d.reload("# B\n".to_string());
        assert_eq!((d.text(), d.is_dirty()), ("# B\n", false));
    }

    /// Methodology: `append_block` on an empty buffer and on one with
    /// trailing blank lines, as `PaperSession::append_block` behaved.
    ///
    /// Result (2026-12-15): passes.
    #[test]
    fn append_block_separates_with_one_blank_line() {
        let mut d = Document::loaded(String::new());
        d.append_block("# X\n\n");
        assert_eq!(d.text(), "# X\n");
        let mut d = Document::loaded("# A\n\n\n".to_string());
        d.append_block("# B");
        assert_eq!(d.text(), "# A\n\n# B\n");
        assert!(d.is_dirty());
    }
}
