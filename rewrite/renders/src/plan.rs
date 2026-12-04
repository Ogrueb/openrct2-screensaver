//! Where the drawing page points the game's screenshot: one render of a park's content per angle.

use std::fs;
use std::path::Path;

use parkread::park::ParkFile;
use serde::{Deserialize, Serialize};
use spots::bounds::Bounds;

use crate::geometry::{to_screen_whole, to_world};
use crate::text::{round_whole, py_max, py_min};
use crate::{Error, Result};

const TILE: f64 = 32.0;
/// Longest side of a render; wider parks are rendered zoomed out.
const MAX_PIXELS: f64 = 4096.0;
/// Share of the content's screen size rendered around it on each side (plus `MARGIN_PX`).
const MARGIN: f64 = 0.2;
const MARGIN_PX: f64 = 256.0;

/// The box around a park's content: tiles, world heights and (when known) where the elements are on average.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContentBox {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
    pub z0: i64,
    pub z1: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cx: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cy: Option<f64>,
    pub zm: i64,
}

impl ContentBox {
    /// A park with no content worth bounding: a 128-tile map.
    pub const EMPTY: ContentBox = ContentBox { x0: 1, y0: 1, x1: 126, y1: 126, z0: 16, z1: 16, cx: None, cy: None, zm: 16 };

    fn bounds(&self) -> Bounds {
        Bounds {
            x0: self.x0,
            y0: self.y0,
            x1: self.x1,
            y1: self.y1,
            z0: self.z0,
            z1: self.z1,
            cx: self.cx.unwrap_or(0.0),
            cy: self.cy.unwrap_or(0.0),
            zm: self.zm,
        }
    }
}

/// One render's place: the screenshot's world point, zoom and size, and the screen position of its top left
/// corner (zoom-0 screen pixels), as the game places the image.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub x: i64,
    pub y: i64,
    pub z: i64,
    pub zoom: i64,
    pub rotation: i64,
    pub width: i64,
    pub height: i64,
    pub left: i64,
    pub top: i64,
    /// Set when the game failed to render.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Plan {
    /// The plan as `json.dumps(sort_keys=True)` writes it, for the render's cache name.
    pub fn sorted_text(&self) -> String {
        format!(
            "{{\"height\": {}, \"left\": {}, \"rotation\": {}, \"top\": {}, \"width\": {}, \"x\": {}, \"y\": {}, \"z\": {}, \"zoom\": {}}}",
            self.height, self.left, self.rotation, self.top, self.width, self.x, self.y, self.z, self.zoom
        )
    }
}

/// Where to point the game's screenshot so it covers the content box (plus a margin) at an angle.
pub fn render_plan(content: &ContentBox, rotation: i64) -> Plan {
    let ((x0, x1), (y0, y1)) = viewgen::screen::screen_extent(&content.bounds(), rotation);
    let mx = (x1 - x0) as f64 * MARGIN + MARGIN_PX;
    let my = (y1 - y0) as f64 * MARGIN + MARGIN_PX;
    let (x0, x1, y0, y1) = (x0 as f64 - mx, x1 as f64 + mx, y0 as f64 - my, y1 as f64 + my);
    let mut zoom = 0i64;
    while zoom < 3 && (x1 - x0).max(y1 - y0) / 2f64.powi(zoom as i32) > MAX_PIXELS {
        zoom += 1;
    }
    let scale = 2f64.powi(zoom as i32);
    let width = ((x1 - x0) / scale).ceil() as i64;
    let height = ((y1 - y0) / scale).ceil() as i64;
    // the world point on the line of sight through the middle that passes nearest the content's middle,
    // kept on the map because the command line reads a negative number as an option
    let (sx, sy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let ((ax, ay), (bx, by)) = (to_world(sx, sy, 0, rotation), to_world(sx, sy, 1, rotation));
    let tx = content.cx.unwrap_or((content.x0 + content.x1 + 1) as f64 / 2.0) * TILE;
    let ty = content.cy.unwrap_or((content.y0 + content.y1 + 1) as f64 / 2.0) * TILE;
    let (dx, dy) = (bx - ax, by - ay);
    let t = ((tx - ax) * dx + (ty - ay) * dy) / (dx * dx + dy * dy);
    let z = round_whole(py_max(content.z0 as f64, py_min(content.z1 as f64, t)));
    let (wx, wy) = to_world(sx, sy, z, rotation);
    let (wx, wy) = (round_whole(wx).max(0), round_whole(wy).max(0));
    let (cx, cy) = to_screen_whole(wx, wy, z, rotation);
    // Screenshot.cpp: top left = centre - (size << zoom) / 2, snapped down to a whole pixel at the render's zoom
    let step = 1i64 << zoom;
    let left = cx - ((width << zoom) / 2);
    let top = cy - ((height << zoom) / 2);
    Plan {
        x: wx,
        y: wy,
        z,
        zoom,
        rotation,
        width,
        height,
        left: left - left.rem_euclid(step),
        top: top - top.rem_euclid(step),
        error: None,
    }
}

/// The content box of a park file read from the file itself, for a build that carries none: its built content,
/// else the whole map.
pub fn park_box(path: &Path) -> ContentBox {
    read_box(path).unwrap_or(ContentBox::EMPTY)
}

fn read_box(path: &Path) -> Result<ContentBox> {
    let data = fs::read(path)?;
    let park = ParkFile::parse(&data)?;
    let map = viewgen::source::load_map(&park, None, false).map_err(|e| Error::value(e.to_string()))?;
    if let Some(b) = spots::bounds::content_bounds(&map).map_err(|e| Error::value(e.to_string()))? {
        return Ok(ContentBox { x0: b.x0, y0: b.y0, x1: b.x1, y1: b.y1, z0: b.z0, z1: b.z1, cx: Some(b.cx), cy: Some(b.cy), zm: b.zm });
    }
    let mut tiles = park.chunk(0x30).ok_or_else(|| Error::value("the park has no tile chunk"))?;
    let (w, h) = (i64::from(tiles.u32()?), i64::from(tiles.u32()?));
    Ok(ContentBox { x0: 1, y0: 1, x1: (w - 2).max(2), y1: (h - 2).max(2), z0: 16, z1: 16, cx: None, cy: None, zm: 16 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_of_the_empty_box_is_on_the_map() {
        let plan = render_plan(&ContentBox::EMPTY, 0);
        assert!(plan.x >= 0 && plan.y >= 0);
        assert!(plan.width > 0 && plan.height > 0);
        assert_eq!(plan.left % (1 << plan.zoom), 0);
    }
}
