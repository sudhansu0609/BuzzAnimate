//! Animate's filters and blend modes, as it writes them on a placed copy.
//!
//! What Animate leaves out of the file is its own default, and those defaults
//! were read off its picture of a file with nothing written (2026-12-24): a
//! glow with no colour is **red**, a shadow is black, 5 px soft, thrown 5 px
//! at 45°, and every strength is 1.

use std::collections::HashMap;

use buzz_scene::{BevelKind, Blend, ColorAdjust, Filter, FilterKind, Quality};
use peniko::Color;

use crate::{attr_bool, attr_f64, parse_color};

fn quality(attrs: &HashMap<String, String>) -> Quality {
    match attrs.get("quality").map(String::as_str) {
        Some("2") => Quality::Medium,
        Some("3") => Quality::High,
        // Nothing written is Low.
        _ => Quality::Low,
    }
}

fn colour(attrs: &HashMap<String, String>, key: &str, alpha: &str, otherwise: Color) -> Color {
    let read = parse_color(attrs, key, alpha);
    if attrs.contains_key(key) { read } else { otherwise.with_alpha(read.components[3]) }
}

/// The filter an element such as `<GlowFilter …/>` describes; `None` for a
/// filter we have no equivalent of (the two gradient ones) and for anything
/// that is not a filter.
pub(crate) fn read(name: &str, attrs: &HashMap<String, String>) -> Option<Filter> {
    let (x, y) = (attr_f64(attrs, "blurX", 5.0), attr_f64(attrs, "blurY", 5.0));
    let strength = attr_f64(attrs, "strength", 1.0);
    let angle = attr_f64(attrs, "angle", 45.0).to_radians();
    let distance = attr_f64(attrs, "distance", 5.0);
    let (inner, knockout) = (attr_bool(attrs, "inner", false), attr_bool(attrs, "knockout", false));
    let quality = quality(attrs);
    let kind = match name {
        "BlurFilter" => FilterKind::Blur { x, y, quality },
        "GlowFilter" => FilterKind::Glow {
            x,
            y,
            strength,
            color: colour(attrs, "color", "alpha", Color::from_rgb8(0xFF, 0, 0)),
            inner,
            knockout,
            quality,
        },
        "DropShadowFilter" => FilterKind::DropShadow {
            x,
            y,
            strength,
            angle,
            distance,
            color: colour(attrs, "color", "alpha", Color::BLACK),
            inner,
            knockout,
            hide_object: attr_bool(attrs, "hideObject", false),
            quality,
        },
        "BevelFilter" => FilterKind::Bevel {
            x,
            y,
            strength,
            angle,
            distance,
            highlight: colour(attrs, "highlightColor", "highlightAlpha", Color::WHITE),
            shadow: colour(attrs, "shadowColor", "shadowAlpha", Color::BLACK),
            kind: match attrs.get("type").map(String::as_str) {
                Some("outer") => BevelKind::Outer,
                Some("full") => BevelKind::Full,
                _ => BevelKind::Inner,
            },
            knockout,
            quality,
        },
        "AdjustColorFilter" => FilterKind::Adjust(ColorAdjust {
            brightness: attr_f64(attrs, "brightness", 0.0),
            contrast: attr_f64(attrs, "contrast", 0.0),
            saturation: attr_f64(attrs, "saturation", 0.0),
            hue: attr_f64(attrs, "hue", 0.0),
        }),
        _ => return None,
    };
    Some(Filter { kind, enabled: attr_bool(attrs, "isEnabled", true) })
}

/// Animate's `blendMode`; `Err` with its name for one we do not draw.
pub(crate) fn blend(attrs: &HashMap<String, String>) -> Result<Blend, String> {
    Ok(match attrs.get("blendMode").map(String::as_str) {
        None | Some("normal") => Blend::Normal,
        Some("layer") => Blend::Layer,
        Some("darken") => Blend::Darken,
        Some("multiply") => Blend::Multiply,
        Some("lighten") => Blend::Lighten,
        Some("screen") => Blend::Screen,
        Some("overlay") => Blend::Overlay,
        Some("hardlight") => Blend::HardLight,
        Some("add") => Blend::Add,
        Some("difference") => Blend::Difference,
        Some(other) => return Err(other.to_string()),
    })
}
