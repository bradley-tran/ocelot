//! Text layout, text editing and fonts.
//!
//! - [`FontFaceOverrides`] and [`FaceDescriptors`]: an `@font-face` rule's family name and
//!   descriptors, which a backend registers a web font by, in [`parlance`]'s font value types.

mod fonts;
pub(crate) mod icons;
mod setup;

pub use parlance;

pub use fonts::{FaceDescriptors, FontFaceOverrides};
pub use icons::{Icon, NARROW_ICONS, ReadIcon, WIDE_ICONS, is_icon};
pub(crate) use setup::only_font;
pub use setup::{TextSetup, set_up_text, symbol};

pub(crate) mod parley;
#[cfg(feature = "svg")]
pub(crate) mod svg_fonts;
