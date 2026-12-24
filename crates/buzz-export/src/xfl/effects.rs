//! Filters and blend modes on a placed copy, as Animate writes them.

use buzz_scene::{BevelKind, Blend, Filter, FilterKind, Quality};

/// ` blendMode="multiply"`, or nothing for Normal.
pub(super) fn blend_attr(blend: Blend) -> String {
    let name = match blend {
        Blend::Normal => return String::new(),
        Blend::Layer => "layer",
        Blend::Darken => "darken",
        Blend::Multiply => "multiply",
        Blend::Lighten => "lighten",
        Blend::Screen => "screen",
        Blend::Overlay => "overlay",
        Blend::HardLight => "hardlight",
        Blend::Add => "add",
        Blend::Difference => "difference",
    };
    format!(" blendMode=\"{name}\"")
}

fn quality(q: Quality) -> u8 {
    match q {
        Quality::Low => 1,
        Quality::Medium => 2,
        Quality::High => 3,
    }
}

fn colour(key: &str, alpha: &str, c: peniko::Color) -> String {
    let [r, g, b, a] = c.to_rgba8().to_u8_array();
    let mut out = format!(" {key}=\"#{r:02X}{g:02X}{b:02X}\"");
    if a < 255 {
        out.push_str(&format!(" {alpha}=\"{}\"", f64::from(a) / 255.0));
    }
    out
}

fn flag(key: &str, on: bool) -> String {
    if on { format!(" {key}=\"true\"") } else { String::new() }
}

/// The `<filters>` of a placed copy, or nothing. A gradient map is
/// BuzzAnimate's own and has no place in the file.
pub(super) fn filters_xml(filters: &[Filter], indent: usize) -> String {
    let pad = " ".repeat(indent);
    let mut inside = String::new();
    for filter in filters {
        let written = match &filter.kind {
            FilterKind::Blur { x, y, quality: q } => {
                format!("BlurFilter blurX=\"{x}\" blurY=\"{y}\" quality=\"{}\"", quality(*q))
            }
            FilterKind::Glow { x, y, strength, color, inner, knockout, quality: q } => format!(
                "GlowFilter blurX=\"{x}\" blurY=\"{y}\"{} strength=\"{strength}\"{}{} quality=\"{}\"",
                colour("color", "alpha", *color),
                flag("inner", *inner),
                flag("knockout", *knockout),
                quality(*q),
            ),
            FilterKind::DropShadow { x, y, strength, angle, distance, color, inner, knockout, hide_object, quality: q } => {
                format!(
                    "DropShadowFilter angle=\"{}\" blurX=\"{x}\" blurY=\"{y}\"{} distance=\"{distance}\" strength=\"{strength}\"{}{}{} quality=\"{}\"",
                    angle.to_degrees(),
                    colour("color", "alpha", *color),
                    flag("inner", *inner),
                    flag("knockout", *knockout),
                    flag("hideObject", *hide_object),
                    quality(*q),
                )
            }
            FilterKind::Bevel { x, y, strength, angle, distance, highlight, shadow, kind, knockout, quality: q } => format!(
                "BevelFilter angle=\"{}\" blurX=\"{x}\" blurY=\"{y}\" distance=\"{distance}\"{}{} strength=\"{strength}\" type=\"{}\"{} quality=\"{}\"",
                angle.to_degrees(),
                colour("highlightColor", "highlightAlpha", *highlight),
                colour("shadowColor", "shadowAlpha", *shadow),
                match kind {
                    BevelKind::Inner => "inner",
                    BevelKind::Outer => "outer",
                    BevelKind::Full => "full",
                },
                flag("knockout", *knockout),
                quality(*q),
            ),
            FilterKind::Adjust(a) => format!(
                "AdjustColorFilter brightness=\"{}\" contrast=\"{}\" saturation=\"{}\" hue=\"{}\"",
                a.brightness, a.contrast, a.saturation, a.hue
            ),
            FilterKind::GradientMap(_) => continue,
        };
        let off = if filter.enabled { "" } else { " isEnabled=\"false\"" };
        inside.push_str(&format!("{pad}  <{written}{off}/>\n"));
    }
    if inside.is_empty() { inside } else { format!("{pad}<filters>\n{inside}{pad}</filters>\n") }
}
