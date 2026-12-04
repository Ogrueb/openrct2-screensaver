//! The contact sheet: renders every view of a built playlist and writes `index.html` and `renders.json`.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use routes::View;
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};

use crate::contact::{event_label, hex, overlay, park_info, route_overlay, total_frame, track_label, views_key, Size};
use crate::playlist::{raw_text, PlaylistPark};
use crate::text::{clock, float_of, html_escape, now, round_whole};
use crate::{Error, Result};

const PAGE_CSS: &str = include_str!("assets/page.css");
const PAGE_JS: &str = include_str!("assets/page.js");
const LEGEND: &str = include_str!("assets/legend.html");
const HAND_PARK: &str = include_str!("assets/hand_park.html");
const HAND_BADGE: &str = include_str!("assets/hand_badge.html");

/// The park file's SHA-1, which the settings page compares with a later build's copy.
pub fn file_hash(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha1::new();
    let mut block = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut block)?;
        if n == 0 {
            break;
        }
        hasher.update(&block[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// The rotation a park file was saved at.
pub fn saved_rotation(path: &Path) -> Result<i64> {
    let data = fs::read(path)?;
    let park = parkread::park::ParkFile::parse(&data)?;
    let interface = park.interface()?.ok_or_else(|| Error::value("the park has no interface chunk"))?;
    Ok(i64::from(interface.rotation))
}

/// The game's screenshot command for a view; the game takes no zoom below 0, so closer views are rendered at 0
/// over a smaller frame. Returns whether the picture exists, and the arguments as the sheet shows them.
fn render(openrct2: &str, park: &Path, out: &Path, view: &View, rotation: i64, size: Size) -> Result<(bool, String)> {
    let zoom = view.zoom.unwrap_or(0);
    let (mut w, mut h, mut zoom) = (size[0], size[1], zoom);
    if zoom < 0 {
        let shift = u32::try_from(-zoom).unwrap_or(63).min(63);
        (w, h, zoom) = (w >> shift, h >> shift, 0);
    }
    let args = [
        "screenshot".to_owned(),
        park.to_string_lossy().into_owned(),
        out.to_string_lossy().into_owned(),
        w.to_string(),
        h.to_string(),
        (view.x as i64 * 32 + 16).to_string(),
        (view.y as i64 * 32 + 16).to_string(),
        view.z.to_string(),
        zoom.to_string(),
        rotation.to_string(),
    ];
    let status = parkdata::process::no_window(&mut Command::new(openrct2)).args(&args).output()?.status;
    Ok((status.success() && out.exists(), args.join(" ")))
}

/// Pictures of an earlier render set that can stand in for new renders: a picture depends only on the park file,
/// where the camera is and the size.
struct Reuse {
    openrct2: String,
    folder: Option<PathBuf>,
    out: PathBuf,
    images: Map<String, Value>,
    made: Map<String, Value>,
    rendered: usize,
    reused: usize,
}

impl Reuse {
    fn new(openrct2: &str, folder: Option<&str>, out: &Path) -> Reuse {
        let images = folder
            .and_then(|f| fs::read_to_string(Path::new(f).join("renders.json")).ok())
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|v| v.get("images").and_then(Value::as_object).cloned())
            .unwrap_or_default();
        Reuse {
            openrct2: openrct2.to_owned(),
            folder: folder.filter(|f| !f.is_empty()).map(PathBuf::from),
            out: out.to_path_buf(),
            images,
            made: Map::new(),
            rendered: 0,
            reused: 0,
        }
    }

    /// `park` is the park file and its hash.
    fn render(&mut self, park: (&Path, &str), name: &str, view: &View, rotation: i64, size: Size) -> Result<(bool, String)> {
        let (park, park_hash) = park;
        let key = format!(
            "{}|{},{},{}|{}|{}|{}x{}",
            park_hash,
            view.x as i64,
            view.y as i64,
            view.z,
            view.zoom.unwrap_or(0),
            rotation,
            size[0],
            size[1]
        );
        let out = self.out.join(name);
        if let (Some(folder), Some(old)) = (&self.folder, self.images.get(&key).and_then(Value::as_str).filter(|o| !o.is_empty())) {
            let earlier = folder.join(old);
            if earlier.exists() {
                fs::copy(&earlier, &out)?;
                self.made.insert(key, Value::from(name));
                self.reused += 1;
                return Ok((true, format!("(reused {old})")));
            }
        }
        let (ok, command) = render(&self.openrct2, park, &out, view, rotation, size)?;
        if ok {
            self.made.insert(key, Value::from(name));
            self.rendered += 1;
        }
        Ok((ok, command))
    }
}

/// What the sheet is asked to do.
pub struct Request<'a> {
    pub playlist: &'a str,
    pub openrct2: &'a str,
    pub out: &'a str,
    pub park: Option<&'a str>,
    pub angles: bool,
    pub size: Size,
    pub reuse: Option<&'a str>,
}

fn figure(name: &str, ok: bool, overlay: &str, badge: &str, caption: &str, command: &str) -> String {
    if ok {
        format!(
            "<figure><div class=\"shot\"><img src=\"{name}\" alt=\"\">{overlay}{badge}</div><figcaption>{}</figcaption></figure>",
            html_escape(caption)
        )
    } else {
        format!("<figure><figcaption>{badge}{}<br>failed: {}</figcaption></figure>", html_escape(caption), html_escape(command))
    }
}

fn scores_of(playlist_path: &str) -> HashMap<String, Vec<Value>> {
    let read = || -> Option<HashMap<String, Vec<Value>>> {
        let stem = playlist_path.get(..playlist_path.len().checked_sub(".playlist.json".len())?)?;
        let text = fs::read_to_string(format!("{stem}.scores.json")).ok()?;
        let data: Value = serde_json::from_str(&text).ok()?;
        let mut out = HashMap::new();
        for p in data.get("parks")?.as_array()? {
            out.insert(p.get("name")?.as_str()?.to_owned(), p.get("views")?.as_array()?.clone());
        }
        Some(out)
    };
    read().unwrap_or_default()
}

fn view_caption(k: usize, view: &View, raw: &Map<String, Value>, rotation: i64, flags: &str) -> Result<String> {
    let pan = view.pan.unwrap_or(0.0);
    let hold = match raw.get("hold") {
        Some(h) => float_of(h)?,
        None => 0.0,
    };
    Ok(format!(
        "{}{}: ({}, {}, z {}) zoom {}, rot {}, {:.1} s{}{}",
        k + 1,
        if view.is_overview() { " overview" } else { "" },
        raw_text(raw, "x", ""),
        raw_text(raw, "y", ""),
        raw_text(raw, "z", "0"),
        raw_text(raw, "zoom", "0"),
        rotation,
        hold,
        if pan != 0.0 { format!(", pan {}% ({:.1} s moving)", round_whole(pan * 100.0), pan * hold) } else { ", cut".to_owned() },
        if flags.is_empty() { String::new() } else { format!(" \u{b7} {flags}") }
    ))
}

/// Renders the playlist's views and writes the sheet; the exit status is 1 when a render failed.
pub fn run(req: &Request, out: &mut dyn Write) -> Result<i32> {
    let size = req.size;
    let playlist: Value = serde_json::from_slice(&parkdata::pytext::read_file(req.playlist)?)?;
    let sequence = playlist.get("sequence").and_then(Value::as_str).ok_or_else(|| Error::value("'sequence'"))?.to_owned();
    let scores = scores_of(req.playlist);
    let absolute = PathBuf::from(parkdata::pytext::abspath(req.playlist));
    let seq_dir = absolute.parent().unwrap_or(Path::new("")).join(&sequence);
    let out_dir = Path::new(req.out);
    fs::create_dir_all(out_dir)?;
    let mut rows: Vec<String> = Vec::new();
    let mut manifest: Vec<Value> = Vec::new();
    let mut failed = 0usize;
    let built_mtime = fs::metadata(req.playlist)?
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0.0, |d| d.as_secs_f64());
    let built = clock(built_mtime);
    let mut reuse = Reuse::new(req.openrct2, req.reuse, out_dir);
    let parks = playlist.get("parks").and_then(Value::as_array).ok_or_else(|| Error::value("'parks'"))?;
    for (i, entry) in parks.iter().enumerate() {
        let park = PlaylistPark::from_json(entry)?;
        let label = park.label().to_owned();
        if let Some(wanted) = req.park.filter(|w| !w.is_empty()) {
            if !format!("{}{}", label, park.file_name).to_lowercase().contains(&wanted.to_lowercase()) {
                continue;
            }
        }
        let path = seq_dir.join(&park.file_name);
        let park_hash = file_hash(&path)?;
        let mut rotation = saved_rotation(&path)?;
        let mut cells: Vec<String> = Vec::new();
        let mut files: Vec<Value> = Vec::new();
        let (mut captions, mut manual, mut overlays) = (Vec::new(), Vec::new(), Vec::new());
        let mut angles: Vec<i64> = Vec::new();
        for view in &park.views {
            rotation = view.rotation.unwrap_or(rotation);
            angles.push(rotation);
        }
        let mut total = Value::Null;
        if !park.views.is_empty() {
            let (frame, frame_rotation) = total_frame(&park.views, &angles, size)?;
            let name = format!("{:02}-total.png", i + 1);
            let (ok, command) = reuse.render((&path, &park_hash), &name, &frame, frame_rotation, size)?;
            failed += usize::from(!ok);
            let n = park.views.len();
            let caption = format!(
                "Route: all {} view{} from the overview's angle (rot {}, zoom {})",
                n,
                if n == 1 { "" } else { "s" },
                frame_rotation,
                frame.zoom.unwrap_or(0)
            );
            let svg = route_overlay(&park.views, &frame, frame_rotation, size);
            writeln!(out, "{} {} {}", if ok { "ok  " } else { "FAIL" }, label, caption)?;
            total = json!({"file": if ok { Value::from(name.as_str()) } else { Value::Null }, "overlay": svg, "caption": caption});
            cells.push(if ok {
                format!("<figure><div class=\"shot\"><img src=\"{}\" alt=\"\">{}</div><figcaption>{}</figcaption></figure>", name, svg, html_escape(&caption))
            } else {
                format!("<figure><figcaption>{}<br>failed: {}</figcaption></figure>", html_escape(&caption), html_escape(&command))
            });
        }
        let n = park.views.len();
        for (k, view) in park.views.iter().enumerate() {
            let rotation = angles[k];
            let name = format!("{:02}-v{}.png", i + 1, k + 1);
            let (ok, command) = reuse.render((&path, &park_hash), &name, view, rotation, size)?;
            failed += usize::from(!ok);
            files.push(if ok { Value::from(name.as_str()) } else { Value::Null });
            let why = scores.get(&label).and_then(|v| v.get(k)).and_then(|s| s.get("why"));
            let flags = [track_label(why)?, event_label(view)].into_iter().filter(|f| !f.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
            let caption = view_caption(k, view, &park.raw_views[k], rotation, &flags)?;
            writeln!(out, "{} {} {}", if ok { "ok  " } else { "FAIL" }, label, caption)?;
            captions.push(caption.clone());
            let drawn = park.hand_set && park.raw_views[k].get("manual").is_some_and(parkdata::pyval::truthy);
            manual.push(drawn);
            let svg = if n > 1 { overlay(view, rotation, &park.views[(k + 1) % n], angles[(k + 1) % n], size) } else { String::new() };
            overlays.push(svg.clone());
            cells.push(figure(&name, ok, &svg, if drawn { HAND_BADGE } else { "" }, &caption, &command));
        }
        if req.angles {
            let overview = park.views.first().ok_or_else(|| Error::value("list index out of range"))?;
            for r in 0..4 {
                let name = format!("{:02}-angle{}.png", i + 1, r);
                let (ok, command) = reuse.render((&path, &park_hash), &name, overview, r, size)?;
                failed += usize::from(!ok);
                let caption = format!("overview from rotation {r}");
                writeln!(out, "{} {} {}", if ok { "ok  " } else { "FAIL" }, label, caption)?;
                cells.push(if ok {
                    format!("<figure><img src=\"{name}\" alt=\"\"><figcaption>{caption}</figcaption></figure>")
                } else {
                    format!("<figure><figcaption>{caption}<br>failed: {}</figcaption></figure>", html_escape(&command))
                });
            }
        }
        let info = park_info(&park)?;
        rows.push(format!(
            "<section class=park id=\"park{}\" data-key=\"{}\"><header><h2>{}. {}{}</h2><div class=info>{}</div></header><div class=views>{}</div></section>",
            i + 1,
            html_escape(park.key.as_deref().unwrap_or("")),
            i + 1,
            html_escape(&label),
            if park.hand_set { HAND_PARK } else { "" },
            html_escape(&info),
            cells.concat()
        ));
        let views_raw = entry.get("views").cloned().unwrap_or_else(|| json!([]));
        manifest.push(json!({
            "key": park.key, "name": label, "anchor": format!("park{}", i + 1), "views": files,
            "captions": captions, "overlays": overlays, "info": info, "total": total,
            "handSet": park.hand_set, "manual": manual,
            "parkHash": park_hash, "viewsKey": views_key(&views_raw),
        }));
    }
    let rendered = clock(now());
    let count = manifest.len();
    let title = html_escape(&sequence);
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>{title} views</title><style>{PAGE_CSS}</style>\
         <div class=top><div><h1>{title}</h1><div class=info>built {built} \u{b7} rendered {rendered} \u{b7} {count} park{}</div></div>\
         <div class=grow></div>{LEGEND}<button id=theme title='Switch between dark and light mode' aria-label='Switch between dark and light mode'>\u{25d0}</button></div>\
         <div class=panes><main id=latest class=pane><div class=inner><div class=panehead>Latest render \u{b7} built {built} \u{b7} rendered {rendered}</div>{}</div></main></div><script>{PAGE_JS}</script>",
        if count == 1 { "" } else { "s" },
        rows.concat()
    );
    fs::write(out_dir.join("index.html"), page)?;
    let manifest_json = json!({
        "sequence": sequence, "built": built, "builtMtime": built_mtime,
        "rendered": rendered, "parks": manifest, "images": reuse.made,
    });
    fs::write(out_dir.join("renders.json"), pipeline_indent(&manifest_json)?)?;
    writeln!(out, "wrote {} ({} rendered, {} unchanged and reused)", out_dir.join("index.html").display(), reuse.rendered, reuse.reused)?;
    Ok(i32::from(failed > 0))
}

fn pipeline_indent(v: &Value) -> Result<String> {
    Ok(parkdata::pyjson::dumps_indent(v, 1))
}
