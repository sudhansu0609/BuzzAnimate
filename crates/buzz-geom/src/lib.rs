//! Geometry foundation for BuzzAnimate.
//!
//! Everything here is `f64`. That is the whole point: Adobe Animate stores
//! coordinates as *twips* (signed 32-bit fixed point at 1/20 px) and rasterises
//! in `f32`, which is why its zoom stops at 2000%. BuzzAnimate stores document
//! coordinates as `f64` and never lets a large magnitude reach the GPU.
//!
//! See [`camera`] for the mechanism that makes unbounded zoom actually work.

pub mod boolean;
pub mod brush;
pub mod camera;
pub mod clip;
pub mod edit;
pub mod hit;
pub mod path_edit;
pub mod projection;
pub mod recognise;
pub mod stroke_fill;
pub mod warp;

pub use boolean::{BoolOp, BooleanOptions, FillMode, boolean, boolean_many, boolean_parts, union_all};
pub use brush::{
    BrushBudget, BrushOutput, BrushProfile, BrushSpine, Conditioning, PatternFit, StampPlan, StrokeBend, StrokeSample,
    TaperEnds, TipShape, WidthResponse, catmull_rom, catmull_rom_tense, centreline, fluid_outline,
    stabilise, stamp_along, stamp_transforms, straighten_drawing,
};
pub use camera::{Camera, RebasedTransform, RenderSplit};
pub use clip::RenderClip;
pub use edit::{
    DashPattern, StrokeStyle, curvier, cut_line, dash_lengths, dash_path, expand_fill, optimize_path, outline_stroke, smooth, without_piece_at,
    is_ink_lines, smoother, split_disjoint, straighten, straighter, turns_backwards, wound_forward,
};
pub use hit::{
    Hit, HitPart, HitTarget, NearestPoint, fill_contains, hit_test_all, hit_test_topmost,
};
pub use path_edit::{
    Anchor, AnchorHandles, Handle, HandleSide, anchor_handles, anchors, delete_anchors, handles,
    SegmentHit, bend_segment, is_smooth, move_anchor, move_anchors, move_handle, nearest_anchor,
    nearest_segment, pull_out_handles, split_segment,
};
pub use projection::Projection;
pub use recognise::{Recognised, Tolerance, recognise};
pub use stroke_fill::FillSpine;
pub use warp::{BilinearWarp, bilinear_warp, drag_corner, map_points, subdivide, subdivide_longer_than};

/// Re-exported so downstream crates share one `kurbo` and one notion of `Point`.
pub use kurbo::{Affine, BezPath, Circle, Line, PathEl, Point, Rect, Shape, Size, Vec2};
