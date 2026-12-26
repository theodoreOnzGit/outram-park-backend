// SPDX-License-Identifier: AGPL-3.0-only
//
// `jenkins_lookup3` is copied from `hdf5-pure` 0.20.1, `src/checksum.rs`
// (MIT, Stephen Berry and contributors), which keeps it private; the notice
// is in this crate's NOTICE. The algorithm is Bob Jenkins' public-domain
// `lookup3.c`.

//! **`2 x N` integer attributes**, which OpenMC uses for the incident-energy
//! interpolation of `continuous`, `correlated` and `kalbach-mann`
//! (`np.vstack((breakpoints, interpolation))`) and `hdf5-pure`'s `AttrValue`
//! cannot express (gh:#2234).
//!
//! [`two_row_attr`] gives a one-row placeholder with one spare element, set as
//! any other attribute; [`finish`] serialises the file, rewrites each
//! placeholder as `2 x N` in place (the spare element's 8 bytes are what the
//! second dimension needs) and recomputes that object header's checksum. No
//! size or address changes.
//!
//! This relies on `hdf5-pure` keeping the attribute in a compact version-2
//! object header. Where it does not (dense storage), no header matches and the
//! file is refused, never written half reshaped.
//!
//! **Verification.** *Methodology:* the elements are read back with
//! `hdf5-pure` (tests below), and the shape and dtype with the HDF5 C library
//! (h5py) on a file `write_nuclide` produced; the reference is OpenMC's own
//! layout, shape `(2, NR)`, `int64`. *Results (2026-12-26, h5py 3.16.0):*
//! shape `(2, 1)`, dtype `int64`, values `[[2], [2]]` as written. For 1, 3
//! and 40 columns (shape `(2, N)`, every element equal) the h5py run was on
//! this algorithm before it was moved here; not re-run since.

use crate::NjoyError;
use hdf5_pure::{AttrValue, FileBuilder};

/// The spare element that marks a placeholder.
const MARKER: i64 = 0x4f50_5f32_524f_5753;

/// The value to pass to `set_attr` for the `2 x N` attribute whose rows are
/// `first` and `second`. The file must then be serialised with [`finish`].
///
/// # Errors
/// The rows differ in length.
pub fn two_row_attr(first: &[i64], second: &[i64]) -> Result<AttrValue, NjoyError> {
    if first.len() != second.len() {
        return Err(NjoyError::Hdf5(format!(
            "a two-row attribute needs equal rows, got {} and {}",
            first.len(),
            second.len()
        )));
    }
    let mut all = Vec::with_capacity(2 * first.len() + 1);
    all.extend_from_slice(first);
    all.extend_from_slice(second);
    all.push(MARKER);
    Ok(AttrValue::I64Array(all))
}

/// Serialise `builder` and reshape its two-row attributes.
///
/// # Errors
/// `hdf5-pure` fails to serialise, or a placeholder could not be reshaped.
pub fn finish(builder: FileBuilder) -> Result<Vec<u8>, NjoyError> {
    let mut bytes = match builder.finish() {
        Ok(bytes) => bytes,
        Err(e) => return Err(NjoyError::Hdf5(e.to_string())),
    };
    let mut at = 0;
    while at + 4 <= bytes.len() {
        if bytes.get(at..at + 4) == Some(b"OHDR".as_slice()) {
            // `None` is a byte run that only looks like a header.
            let _ = reshape_header(&mut bytes, at);
        }
        at += 1;
    }
    let marker = MARKER.to_le_bytes();
    if bytes.windows(marker.len()).any(|w| w == marker) {
        return Err(NjoyError::Hdf5(
            "a two-row attribute is not in a compact version-2 object header".into(),
        ));
    }
    Ok(bytes)
}

/// A little-endian unsigned integer of `width` bytes at `at`.
fn uint(bytes: &[u8], at: usize, width: usize) -> Option<usize> {
    let mut value = 0usize;
    for (i, &b) in bytes.get(at..at.checked_add(width)?)?.iter().enumerate() {
        value |= usize::from(b).checked_shl(8 * u32::try_from(i).ok()?)?;
    }
    Some(value)
}

/// Reshape the placeholders of the version-2 object header at `start`. `None`
/// if the bytes there are not a whole, checksummed header.
fn reshape_header(bytes: &mut [u8], start: usize) -> Option<usize> {
    if *bytes.get(start + 4)? != 2 {
        return None;
    }
    let flags = *bytes.get(start + 5)?;
    let mut at = start + 6;
    if flags & 0x20 != 0 {
        at += 16; // access, modification, change and birth times
    }
    if flags & 0x10 != 0 {
        at += 4; // attribute phase-change values
    }
    let width = 1usize << (flags & 0x03);
    let size = uint(bytes, at, width)?;
    at += width;
    let end = at.checked_add(size)?;
    let stored = u32::try_from(uint(bytes, end, 4)?).ok()?;
    if jenkins_lookup3(bytes.get(start..end)?) != stored {
        return None;
    }
    let tracked = if flags & 0x04 != 0 { 2 } else { 0 };
    let mut reshaped = 0;
    while at + 4 + tracked <= end {
        let kind = *bytes.get(at)?;
        let length = uint(bytes, at + 1, 2)?;
        let body = at + 4 + tracked;
        if kind == 0x0c && reshape_attribute(bytes.get_mut(body..body.checked_add(length)?)?).is_some() {
            reshaped += 1;
        }
        at = body + length;
    }
    if reshaped > 0 {
        let sum = jenkins_lookup3(bytes.get(start..end)?);
        bytes.get_mut(end..end + 4)?.copy_from_slice(&sum.to_le_bytes());
    }
    Some(reshaped)
}

/// Turn one attribute message body from a placeholder into `2 x N`, keeping
/// its length. `None` if it is not a placeholder.
fn reshape_attribute(body: &mut [u8]) -> Option<()> {
    let version = *body.first()?;
    let header = match version {
        2 => 8,
        3 => 9, // one more byte: the name's character set
        _ => return None,
    };
    let name = uint(body, 2, 2)?;
    let datatype = uint(body, 4, 2)?;
    let space = uint(body, 6, 2)?;
    let space_at = header + name + datatype;
    let data_at = space_at + space;
    // Version 2 dataspace, rank 1, no maximum dimensions, 8-byte lengths.
    if body.get(space_at..space_at + 4)? != [2, 1, 0, 1] || space != 12 {
        return None;
    }
    let elements = uint(body, space_at + 4, 8)?;
    if elements % 2 != 1 || body.len() != data_at.checked_add(elements.checked_mul(8)?)? {
        return None;
    }
    if body.get(body.len() - 8..)? != MARKER.to_le_bytes() {
        return None;
    }
    let columns = u64::try_from(elements / 2).ok()?;
    // Move the data up by the 8 bytes the second dimension takes.
    body.copy_within(data_at..body.len() - 8, data_at + 8);
    body.get_mut(space_at + 1..space_at + 2)?.copy_from_slice(&[2]);
    body.get_mut(space_at + 4..space_at + 12)?.copy_from_slice(&2u64.to_le_bytes());
    body.get_mut(space_at + 12..space_at + 20)?.copy_from_slice(&columns.to_le_bytes());
    body.get_mut(6..8)?.copy_from_slice(&20u16.to_le_bytes());
    Some(())
}

pub fn jenkins_lookup3(data: &[u8]) -> u32 {
    hashlittle(data, 0)
}

fn rot(x: u32, k: u32) -> u32 {
    x.rotate_left(k)
}

fn mix(a: &mut u32, b: &mut u32, c: &mut u32) {
    *a = a.wrapping_sub(*c);
    *a ^= rot(*c, 4);
    *c = c.wrapping_add(*b);
    *b = b.wrapping_sub(*a);
    *b ^= rot(*a, 6);
    *a = a.wrapping_add(*c);
    *c = c.wrapping_sub(*b);
    *c ^= rot(*b, 8);
    *b = b.wrapping_add(*a);
    *a = a.wrapping_sub(*c);
    *a ^= rot(*c, 16);
    *c = c.wrapping_add(*b);
    *b = b.wrapping_sub(*a);
    *b ^= rot(*a, 19);
    *a = a.wrapping_add(*c);
    *c = c.wrapping_sub(*b);
    *c ^= rot(*b, 4);
    *b = b.wrapping_add(*a);
}

fn final_mix(a: &mut u32, b: &mut u32, c: &mut u32) {
    *c ^= *b;
    *c = c.wrapping_sub(rot(*b, 14));
    *a ^= *c;
    *a = a.wrapping_sub(rot(*c, 11));
    *b ^= *a;
    *b = b.wrapping_sub(rot(*a, 25));
    *c ^= *b;
    *c = c.wrapping_sub(rot(*b, 16));
    *a ^= *c;
    *a = a.wrapping_sub(rot(*c, 4));
    *b ^= *a;
    *b = b.wrapping_sub(rot(*a, 14));
    *c ^= *b;
    *c = c.wrapping_sub(rot(*b, 24));
}

fn read_u32_le(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}

fn hashlittle(data: &[u8], initval: u32) -> u32 {
    let length = data.len();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "lookup3 seeds the mix with length mod 2^32 by definition; matching the \
                  reference (uint32_t) cast keeps checksums identical to the HDF5 C library"
    )]
    let mut a: u32 = 0xdeadbeefu32
        .wrapping_add(length as u32)
        .wrapping_add(initval);
    let mut b: u32 = a;
    let mut c: u32 = a;

    let mut offset = 0;
    let mut remaining = length;

    // Process 12-byte blocks
    while remaining > 12 {
        a = a.wrapping_add(read_u32_le(data, offset));
        b = b.wrapping_add(read_u32_le(data, offset + 4));
        c = c.wrapping_add(read_u32_le(data, offset + 8));
        mix(&mut a, &mut b, &mut c);
        offset += 12;
        remaining -= 12;
    }

    // Handle the last few bytes (switch fall-through pattern)
    let tail = &data[offset..];
    // Using the little-endian byte reading approach from hashlittle
    match remaining {
        12 => {
            a = a.wrapping_add(read_u32_le(tail, 0));
            b = b.wrapping_add(read_u32_le(tail, 4));
            c = c.wrapping_add(read_u32_le(tail, 8));
        }
        11 => {
            c = c.wrapping_add((tail[10] as u32) << 16);
            c = c.wrapping_add((tail[9] as u32) << 8);
            c = c.wrapping_add(tail[8] as u32);
            b = b.wrapping_add(read_u32_le(tail, 4));
            a = a.wrapping_add(read_u32_le(tail, 0));
        }
        10 => {
            c = c.wrapping_add((tail[9] as u32) << 8);
            c = c.wrapping_add(tail[8] as u32);
            b = b.wrapping_add(read_u32_le(tail, 4));
            a = a.wrapping_add(read_u32_le(tail, 0));
        }
        9 => {
            c = c.wrapping_add(tail[8] as u32);
            b = b.wrapping_add(read_u32_le(tail, 4));
            a = a.wrapping_add(read_u32_le(tail, 0));
        }
        8 => {
            b = b.wrapping_add(read_u32_le(tail, 4));
            a = a.wrapping_add(read_u32_le(tail, 0));
        }
        7 => {
            b = b.wrapping_add((tail[6] as u32) << 16);
            b = b.wrapping_add((tail[5] as u32) << 8);
            b = b.wrapping_add(tail[4] as u32);
            a = a.wrapping_add(read_u32_le(tail, 0));
        }
        6 => {
            b = b.wrapping_add((tail[5] as u32) << 8);
            b = b.wrapping_add(tail[4] as u32);
            a = a.wrapping_add(read_u32_le(tail, 0));
        }
        5 => {
            b = b.wrapping_add(tail[4] as u32);
            a = a.wrapping_add(read_u32_le(tail, 0));
        }
        4 => {
            a = a.wrapping_add(read_u32_le(tail, 0));
        }
        3 => {
            a = a.wrapping_add((tail[2] as u32) << 16);
            a = a.wrapping_add((tail[1] as u32) << 8);
            a = a.wrapping_add(tail[0] as u32);
        }
        2 => {
            a = a.wrapping_add((tail[1] as u32) << 8);
            a = a.wrapping_add(tail[0] as u32);
        }
        1 => {
            a = a.wrapping_add(tail[0] as u32);
        }
        0 => return c,
        _ => unreachable!(),
    }

    final_mix(&mut a, &mut b, &mut c);
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use hdf5_pure::File;

    #[test]
    fn two_row_attributes_read_back() {
        let mut builder = FileBuilder::new();
        let mut group = builder.create_group("g");
        for (name, n) in [("one", 1i64), ("three", 3), ("forty", 40)] {
            let first: Vec<i64> = (0..n).map(|i| i * 7 + 2).collect();
            let second: Vec<i64> = (0..n).map(|i| 1 + i % 5).collect();
            let dataset = group.create_dataset(name);
            dataset.with_f64_data(&[1.0, 2.0, 3.0]);
            dataset.set_attr("interpolation", two_row_attr(&first, &second).unwrap());
            dataset.set_attr("type", AttrValue::AsciiString("continuous".into()));
        }
        builder.add_group(group.finish());
        let file = File::from_bytes(finish(builder).unwrap()).unwrap();
        for (name, n) in [("one", 1i64), ("three", 3), ("forty", 40)] {
            let dataset = file.dataset(&format!("g/{name}")).unwrap();
            let want: Vec<i64> = (0..n).map(|i| i * 7 + 2).chain((0..n).map(|i| 1 + i % 5)).collect();
            assert_eq!(dataset.attrs().unwrap().get("interpolation"), Some(&AttrValue::I64Array(want)), "{name}");
            assert_eq!(dataset.read_f64().unwrap(), [1.0, 2.0, 3.0]);
        }
    }

    #[test]
    fn unequal_rows_are_refused() {
        assert!(two_row_attr(&[1, 2], &[1]).is_err());
    }
}
