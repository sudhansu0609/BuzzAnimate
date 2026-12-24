//! **Classic motion guides**: a Guided layer's classic tween travels along the
//! line drawn on the guide layer above it.
//!
//! The kinds were here from the start and the Layer panel promised it, and the
//! object went straight from key to key all the same (2026-12-24, found against
//! Animate). Measured there: it goes by distance along the line, eased as the
//! tween is; the transformation point rides the line; and Orient to Path adds
//! however far the line has turned, less the share of its whole turn the tween
//! has already spent, so both keyframes stay exactly as they were posed.

use buzz_geom::{Affine, PathEl, Point, Vec2};

use crate::layer::{LayerId, LayerKind, LayerStack};
use crate::object::{Object, ObjectKind};
use crate::time::AtTime;
use crate::timeline::ResolvedFrame;
use crate::tween::{EasedProgress, TweenKind, classic_partners, interpolate_objects};

/// One unbroken line, and how far along it each corner is.
struct Track {
    points: Vec<Point>,
    along: Vec<f64>,
}

impl Track {
    fn new(points: Vec<Point>) -> Option<Self> {
        let mut far = 0.0;
        let along: Vec<f64> = points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                far += if i > 0 { points[i - 1].distance(*p) } else { 0.0 };
                far
            })
            .collect();
        (far > 1e-6).then_some(Self { points, along })
    }

    fn length(&self) -> f64 {
        self.along.last().copied().unwrap_or(0.0)
    }

    /// The nearest place on the line: how far off, and how far along.
    fn nearest(&self, p: Point) -> (f64, f64) {
        let mut best = (f64::INFINITY, 0.0);
        for (i, w) in self.points.windows(2).enumerate() {
            let side = w[1] - w[0];
            let long = side.hypot2();
            let t = if long > 0.0 { ((p - w[0]).dot(side) / long).clamp(0.0, 1.0) } else { 0.0 };
            let off = (w[0] + side * t).distance(p);
            if off < best.0 - 1e-9 {
                best = (off, self.along[i] + side.hypot() * t);
            }
        }
        best
    }

    /// Where the line is, `at` along it, and which way it is going there.
    fn at(&self, at: f64) -> (Point, f64) {
        let i = self.along.partition_point(|a| *a <= at).clamp(1, self.points.len() - 1);
        let (a, b) = (self.points[i - 1], self.points[i]);
        let side = b - a;
        let t = if side.hypot() > 0.0 { ((at - self.along[i - 1]) / side.hypot()).clamp(0.0, 1.0) } else { 0.0 };
        (a + side * t, side.y.atan2(side.x))
    }
}

/// The lines among `objects`, pieces that meet end to end joined up.
fn tracks(objects: &[std::sync::Arc<Object>]) -> Vec<Track> {
    let mut lines: Vec<Vec<Point>> = Vec::new();
    let mut gather = |object: &Object| {
        let ObjectKind::Shape(shape) = &object.kind else { return };
        let path = object.transform * shape.path.clone();
        let mut line: Vec<Point> = Vec::new();
        kurbo::flatten(path.elements().iter().copied(), 0.1, |el| match el {
            PathEl::MoveTo(p) => {
                lines.push(std::mem::take(&mut line));
                line.push(p);
            }
            PathEl::LineTo(p) => line.push(p),
            PathEl::ClosePath => line.extend(line.first().copied()),
            _ => {}
        });
        lines.push(line);
    };
    fn walk(object: &Object, gather: &mut dyn FnMut(&Object)) {
        match &object.kind {
            ObjectKind::Group(children) => {
                for child in children.iter() {
                    let mut child = (**child).clone();
                    child.transform = object.transform * child.transform;
                    walk(&child, gather);
                }
            }
            _ => gather(object),
        }
    }
    objects.iter().for_each(|o| walk(o, &mut gather));
    lines.retain(|l| l.len() > 1);
    let mut i = 0;
    while i < lines.len() {
        let meets = |a: Point, b: Point| a.distance(b) < 0.5;
        let (first, last) = (lines[i][0], lines[i][lines[i].len() - 1]);
        let joined = !meets(first, last);
        let next = (i + 1..lines.len()).find(|&j| {
            let (a, b) = (lines[j][0], lines[j][lines[j].len() - 1]);
            joined && [a, b].iter().any(|e| meets(*e, first) || meets(*e, last))
        });
        let Some(j) = next else {
            i += 1;
            continue;
        };
        let mut other = lines.remove(j);
        if meets(other[0], first) || meets(other[other.len() - 1], first) {
            lines[i].reverse();
        }
        let end = lines[i][lines[i].len() - 1];
        if !meets(other[0], end) {
            other.reverse();
        }
        lines[i].extend(other.into_iter().skip(1));
    }
    lines.into_iter().filter_map(Track::new).collect()
}

fn turn(from: f64, to: f64) -> f64 {
    let full = std::f64::consts::TAU;
    (to - from + full / 2.0).rem_euclid(full) - full / 2.0
}

/// What the Guided layer `id` shows at `at`, or `None` when no guide has a say:
/// no guide, no line on it, no tween, or a line nowhere near the object.
pub(crate) fn along_the_guide(stack: &LayerStack, id: LayerId, at: impl AtTime, reference: Option<Affine>) -> Option<ResolvedFrame<'static>> {
    let layer = stack.get(id)?;
    if layer.kind != LayerKind::Guided {
        return None;
    }
    let keys = layer.frames.keyframes();
    let index = keys.iter().rposition(|k| k.start <= at.frame())?;
    let (key, next) = (&keys[index], keys.get(index + 1)?);
    if !matches!(key.tween.kind, TweenKind::Classic | TweenKind::Motion) {
        return None;
    }
    let progress = (at.as_time() - f64::from(key.start)) / f64::from(next.start - key.start);
    if progress <= 0.0 || progress >= 1.0 {
        return None;
    }
    let guide = stack.get(stack.guide_for(id)?)?;
    let tracks = tracks(guide.frames.objects_at(key.start));
    if tracks.is_empty() {
        return None;
    }
    let mut plain = key.tween;
    plain.orient_to_path = false;
    let mut shown = interpolate_objects(&key.objects, &next.objects, &plain, key.ease_curve.as_ref(), progress, reference);
    let eased = EasedProgress::compute(&key.tween, key.ease_curve.as_ref(), progress);
    let mut followed = false;
    for ((object, start), partner) in shown.iter_mut().zip(key.objects.iter()).zip(classic_partners(&key.objects, &next.objects)) {
        let Some(end) = partner.map(|j| &next.objects[j]) else { continue };
        // The point that rides the line: the transformation point, or the
        // registration point where there is none.
        let rides = |o: &Object| o.transform * o.pivot.unwrap_or(Point::ORIGIN);
        let (from, to) = (rides(start), rides(end));
        let Some(track) = tracks.iter().min_by(|a, b| {
            let off = |t: &Track| t.nearest(from).0 + t.nearest(to).0;
            off(a).total_cmp(&off(b))
        }) else {
            continue;
        };
        let ((off_a, a), (off_b, b)) = (track.nearest(from), track.nearest(to));
        // Beside the line it keeps its distance; far from it, it is not on it.
        if off_a.max(off_b) > (track.length() * 0.25).max(20.0) {
            continue;
        }
        let ((on_a, way_a), (on_b, way_b)) = (track.at(a), track.at(b));
        let (on, way) = track.at(a + (b - a) * eased.position);
        let beside: Vec2 = (from - on_a) * (1.0 - eased.position) + (to - on_b) * eased.position;
        let now = rides(object);
        object.transform = Affine::translate(on + beside - now) * object.transform;
        if key.tween.orient_to_path {
            let whole = turn(way_a, way_b);
            let angle = turn(way_a, way) - whole * eased.rotation;
            object.transform = Affine::rotate_about(angle, on + beside) * object.transform;
        }
        followed = true;
    }
    followed.then_some(ResolvedFrame::Tweened(shown))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scene, ShapeData, StrokeSpec, SymbolKind, tween::Tween};
    use peniko::Color;

    /// Animate 2023's own chart: a line from (975, 345) to (1150, 450) and on
    /// to (980, 600), drawn as two lines, and an object from one end to the
    /// other in 23 frames.
    fn chart(orient: bool) -> (Scene, LayerId) {
        let mut scene = Scene::default();
        let rider = scene.add_layer("rider", LayerKind::Guided);
        let track = scene.add_layer("track", LayerKind::Guide);
        for ends in [[(975.0, 345.0), (1150.0, 450.0)], [(980.0, 600.0), (1150.0, 450.0)]] {
            let mut path = buzz_geom::BezPath::new();
            path.move_to(ends[0]);
            path.line_to(ends[1]);
            let mut line = ShapeData::filled(path, Color::BLACK);
            line.fill = None;
            line.stroke = Some(StrokeSpec::new(Color::BLACK, 1.0));
            let id = scene.next_object_id();
            scene.add_object(track, Object::shape(id, line));
        }
        let symbol = scene.add_symbol("rider", SymbolKind::Graphic, None);
        let id = scene.next_object_id();
        let at = |x: f64, y: f64| Object::instance_of(id, symbol).with_transform(Affine::translate((x, y)));
        scene.update_layer(rider, |l| {
            l.frames.set_objects(0, vec![std::sync::Arc::new(at(975.0, 345.0))]);
            l.frames.insert_keyframe(23);
            l.frames.set_objects(23, vec![std::sync::Arc::new(at(980.0, 600.0))]);
            l.frames.set_tween(0, Tween { orient_to_path: orient, ..Tween::classic() });
        });
        (scene, rider)
    }

    fn pose(scene: &Scene, layer: LayerId, frame: u32) -> (f64, f64, f64) {
        let shown = scene.layers().resolved_at_rigged(layer, frame);
        let [a, b, _, _, x, y] = shown.iter().next().unwrap().transform.as_coeffs();
        (x, y, b.atan2(a).to_degrees())
    }

    #[test]
    fn a_guided_layer_follows_the_line_on_its_guide() {
        let (scene, rider) = chart(false);
        assert_eq!(pose(&scene, rider, 0), (975.0, 345.0, 0.0));
        let (x, y, turned) = pose(&scene, rider, 12);
        assert!((x - 1134.6).abs() < 1.5 && (y - 463.6).abs() < 1.5 && turned.abs() < 1e-6, "{x} {y} {turned}");
        assert_eq!(pose(&scene, rider, 23), (980.0, 600.0, 0.0));
    }

    #[test]
    fn orient_to_path_turns_with_the_line_and_keeps_both_keys() {
        let (scene, rider) = chart(true);
        let (_, _, turned) = pose(&scene, rider, 12);
        // Animate: 51 degrees on frame 12, and as keyed at both ends.
        assert!((turned - 51.4).abs() < 1.5, "{turned}");
        assert_eq!((pose(&scene, rider, 0).2, pose(&scene, rider, 23).2), (0.0, 0.0));
    }

    #[test]
    fn a_keyframe_put_in_on_the_way_stays_on_the_line() {
        let (mut scene, rider) = chart(false);
        let shown = pose(&scene, rider, 12);
        assert!(scene.ensure_keyframe(rider, 12));
        assert_eq!(pose(&scene, rider, 12), shown);
        let (x, y, _) = pose(&scene, rider, 6);
        assert!((x - 1071.4).abs() < 1.5 && (y - 402.8).abs() < 1.5, "{x} {y}");
    }

    #[test]
    fn a_shape_tween_changes_colour_and_line_on_the_way() {
        use crate::{Gradient, GradientKind, GradientStop, Paint};
        let mut scene = Scene::default();
        let layer = scene.add_layer("morph", LayerKind::Normal);
        let square = buzz_geom::Shape::to_path(&buzz_geom::Rect::new(0.0, 0.0, 50.0, 50.0), 1e-9);
        let mut first = ShapeData::filled(square, Color::from_rgb8(200, 0, 100));
        first.stroke = Some(StrokeSpec::new(Color::BLACK, 2.0));
        let mut last = first.clone();
        last.fill.as_mut().unwrap().paint = Paint::Solid(Color::from_rgb8(0, 100, 200));
        last.stroke = Some(StrokeSpec::new(Color::WHITE, 6.0));
        let id = scene.next_object_id();
        scene.update_layer(layer, |l| {
            l.frames.set_objects(0, vec![std::sync::Arc::new(Object::shape(id, first.clone()))]);
            l.frames.insert_keyframe(10);
            l.frames.set_objects(10, vec![std::sync::Arc::new(Object::shape(id, last.clone()))]);
            l.frames.set_tween(0, Tween::shape());
        });
        let at = |scene: &Scene| {
            let shown = scene.layers().resolved_at_rigged(layer, 5);
            let ObjectKind::Shape(shape) = &shown.iter().next().unwrap().kind else { panic!() };
            shape.clone()
        };
        let mid = at(&scene);
        assert_eq!(mid.fill.as_ref().unwrap().paint.color().to_rgba8().to_u8_array(), [100, 50, 150, 255]);
        let line = mid.stroke.as_ref().unwrap();
        assert!((line.width - 4.0).abs() < 1e-9 && line.color().to_rgba8().r.abs_diff(128) < 2, "{line:?}");
        // From a flat colour into a ramp: halfway there, not still flat.
        let ramp = Gradient::new(GradientKind::Linear, vec![GradientStop::new(0.0, Color::WHITE), GradientStop::new(1.0, Color::BLACK)]);
        last.fill.as_mut().unwrap().paint = Paint::from(ramp);
        scene.update_layer(layer, |l| {
            l.frames.set_objects(10, vec![std::sync::Arc::new(Object::shape(id, last.clone()))]);
        });
        let Paint::Gradient(mid) = at(&scene).fill.unwrap().paint else { panic!("still flat") };
        assert_eq!((mid.sample(0.0).to_rgba8().to_u8_array(), mid.sample(1.0).to_rgba8().to_u8_array()), ([228, 128, 178, 255], [100, 0, 50, 255]));
    }

    #[test]
    fn with_nothing_to_follow_it_goes_straight() {
        let (mut scene, rider) = chart(false);
        scene.update_layer(rider, |l| l.kind = LayerKind::Normal);
        let (x, _, _) = pose(&scene, rider, 12);
        assert!((x - 977.6).abs() < 0.1, "{x}");
        // A line on the far side of the stage is some other object's.
        let (mut scene, rider) = chart(false);
        let track = scene.layers().guide_for(rider).unwrap();
        scene.update_layer(track, |l| {
            let far: Vec<_> = l.frames.objects_at(0).iter().map(|o| std::sync::Arc::new((**o).clone().with_transform(Affine::translate((-900.0, 0.0))))).collect();
            l.frames.set_objects(0, far);
        });
        let (x, _, _) = pose(&scene, rider, 12);
        assert!((x - 977.6).abs() < 0.1, "{x}");
    }
}
