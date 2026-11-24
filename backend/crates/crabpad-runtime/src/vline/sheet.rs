//! Minimal native root defaults; component appearance comes from an explicit StyleSet.
use super::style::{Dim, FlexDir, Style};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeKind { Light, Dark, Green }

pub fn resolve(tag: &str, _: &[&str], _: &[&str], _: bool, _: ThemeKind, viewport: (f32, f32)) -> Style {
    let mut style = Style::default();
    if matches!(tag, "ROOT" | "OVL") {
        style.width = Some(Dim::Px(viewport.0));
        style.height = Some(Dim::Px(viewport.1));
        style.flex_direction = Some(FlexDir::Column);
    }
    style
}
