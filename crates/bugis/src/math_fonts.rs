// SPDX-License-Identifier: AGPL-3.0-only
//! The STIX Two fonts, for typeset mathematics (feature `math_fonts`;
//! maintainer, 2026-12-21: KOVAN's "Write equation" live preview).
//!
//! STIX Two Math carries the OpenType MATH table a maths typesetter needs;
//! the four STIX Two Text faces set the prose between equations, so the two
//! match. They are embedded unchanged from the STIX Fonts project release
//! v2.13b171 (<https://github.com/stipub/stixfonts>,
//! `fonts/static_otf/`, fetched 2026-12-21), and are licensed under the
//! SIL Open Font License 1.1 ([`STIX_LICENSE`], the project's `OFL.txt`):
//! Copyright 2001-2021 The STIX Fonts Project Authors, with Reserved Font
//! Name "TM Math". STIX Fonts is a trademark of The Institute of
//! Electrical and Electronics Engineers, Inc. The OFL governs the fonts as
//! a separate work; it does not change this crate's licence. `NOTICE`
//! records them, with each file's SHA-256.
//!
//! Kept in BUGIS, beside the Nerd Font, so every GUI takes its fonts from
//! one place (KOVAN UI rule 12), and behind a feature, so the ~2 MB is
//! carried only by an application that typesets maths.

/// STIX Two Math, Regular (OpenType, with a MATH table).
pub const STIX_TWO_MATH: &[u8] = include_bytes!("../fonts/stix-two/STIXTwoMath-Regular.otf");
/// STIX Two Text, Regular.
pub const STIX_TWO_TEXT_REGULAR: &[u8] = include_bytes!("../fonts/stix-two/STIXTwoText-Regular.otf");
/// STIX Two Text, Italic.
pub const STIX_TWO_TEXT_ITALIC: &[u8] = include_bytes!("../fonts/stix-two/STIXTwoText-Italic.otf");
/// STIX Two Text, Bold.
pub const STIX_TWO_TEXT_BOLD: &[u8] = include_bytes!("../fonts/stix-two/STIXTwoText-Bold.otf");
/// STIX Two Text, Bold Italic.
pub const STIX_TWO_TEXT_BOLD_ITALIC: &[u8] = include_bytes!("../fonts/stix-two/STIXTwoText-BoldItalic.otf");

/// Every STIX Two face above, maths first.
pub const ALL: [&[u8]; 5] =
    [STIX_TWO_MATH, STIX_TWO_TEXT_REGULAR, STIX_TWO_TEXT_ITALIC, STIX_TWO_TEXT_BOLD, STIX_TWO_TEXT_BOLD_ITALIC];

/// The SIL Open Font License 1.1, as the STIX Fonts project ships it
/// (`OFL.txt`, with its copyright line).
pub const STIX_LICENSE: &str = include_str!("../fonts/stix-two/OFL.txt");

#[cfg(test)]
mod tests {
    use super::*;

    /// Every face is an OpenType (CFF) font, and the licence is the OFL
    /// with the STIX copyright, so a wrong or truncated file fails here.
    #[test]
    fn the_stix_fonts_are_opentype_and_carry_their_licence() {
        for f in ALL {
            assert!(f.starts_with(b"OTTO"), "an OpenType CFF font");
            assert!(f.len() > 200_000);
        }
        assert!(STIX_LICENSE.contains("SIL Open Font License, Version 1.1"));
        assert!(STIX_LICENSE.contains("The STIX Fonts Project Authors"));
    }
}
