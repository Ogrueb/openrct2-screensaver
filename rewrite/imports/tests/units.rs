use imports::bundle::safe_member;
use imports::importer::{download_name, file_slug, toml_string};
use imports::owners::object_id;
use imports::paths::{relpath, slug};

#[test]
fn file_slug_keeps_ascii_words() {
    assert_eq!(file_slug("Fiesta! Park"), "Fiesta_Park");
    assert_eq!(file_slug("!!!"), "park");
    assert_eq!(file_slug("[a].b-c"), "[a].b-c");
}

#[test]
fn download_names() {
    assert_eq!(download_name("/x/y/Park.zip"), "Park");
    assert_eq!(download_name("/x/y/Park.zip/"), "Park");
}

#[test]
fn dat_ids_strip_trailing_blanks() {
    let mut blob = vec![0u8; 4];
    blob.extend_from_slice(b"OLDOBJ  ");
    blob.extend_from_slice(&[0, 0, 0, 0]);
    assert_eq!(object_id("a.DAT", &blob).as_deref(), Some("OLDOBJ"));
    assert_eq!(object_id("a.DAT", &blob[..10]), None);
}

#[test]
fn member_names_are_checked() {
    assert!(safe_member("parks/a.park").is_ok());
    assert!(safe_member("../x").is_err());
    assert!(safe_member("a:b").is_err());
    assert!(safe_member("/abs").is_err());
}

#[test]
fn slugs_and_paths() {
    assert_eq!(slug("My List!"), "my-list");
    assert_eq!(slug("***"), "park");
    assert_eq!(relpath("/a/b/c", "/a/d"), "../b/c");
    assert_eq!(toml_string("a\"b"), "\"a\\\"b\"");
}
