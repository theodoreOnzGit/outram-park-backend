use std::path::Path;

use outram_mc_libs::{material::material::*, model::NuclearData};
/// to run this 
///
/// ```
/// cargo watch -x "test --release --test human_coded_godiva -- --nocapture"
/// ```
///
/// note that the human_coded_godiva test entry is in the outram_mc_libs 
/// Cargo.toml
#[test]
pub fn godiva_1(){
    // load endf library 

    let endf_data_result = NuclearData::from_folder(
        Path::new("/home/teddy0/Documents/research/ENDF-B-VIII.0/")
    );

    // exit silently on bad path
    let endf_data: NuclearData = match endf_data_result {
        Ok(nuclear_data) => nuclear_data,
        Err(_) => {

            println!("load the proper endf libraries in ur path!");
            return;

        },
    };
    endf_data.print_summary();
    println!("nuclear data loaded!");

    // now materials,

    let material = godiva_material();

    dbg!(&material);


}


/// Godiva atom densities (HEU-MET-FAST-001), atoms/barn-cm.
fn godiva_material() -> Material {

    // probably want a constructor here or something
    Material {
        id: 1,
        name: "Godiva HEU".into(),
        temperature_kelvin: 293.6,
        components: vec![
            NuclideComponent {
                nuclide_idx: 0,
                atom_density: 4.9184e-4,
            }, // U-234
            NuclideComponent {
                nuclide_idx: 1,
                atom_density: 4.4994e-2,
            }, // U-235
            NuclideComponent {
                nuclide_idx: 2,
                atom_density: 2.4984e-3,
            }, // U-238
        ],
    }
}
