//! The check's call driver for the view-drawing tools: tagged arguments in, tagged answers out.
#![forbid(unsafe_code)]

use std::path::Path;

use rctcall::serde_json::{json, Value};
use rctcall::tagged;
use rctcall::{Answer, Call, Failure};
use renders::contact::{self, Size};
use renders::playlist::PlaylistPark;
use renders::{draw, drawn, geometry, plan, screen, sheet, state};
use routes::View;

type Res<T> = Result<T, Failure>;

fn raised(what: impl std::fmt::Display) -> Failure {
    Failure::Raised(what.to_string())
}

/// Tagged JSON as plain JSON: tuples and sets as lists, dicts with string keys as objects.
fn plain(v: &Value) -> Value {
    if tagged::is_tagged(v) {
        if let Some(items) = tagged::items(v) {
            return Value::Array(items.iter().map(plain).collect());
        }
        if let Some(pairs) = tagged::pairs(v).filter(|p| p.iter().all(|(k, _)| k.is_string())) {
            return Value::Object(pairs.into_iter().map(|(k, x)| (k.as_str().unwrap_or_default().to_owned(), plain(x))).collect());
        }
        return v.clone();
    }
    match v {
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), plain(x))).collect()),
        other => other.clone(),
    }
}

fn text(v: &Value) -> Res<&str> {
    tagged::text(v).ok_or_else(|| raised(format!("not a string: {v}")))
}

fn int(v: &Value) -> Res<i64> {
    Ok(renders::text::int_of(v)?)
}

fn num(v: &Value) -> Res<f64> {
    tagged::float(v).ok_or_else(|| raised(format!("not a number: {v}")))
}

fn view(v: &Value) -> Res<View> {
    Ok(View::from_json(&plain(v))?)
}

fn views(v: &Value) -> Res<Vec<View>> {
    match plain(v) {
        Value::Array(items) => items.iter().map(|i| Ok(View::from_json(i)?)).collect(),
        _ => Err(raised("views is not a list")),
    }
}

fn size(v: &Value) -> Res<Size> {
    match plain(v) {
        Value::Array(items) if items.len() >= 2 => Ok([int(&items[0])?, int(&items[1])?]),
        _ => Err(raised("size is not a pair")),
    }
}

fn pair(a: f64, b: f64) -> Value {
    tagged::tuple(vec![tagged::float_value(a), tagged::float_value(b)])
}

fn answer(v: Value) -> Res<Answer> {
    Ok(Answer::of(v))
}

fn dispatch(call: &Call) -> Res<Answer> {
    let arg = |name: &str| call.arg(name);
    match call.func.as_str() {
        "renderviews.file_hash" => answer(json!(sheet::file_hash(Path::new(text(arg("path")?)?))?)),
        "renderviews.saved_rotation" => answer(json!(sheet::saved_rotation(Path::new(text(arg("path")?)?))?)),
        "renderviews.to_screen" => {
            let (x, y) = geometry::to_screen(int(arg("x")?)?, int(arg("y")?)?, int(arg("z")?)?, int(arg("rotation")?)?);
            answer(tagged::tuple(vec![json!(x), tagged::float_value(y)]))
        }
        "renderviews.overlay" => answer(json!(contact::overlay(
            &view(arg("view")?)?,
            int(arg("rotation")?)?,
            &view(arg("after")?)?,
            int(arg("after_rotation")?)?,
            size(arg("size")?)?
        ))),
        "renderviews.track_label" => {
            let why = plain(arg("why")?);
            answer(json!(contact::track_label(Some(&why))?))
        }
        "renderviews.event_label" => answer(json!(contact::event_label(&view(arg("view")?)?))),
        "renderviews.views_key" => {
            let park = plain(arg("park")?);
            let views = park.get("views").cloned().unwrap_or_else(|| json!([]));
            answer(json!(contact::views_key(&views)))
        }
        "renderviews.park_info" => answer(json!(contact::park_info(&PlaylistPark::from_json(&plain(arg("park")?))?)?)),
        "renderviews.total_frame" => {
            let angles: Vec<i64> = match plain(arg("angles")?) {
                Value::Array(a) => a.iter().map(int).collect::<Res<_>>()?,
                _ => return Err(raised("angles is not a list")),
            };
            let (frame, rotation) = contact::total_frame(&views(arg("views")?)?, &angles, size(arg("size")?)?)?;
            answer(tagged::tuple(vec![frame.to_json(), json!(rotation)]))
        }
        "renderviews.route_overlay" => answer(json!(contact::route_overlay(
            &views(arg("views")?)?,
            &view(arg("frame")?)?,
            int(arg("rotation")?)?,
            size(arg("size")?)?
        ))),
        "drawviews.to_screen" => {
            let (x, y) = geometry::to_screen_whole(int(arg("x")?)?, int(arg("y")?)?, int(arg("z")?)?, int(arg("rotation")?)?);
            answer(tagged::tuple(vec![json!(x), json!(y)]))
        }
        "drawviews.to_world" => {
            let (x, y) = geometry::to_world(num(arg("sx")?)?, num(arg("sy")?)?, int(arg("z")?)?, int(arg("rotation")?)?);
            answer(pair(x, y))
        }
        "drawviews.render_plan" => {
            let content: plan::ContentBox = serde_json::from_value(plain(arg("box")?)).map_err(raised)?;
            let planned = plan::render_plan(&content, int(arg("rotation")?)?);
            answer(serde_json::to_value(planned).map_err(raised)?)
        }
        "drawviews.park_box" => answer(serde_json::to_value(plan::park_box(Path::new(text(arg("path")?)?))).map_err(raised)?),
        "drawviews.default_screen" => {
            let (found, source) = screen::default_screen(Path::new(text(arg("user_dir")?)?));
            let found = found.map_or(Value::Null, |(w, h)| tagged::tuple(vec![json!(w), json!(h)]));
            answer(tagged::tuple(vec![found, json!(source)]))
        }
        "drawviews.clean_view" => answer(drawn::clean_view(&plain(arg("v")?))?.to_json()),
        "drawviews.page_state" => page_state(call),
        _ => Err(Failure::Unsupported),
    }
}

fn page_state(call: &Call) -> Res<Answer> {
    let result = plain(call.arg("result")?);
    let screen = size(call.arg("screen")?)?;
    let source = text(call.arg("source")?)?;
    let store_path = text(call.arg("store_path")?)?;
    let timing = plain(call.arg("timing")?);
    let mut parks = Vec::new();
    for p in result.get("parks").and_then(Value::as_array).ok_or_else(|| raised("'parks'"))? {
        let field = |k: &str| p.get(k).ok_or_else(|| raised(format!("'{k}'")));
        let default_views = match field("defaultViews")? {
            Value::Null => None,
            other => Some(views(other)?),
        };
        parks.push(state::DrawPark {
            key: text(field("key")?)?.to_owned(),
            name: text(field("name")?)?.to_owned(),
            file_name: text(field("fileName")?)?.to_owned(),
            content_box: match field("box")? {
                Value::Null => None,
                other => Some(serde_json::from_value(other.clone()).map_err(raised)?),
            },
            views: views(field("views")?)?,
            default_views,
            view_screen: draw::pair(p.get("viewScreen")),
            data: Vec::new(),
        });
    }
    let design = draw::pair(result.get("playlist").and_then(|pl| pl.get("screen")));
    let name = text(result.get("name").ok_or_else(|| raised("'name'"))?)?;
    let built = state::page_state(name, &parks, design, (screen[0], screen[1]), source, Path::new(store_path), timing)?;
    answer(serde_json::to_value(built).map_err(raised)?)
}

fn main() -> std::io::Result<()> {
    rctcall::serve("renders", dispatch)
}
