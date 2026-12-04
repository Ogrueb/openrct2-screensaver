#![forbid(unsafe_code)]
use frames::moulding::{ramp, Rgb, Stops, RAMP};
use frames::noise::{lattice, noise, slubs, Fractal};
use frames::pieces::{aero_colours, mix, AeroColours};
use rctcall::serde_json::{json, Value};
use rctcall::{tagged, Answer, Call, Failure};

fn num(call: &Call, name: &str) -> Result<f64, Failure> {
    call.arg(name)?.as_f64().ok_or_else(|| Failure::Raised(format!("{name}: not a number")))
}

fn int(call: &Call, name: &str) -> Result<u64, Failure> {
    call.arg(name)?.as_u64().ok_or_else(|| Failure::Raised(format!("{name}: not an integer")))
}

fn colour(v: &Value) -> Result<Rgb, Failure> {
    let items = tagged::items(v).ok_or_else(|| Failure::Raised("not a colour".into()))?;
    let get = |i: usize| items.get(i).and_then(Value::as_f64).ok_or_else(|| Failure::Raised("not a colour".into()));
    Ok([get(0)?, get(1)?, get(2)?])
}

fn tuple(c: &[f64]) -> Value {
    json!({"__tuple__": c})
}

fn layer((c, a): (Rgb, f64)) -> Value {
    json!({"__tuple__": [tuple(&c), a]})
}

fn colours(c: &AeroColours) -> Value {
    json!({"outline": layer(c.outline), "bright": layer(c.bright), "rim": layer(c.rim),
           "bevel": layer(c.bevel), "inner": layer(c.inner)})
}

fn stops(v: &Value) -> Result<Vec<(f64, Rgb)>, Failure> {
    let bad = || Failure::Raised("bad stops".to_string());
    tagged::items(v)
        .ok_or_else(bad)?
        .iter()
        .map(|s| {
            let pair = tagged::items(s).ok_or_else(bad)?;
            Ok((pair.first().and_then(Value::as_f64).ok_or_else(bad)?, colour(pair.get(1).ok_or_else(bad)?)?))
        })
        .collect()
}

fn grid(v: &Value) -> Result<Vec<Vec<f64>>, Failure> {
    let bad = || Failure::Raised("bad grid".to_string());
    tagged::items(v)
        .ok_or_else(bad)?
        .iter()
        .map(|row| tagged::items(row).ok_or_else(bad)?.iter().map(|x| x.as_f64().ok_or_else(bad)).collect())
        .collect()
}

fn handle(call: &Call) -> Result<Answer, Failure> {
    let result = match call.func.as_str() {
        "mkframe.ramp" => {
            let given = stops(call.arg("stops")?)?;
            let s: &Stops = &given;
            tuple(&ramp(num(call, "b")?, s))
        }
        "mkframe.lattice" => {
            let n = int(call, "n")? as usize;
            if n > 1024 {
                return Err(Failure::Unsupported);
            }
            json!(lattice(n, int(call, "seed")?))
        }
        "mkframe.noise" => {
            let g = grid(call.arg("grid")?)?;
            let v = noise(&g, num(call, "x")?, num(call, "y")?).ok_or_else(|| Failure::Raised("bad grid".into()))?;
            json!(v)
        }
        "mkframe.fbm" => json!(Fractal::default().at(num(call, "u")?, num(call, "v")?)),
        "mkframe._mix" => {
            tuple(&mix(colour(call.arg("c")?)?, colour(call.arg("d")?)?, num(call, "t")?))
        }
        "mkframe.aero_colours" => colours(&aero_colours(colour(call.arg("tint")?)?)),
        "mkframe._slubs" => json!(slubs(int(call, "n")? as usize, int(call, "seed")?)),
        _ => return Err(Failure::Unsupported),
    };
    Ok(Answer::of(result))
}

fn main() -> std::io::Result<()> {
    let _ = RAMP.len();
    rctcall::serve("frames", handle)
}
