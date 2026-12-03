use outram_mc_libs::material::material::*;
#[test]
fn godiva_1(){
    println!("hello world from godiva");

    let material = godiva_material();

    dbg!(&material);

}


/// Godiva atom densities (HEU-MET-FAST-001), atoms/barn-cm.
fn godiva_material() -> Material {

    // probably want a constructor here or something
    Material {
        id: 1,
        name: "Godiva HEU".into(),
        temperature: 293.6,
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
