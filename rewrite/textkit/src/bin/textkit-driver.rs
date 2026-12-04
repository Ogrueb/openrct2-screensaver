#![forbid(unsafe_code)]

use rctcall::tagged;
use rctcall::{Answer, Call, Failure};
use serde_json::{json, Map, Value};
use textkit::cameralog::{self, Row, Settings, View, Values};
use textkit::tomlwrite;

fn raised(msg: &str) -> Failure {
    Failure::Raised(msg.to_string())
}

fn text<'a>(call: &'a Call, name: &str) -> Result<&'a str, Failure> {
    call.arg(name)?.as_str().ok_or_else(|| raised(&format!("{name} is not a string")))
}

fn opt_int(v: Option<&Value>) -> Result<Option<i64>, Failure> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_i64().map(Some).ok_or_else(|| raised("not an integer")),
    }
}

fn int(v: Option<&Value>) -> Result<i64, Failure> {
    opt_int(v)?.ok_or_else(|| raised("missing integer"))
}

fn string_of(v: Option<&Value>) -> Result<String, Failure> {
    match v {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        _ => Err(raised("not a string")),
    }
}

fn flag(v: Option<&Value>) -> Result<bool, Failure> {
    v.and_then(Value::as_bool).ok_or_else(|| raised("not a boolean"))
}

fn view_from(v: &Value) -> Result<View, Failure> {
    let m = v.as_object().ok_or_else(|| raised("a view is a dict"))?;
    let mut changes = Vec::new();
    for c in tagged::items(m.get("changes").ok_or_else(|| raised("no changes"))?).ok_or_else(|| raised("changes"))? {
        let pair = tagged::items(c).ok_or_else(|| raised("change"))?;
        changes.push((int(pair.first())?, string_of(pair.get(1))?));
    }
    let plan = match m.get("plan") {
        None | Some(Value::Null) => None,
        Some(p) => {
            let mut plan = Values::new();
            for (k, x) in tagged::pairs(p).ok_or_else(|| raised("plan"))? {
                plan.insert(string_of(Some(&k))?, string_of(Some(x))?);
            }
            Some(plan)
        }
    };
    Ok(View {
        t: int(m.get("t"))?,
        park: int(m.get("park"))?,
        view: string_of(m.get("view"))?,
        panned: flag(m.get("panned"))?,
        overview: flag(m.get("overview"))?,
        hold: opt_int(m.get("hold"))?.unwrap_or(0),
        changes,
        plan,
        move_at: opt_int(m.get("move"))?,
        stop: opt_int(m.get("stop"))?,
        held: flag(m.get("held"))?,
        name: string_of(m.get("name"))?,
        peak: opt_int(m.get("peak"))?,
        ticks: opt_int(m.get("ticks"))?,
        rest: None,
    })
}

fn opt(v: Option<i64>) -> Value {
    v.map_or(Value::Null, Value::from)
}

fn view_value(v: &View, with_rest: bool) -> Value {
    let mut m = Map::new();
    m.insert("t".into(), v.t.into());
    m.insert("park".into(), v.park.into());
    m.insert("view".into(), v.view.clone().into());
    m.insert("panned".into(), v.panned.into());
    m.insert("overview".into(), v.overview.into());
    m.insert("hold".into(), v.hold.into());
    m.insert("changes".into(), Value::Array(v.changes.iter().map(|(t, s)| json!([t, s])).collect()));
    m.insert(
        "plan".into(),
        v.plan.as_ref().map_or(Value::Null, |p| Value::Object(p.iter().map(|(k, x)| (k.clone(), x.clone().into())).collect())),
    );
    m.insert("move".into(), opt(v.move_at));
    m.insert("stop".into(), opt(v.stop));
    m.insert("held".into(), v.held.into());
    m.insert("name".into(), v.name.clone().into());
    if let Some(p) = v.peak {
        m.insert("peak".into(), p.into());
    }
    if let Some(p) = v.ticks {
        m.insert("ticks".into(), p.into());
    }
    if with_rest {
        m.insert("rest".into(), opt(v.rest));
    }
    Value::Object(m)
}

fn row_value(r: &Row) -> Value {
    json!({
        "park": r.park, "view": r.view, "arrive": r.arrive, "total": opt(r.total),
        "after_change": opt(r.after_change), "still": opt(r.still), "moving": opt(r.moving),
        "speed": opt(r.speed), "travel": r.travel, "zoom": r.zoom, "tol": opt(r.tol),
        "peak": opt(r.peak), "ticks": opt(r.ticks),
        "tick_share": r.tick_share.map_or(Value::Null, tagged::float_value),
        "rest": opt(r.rest), "problems": r.problems,
    })
}

fn settings_from(v: &Value) -> Result<Settings, Failure> {
    let fields = tagged::object(v, "Namespace").ok_or_else(|| raised("args is a Namespace"))?;
    let num = |k: &str| {
        fields.get(k).and_then(Value::as_f64).ok_or_else(|| raised(&format!("args.{k} is not a number")))
    };
    Ok(Settings {
        change_hold: num("change_hold")?,
        arrive_hold: num("arrive_hold")?,
        tolerance: num("tolerance")?,
        tolerance_step: num("tolerance_step")?,
    })
}

fn visits_from(v: &Value) -> Result<Vec<Vec<i64>>, Failure> {
    let mut out = Vec::new();
    for visit in tagged::items(v).ok_or_else(|| raised("visits"))? {
        let ticks = tagged::items(visit).ok_or_else(|| raised("visit"))?;
        out.push(ticks.iter().map(|t| int(Some(t))).collect::<Result<Vec<_>, _>>()?);
    }
    Ok(out)
}

fn handle(call: &Call) -> Result<Answer, Failure> {
    match call.func.as_str() {
        "tomlwrite.dumps" => {
            let header = text(call, "header")?;
            Ok(Answer::of(Value::String(tomlwrite::dumps(call.arg("data")?, header)?)))
        }
        "tomlwrite.patch" => {
            let patched = tomlwrite::patch(text(call, "text")?, call.arg("data")?)?;
            Ok(Answer::of(patched.map_or(Value::Null, Value::String)))
        }
        "cameralog.values" => {
            let v = cameralog::values(text(call, "text")?);
            Ok(Answer::of(Value::Object(v.into_iter().map(|(k, x)| (k, Value::String(x))).collect())))
        }
        "cameralog.read" => {
            let mut buf = Vec::new();
            let views = cameralog::read(text(call, "path")?, &mut buf)?;
            let mut answer = Answer::of(Value::Array(views.iter().map(|v| view_value(v, false)).collect()));
            answer.stdout = String::from_utf8_lossy(&buf).into_owned();
            Ok(answer)
        }
        "cameralog.analyse" => {
            let mut views = tagged::items(call.arg("views")?)
                .ok_or_else(|| raised("views"))?
                .iter()
                .map(view_from)
                .collect::<Result<Vec<_>, _>>()?;
            let settings = settings_from(call.arg("args")?)?;
            let (rows, flags) = cameralog::analyse(&mut views, &settings)?;
            let list = |rs: &[Row]| Value::Array(rs.iter().map(row_value).collect());
            let mut answer = Answer::of(tagged::tuple(vec![list(&rows), list(&flags)]));
            answer.args = Some(vec![Value::Array(views.iter().map(|v| view_value(v, true)).collect()), call.arg("args")?.clone()]);
            Ok(answer)
        }
        "cameralog.triggers" => {
            let found = cameralog::triggers(text(call, "path")?)?;
            let pairs = found
                .into_iter()
                .map(|((park, animation), visits)| {
                    (tagged::tuple(vec![park.into(), animation.into()]), json!(visits))
                })
                .collect();
            Ok(Answer::of(tagged::dict(pairs)))
        }
        "cameralog.period" => {
            let (lap, laps) = cameralog::period(&visits_from(call.arg("visits")?)?);
            Ok(Answer::of(tagged::tuple(vec![opt(lap), json!(laps)])))
        }
        _ => Err(Failure::Unsupported),
    }
}

fn main() -> std::io::Result<()> {
    rctcall::serve("textkit", handle)
}
