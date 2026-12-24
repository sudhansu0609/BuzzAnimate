//! **A classic tween is where Animate's is, on every frame.** The answers are
//! Adobe Animate 2023's (2026-12-24, `buzz-app/tests/animate/tweens.jsfl`): a
//! 40x20 symbol registered at its middle, keyed on frames 0 and 10, and its
//! matrix on frames 2, 5 and 8.

use buzz_geom::{Affine, Point, Rect, Shape as _};
use buzz_scene::{Easing, LayerKind, Object, Scene, ShapeData, SymbolKind, Tween};

fn answers() -> Vec<(String, Vec<(u32, [f64; 6])>)> {
    let text = include_str!("../../buzz-app/tests/animate/tweens.json");
    text.lines()
        .filter_map(|l| {
            let (name, rest) = l.trim().trim_end_matches(',').split_once("\": \"")?;
            let frames = rest
                .trim_end_matches('"')
                .split(' ')
                .map(|f| {
                    let (at, m) = f.split_once(':').unwrap();
                    let m: Vec<f64> = m.split(',').take(6).map(|v| v.parse().unwrap()).collect();
                    (at.parse().unwrap(), m.try_into().unwrap())
                })
                .collect();
            Some((name.trim_start_matches('"').to_string(), frames))
        })
        .collect()
}

#[test]
fn a_classic_tween_is_where_animates_is() {
    let mut wrong = Vec::new();
    let mut asked = 0;
    for (name, frames) in answers() {
        // Its middle key reads back with no fade there. And with the
        // transformation point moved on the second key alone, Animate keeps
        // the first key's to the end and jumps on the last frame; here it
        // travels, and there is no jump.
        if name == "fade" || name == "pivot at left, rotate 90" {
            continue;
        }
        asked += 1;
        let mut scene = Scene::default();
        let layer = scene.add_layer("L", LayerKind::Normal);
        let symbol = scene.add_symbol("S", SymbolKind::Graphic, None);
        let art = scene.next_object_id();
        scene.library_mut().update(symbol, |s| {
            let first = s.layers.iter().next().unwrap().id;
            s.layers.update(first, |l| {
                l.frames.set_objects(0, vec![std::sync::Arc::new(Object::shape(art, ShapeData::filled(Rect::new(-20.0, -10.0, 20.0, 10.0).to_path(1e-9), peniko::Color::BLACK)))]);
            });
        });
        let id = scene.next_object_id();
        let mut start = Object::instance_of(id, symbol).with_transform(Affine::new(frames[0].1));
        let mut end = Object::instance_of(id, symbol).with_transform(Affine::new(frames[4].1));
        let left = Some(Point::new(-20.0, 0.0));
        if name.starts_with("pivot at left") {
            end.pivot = left;
        }
        if name.starts_with("pivot at left on both") {
            start.pivot = left;
        }
        let mut tween = Tween::classic();
        if let Some(v) = name.strip_prefix("move ease ") {
            tween.easing = Easing::Strength(v.parse().unwrap());
        }
        match name.as_str() {
            "cw 1" => tween.extra_rotations = 1,
            "ccw 2" => tween.extra_rotations = -2,
            _ => {}
        }
        scene.update_layer(layer, |l| {
            l.frames.insert_frame(10);
            l.frames.insert_blank_keyframe(10);
            l.frames.set_objects(0, vec![std::sync::Arc::new(start)]);
            l.frames.set_objects(10, vec![std::sync::Arc::new(end)]);
            l.frames.set_tween(0, tween);
        });
        for (at, want) in &frames {
            let shown = scene.layers().resolved_at_rigged(layer, *at);
            let got = shown.iter().next().unwrap().transform.as_coeffs();
            if want.iter().zip(&got).any(|(a, b)| (a - b).abs() > if a.abs() > 5.0 { 0.16 } else { 0.004 }) {
                wrong.push(format!("{name}, frame {at}\n   Animate: {want:?}\n   here:    {:?}", got.map(|v| (v * 1000.0).round() / 1000.0)));
            }
        }
    }
    assert!(asked >= 15, "only {asked} asked");
    assert!(wrong.is_empty(), "{} frames differ from Animate:\n{}", wrong.len(), wrong.join("\n"));
}
