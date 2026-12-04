//! The download and naming half of the `.park` reader: archives, names, saving, entries.

mod archive;
mod container;
mod entries;
mod names;

pub use archive::{is_junk, latest, read_park_bytes, Archive, Member, LEGACY_EXTENSIONS, PARK_EXTENSIONS};
pub use container::{fnv1a, parkobj_json, save};
pub use entries::{main, park_entry, scan_folder};
pub use names::{
    alnum, archive_title, clean_name, display_name, download_authors, fallback_name, icon_title, is_placeholder, slug_parts,
    title_case,
};
