use serde::Serialize;

use super::cursor::Cursor;
use super::error::Result;

const DEFAULT_LANGUAGE: &str = "en-GB";
const FLAG_OPEN: u64 = 1;
const FLAG_NO_MONEY: u64 = 1 << 11;

/// A localised string table: the en-GB text, else the first text, else nothing.
fn localised(cur: &mut Cursor<'_>) -> Result<String> {
    let count = cur.array_header()?.count;
    let mut first = None;
    let mut preferred = None;
    for _ in 0..count {
        let language = cur.string()?;
        let text = cur.string()?;
        if preferred.is_none() && language == DEFAULT_LANGUAGE {
            preferred = Some(text.clone());
        }
        first.get_or_insert(text);
    }
    Ok(preferred.or(first).unwrap_or_default())
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Scenario {
    pub scenario_name: String,
    pub park_name: String,
    pub details: String,
}

pub fn scenario(mut cur: Cursor<'_>) -> Result<Scenario> {
    cur.u32()?; // category
    Ok(Scenario { scenario_name: localised(&mut cur)?, park_name: localised(&mut cur)?, details: localised(&mut cur)? })
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ParkInfo {
    pub name: String,
    pub open: bool,
    pub no_money: bool,
    pub guests_in_park: u32,
    pub guests_heading: u32,
    pub rating: u32,
    pub owned_tiles: u32,
}

pub fn park(mut cur: Cursor<'_>, version: u32) -> Result<ParkInfo> {
    let name = cur.string()?;
    for _ in 0..3 {
        cur.i64()?; // cash, loan, maximum loan
    }
    cur.u32()?; // interest
    let flags = cur.u64()?;
    if version <= 18 {
        cur.i32()?;
    } else {
        cur.i64()?;
    }
    for _ in 0..3 {
        cur.u32()?; // staff colours
    }
    cur.u64()?; // same price throughout the park
    let months = u64::from(cur.u32()?);
    let kinds = u64::from(cur.u32()?);
    cur.skip(8u64.saturating_mul(months).saturating_mul(kinds));
    cur.i64()?; // historical profit
    let campaigns = cur.array_header()?;
    for _ in 0..campaigns.count {
        for _ in 0..4 {
            cur.u32()?;
        }
    }
    let list = cur.array_header()?;
    cur.skip(u64::from(list.count) * 8);
    cur.i64()?; // value
    cur.i64()?; // company value
    let owned_tiles = cur.u32()?;
    let guests_in_park = cur.u32()?;
    let guests_heading = cur.u32()?;
    let rating = cur.u32()?;
    Ok(ParkInfo {
        name,
        open: flags & FLAG_OPEN != 0,
        no_money: flags & FLAG_NO_MONEY != 0,
        guests_in_park,
        guests_heading,
        rating,
        owned_tiles,
    })
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub park_name: String,
    pub rating: u32,
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub uses_money: u32,
    pub cash: i64,
    pub rides: u32,
    pub guests: u32,
}

pub fn preview(mut cur: Cursor<'_>) -> Result<Preview> {
    Ok(Preview {
        park_name: cur.string()?,
        rating: cur.u32()?,
        year: cur.u32()?,
        month: cur.u32()?,
        day: cur.u32()?,
        uses_money: cur.u32()?,
        cash: cur.i64()?,
        rides: cur.u32()?,
        guests: cur.u32()?,
    })
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Interface {
    pub view_x: i32,
    pub view_y: i32,
    pub zoom: i32,
    pub rotation: u32,
}

pub fn interface(mut cur: Cursor<'_>) -> Result<Interface> {
    Ok(Interface { view_x: cur.i32()?, view_y: cur.i32()?, zoom: cur.i32()?, rotation: cur.u32()? })
}
