// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::geometry::cell::{RegionToken, SurfaceToken};
use crate::geometry::geometry::Geometry;
use crate::geometry::position::{Direction, Position};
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
    assert_eq!(model.materials[0].sab, [("c_H_in_H2O".to_string(), 1.0)]);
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

/// A written geometry reads back to the same material everywhere: rect and hex
/// lattices, a union inside an intersection, a complement and a translation.
#[test]
fn a_written_geometry_reads_back_the_same() {
    let tiles = alloc::vec!["2"; 7 * 2].join(" ").replacen('2', "3", 3);
    let deck = alloc::format!(
        "<geometry>\
         <surface id=\"1\" type=\"z-cylinder\" coeffs=\"0 0 6\" boundary=\"vacuum\"/>\
         <surface id=\"2\" type=\"z-plane\" coeffs=\"-4\" boundary=\"vacuum\"/>\
         <surface id=\"3\" type=\"z-plane\" coeffs=\"4\" boundary=\"vacuum\"/>\
         <surface id=\"4\" type=\"sphere\" coeffs=\"0 0 0 0.4\"/>\
         <surface id=\"5\" type=\"z-plane\" coeffs=\"0\"/>\
         <surface id=\"6\" type=\"x-plane\" coeffs=\"0\"/>\
         <cell id=\"1\" region=\"-1 2 -3 (5 | -6) \" fill=\"10\"/>\
         <cell id=\"2\" region=\"-1 2 -3 ~(5 | -6) 6\" fill=\"11\" translation=\"0.1 0.2 0\"/>\
         <cell id=\"7\" region=\"-1 2 -3 ~(5 | -6) -6\" fill=\"11\" translation=\"0.3 0 0.1\"/>\
         <cell id=\"3\" universe=\"2\" region=\"-4\" material=\"1\"/>\
         <cell id=\"4\" universe=\"2\" region=\"4\" material=\"2\"/>\
         <cell id=\"5\" universe=\"3\" material=\"2\"/>\
         <cell id=\"6\" universe=\"4\" material=\"1\"/>\
         <hex_lattice id=\"10\" n_rings=\"2\" n_axial=\"2\"><center>0 0 0</center>\
         <pitch>2 3</pitch><outer>4</outer><universes>{tiles}</universes></hex_lattice>\
         <lattice id=\"11\"><dimension>2 3</dimension><lower_left>-2 -3</lower_left>\
         <pitch>2 2</pitch><outer>4</outer><universes>2 3 3 2 2 2</universes></lattice>\
         </geometry>"
    );
    let first = match read(MATERIALS, &deck, SETTINGS) {
        Ok(model) => model.geometry.geometry,
        Err(e) => panic!("the deck is valid: {e}"),
    };
    let (written, materials) = match write_geometry(&first) {
        Ok(written) => written,
        Err(e) => panic!("writable: {e}"),
    };
    assert_eq!(materials.into_iter().collect::<alloc::vec::Vec<_>>(), [0, 1]);
    let second = match read(MATERIALS, &written, SETTINGS) {
        Ok(model) => model.geometry.geometry,
        Err(e) => panic!("its own output is valid: {e}\n{written}"),
    };
    let u = Direction { u: 0.48, v: 0.6, w: 0.64 };
    let mut found = [0usize; 2];
    let mut seed = 7u64;
    for _ in 0..20_000 {
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let r = Position::new(14.0 * next() - 7.0, 14.0 * next() - 7.0, 10.0 * next() - 5.0);
        let at = |g: &Geometry| {
            g.locate(r, u, SurfaceToken::NONE).and_then(|path| path.material)
        };
        let (a, b) = (at(&first), at(&second));
        assert_eq!(a, b, "at {r:?}");
        if let Some(m) = a {
            found[m] += 1;
        }
    }
    assert!(found[0] > 0 && found[1] > 0, "both materials sampled: {found:?}");
    // Lattice 11 is filled twice, so it sits behind a wrapper universe.
    assert!(written.contains("universe=\"900000\""), "{written}");
}

/// OpenMC v0.16.0 misreads `~(a | b c)` (gh:#2231), so the writer must not
/// emit `~`; the region written instead must hold the same points.
#[test]
fn a_complement_is_written_out_and_keeps_the_same_points() {
    let geometry = "<geometry>\
        <cell id=\"1\" material=\"1\" universe=\"0\" region=\"-4 ~(-1 | 2 -3)\"/>\
        <surface id=\"1\" type=\"z-cylinder\" coeffs=\"6 0 1\"/>\
        <surface id=\"2\" type=\"x-plane\" coeffs=\"2\"/>\
        <surface id=\"3\" type=\"x-plane\" coeffs=\"4\"/>\
        <surface id=\"4\" type=\"sphere\" coeffs=\"0 0 0 10\" boundary=\"vacuum\"/>\
        </geometry>";
    let first = match read(MATERIALS, geometry, SETTINGS) {
        Ok(model) => model.geometry.geometry,
        Err(e) => panic!("the deck is valid: {e}"),
    };
    let written = match write_geometry(&first) {
        Ok((written, _)) => written,
        Err(e) => panic!("writes: {e}"),
    };
    assert!(!written.contains('~'), "{written}");
    let again = match read(MATERIALS, &written, SETTINGS) {
        Ok(model) => model.geometry.geometry,
        Err(e) => panic!("reads back: {e}\n{written}"),
    };
    let u = Direction { u: 0.48, v: 0.6, w: 0.64 };
    for (x, inside) in [(0.0, true), (6.0, false), (3.0, false), (8.0, true)] {
        for g in [&first, &again] {
            let found = g.locate(Position::new(x, 0.0, 0.0), u, SurfaceToken::NONE).is_some();
            assert_eq!(found, inside, "x = {x}");
        }
    }
}

/// `orientation="x"` follows `HexLattice::fill_lattice_x` (`src/lattice.cpp`):
/// the top row is read first, left to right. `<sab fraction>` is kept.
#[test]
fn an_x_hex_lattice_and_an_sab_fraction_are_read() {
    let materials = MATERIALS.replace(r#"<sab name="c_H_in_H2O"/>"#, r#"<sab name="c_H_in_H2O" fraction="0.25"/>"#);
    // Seven universes of one unbounded cell each, cell ids 11 to 17.
    let mut cells = alloc::string::String::from(r#"<geometry><cell id="1" region="-1" fill="100"/><surface id="1" type="sphere" coeffs="0 0 0 3" boundary="vacuum"/>"#);
    for i in 1..=7 {
        cells.push_str(&alloc::format!(r#"<cell id="{}" universe="{i}" material="1"/>"#, i + 10));
    }
    cells.push_str(r#"<hex_lattice id="100" n_rings="2" orientation="x"><pitch>1</pitch><center>0 0</center><universes>1 2 3 4 5 6 7</universes></hex_lattice></geometry>"#);
    let model = match read(&materials, &cells, SETTINGS) {
        Ok(model) => model,
        Err(e) => panic!("the deck is valid: {e}"),
    };
    assert_eq!(model.materials[0].sab, [("c_H_in_H2O".to_string(), 0.25)]);
    let geometry = &model.geometry.geometry;
    let up = 3.0_f64.sqrt() / 2.0;
    // Tile centres in the drawn order: two above, three across, two below.
    let centres = [(-0.5, up), (0.5, up), (-1.0, 0.0), (0.0, 0.0), (1.0, 0.0), (-0.5, -up), (0.5, -up)];
    let ids: alloc::vec::Vec<i32> = centres
        .iter()
        .map(|&(x, y)| {
            let u = Direction { u: 0.48, v: 0.6, w: 0.64 };
            match geometry.locate(Position::new(x, y, 0.0), u, SurfaceToken::NONE) {
                Some(path) => path.levels.last().map_or(0, |level| geometry.cells[level.cell].id),
                None => 0,
            }
        })
        .collect();
    assert_eq!(ids, [11, 12, 13, 14, 15, 16, 17]);
}
