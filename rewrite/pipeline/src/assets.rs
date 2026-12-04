//! What the Python keeps as module state: the New Element Designs catalogue and the profiles' spots and shows.

use parkdata::companions::Library;
use parkdata::nedesigns::Catalogue;
use parkdata::profiles::{self, Definitions};

use crate::error::Result;

/// Data every build reads besides its playlist.
pub struct Assets {
    pub catalogue: Catalogue,
    pub definitions: Definitions,
}

impl Assets {
    /// The shipped catalogue and the animation spots and shows of the parks' profiles (the repository's and the
    /// user's).
    pub fn load() -> Result<Assets> {
        let loaded = profiles::load(&profiles::profile_dir(), true)?;
        Ok(Assets { catalogue: Catalogue::shipped(), definitions: profiles::definitions(&loaded)? })
    }
}

/// A library with no companions, for a park resolved outside a playlist.
pub fn no_library() -> Library {
    Library::new()
}
