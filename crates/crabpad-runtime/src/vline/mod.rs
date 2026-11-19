//! Shared component tree, layout and painting. Product services are explicitly injected.

pub mod host;
pub mod cssrules;
pub mod diagnostics;
pub mod layout;
pub mod paint;
pub mod sheet;
#[cfg(any(feature = "product-compat", test))]
pub mod product_sheet;
pub mod style;
pub mod transform;
pub mod animation;
pub mod svg;
pub mod tree;
mod app;

pub use app::{HostAccess, VlineApp};
pub use cssrules::{Key, StyleSet, StyleSheet};
pub use host::VlineHost;
pub use layout::{AbsRect, VLayout};
pub use paint::{Painted, TextDraw};
pub use style::Style;
pub use tree::{parse_ops, Tree};
