use std::collections::BTreeMap;

use serde::Serialize;

use super::cursor::Cursor;
use super::error::Result;

const TYPE_NAMES: &[&str] = &[
    "Spiral Roller Coaster", "Stand-up Roller Coaster", "Suspended Swinging Coaster",
    "Inverted Roller Coaster", "Junior Roller Coaster", "Miniature Railway", "Monorail",
    "Mini Suspended Coaster", "Boat Hire", "Wooden Wild Mouse", "Steeplechase", "Car Ride",
    "Launched Freefall", "Bobsleigh Coaster", "Observation Tower", "Looping Roller Coaster", "Dinghy Slide",
    "Mine Train Coaster", "Chairlift", "Corkscrew Roller Coaster", "Maze", "Spiral Slide", "Go-Karts",
    "Log Flume", "River Rapids", "Dodgems", "Swinging Ship", "Swinging Inverter Ship", "Food Stall", "1D",
    "Drink Stall", "1F", "Shop", "Merry-Go-Round", "22", "Information Kiosk", "Toilets", "Ferris Wheel",
    "Motion Simulator", "3D Cinema", "Top Spin", "Space Rings", "Reverse Freefall Coaster", "Lift",
    "Vertical Drop Roller Coaster", "Cash Machine", "Twist", "Haunted House", "First Aid", "Circus",
    "Ghost Train", "Twister Roller Coaster", "Wooden Roller Coaster", "Side-Friction Roller Coaster",
    "Steel Wild Mouse", "Multi-Dimension Roller Coaster", "Multi-Dimension Roller Coaster (alt)",
    "Flying Roller Coaster", "Flying Roller Coaster (alt)", "Virginia Reel", "Splash Boats",
    "Mini Helicopters", "Lay-down Roller Coaster", "Suspended Monorail", "Lay-down Roller Coaster (alt)",
    "Reverser Roller Coaster", "Heartline Twister Coaster", "Mini Golf", "Giga Coaster", "Roto-Drop",
    "Flying Saucers", "Crooked House", "Monorail Cycles", "Compact Inverted Coaster", "Water Coaster",
    "Air Powered Vertical Coaster", "Inverted Hairpin Coaster", "Magic Carpet", "Submarine Ride",
    "River Rafts", "50", "Enterprise", "52", "53", "54", "55", "Inverted Impulse Coaster",
    "Mini Roller Coaster", "Mine Ride", "59", "LIM Launched Roller Coaster", "Hypercoaster", "Hyper-Twister",
    "Monster Trucks", "Spinning Wild Mouse", "Classic Mini Roller Coaster", "Hybrid Coaster",
    "Single Rail Roller Coaster", "Alpine Coaster", "Classic Wooden Roller Coaster",
    "Classic Stand-up Roller Coaster", "LSM Launched Roller Coaster", "Classic Wooden Twister Roller Coaster",
];

fn type_name(kind: u32) -> String {
    TYPE_NAMES.get(kind as usize).map_or_else(|| format!("type {kind}"), |n| (*n).to_owned())
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Ride {
    #[serde(rename = "type")]
    pub kind: u32,
    pub subtype: u32,
    pub mode: u32,
    pub status: u32,
    pub flags: u32,
    pub custom_name: String,
    pub name_number: u32,
    pub stations: u32,
    pub segment_length: i64,
    pub overall_view: (i32, i32),
    pub trains: u32,
    pub cars: u32,
    pub max_speed: i32,
    pub average_speed: i32,
    pub excitement: f64,
    pub build_date: i32,
    pub customers: u32,
    pub total_customers: u32,
    pub name: String,
}

/// Bytes of one 32-bit field that the file format widens to 64 bits after the given version.
fn wide(version: u32, newer_than: u32) -> u64 {
    if version > newer_than {
        8
    } else {
        4
    }
}

/// Reads one ride record field by field, stepping over everything the report does not keep.
fn read_ride(cur: &mut Cursor<'_>, version: u32) -> Result<(u32, Ride)> {
    let id = cur.u32()?;
    let kind = cur.u32()?;
    let subtype = cur.u32()?;
    let mode = cur.u32()?;
    let status = cur.u32()?;
    cur.u32()?; // departure flags
    let flags = cur.u32()?;
    let custom_name = cur.string()?;
    let name_number = cur.u32()?;
    cur.skip_array(wide(version, 18))?; // prices
    cur.u32()?; // entrance style
    cur.u32()?; // vehicle colour settings
    cur.skip_array(12)?; // track colours
    cur.skip_array(12)?; // vehicle colours
    let stations = cur.u32()?;
    let station_table = cur.array_header()?;
    let mut segment_length = 0i64;
    for _ in 0..station_table.count {
        let entry_start = cur.position();
        cur.skip(56); // position, entrance and exit
        segment_length += i64::from(cur.i32()?);
        cur.skip(16);
        if station_table.element_size != 0 {
            cur.jump_to(entry_start.saturating_add(station_table.element_size as usize));
        }
    }
    let overall_view = (cur.i32()?.div_euclid(32), cur.i32()?.div_euclid(32));
    let trains = cur.u32()?;
    let cars = cur.u32()?;
    cur.skip(12 + wide(version, 4) + 8); // train and car limits, waiting times
    cur.skip_array(4)?; // vehicles
    cur.skip(12 + 12 + 28 + 16 + 8 + 12); // options, boats, chairlift, slide, race, cable lift
    if cur.u32()? != 0 {
        cur.skip(8);
        let items = cur.u32()?;
        cur.skip(12);
        cur.skip(u64::from(items) * 16);
    }
    cur.skip(wide(version, 54)); // helices
    let max_speed = cur.i32()?;
    let average_speed = cur.i32()?;
    cur.skip(8 + 20 + 4 + 12 + 12); // test data, g-forces, flags, turn counts
    cur.skip(if version < 55 { 8 } else { 12 }); // inversions, drops
    cur.skip(20);
    if version >= 6 {
        cur.skip(8);
    }
    cur.skip(12);
    let excitement = f64::from(cur.i32()?) / 100.0;
    cur.skip(8); // intensity, nausea
    cur.skip(wide(version, 18)); // value
    cur.u32()?; // riders
    let build_date = cur.i32()?;
    cur.skip(wide(version, 18)); // upkeep
    let customers = cur.u32()?;
    cur.u32()?;
    cur.skip_array(4)?; // customer history
    let total_customers = cur.u32()?;
    cur.skip(8 + 12 + 4 + 8 + 16 + 12 + 28 + 24);
    cur.skip_array(4)?; // downtime history
    cur.skip(16 + 4 + 4 + 4 + 12);
    let name = if custom_name.is_empty() {
        format!("{} {name_number}", type_name(kind))
    } else {
        custom_name.clone()
    };
    Ok((
        id,
        Ride {
            kind,
            subtype,
            mode,
            status,
            flags,
            custom_name,
            name_number,
            stations,
            segment_length,
            overall_view,
            trains,
            cars,
            max_speed,
            average_speed,
            excitement,
            build_date,
            customers,
            total_customers,
            name,
        },
    ))
}

/// The rides chunk, keyed by ride index; a repeated index keeps the later ride.
pub fn parse(mut cur: Cursor<'_>, version: u32) -> Result<BTreeMap<u32, Ride>> {
    let table = cur.array_header()?;
    let mut rides = BTreeMap::new();
    for _ in 0..table.count {
        let start = cur.position();
        let (id, ride) = read_ride(&mut cur, version)?;
        if table.element_size != 0 {
            cur.jump_to(start.saturating_add(table.element_size as usize));
        }
        rides.insert(id, ride);
    }
    Ok(rides)
}

#[cfg(test)]
mod tests {
    #[test]
    fn type_table_has_every_ride_type() {
        assert_eq!(super::TYPE_NAMES.len(), 103);
        assert_eq!(super::type_name(103), "type 103");
    }
}
