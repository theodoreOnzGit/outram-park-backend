// SPDX-License-Identifier: AGPL-3.0-only

//! Write the `pyapi` lid-driven cavity as an OpenFOAM case (gh:#2262), or with
//! no argument run it in memory and print the final centre velocity (gh:#2264).
//! Research, education and V&V only.
//!
//! ```text
//! cargo run --release -p outram-foam-appbuilder-lib --example pyapi_cavity -- <case dir>
//! ```

#[cfg(feature = "std")]
fn main() {
    use outram_foam_appbuilder_lib::pyapi::PimpleFoamModel;
    let model = PimpleFoamModel::lid_driven_cavity();
    match std::env::args().nth(1) {
        Some(dir) => {
            if let Err(e) = model.export_to_case(&dir) {
                eprintln!("export failed: {e}");
                std::process::exit(1);
            }
            println!("wrote {dir}");
        }
        None => match model.run() {
            Ok(solver) => println!("U at cell 210 = {:?}", solver.u.internal.iter().nth(210)),
            Err(e) => {
                eprintln!("run failed: {e}");
                std::process::exit(1);
            }
        },
    }
}

#[cfg(not(feature = "std"))]
fn main() {}
