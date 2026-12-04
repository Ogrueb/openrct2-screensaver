#![forbid(unsafe_code)]
use icons::menu::{self, Span};
use icons::shapes::{self, Pt, Shape};
use icons::render;
use rctcall::serde_json::{json, Value};
use rctcall::tagged;
use rctcall::{Answer, Call, Failure};
use std::path::Path;

fn bad(what: &str) -> Failure {
    Failure::Raised(format!("bad argument: {what}"))
}

fn num(v: &Value) -> Result<f64, Failure> {
    tagged::float(v).ok_or_else(|| bad("number"))
}

fn arg_num(c: &Call, name: &str) -> Result<f64, Failure> {
    num(c.arg(name)?)
}

fn int(v: &Value) -> Result<i64, Failure> {
    v.as_i64().ok_or_else(|| bad("integer"))
}

fn out_num(f: f64) -> Value {
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
        json!(f as i64)
    } else {
        tagged::float_value(f)
    }
}

fn point(v: &Value) -> Result<Pt, Failure> {
    match tagged::items(v).map(Vec::as_slice) {
        Some([x, y]) => Ok((num(x)?, num(y)?)),
        _ => Err(bad("point")),
    }
}

fn points(v: &Value) -> Result<Vec<Pt>, Failure> {
    tagged::items(v).ok_or_else(|| bad("points"))?.iter().map(point).collect()
}

fn shape(v: &Value) -> Result<Shape, Failure> {
    let items = tagged::items(v).ok_or_else(|| bad("shape"))?;
    let kind = items.first().and_then(Value::as_str).ok_or_else(|| bad("shape kind"))?;
    let at = |i: usize| items.get(i).ok_or_else(|| bad("shape"));
    match kind {
        "poly" => Ok(Shape::Poly(points(at(1)?)?)),
        "line" => Ok(Shape::Line(points(at(1)?)?, num(at(2)?)?)),
        _ => Ok(Shape::Ellipse {
            cx: num(at(1)?)?,
            cy: num(at(2)?)?,
            rx: num(at(3)?)?,
            ry: num(at(4)?)?,
            angle: num(at(5)?)?,
        }),
    }
}

fn shape_list(v: &Value) -> Result<Vec<Shape>, Failure> {
    tagged::items(v).ok_or_else(|| bad("shapes"))?.iter().map(shape).collect()
}

fn pt_value(p: &Pt) -> Value {
    tagged::tuple(vec![out_num(p.0), out_num(p.1)])
}

fn pts_value(p: &[Pt]) -> Value {
    Value::Array(p.iter().map(pt_value).collect())
}

fn shape_value(s: &Shape) -> Value {
    match s {
        Shape::Poly(p) => tagged::tuple(vec![json!("poly"), pts_value(p)]),
        Shape::Line(p, w) => tagged::tuple(vec![json!("line"), pts_value(p), out_num(*w)]),
        Shape::Ellipse { cx, cy, rx, ry, angle } => tagged::tuple(vec![
            json!("ellipse"),
            out_num(*cx),
            out_num(*cy),
            out_num(*rx),
            out_num(*ry),
            out_num(*angle),
        ]),
    }
}

fn shapes_value(s: &[Shape]) -> Value {
    Value::Array(s.iter().map(shape_value).collect())
}

fn span_list(v: &Value) -> Result<Vec<Span>, Failure> {
    let mut out = Vec::new();
    for s in tagged::items(v).ok_or_else(|| bad("spans"))? {
        match tagged::items(s).map(Vec::as_slice) {
            Some([y, x, length, index]) => {
                out.push(Span { y: int(y)?, x: int(x)?, length: int(length)?, index: int(index)? })
            }
            _ => return Err(bad("span")),
        }
    }
    Ok(out)
}

fn spans_value(spans: &[Span]) -> Value {
    Value::Array(spans.iter().map(|s| tagged::tuple(vec![json!(s.y), json!(s.x), json!(s.length), json!(s.index)])).collect())
}

fn triple(v: &Value) -> Result<[i64; 3], Failure> {
    match tagged::items(v).map(Vec::as_slice) {
        Some([a, b, c]) => Ok([int(a)?, int(b)?, int(c)?]),
        _ => Err(bad("colour")),
    }
}

fn palette_arg(v: &Value) -> Result<menu::Palette, Failure> {
    tagged::items(v).ok_or_else(|| bad("palette"))?.iter().map(triple).collect()
}

fn colour(v: &Value) -> Result<menu::Colour, Failure> {
    let t = triple(v)?;
    let b = |i: i64| u8::try_from(i).map_err(|_| bad("colour"));
    Ok((b(t[0])?, b(t[1])?, b(t[2])?))
}

fn handle(c: &Call) -> Result<Answer, Failure> {
    let name = c.func.rsplit('.').next().unwrap_or_default();
    let module = c.func.split('.').next().unwrap_or_default();
    let value = match (module, name) {
        ("mkmenuicon", "rect") => shape_value(&shapes::rect(arg_num(c, "x0")?, arg_num(c, "y0")?, arg_num(c, "x1")?, arg_num(c, "y1")?)),
        ("mkmenuicon", "layers") => Value::Array(
            menu::layers()
                .iter()
                .map(|((r, g, b), s)| tagged::tuple(vec![tagged::tuple(vec![json!(r), json!(g), json!(b)]), shape_value(s)]))
                .collect(),
        ),
        ("mkmenuicon", "palette") => {
            let engine = tagged::text(c.arg("engine")?).ok_or_else(|| bad("engine"))?;
            Value::Array(
                menu::palette(Path::new(engine))?
                    .iter()
                    .map(|[r, g, b]| tagged::tuple(vec![json!(r), json!(g), json!(b)]))
                    .collect(),
            )
        }
        ("mkmenuicon", "nearest") => {
            json!(menu::nearest(&palette_arg(c.arg("pal")?)?, triple(c.arg("colour")?)?)?)
        }
        ("mkmenuicon", "runs") => {
            let rows = tagged::items(c.arg("pixels")?).ok_or_else(|| bad("pixels"))?;
            let mut pixels = Vec::new();
            for r in rows {
                let cells = tagged::items(r).ok_or_else(|| bad("row"))?;
                pixels.push(cells.iter().map(|v| if v.is_null() { Ok(None) } else { colour(v).map(Some) }).collect::<Result<Vec<_>, _>>()?);
            }
            spans_value(&menu::runs(&pixels, &palette_arg(c.arg("pal")?)?)?)
        }
        ("mkmenuicon", "trim") => spans_value(&menu::trim(&span_list(c.arg("spans")?)?)?),
        ("mkmenuicon", "bbox") => {
            let (w, h) = menu::bbox(&span_list(c.arg("spans")?)?)?;
            tagged::tuple(vec![json!(w), json!(h)])
        }
        ("mkmenuicon", "header") => json!(menu::header(&span_list(c.arg("spans")?)?)?),
        ("mkicons", "inside_poly") => {
            json!(shapes::inside_poly(&points(c.arg("pts")?)?, arg_num(c, "x")?, arg_num(c, "y")?))
        }
        ("mkicons", "near_line") => json!(shapes::near_line(
            &points(c.arg("pts")?)?,
            arg_num(c, "w")?,
            arg_num(c, "x")?,
            arg_num(c, "y")?
        )),
        ("mkicons", "inside_ellipse") => json!(shapes::inside_ellipse(
            arg_num(c, "cx")?,
            arg_num(c, "cy")?,
            arg_num(c, "rx")?,
            arg_num(c, "ry")?,
            arg_num(c, "angle")?,
            arg_num(c, "x")?,
            arg_num(c, "y")?
        )?),
        ("mkicons", "hit") => json!(shapes::hit(&shape(c.arg("shape")?)?, arg_num(c, "x")?, arg_num(c, "y")?)?),
        ("mkicons", "bbox") => {
            let s = shape(c.arg("shape")?)?;
            if matches!(&s, Shape::Poly(p) | Shape::Line(p, _) if p.is_empty()) {
                return Err(bad("empty shape"));
            }
            let (a, b, x, y) = shapes::bbox(&s);
            tagged::tuple(vec![out_num(a), out_num(b), out_num(x), out_num(y)])
        }
        ("mkicons", "sizes") => json!(render::sizes()),
        ("mkicons", "mirror") => shapes_value(&shapes::mirror(&shape_list(c.arg("shapes")?)?)),
        ("mkicons", "gear") => shapes_value(&shapes::gear()),
        ("mkicons", "moon") => shapes_value(&shapes::moon()),
        ("mkicons", "cycle") => shapes_value(&shapes::cycle()),
        ("mkicons", "pencil") => shapes_value(&shapes::pencil()),
        ("mkicons", "undo_arrow") => shapes_value(&shapes::undo_arrow()),
        ("mkicons", "trash") => shapes_value(&shapes::trash()),
        ("mkicons", "target") => shapes_value(&shapes::target()),
        ("mkicons", "frame_icon") => shapes_value(&shapes::frame_icon()),
        ("mkicons", "map_icon") => shapes_value(&shapes::map_icon()),
        ("mkicons", "pin") => shapes_value(&shapes::pin()),
        ("mkicons", "bookmark_plus") => shapes_value(&shapes::bookmark_plus()),
        ("mkicons", "clock_back") => shapes_value(&shapes::clock_back()),
        ("mkicons", "copy_icon") => shapes_value(&shapes::copy_icon()),
        ("mkicons", "paste_icon") => shapes_value(&shapes::paste_icon()),
        ("mkicons", "floppy") => shapes_value(&shapes::floppy()),
        ("mkicons", "reset_view") => shapes_value(&shapes::reset_view()),
        ("mkicons", "render") => {
            let size = int(c.arg("size")?)?;
            let size = u32::try_from(size).map_err(|_| bad("size"))?;
            let rows = render::render(&shape_list(c.arg("shapes")?)?, size);
            Value::Array(rows.iter().map(|r| tagged::bytes_value(r)).collect())
        }
        _ => return Err(Failure::Unsupported),
    };
    Ok(Answer::of(value))
}

fn main() -> std::io::Result<()> {
    rctcall::serve("icons", handle)
}
