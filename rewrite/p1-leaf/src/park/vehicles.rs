use serde::Serialize;

use super::cursor::Cursor;
use super::error::{ParkError, Result};

const ENTITY_KINDS: [&str; 13] = [
    "vehicle",
    "guest",
    "staff",
    "litter",
    "steamParticle",
    "moneyEffect",
    "crashedVehicleParticle",
    "explosionCloud",
    "crashSplash",
    "explosionFlare",
    "jumpingFountain",
    "balloon",
    "duck",
];
const STRIDES: std::ops::Range<u64> = 64..1024;
const FIELDS: usize = 16;

/// Tile x, tile y, height, ride, velocity, orientation.
#[derive(Serialize, Debug, PartialEq)]
pub struct Vehicle(pub i32, pub i32, pub i32, pub i32, pub i32, pub i32);

/// The first entity group's kind name and entry count.
pub fn first_group(cursor: &mut Cursor<'_>) -> Result<(&'static str, u32)> {
    let kind = cursor.u32()?;
    let name = ENTITY_KINDS.get(kind as usize).ok_or(ParkError::UnknownEntityType(kind))?;
    Ok((name, cursor.u32()?))
}

fn word(data: &[u8], at: u64) -> Option<u32> {
    let at = usize::try_from(at).ok()?;
    let bytes: [u8; 4] = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// The record length is not stored: it is the one at which every record repeats its index as its
/// id and a 1 follows the last record.
fn find_stride(data: &[u8], count: u64) -> Option<u64> {
    STRIDES.clone().find(|&stride| {
        let end = count * stride;
        word(data, end) == Some(1)
            && (0..count).all(|k| word(data, k * stride) == word(data, k * stride + 4))
    })
}

pub fn parse(mut cursor: Cursor<'_>) -> Result<Vec<Vehicle>> {
    let kind = cursor.u32()?;
    let count = u64::from(cursor.u32()?);
    if kind != 0 || count == 0 {
        return Ok(Vec::new());
    }
    let data = cursor.rest();
    let Some(stride) = find_stride(data, count) else {
        return Ok(Vec::new());
    };
    (0..count)
        .map(|k| {
            let mut f = [0i32; FIELDS];
            for (i, slot) in f.iter_mut().enumerate() {
                *slot = word(data, k * stride + 4 * i as u64).ok_or(ParkError::Truncated)? as i32;
            }
            Ok(Vehicle(f[3].div_euclid(32), f[4].div_euclid(32), f[5], f[15], f[13], f[8]))
        })
        .collect()
}
