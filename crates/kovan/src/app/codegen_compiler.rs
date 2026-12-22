//! Asking the compiler which functions a crate has (gh:#2181).
//!
//! The parser cannot see a function a macro writes; the compiler's MIR lists
//! it. The reader is kovan's own ([`crate::commands::mir_calls`]), which
//! first checks on a built-in crate that it understands this toolchain's
//! format, and refuses otherwise.
//!
//! Blocking (it compiles the crate): call from a worker thread.

use std::path::Path;
use std::process::Command;

use kovan_codegen::project::discovery::{discover_symbols, only_in_compiler};

use crate::commands::mir_calls::canary;

/// The library functions of the crate at `root` that only the compiler sees,
/// by the name or path rustc gives them. `files` are its sources, `(module, text)`.
pub fn compiler_only_functions(root: &Path, files: &[(String, String)]) -> Result<Vec<String>, String> {
    let adapter = match canary(root) {
        Ok((adapter, _)) => adapter,
        Err(e) => return Err(format!("The compiler's format was not recognised, so only the parser's list is shown: {e}")),
    };
    let target = root.join("target").join("kovan-codegen-mir");
    let mir = target.join("lib.mir");
    let emit = format!("--emit=mir={}", mir.display());
    let run = Command::new("cargo").args(["rustc", "--release", "--lib", "--target-dir"]).arg(&target).arg("--").arg(&emit).current_dir(root).output();
    match run {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            let text = String::from_utf8_lossy(&o.stderr);
            let line = text.lines().find(|l| l.starts_with("error")).unwrap_or("cargo failed");
            return Err(format!("The crate did not compile: {line}"));
        }
        Err(e) => return Err(format!("cannot run cargo: {e}")),
    }
    let text = match std::fs::read_to_string(&mir) {
        Ok(t) => t,
        Err(e) => return Err(format!("{}: {e}", mir.display())),
    };
    let headers: Vec<String> = adapter.parse(&text).into_iter().map(|f| f.header).collect();
    let parsed: Vec<_> = files.iter().filter_map(|(module, text)| discover_symbols(module, text).ok()).collect();
    Ok(only_in_compiler(&headers, &parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compiler_finds_a_macro_generated_function() {
        let dir = match tempfile::tempdir() {
            Ok(d) => d,
            Err(e) => panic!("{e}"),
        };
        let lib = "macro_rules! make { ($n:ident) => { pub fn $n() -> u8 { 1 } }; }\nmake!(hidden);\npub mod a { make!(deep); pub fn written() {} }\npub struct S;\nimpl S { pub fn method(&self) {} }\n";
        let write = |p: &str, t: &str| {
            let at = dir.path().join(p);
            match std::fs::create_dir_all(at.parent().unwrap_or(dir.path())).and_then(|()| std::fs::write(&at, t)) {
                Ok(()) => {}
                Err(e) => panic!("{e}"),
            }
        };
        write("Cargo.toml", "[package]\nname = \"made\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n");
        write("src/lib.rs", lib);
        let found = match compiler_only_functions(dir.path(), &[("crate".to_string(), lib.to_string())]) {
            Ok(f) => f,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(found, ["deep", "hidden"]);
    }
}
