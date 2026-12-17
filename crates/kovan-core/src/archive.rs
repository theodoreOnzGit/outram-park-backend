// SPDX-License-Identifier: AGPL-3.0-only
//! The library ZIP's bytes (Flow 5, GitHub #2102; moved here from
//! `kovan_notes::interop` for #2133, 2026-12-17, so the desktop and the
//! browser read and write one format with one implementation).
//!
//! Pure bytes in, bytes out: no filesystem. Needs the `zip` feature (the
//! `zip` crate needs `std`); the rules it applies (manifest, safe names,
//! caps, hashes) are [`crate::interop`]'s and stay `no_std`.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::string::{String, ToString};
use std::vec::Vec;
use std::format;

use crate::interop::{check_entries, safe_entry_name, verify, EntryMeta, Manifest, MANIFEST};

/// A ZIP of `manifest` and `files`, deterministic (module doc of
/// `kovan_notes::interop::export`). Shared by every exporter, so a web export writes the same
/// bytes for the same files.
///
/// # Errors
/// The ZIP writer's message.
pub fn write_zip(manifest: &Manifest, files: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let text = match manifest.to_toml() {
        Ok(t) => t,
        Err(e) => return Err(e),
    };
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let entries = std::iter::once((MANIFEST, text.as_bytes())).chain(files.iter().map(|(p, b)| (p.as_str(), b.as_slice())));
    for (name, bytes) in entries {
        if let Err(e) = zip.start_file(name, opts) {
            return Err(format!("{name}: {e}"));
        }
        if let Err(e) = zip.write_all(bytes) {
            return Err(format!("{name}: {e}"));
        }
    }
    match zip.finish() {
        Ok(cursor) => Ok(cursor.into_inner()),
        Err(e) => Err(e.to_string()),
    }
}

/// Read and check a ZIP: every entry passes `check_entries` before any is
/// read, no entry yields more bytes than it declares, the manifest parses,
/// its paths are safe, and every file matches its hash. Returns the
/// manifest and the files (manifest excluded).
///
/// # Errors
/// The first refusal, as text; nothing has been written.
pub fn read_zip(bytes: &[u8]) -> Result<(Manifest, BTreeMap<String, Vec<u8>>), String> {
    let mut zip = match zip::ZipArchive::new(std::io::Cursor::new(bytes)) {
        Ok(z) => z,
        Err(e) => return Err(format!("not a ZIP: {e}")),
    };
    let mut metas = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        match zip.by_index_raw(i) {
            Ok(e) => metas.push(EntryMeta {
                name: e.name().to_string(),
                size: e.size(),
                compressed: e.compressed_size(),
                symlink: e.is_symlink(),
                dir: e.is_dir(),
            }),
            Err(e) => return Err(e.to_string()),
        }
    }
    if let Err(e) = check_entries(&metas) {
        return Err(e.to_string());
    }
    let mut manifest_text: Option<String> = None;
    let mut files = BTreeMap::new();
    for (i, meta) in metas.iter().enumerate() {
        if meta.dir {
            continue;
        }
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            Err(e) => return Err(format!("{}: {e}", meta.name)),
        };
        // Never more than the entry declares (the caps were checked on it).
        let mut buf = Vec::new();
        if let Err(e) = (&mut entry).take(meta.size + 1).read_to_end(&mut buf) {
            return Err(format!("{}: {e}", meta.name));
        }
        if buf.len() as u64 != meta.size {
            return Err(format!("refusing entry {:?}: its size is not the one it declares", meta.name));
        }
        let name = match safe_entry_name(&meta.name) {
            Ok(n) => n,
            Err(e) => return Err(e.to_string()),
        };
        if name == MANIFEST {
            match String::from_utf8(buf) {
                Ok(t) => manifest_text = Some(t),
                Err(_) => return Err(format!("{MANIFEST}: not UTF-8")),
            }
        } else {
            files.insert(name, buf);
        }
    }
    let manifest = match manifest_text {
        Some(t) => match Manifest::from_toml(&t) {
            Ok(m) => m,
            Err(e) => return Err(e.to_string()),
        },
        None => return Err(format!("no {MANIFEST} in the ZIP")),
    };
    for path in manifest.files.iter().map(|f| &f.path).chain(manifest.removed.iter().map(|r| &r.path)) {
        match safe_entry_name(path) {
            Ok(n) if n == *path => {}
            Ok(_) => return Err(format!("{MANIFEST}: path {path:?} is not '/'-separated")),
            Err(e) => return Err(format!("{MANIFEST}: {e}")),
        }
    }
    match verify(&manifest, &files) {
        Ok(()) => Ok((manifest, files)),
        Err(e) => Err(e.to_string()),
    }
}

