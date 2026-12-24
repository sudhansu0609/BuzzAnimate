//! Animate's text fields, as text that can still be edited (2026-12-24: a
//! "POLICE" on the side of a car simply was not there).
//!
//! A field is a box: its matrix says where the box's corner is, its runs say
//! what is written and how. Ours is a string with a base look and the runs
//! that differ from it, its first baseline at the origin.

use std::collections::HashMap;
use std::sync::Arc;

use buzz_geom::{Affine, BezPath};
use buzz_scene::{Object, ObjectId, ObjectKind, ShapeData, TextData, TextRun};
use peniko::Color;

/// One `<DOMTextRun>`: what it says, and the look it says it in.
struct Run {
    words: String,
    size: f64,
    family: Option<String>,
    bold: bool,
    italic: bool,
    color: Color,
    align: buzz_text::TextAlign,
}

/// A text field while it is being read.
#[derive(Default)]
pub struct PendingText {
    /// The field's corner, in its own space, and its width.
    left: f64,
    top: f64,
    width: f64,
    /// One line however long, rather than broken at the width.
    grows: bool,
    placed: Option<Affine>,
    words: String,
    runs: Vec<Run>,
}

impl PendingText {
    pub fn new(attrs: &HashMap<String, String>) -> Self {
        let number = |k: &str| attrs.get(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        Self {
            left: number("left"),
            top: number("top"),
            width: number("width"),
            grows: attrs.get("autoExpand").is_some_and(|v| v == "true"),
            ..Default::default()
        }
    }

    /// The field's own matrix, which is the first one in it.
    pub fn place(&mut self, matrix: Affine) {
        self.placed.get_or_insert(matrix);
    }

    pub fn says(&mut self, words: &str) {
        // A paragraph ends with a carriage return.
        self.words.push_str(&words.replace("\r\n", "\n").replace('\r', "\n"));
    }

    /// `<DOMTextAttrs>`, which comes after the words it is about.
    pub fn looks(&mut self, attrs: &HashMap<String, String>, color: Color) {
        let words = std::mem::take(&mut self.words);
        if words.is_empty() {
            return;
        }
        let (family, bold, italic) = attrs.get("face").map_or((None, false, false), |face| family_of(face));
        self.runs.push(Run {
            words,
            size: attrs.get("size").and_then(|v| v.parse().ok()).unwrap_or(12.0),
            family,
            bold,
            italic,
            color,
            align: match attrs.get("alignment").map(String::as_str) {
                Some("center") => buzz_text::TextAlign::Centre,
                Some("right") => buzz_text::TextAlign::Right,
                _ => buzz_text::TextAlign::Left,
            },
        });
    }

    /// The finished object, or `None` for a field with nothing written in it
    /// (or no font anywhere to write it with).
    pub fn finish(mut self, mut id: impl FnMut() -> ObjectId) -> Option<Object> {
        if let Some(last) = self.runs.last_mut() {
            // Animate ends the last paragraph too; a line under it says nothing.
            let kept = last.words.trim_end_matches('\n').len();
            last.words.truncate(kept);
        }
        self.runs.retain(|r| !r.words.is_empty());
        let base = self.runs.first()?;
        let (size, align, color) = (base.size, base.align, base.color);
        let style = buzz_text::FontStyle::new(base.bold, base.italic);
        let font = base.family.clone();

        let mut content: String = self.runs.iter().map(|r| r.words.as_str()).collect();
        if !self.grows && self.width > 0.0 {
            content = wrapped(&content, self.width, |line| buzz_text::measure_styled(line, size, font.as_deref(), style).0);
        }
        let mut runs = Vec::new();
        let mut at = 0;
        for run in &self.runs {
            let long = run.words.chars().count();
            let same = run.size == size && run.family == font && (run.bold, run.italic) == (style.bold, style.italic) && run.color == color;
            if !same {
                runs.push(TextRun {
                    start: at,
                    end: at + long,
                    bold: Some(run.bold),
                    italic: Some(run.italic),
                    size: Some(run.size),
                    color: Some(run.color),
                    font: run.family.clone(),
                });
            }
            at += long;
        }

        let data = TextData { content, size, font, style, align, runs };
        let kind = if data.runs.is_empty() {
            let path = buzz_text::outline_styled(&data.content, size, data.font.as_deref(), style, align)?;
            ObjectKind::Shape(ShapeData::filled(path, color))
        } else {
            let spans = buzz_scene::partition_text_runs(&data.content, size, data.font.as_deref(), style, color, &data.runs);
            let looks: Vec<buzz_text::TextSpan> = spans.iter().map(|(s, _)| s.clone()).collect();
            let mut drawn = vec![BezPath::new(); spans.len()];
            for (path, i) in buzz_text::outline_runs(&data.content, size, data.font.as_deref(), style, align, &looks) {
                drawn[i].extend(path.elements().iter().copied());
            }
            ObjectKind::Group(
                drawn
                    .into_iter()
                    .zip(&spans)
                    .map(|(path, (_, color))| Arc::new(Object::shape(id(), ShapeData::filled(path, *color))))
                    .collect(),
            )
        };

        // Our lines are lined up within the widest of them; the field's, within
        // the box.
        let wide = buzz_text::measure_styled(&data.content, size, data.font.as_deref(), style).0;
        let aside = match align {
            buzz_text::TextAlign::Centre => (self.width - wide) / 2.0,
            buzz_text::TextAlign::Right => self.width - wide,
            _ => 0.0,
        };
        let tallest = self.runs.iter().map(|r| r.size).fold(size, f64::max);
        let down = buzz_text::ascent(tallest, data.font.as_deref(), style);
        let mut object = Object::shape(id(), ShapeData::filled(BezPath::new(), color));
        object.kind = kind;
        object.transform =
            self.placed.unwrap_or_default() * Affine::translate((self.left + aside, self.top + down));
        object.text = Some(data);
        Some(object)
    }
}

/// Break `text` at its spaces so no line is wider than `width`, keeping every
/// character where it was: a space becomes the line end, so runs still count.
fn wrapped(text: &str, width: f64, measure: impl Fn(&str) -> f64) -> String {
    // A field drawn round its own words is as wide as they are, to a rounding.
    let most = width * 1.02 + 2.0;
    text.split('\n')
        .map(|line| {
            let mut out = String::new();
            let mut current = String::new();
            for word in line.split(' ') {
                let longer = if current.is_empty() { word.to_string() } else { format!("{current} {word}") };
                if !current.is_empty() && measure(&longer) > most {
                    out.push_str(&current);
                    out.push('\n');
                    current = word.to_string();
                } else {
                    current = longer;
                }
            }
            out + &current
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The installed family behind a PostScript face name, and which cut of it:
/// `TimesNewRomanPS-BoldItalicMT` is Times New Roman, bold and italic.
fn family_of(face: &str) -> (Option<String>, bool, bool) {
    let flat = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
    let (name, cut) = face.split_once(['-', ',']).unwrap_or((face, ""));
    let cut = flat(cut);
    let mut name = flat(name);
    let families = buzz_text::font_families();
    loop {
        if let Some(found) = families.iter().find(|f| flat(&f.name) == name) {
            return (Some(found.name.clone()), cut.contains("bold") || cut.contains("black"), cut.contains("italic") || cut.contains("oblique"));
        }
        let Some(shorter) = ["psmt", "mt", "ps", "regular", "roman"].iter().find_map(|end| name.strip_suffix(end)) else {
            break;
        };
        name = shorter.to_string();
    }
    // Not installed here: kept by name, so the file still says what it wants.
    let spaced = face.split('-').next().unwrap_or(face).to_string();
    (Some(spaced), cut.contains("bold"), cut.contains("italic"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_broken_at_a_space_and_nothing_moves() {
        let w = wrapped("one two three", 8.0, |l| l.chars().count() as f64);
        assert_eq!(w, "one two\nthree");
        assert_eq!(w.chars().count(), "one two three".chars().count());
        assert_eq!(wrapped("one two", 7.0, |l| l.chars().count() as f64), "one two");
    }
}
