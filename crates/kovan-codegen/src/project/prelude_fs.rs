//! On-disk promotion and demotion of the permanent prelude root (gh:#2180).
//!
//! The prelude is `src/prelude.rs` or, once it has children, `src/prelude/mod.rs`.
//! Exactly one of the two exists after every transition. Content moves with
//! `rename`, so its bytes are unchanged, and nothing is overwritten.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::prelude::{is_generated_only, prelude_files, PreludeFiles};

/// Why a transition was refused or failed.
#[derive(Debug)]
pub enum PreludeFsError {
    /// Both `prelude.rs` and `prelude/mod.rs` exist: the state is ambiguous.
    Ambiguous,
    /// Demotion would lose researcher-written code in `mod.rs`.
    HandwrittenContent { path: PathBuf },
    /// Demotion would flatten a folder that still holds child modules.
    ChildrenPresent { path: PathBuf },
    /// A filesystem operation failed.
    Io { message: String },
}

fn io_err(e: io::Error) -> PreludeFsError {
    PreludeFsError::Io {
        message: e.to_string(),
    }
}

/// Bring the prelude on disk to the shape `has_children` requires.
///
/// * Children present: `prelude.rs` becomes `prelude/mod.rs`.
/// * No children: `prelude/mod.rs` becomes `prelude.rs`, but only when it
///   holds nothing but generated re-exports and the folder has no other files.
///
/// If the prelude is already in the right shape, nothing changes.
pub fn sync_prelude_shape(src: &Path, has_children: bool) -> Result<PreludeFiles, PreludeFsError> {
    let single = src.join("prelude.rs");
    let folder = src.join("prelude");
    let mod_rs = folder.join("mod.rs");

    let single_exists = single.is_file();
    let folder_exists = mod_rs.is_file();

    if single_exists && folder_exists {
        return Err(PreludeFsError::Ambiguous);
    }

    if has_children {
        if folder_exists {
            return Ok(PreludeFiles::Folder);
        }
        if single_exists {
            fs::create_dir_all(&folder).map_err(io_err)?;
            fs::rename(&single, &mod_rs).map_err(io_err)?;
            return Ok(PreludeFiles::Folder);
        }
        // Neither exists: the permanent root starts in its folder form.
        fs::create_dir_all(&folder).map_err(io_err)?;
        fs::write(&mod_rs, "").map_err(io_err)?;
        return Ok(prelude_files(true));
    }

    // No children: the single-file form is wanted.
    if single_exists {
        return Ok(PreludeFiles::SingleFile);
    }
    if !folder_exists {
        fs::write(&single, "").map_err(io_err)?;
        return Ok(PreludeFiles::SingleFile);
    }

    let text = fs::read_to_string(&mod_rs).map_err(io_err)?;
    if !is_generated_only(&text) {
        return Err(PreludeFsError::HandwrittenContent { path: mod_rs });
    }
    let other_entries = fs::read_dir(&folder)
        .map_err(io_err)?
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name() != "mod.rs")
        .count();
    if other_entries > 0 {
        return Err(PreludeFsError::ChildrenPresent { path: folder });
    }
    fs::rename(&mod_rs, &single).map_err(io_err)?;
    fs::remove_dir(&folder).map_err(io_err)?;
    Ok(PreludeFiles::SingleFile)
}

/// Why on-disk prelude generation failed. Shape changes made before the
/// failure stay (they are byte-preserving renames); no source edit is written.
#[derive(Debug)]
pub enum GenerateError {
    Shape(PreludeFsError),
    Read { path: String, message: String },
    Plan(super::prelude_plan::PlanError),
    Persist(super::adapter::PersistError),
}

/// Generate the prelude of the crate at `root` on disk (gh:#2180): bring the
/// prelude to the shape `has_children` needs, then promote the owner items
/// and write the re-exports as one persisted transaction. Owner files are
/// crate-relative (`src/kinetics.rs`). Returns the number of files edited;
/// zero on a repeated run.
pub fn generate_prelude(
    root: &Path,
    has_children: bool,
    entries: &[super::prelude::PreludeEntry],
    owners: &[super::prelude_plan::OwnerFile],
) -> Result<usize, GenerateError> {
    let shape = match sync_prelude_shape(&root.join("src"), has_children) {
        Ok(shape) => shape,
        Err(e) => return Err(GenerateError::Shape(e)),
    };
    let prelude_file = match shape {
        PreludeFiles::SingleFile => "src/prelude.rs",
        PreludeFiles::Folder => "src/prelude/mod.rs",
    };
    let mut set = kovan_core::source_transaction::SourceSet::new();
    let mut paths: Vec<&str> = owners.iter().map(|o| o.file.as_str()).collect();
    paths.push(prelude_file);
    for path in paths {
        match fs::read_to_string(root.join(path)) {
            Ok(text) => set.insert(path, &text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(GenerateError::Read {
                    path: path.to_string(),
                    message: e.to_string(),
                })
            }
        }
    }
    let tx = match super::prelude_plan::plan_prelude(&set, prelude_file, entries, owners) {
        Ok(tx) => tx,
        Err(e) => return Err(GenerateError::Plan(e)),
    };
    match super::adapter::persist(root, &tx) {
        Ok(()) => Ok(tx.edits.len()),
        Err(e) => Err(GenerateError::Persist(e)),
    }
}

/// Generate a prelude with children on disk (gh:#2180): `src/prelude/mod.rs`
/// plus one `src/prelude/<child>.rs` each, as one persisted transaction.
/// With no children this is [`generate_prelude`]. Returns files edited.
pub fn generate_prelude_tree(
    root: &Path,
    entries: &[super::prelude::PreludeEntry],
    children: &[super::prelude_plan::PreludeChild],
    owners: &[super::prelude_plan::OwnerFile],
) -> Result<usize, GenerateTreeError> {
    if children.is_empty() {
        return match generate_prelude(root, false, entries, owners) {
            Ok(n) => Ok(n),
            Err(e) => Err(GenerateTreeError::Generate(e)),
        };
    }
    match sync_prelude_shape(&root.join("src"), true) {
        Ok(_) => {}
        Err(e) => return Err(GenerateTreeError::Generate(GenerateError::Shape(e))),
    }
    let mut set = kovan_core::source_transaction::SourceSet::new();
    let mut paths: Vec<String> = owners.iter().map(|o| o.file.clone()).collect();
    paths.push("src/prelude/mod.rs".to_string());
    for c in children {
        paths.push(format!("src/prelude/{}.rs", c.name));
    }
    for path in &paths {
        match fs::read_to_string(root.join(path)) {
            Ok(text) => set.insert(path, &text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(GenerateTreeError::Generate(GenerateError::Read { path: path.clone(), message: e.to_string() })),
        }
    }
    let tx = match super::prelude_plan::plan_prelude_tree(&set, entries, children, owners) {
        Ok(tx) => tx,
        Err(e) => return Err(GenerateTreeError::Tree(e)),
    };
    match super::adapter::persist(root, &tx) {
        Ok(()) => Ok(tx.edits.len()),
        Err(e) => Err(GenerateTreeError::Generate(GenerateError::Persist(e))),
    }
}

/// Why [`generate_prelude_tree`] wrote nothing.
#[derive(Debug)]
pub enum GenerateTreeError {
    Generate(GenerateError),
    Tree(super::prelude_plan::TreeError),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh source directory unique to this process and test name.
    fn src_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kovan-codegen-prelude-{}-{}",
            std::process::id(),
            name
        ));
        let _ = fs::remove_dir_all(&dir);
        match fs::create_dir_all(&dir) {
            Ok(()) => dir,
            Err(e) => panic!("cannot create test directory: {e}"),
        }
    }

    fn read(path: &Path) -> String {
        match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => panic!("cannot read {}: {e}", path.display()),
        }
    }

    #[test]
    fn promotion_keeps_content_byte_for_byte() {
        let src = src_dir("promote");
        let body = "// researcher note\npub fn kept() {}\n";
        match fs::write(src.join("prelude.rs"), body) {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        match sync_prelude_shape(&src, true) {
            Ok(shape) => assert_eq!(shape, PreludeFiles::Folder),
            Err(e) => panic!("promotion failed: {e:?}"),
        }
        assert!(!src.join("prelude.rs").exists());
        assert_eq!(read(&src.join("prelude/mod.rs")), body);
    }

    #[test]
    fn demotion_restores_the_single_file() {
        let src = src_dir("demote");
        match fs::create_dir_all(src.join("prelude")) {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        let generated = "// Generated: public prelude. Re-exports only.\npub use crate::a::f;\n";
        match fs::write(src.join("prelude/mod.rs"), generated) {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        match sync_prelude_shape(&src, false) {
            Ok(shape) => assert_eq!(shape, PreludeFiles::SingleFile),
            Err(e) => panic!("demotion failed: {e:?}"),
        }
        assert_eq!(read(&src.join("prelude.rs")), generated);
        assert!(!src.join("prelude").exists());
    }

    #[test]
    fn demotion_refused_when_handwritten_content_present() {
        let src = src_dir("handwritten");
        match fs::create_dir_all(src.join("prelude")) {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        match fs::write(src.join("prelude/mod.rs"), "pub fn mine() {}\n") {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        assert!(matches!(
            sync_prelude_shape(&src, false),
            Err(PreludeFsError::HandwrittenContent { .. })
        ));
        assert!(src.join("prelude/mod.rs").exists());
    }

    #[test]
    fn demotion_refused_when_other_children_exist() {
        let src = src_dir("children");
        match fs::create_dir_all(src.join("prelude")) {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        match fs::write(src.join("prelude/mod.rs"), "// Generated: public prelude. Re-exports only.\n") {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        match fs::write(src.join("prelude/physics.rs"), "") {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        assert!(matches!(
            sync_prelude_shape(&src, false),
            Err(PreludeFsError::ChildrenPresent { .. })
        ));
        assert!(src.join("prelude/physics.rs").exists());
    }

    #[test]
    fn permanent_root_is_never_removed() {
        let src = src_dir("root");
        match sync_prelude_shape(&src, false) {
            Ok(_) => {}
            Err(e) => panic!("initial creation failed: {e:?}"),
        }
        assert!(src.join("prelude.rs").is_file());
        match sync_prelude_shape(&src, true) {
            Ok(_) => {}
            Err(e) => panic!("promotion failed: {e:?}"),
        }
        assert!(src.join("prelude/mod.rs").is_file());
        assert!(!src.join("prelude.rs").exists());
    }

    #[test]
    fn existing_target_is_never_overwritten() {
        let src = src_dir("ambiguous");
        match fs::create_dir_all(src.join("prelude")) {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        match fs::write(src.join("prelude/mod.rs"), "keep\n") {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        match fs::write(src.join("prelude.rs"), "also here\n") {
            Ok(()) => {}
            Err(e) => panic!("setup failed: {e}"),
        }
        assert!(matches!(
            sync_prelude_shape(&src, true),
            Err(PreludeFsError::Ambiguous)
        ));
        assert_eq!(read(&src.join("prelude/mod.rs")), "keep\n");
        assert_eq!(read(&src.join("prelude.rs")), "also here\n");
    }

    #[test]
    fn generation_on_disk_promotes_writes_and_is_stable() {
        use super::super::prelude::{EntryKind, PreludeEntry};
        use super::super::prelude_plan::OwnerFile;
        let root = src_dir("generate").join("crate");
        let src = root.join("src");
        match fs::create_dir_all(&src) {
            Ok(()) => {}
            Err(e) => panic!("cannot create src: {e}"),
        }
        match fs::write(src.join("kinetics.rs"), "pub(crate) fn decay() {}\n") {
            Ok(()) => {}
            Err(e) => panic!("cannot write fixture: {e}"),
        }
        let entries = [PreludeEntry { name: "decay".to_string(), owner_path: "crate::kinetics".to_string(), kind: EntryKind::FreeItem }];
        let owners = [OwnerFile { owner_path: "crate::kinetics".to_string(), file: "src/kinetics.rs".to_string() }];
        match generate_prelude(&root, false, &entries, &owners) {
            Ok(n) => assert_eq!(n, 2),
            Err(e) => panic!("generation failed: {e:?}"),
        }
        assert_eq!(read(&src.join("kinetics.rs")), "pub fn decay() {}\n");
        assert_eq!(read(&src.join("prelude.rs")), "// Generated: public prelude. Re-exports only.\npub use crate::kinetics::decay;\n");
        match generate_prelude(&root, false, &entries, &owners) {
            Ok(n) => assert_eq!(n, 0, "a repeated run must edit nothing"),
            Err(e) => panic!("second generation failed: {e:?}"),
        }
        // Gaining children moves the generated prelude into the folder, bytes kept.
        match generate_prelude(&root, true, &entries, &owners) {
            Ok(n) => assert_eq!(n, 0),
            Err(e) => panic!("folder generation failed: {e:?}"),
        }
        assert!(!src.join("prelude.rs").exists());
        assert_eq!(read(&src.join("prelude/mod.rs")), "// Generated: public prelude. Re-exports only.\npub use crate::kinetics::decay;\n");
    }

    #[test]
    fn children_on_disk_are_written_and_stable() {
        let src = src_dir("tree");
        let root = match src.parent() {
            Some(_) => src.clone(),
            None => panic!("no dir"),
        };
        match fs::create_dir_all(root.join("src")) {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        }
        match fs::write(root.join("src/kinetics.rs"), "pub(crate) fn decay() {}\n") {
            Ok(()) => {}
            Err(e) => panic!("{e}"),
        }
        let owners = [super::super::prelude_plan::OwnerFile { owner_path: "crate::kinetics".to_string(), file: "src/kinetics.rs".to_string() }];
        let children = [super::super::prelude_plan::PreludeChild {
            name: "physics".to_string(),
            entries: vec![super::super::prelude::PreludeEntry { name: "decay".to_string(), owner_path: "crate::kinetics".to_string(), kind: super::super::prelude::EntryKind::FreeItem }],
        }];
        match generate_prelude_tree(&root, &[], &children, &owners) {
            Ok(n) => assert_eq!(n, 3),
            Err(e) => panic!("{e:?}"),
        }
        assert_eq!(read(&root.join("src/prelude/physics.rs")), "// Generated: public prelude. Re-exports only.\npub use crate::kinetics::decay;\n");
        assert!(read(&root.join("src/prelude/mod.rs")).ends_with("pub mod physics;\n"));
        assert!(!root.join("src/prelude.rs").exists());
        match generate_prelude_tree(&root, &[], &children, &owners) {
            Ok(n) => assert_eq!(n, 0),
            Err(e) => panic!("{e:?}"),
        }
        let _ = fs::remove_dir_all(&root);
    }
}
