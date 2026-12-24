// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::geometry::cell::RegionToken;
use crate::geometry::surface::BoundaryType;

const MATERIALS: &str = r#"<?xml version="1.0"?>
<materials>
  <!-- a comment with a <tag> in it -->
  <material id="1" name="water">
    <density units="g/cm3" value="1.0"/>
    <nuclide name="H1" ao="2.0"/>
    <nuclide name="O16" ao="1.0"/>
    <sab name="c_H_in_H2O"/>
  </material>
  <material id="2">
    <density units="sum"/>
    <nuclide name="C0" ao="0.08"/>
    <nuclide name="U235" ao="1.0e-4"/>
  </material>
</materials>"#;

const GEOMETRY: &str = r#"<geometry>
  <cell id="1" region="-1" material="2"/>
  <cell id="2" region="(1 | ~-1) 2 -3" material="1" universe="0"/>
  <surface id="1" type="z-cylinder" coeffs="0 0 0.4"/>
  <surface id="2" type="x-plane" coeffs="-1" boundary="periodic"/>
  <surface id="3" type="x-plane" coeffs="1" boundary="periodic"/>
</geometry>"#;

const SETTINGS: &str = r#"<settings>
  <run_mode>eigenvalue</run_mode>
  <particles>100</particles><batches>10</batches><inactive>5</inactive>
  <source><space type="box"><parameters>-1 -1 -1 1 1 1</parameters></space></source>
</settings>"#;

fn awr(name: &str) -> Option<f64> {
    match name {
        "H1" => Some(0.999167),
        "O16" => Some(15.8575),
        _ => None,
    }
}

#[test]
fn a_small_deck_reads_as_openmc_reads_it() {
    let model = match read(MATERIALS, GEOMETRY, SETTINGS) {
        Ok(model) => model,
        Err(e) => panic!("the deck is valid: {e}"),
    };
    assert_eq!(model.settings.particles, 100);
    assert_eq!(model.materials[0].sab, ["c_H_in_H2O"]);
    let surfaces = &model.geometry.geometry.surfaces;
    assert_eq!(surfaces[1].bc(), BoundaryType::PeriodicWith(2));
    assert_eq!(surfaces[2].bc(), BoundaryType::PeriodicWith(1));
    // (1 | ~-1) 2 -3  in postfix: 1, -1, ~, |, 2, &, -3, &
    let region = &model.geometry.geometry.cells[1].region;
    let shape: alloc::vec::Vec<char> = region
        .iter()
        .map(|t| match t {
            RegionToken::HalfSpace { .. } => 'h',
            RegionToken::Intersection => '&',
            RegionToken::Union => '|',
            RegionToken::Complement => '~',
        })
        .collect();
    assert_eq!(shape.iter().collect::<alloc::string::String>(), "hh~|h&h&");

    // Water at 1 g/cm3: n = rho N_A / (m_n * mean awr), split 2:1.
    let water = match model.materials[0].atom_densities(awr) {
        Ok(densities) => densities,
        Err(e) => panic!("both weights are given: {e}"),
    };
    let mean = (2.0 * 0.999167 + 15.8575) / 3.0;
    let n = 0.602214076 / 1.00866491595 / mean;
    assert!((water[0].1 - n * 2.0 / 3.0).abs() < 1e-15);
    assert!((water[1].1 - n / 3.0).abs() < 1e-15);
}

#[test]
fn natural_carbon_splits_to_the_end_of_the_material() {
    let mut card = match read(MATERIALS, GEOMETRY, SETTINGS) {
        Ok(model) => model.materials[1].clone(),
        Err(e) => panic!("the deck is valid: {e}"),
    };
    card.split_natural_carbon();
    let names: alloc::vec::Vec<&str> = card.nuclides.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["U235", "C12", "C13"]);
}

#[test]
fn what_the_reader_does_not_implement_is_an_error() {
    let settings = SETTINGS.replace("</settings>", "<survival_biasing>true</survival_biasing></settings>");
    match read(MATERIALS, GEOMETRY, &settings) {
        Err(XmlError::Unsupported(what)) => assert!(what.contains("survival_biasing"), "{what}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
    let geometry = GEOMETRY.replace("material=\"2\"", "material=\"2\" rotation=\"0 0 90\"");
    assert!(matches!(read(MATERIALS, &geometry, SETTINGS), Err(XmlError::Unsupported(_))));
    assert!(matches!(read(MATERIALS, "<geometry><cell>", SETTINGS), Err(XmlError::Syntax(_))));
}

#[test]
fn the_older_eigenvalue_block_gives_the_counts_and_the_run_mode() {
    let settings = "<settings><eigenvalue><batches>7</batches><inactive>2</inactive>\
                    <particles>30</particles></eigenvalue></settings>";
    match read(MATERIALS, GEOMETRY, settings) {
        Ok(model) => {
            let s = model.settings;
            assert_eq!((s.batches, s.inactive, s.particles), (7, 2, 30));
            assert_eq!(s.run_mode, RunMode::Eigenvalue);
        }
        Err(e) => panic!("the deck is valid: {e}"),
    }
}

/// A 3-ring `y` hex lattice whose tiles are numbered in the drawn order lands
/// where OpenMC's `fill_lattice_y` puts them: the same array as the ring
/// constructor gives from the Python ring order.
#[test]
fn a_hex_lattice_is_filled_as_openmc_fills_it() {
    use crate::geometry::lattice::{HexLattice, HexOrientation, Lattice};
    use crate::geometry::position::Position;
    // Universe 10 + k marks ring-order position k; the drawn rows of a 3-ring
    // `y` lattice (`openmc/lattice.py`, `_repr_axial_slice_y`) list the ring
    // positions below.
    let outer_ring = |i: usize| 10 + i;
    let inner_ring = |i: usize| 22 + i;
    let centre = 28;
    let drawn = [
        outer_ring(0),
        outer_ring(11), outer_ring(1),
        outer_ring(10), inner_ring(0), outer_ring(2),
        inner_ring(5), inner_ring(1),
        outer_ring(9), centre, outer_ring(3),
        inner_ring(4), inner_ring(2),
        outer_ring(8), inner_ring(3), outer_ring(4),
        outer_ring(7), outer_ring(5),
        outer_ring(6),
    ];
    let words: alloc::vec::Vec<alloc::string::String> =
        drawn.iter().map(|u| alloc::format!("{u}")).collect();
    let mut geometry = alloc::string::String::from(
        "<geometry><surface id=\"1\" type=\"sphere\" coeffs=\"0 0 0 50\" boundary=\"vacuum\"/>",
    );
    geometry.push_str("<cell id=\"1\" universe=\"0\" region=\"-1\" fill=\"3\"/>");
    for u in 10..29 {
        geometry.push_str(&alloc::format!(
            "<cell id=\"{u}\" universe=\"{u}\" material=\"void\"/>"
        ));
    }
    geometry.push_str(&alloc::format!(
        "<hex_lattice id=\"3\" n_rings=\"3\"><center>0 0</center><pitch>1</pitch>\
         <universes>{}</universes></hex_lattice></geometry>",
        words.join(" ")
    ));
    let model = match read(MATERIALS, &geometry, SETTINGS) {
        Ok(model) => model,
        Err(e) => panic!("the deck is valid: {e}"),
    };
    let geometry = model.geometry.geometry;
    let Lattice::Hex(read_in) = &geometry.lattices[0] else {
        panic!("a hex lattice");
    };
    let index = |id: usize| geometry.universes.iter().position(|u| u.id == id as i32);
    let ring = |from: usize, n: usize| -> alloc::vec::Vec<usize> {
        (from..from + n).filter_map(index).collect()
    };
    let rings = [ring(10, 12), ring(22, 6), ring(28, 1)];
    let built =
        HexLattice::from_rings(3, HexOrientation::Y, Position::ZERO, 1.0, &rings, None);
    assert_eq!(read_in.universes, built.universes);
}

/// The settings OpenMC's Python writes for the Seker bed.
#[test]
fn resonance_scattering_and_the_rejection_fraction_are_read() {
    let settings = SETTINGS.replace(
        "</settings>",
        "<source_rejection_fraction>1e-05</source_rejection_fraction>\
         <resonance_scattering><enable>true</enable><method>rvs</method></resonance_scattering>\
         </settings>",
    );
    for (text, on) in [(SETTINGS.into(), false), (settings, true)] {
        let text: alloc::string::String = text;
        match read(MATERIALS, GEOMETRY, &text) {
            Ok(model) => assert_eq!(model.settings.resonance_scattering, on),
            Err(e) => panic!("the deck is valid: {e}"),
        }
    }
}
