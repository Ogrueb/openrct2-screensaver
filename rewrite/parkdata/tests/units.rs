use parkdata::{companions, nedesigns, parkinfo, profiles, pyjson, pytext};
use serde_json::json;

#[test]
fn python_path_helpers() {
    assert_eq!(pytext::splitext("a/b.tar.gz"), ("a/b.tar", ".gz"));
    assert_eq!(pytext::splitext(".hidden"), (".hidden", ""));
    assert_eq!(pytext::normpath("/a/./b/../c//d"), "/a/c/d");
    assert_eq!(pytext::normpath("../x"), "../x");
    assert_eq!(pytext::floor_div(-7, 2), -4);
}

#[test]
fn float_repr_follows_python() {
    assert_eq!(pyjson::float_repr(0.1), "0.1");
    assert_eq!(pyjson::float_repr(1e16), "1e+16");
    assert_eq!(pyjson::float_repr(1e-5), "1e-05");
    assert_eq!(pyjson::float_repr(100.0), "100.0");
    assert_eq!(pyjson::dumps(&json!({"a": [1, 2.5, "\u{e9}"]})), "{\"a\": [1, 2.5, \"\\u00e9\"]}");
}

#[test]
fn catalogue_names() {
    assert_eq!(nedesigns::norm("Tom & Jerry's Café"), "tomandjerryscafe");
    let s = nedesigns::suffixes("artist-busch_gardens");
    assert!(s.contains("artistbuschgardens") && s.contains("buschgardens") && s.contains("gardens"));
}

#[test]
fn download_names() {
    let (authors, title) = parkinfo::slug_parts("230116-rct2-lurker-tin_train.zip", None);
    assert_eq!(authors, Some(vec!["lurker".to_owned()]));
    assert_eq!(title, "tin_train");
    assert_eq!(parkinfo::archive_title("hurricanes_-_rowling_versus_tolkien.zip", None), "hurricanes - rowling versus tolkien");
    assert_eq!(parkinfo::clean_name("{RED}Big   Park{BLACK} "), "Big Park");
    assert!(parkinfo::is_placeholder("Workbench 2021"));
}

#[test]
fn checksum_of_short_data() {
    assert_eq!(parkinfo::fnv1a(b""), 0xCBF2_9CE4_8422_2325u64.to_le_bytes());
}

#[test]
fn slugs_and_versions() {
    assert_eq!(profiles::slug("The Koi Pond!", 40), "the-koi-pond");
    assert_eq!(profiles::slug("", 40), "park");
    assert_eq!(companions::slug("Object Animator"), "object-animator");
    assert!(companions::version_key("1.3.10").unwrap() > companions::version_key("1.3.6").unwrap());
}

#[test]
fn companion_metadata() {
    let code = r#"registerPlugin({ name: "Tool", version: V, type: "local" }); var V = "2.1";"#;
    let meta = companions::metadata(code, "tool.js").unwrap();
    assert_eq!((meta.name.as_str(), meta.version.as_str()), ("Tool", "2.1"));
    assert!(companions::metadata("nothing", "x.js").is_err());
}
