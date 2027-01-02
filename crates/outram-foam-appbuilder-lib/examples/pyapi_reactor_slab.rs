// SPDX-License-Identifier: AGPL-3.0-only

//! Write the `pyapi` 1-D reactor slab as a GeN-Foam case (gh:#2262), or with no
//! argument run it in memory and print the final `keff` (gh:#2264). Research,
//! education and V&V only.
//!
//! ```text
//! cargo run --release -p outram-foam-appbuilder-lib --example pyapi_reactor_slab -- <case dir>
//! ```

#[cfg(feature = "std")]
fn main() {
    use outram_foam_appbuilder_lib::pyapi::GeNFoamDiffusionModel;
    let model = GeNFoamDiffusionModel::reactor_slab_1d();
    match std::env::args().nth(1) {
        Some(dir) => {
            if let Err(e) = model.export_to_case(&dir) {
                eprintln!("export failed: {e}");
                std::process::exit(1);
            }
            println!("wrote {dir}");
        }
        None => match model.run() {
            Ok(r) => println!("{} steps, keff {:?}", r.history.len(), r.history.last().map(|h| h.step.k_eff)),
            Err(e) => {
                eprintln!("run failed: {e}");
                std::process::exit(1);
            }
        },
    }
}

#[cfg(not(feature = "std"))]
fn main() {}
