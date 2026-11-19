use crabpad_runtime::render::{image_visibility, SceneDraw};
use crabpad_runtime::vline::transform::{Affine, RoundedClip};

#[test]
fn image_wakes_follow_viewport_clip_and_opacity_without_reindexing_draws() {
    let rects = [[2.0, 2.0, 8.0, 8.0], [120.0, 2.0, 8.0, 8.0], [2.0, 2.0, 8.0, 8.0], [2.0, 2.0, 8.0, 8.0]];
    let order = [SceneDraw::Image(0), SceneDraw::Image(1), SceneDraw::PushOpacity(0.0), SceneDraw::Image(2), SceneDraw::PopOpacity,
        SceneDraw::Clip(Some([30.0, 30.0, 10.0, 10.0])), SceneDraw::Image(3), SceneDraw::Clip(None)];
    assert_eq!(image_visibility(&order, &rects, (100, 100)).unwrap(), [true, false, false, false]);
    assert_eq!(image_visibility(&[SceneDraw::Image(0)], &rects, (0, 0)).unwrap(), [false; 4]);
    assert!(image_visibility(&[SceneDraw::Image(4)], &rects, (100, 100)).is_err(), "invalid index cannot silently choose another image");
}

#[test]
fn image_wakes_use_the_paint_transform_and_restore_frozen_masks() {
    let rects = [[2.0, 2.0, 8.0, 8.0]; 3];
    let transform = Affine([0.0, 1.0, -1.0, 0.0, 70.0, 20.0]);
    let outside = RoundedClip::uniform([80.0, 80.0, 10.0, 10.0], 2.0, Affine::IDENTITY);
    let order = [SceneDraw::Clip(Some([0.0, 0.0, 20.0, 20.0])), SceneDraw::PushTransform(transform),
        SceneDraw::Clip(None), SceneDraw::Image(0), SceneDraw::PopTransform, SceneDraw::Clip(None),
        SceneDraw::PushRoundedClip(outside), SceneDraw::Image(1), SceneDraw::PopRoundedClip,
        SceneDraw::PushTransform(transform), SceneDraw::Image(2), SceneDraw::PopTransform];
    assert_eq!(image_visibility(&order, &rects, (100, 100)).unwrap(), [false, false, true]);
}
