//! `parkdata::ospath` against CPython 3.13's ntpath and posixpath (answers in data/ospath.json, written by
//! Python on these inputs).
use parkdata::ospath::{nt, posix};
use serde_json::Value;

fn data() -> Value {
    serde_json::from_str(include_str!("data/ospath.json")).unwrap()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn pair(v: &Value) -> (String, String) {
    (s(&v[0]).to_owned(), s(&v[1]).to_owned())
}

macro_rules! check_flavour {
    ($name:ident, $m:ident, $key:literal, $cwd:literal) => {
        #[test]
        fn $name() {
            let d = data();
            let mut bad = Vec::new();
            for r in d[$key].as_array().unwrap() {
                let p = s(&r["p"]);
                if $m::isabs(p) != r["isabs"].as_bool().unwrap() { bad.push(format!("isabs {p:?}")); }
                if $m::split(p) != pair(&r["split"]) { bad.push(format!("split {p:?}: {:?}", $m::split(p))); }
                if $m::basename(p) != s(&r["basename"]) { bad.push(format!("basename {p:?}: {:?}", $m::basename(p))); }
                if $m::dirname(p) != s(&r["dirname"]) { bad.push(format!("dirname {p:?}: {:?}", $m::dirname(p))); }
                let (a, b) = $m::splitext(p);
                if (a.to_owned(), b.to_owned()) != pair(&r["splitext"]) { bad.push(format!("splitext {p:?}: {a:?} {b:?}")); }
                if let Some(n) = r["normpath"].as_str() {
                    if $m::normpath(p) != n { bad.push(format!("normpath {p:?}: {:?} want {n:?}", $m::normpath(p))); }
                }
                if $m::normcase(p) != s(&r["normcase"]) { bad.push(format!("normcase {p:?}")); }
            }
            for j in d[concat!($key, "_join")].as_array().unwrap() {
                let got = $m::join(s(&j[0]), s(&j[1]));
                if got != s(&j[2]) { bad.push(format!("join {:?} {:?}: {got:?} want {:?}", s(&j[0]), s(&j[1]), s(&j[2]))); }
            }
            for a in d[concat!($key, "_abs")].as_array().unwrap() {
                let got = $m::abspath_in(s(&a[0]), $cwd);
                if got != s(&a[1]) { bad.push(format!("abspath {:?}: {got:?} want {:?}", s(&a[0]), s(&a[1]))); }
            }
            assert!(bad.is_empty(), "{}", bad.join("\n"));
        }
    };
}

check_flavour!(posix_matches_posixpath, posix, "posix", "/work/dir");
check_flavour!(nt_matches_ntpath, nt, "nt", "C:\\work\\dir");

#[test]
fn nt_splitroot_matches() {
    for r in data()["nt"].as_array().unwrap() {
        let p = s(&r["p"]);
        let (d, ro, t) = nt::splitroot(p);
        let want = r["splitroot"].as_array().unwrap();
        assert_eq!((d, ro, t), (s(&want[0]), s(&want[1]), s(&want[2])), "{p:?}");
    }
}
