use std::time::{Duration, Instant};
use cosmic_text::FontSystem;
use crabpad_runtime::vline::{Tree, VLayout, Style, parse_ops, sheet::ThemeKind, paint::{paint, PaintOp}};
use crabpad_runtime::vline::animation::{TransitionTimeline, AnimationTimeline};

fn fixture(declarations: &[(&str, &str)]) -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1e",
        "y\x1f2\x1fbox-sizing\x1fborder-box\x1ey\x1f2\x1fwidth\x1f80px\x1ey\x1f2\x1fheight\x1f60px\x1ey\x1f2\x1fborder\x1f4px solid red",
    )));
    for (key, value) in declarations { set(&mut tree, key, value); }
    tree
}

fn set(tree: &mut Tree, key: &str, value: &str) {
    tree.replay(&parse_ops(&format!("y\x1f2\x1f{key}\x1f{value}")));
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const GREEN: [f32; 4] = [0.0, 128.0/255.0, 0.0, 1.0];
const YELLOW: [f32; 4] = [1.0, 1.0, 0.0, 1.0];

#[test]
fn four_border_color_tokens_expand_in_css_edge_order_and_reset_earlier_longhands() {
    let mut style = Style::default();
    assert!(style.apply("border-color", "red green blue yellow"));
    assert_eq!(style.effective_border_colors(), [Some(RED), Some(GREEN), Some(BLUE), Some(YELLOW)]);
    assert!(style.apply("border-right-color", "blue"));
    assert_eq!(style.effective_border_colors()[1], Some(BLUE));
    assert!(style.apply("border-color", "red green"));
    assert_eq!(style.effective_border_colors(), [Some(RED), Some(GREEN), Some(RED), Some(GREEN)]);
    assert!(style.apply("border-color", "yellow"));
    assert_eq!(style.effective_border_colors(), [Some(YELLOW); 4]);
}

#[test]
fn border_current_color_is_resolved_after_cascade_without_recoloring_other_edges() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = fixture(&[("border-right-color", "currentColor"), ("color", "blue")]);
        tree.resolve_native_styles_scaled(ThemeKind::Light, 160.0, 140.0, dpi);
        assert_eq!(tree.get(2).unwrap().style.effective_border_colors(),
            [Some(RED), Some(BLUE), Some(RED), Some(RED)]);
        set(&mut tree, "color", "green");
        tree.resolve_native_styles_scaled(ThemeKind::Light, 160.0, 140.0, dpi);
        assert_eq!(tree.get(2).unwrap().style.effective_border_colors()[1], Some(GREEN));
    }
}

#[test]
fn invalid_border_values_preserve_all_previously_valid_edges() {
    let mut style = Style::default();
    assert!(style.apply("border", "3px solid red"));
    for (key, value) in [("border", "-2px solid blue"), ("border", "3px dashed blue"),
        ("border", "1px 2px solid blue"), ("border-width", "1px -2px"),
        ("border-color", "red green blue yellow black"), ("border-right-color", "unknown-color"),
        ("border-left-width", "NaNpx")] {
        let before = style.clone();
        assert!(!style.apply(key, value), "unsupported/invalid border value must be diagnosed: {key}: {value}");
        assert_eq!(style, before, "invalid declaration must not partially modify borders: {key}: {value}");
    }
}

fn animated(tree: &Tree, transitions: &mut TransitionTimeline, animations: &mut AnimationTimeline, now: Instant, dpi: f32) -> Tree {
    let mut frame = tree.clone();
    frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 160.0, 140.0, dpi,
        &Default::default(), Default::default(), transitions, animations, now);
    frame
}

#[test]
fn border_color_transition_samples_each_edge_and_paints_the_presented_not_author_color() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = fixture(&[("transition", "border-color 100ms linear")]);
        let mut transitions = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let start = Instant::now();
        animated(&tree, &mut transitions, &mut animations, start, dpi);
        set(&mut tree, "border-right-color", "blue");
        animated(&tree, &mut transitions, &mut animations, start, dpi);
        let frame = animated(&tree, &mut transitions, &mut animations, start + Duration::from_millis(50), dpi);
        let purple = [0.5, 0.0, 0.5, 1.0];
        assert_eq!(frame.get(2).unwrap().style.effective_border_colors(),
            [Some(RED), Some(purple), Some(RED), Some(RED)], "each edge is a typed transition longhand");
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&frame, 160.0*dpi, 140.0*dpi, Some(&mut font)).unwrap();
        assert!(paint(&frame, &layout, &mut font).quads.iter().any(|quad| quad.color == purple),
            "GPU input must use the same presented midpoint");
        assert_eq!(tree.get(2).unwrap().inline_style.iter().find(|(key, _)| key == "border-right-color").unwrap().1, "blue");
        animated(&tree, &mut transitions, &mut animations, start + Duration::from_millis(100), dpi);
        assert_eq!(transitions.deadline(), None);
    }
}

#[test]
fn border_color_keyframes_expand_shorthands_and_preserve_unanimated_edges() {
    let mut tree = fixture(&[("animation", "edge 100ms linear forwards")]);
    tree.styles = crabpad_runtime::vline::cssrules::StyleSet::new("", "",
        "@edge\t0\tborder-right-color\tred\n@edge\t10000\tborder-right-color\tblue\n", "");
    let mut transitions = TransitionTimeline::default();
    let mut animations = AnimationTimeline::default();
    let start = Instant::now();
    animated(&tree, &mut transitions, &mut animations, start, 1.0);
    let frame = animated(&tree, &mut transitions, &mut animations, start + Duration::from_millis(50), 1.0);
    assert_eq!(frame.get(2).unwrap().style.effective_border_colors(),
        [Some(RED), Some([0.5,0.0,0.5,1.0]), Some(RED), Some(RED)]);
    animated(&tree, &mut transitions, &mut animations, start + Duration::from_millis(100), 1.0);
    assert_eq!(animations.deadline(), None);
}

#[test]
fn translucent_unequal_edges_are_not_double_blended_and_have_a_gpu_negative_control() {
    use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = fixture(&[("border-top", "2px solid rgba(255,0,0,.5)"),
            ("border-right", "3px solid rgba(0,0,255,.5)"), ("border-bottom", "4px solid rgba(0,255,0,.5)"),
            ("border-left", "5px solid rgba(255,255,0,.5)"), ("opacity", "0.5")]);
        tree.resolve_native_styles_scaled(ThemeKind::Light, 160.0, 140.0, dpi);
        let mut font = FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 160.0*dpi, 140.0*dpi, Some(&mut font)).unwrap();
        assert_eq!(layout.rects[&2].w, 80.0*dpi, "pixel oracle uses the declared border box");
        assert_eq!(layout.rects[&2].h, 60.0*dpi);
        let painted = paint(&tree, &layout, &mut font);
        let mut renderer = Renderer::new_offscreen((160.0*dpi) as u32, (140.0*dpi) as u32);
        renderer.set_clear([1.0; 4]);
        let mut scene = Scene::new(&mut font);
        scene.set_background(&painted.quads);
        renderer.upload(&mut scene);
        let draw = |borders: bool| painted.order.iter().filter_map(|op| match *op {
            PaintOp::Quad(index) => borders.then_some(SceneDraw::Quad(index)),
            PaintOp::PushOpacity(alpha) => Some(SceneDraw::PushOpacity(alpha)), PaintOp::PopOpacity => Some(SceneDraw::PopOpacity),
            PaintOp::PushTransform(matrix) => Some(SceneDraw::PushTransform(matrix)), PaintOp::PopTransform => Some(SceneDraw::PopTransform),
            PaintOp::Clip(clip) => Some(SceneDraw::Clip(clip)), _ => None,
        }).collect();
        renderer.set_draw_order(draw(true));
        renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
        let (width, height, pixels) = renderer.read_offscreen();
        let pixel = |x: f32, y: f32| { let i = ((y*dpi) as usize*width as usize + (x*dpi) as usize)*4; &pixels[i..i+4] };
        for (x, y, expected) in [(40.0,21.0,[255,191,191,255]), (98.0,40.0,[191,191,255,255]),
            (40.0,79.0,[191,255,191,255]), (22.0,40.0,[255,255,191,255]), (22.0,21.0,[255,191,191,255])] {
            assert!(pixel(x,y).iter().zip(expected).all(|(actual, expected)| actual.abs_diff(expected) <= 1),
                "border alpha applies once: dpi={dpi} sample=({x},{y}) actual={:?} expected={expected:?} frame={width}x{height}", pixel(x,y));
        }
        assert_eq!(pixel(40.0,40.0), [255;4], "transparent owner remains hollow");
        renderer.set_draw_order(draw(false)); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
        assert_ne!(pixels, renderer.read_offscreen().2, "same-consumer negative control must change pixels");
    }
}
