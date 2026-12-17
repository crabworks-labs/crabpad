use std::time::{Duration, Instant};
use cosmic_text::FontSystem;
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{Tree, VLayout, Style, parse_ops, sheet::ThemeKind, paint::{paint, PaintOp}};
use crabpad_runtime::vline::animation::{TransitionTimeline, AnimationTimeline};

fn page(width: f32, height: f32, declarations: &[(&str, &str)]) -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fbutton\x1ei\x1f2\x1f1\x1f-\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1e",
        "y\x1f2\x1fbox-sizing\x1fborder-box\x1ey\x1f2\x1fbackground\x1fred\x1ep\x1f2\x1fonClick\x1f1",
    )));
    for (key, value) in [("width", format!("{width}px")), ("height", format!("{height}px"))] {
        set(&mut tree, 2, key, &value);
    }
    for (key, value) in declarations { set(&mut tree, 2, key, value); }
    tree
}

fn set(tree: &mut Tree, id: u32, key: &str, value: &str) {
    tree.replay(&parse_ops(&format!("y\x1f{id}\x1f{key}\x1f{value}")));
}

fn layout(tree: &mut Tree, dpi: f32) -> VLayout {
    tree.resolve_native_styles_scaled(ThemeKind::Light, 180.0, 140.0, dpi);
    VLayout::build_with_font(tree, 180.0*dpi, 140.0*dpi, Some(&mut FontSystem::new())).unwrap()
}

fn render(tree: &Tree, layout: &VLayout) -> (u32, u32, Vec<u8>) {
    let mut font = FontSystem::new();
    let painted = paint(tree, layout, &mut font);
    assert!(painted.texts.is_empty() && painted.images.is_empty());
    let mut renderer = Renderer::new_offscreen(layout.viewport.0 as u32, layout.viewport.1 as u32);
    renderer.set_clear([1.0;4]);
    let mut scene = Scene::new(&mut font);
    scene.set_background(&painted.quads); scene.set_shadows(&painted.shadows);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Shadow(i) => SceneDraw::Shadow(i),
        PaintOp::Text(i) => SceneDraw::Text(i), PaintOp::Image(i) => SceneDraw::Image(i),
        PaintOp::Clip(c) => SceneDraw::Clip(c),
        PaintOp::PushOpacity(a) => SceneDraw::PushOpacity(a), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(m) => SceneDraw::PushTransform(m), PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(c) => SceneDraw::PushRoundedClip(c), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
    }).collect());
    renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    renderer.read_offscreen()
}

fn at(frame: &(u32,u32,Vec<u8>), dpi: f32, x: f32, y: f32) -> [u8;4] {
    let i = (((y*dpi) as u32*frame.0 + (x*dpi) as u32)*4) as usize;
    frame.2[i..i+4].try_into().unwrap()
}

#[test]
fn corner_longhands_keep_other_corners_square_in_pixels_and_both_hit_paths() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,60.0, &[("border-top-left-radius", "30px")]);
        let layout = layout(&mut tree,dpi);
        let frame = render(&tree,&layout);
        for (x,y,color,hit) in [(21.0,21.0,[255;4],None), (98.0,21.0,[255,0,0,255],Some(2)),
            (21.0,78.0,[255,0,0,255],Some(2)), (98.0,78.0,[255,0,0,255],Some(2)), (50.0,50.0,[255,0,0,255],Some(2))] {
            assert_eq!(at(&frame,dpi,x,y),color,"corner color: dpi={dpi} point=({x},{y}) frame={}x{}",frame.0,frame.1);
            assert_eq!(layout.hit_test(&tree,x*dpi,y*dpi),hit,"corner activation uses the presented curve");
            assert_eq!(layout.hit_test_deep(&tree,x*dpi,y*dpi).filter(|id|*id!=1),hit,"deep target uses the same curve");
        }
    }
}

#[test]
fn four_corner_shorthand_and_longhand_order_do_not_reduce_to_the_first_radius() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,60.0, &[("border-radius","24px 0 18px 0"), ("border-bottom-left-radius","12px")]);
        let first = layout(&mut tree,dpi);
        assert_eq!(first.hit_test(&tree,21.0*dpi,21.0*dpi),None);
        assert_eq!(first.hit_test(&tree,98.0*dpi,21.0*dpi),Some(2));
        assert_eq!(first.hit_test(&tree,98.0*dpi,78.0*dpi),None);
        assert_eq!(first.hit_test(&tree,21.0*dpi,78.0*dpi),None);
        set(&mut tree,2,"border-radius","0");
        let reset = layout(&mut tree,dpi);
        assert_eq!(reset.rects[&2],first.rects[&2],"radius reset never changes layout dimensions");
        assert_eq!(reset.hit_test(&tree,21.0*dpi,78.0*dpi),Some(2),"later shorthand resets earlier corner longhands");
    }
}

#[test]
fn percentage_radii_resolve_width_and_height_separately_for_a_real_ellipse() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,40.0,&[("border-radius","50%")]);
        let layout = layout(&mut tree,dpi);
        let frame = render(&tree,&layout);
        assert_eq!(at(&frame,dpi,30.0,24.0),[255;4],"80x40 ellipse is not a 20px circular capsule: dpi={dpi}");
        assert_eq!(layout.hit_test(&tree,30.0*dpi,24.0*dpi),None);
        assert_eq!(at(&frame,dpi,60.0,22.0),[255,0,0,255]);
        assert_eq!(layout.hit_test(&tree,60.0*dpi,22.0*dpi),Some(2));
    }
}

#[test]
fn elliptical_corner_syntax_and_invalid_declarations_preserve_previous_valid_geometry() {
    let mut style = Style::default();
    assert!(style.apply("border-radius","20px 10px / 12px 6px"));
    assert!(style.apply("border-top-right-radius","30% 20%"));
    for (key,value) in [("border-radius","-1px 2px"), ("border-radius","1px 2px 3px 4px 5px"),
        ("border-radius","1px / 2px / 3px"), ("border-top-left-radius","1px 2px 3px"),
        ("border-bottom-right-radius","NaNpx")] {
        let before = style.clone();
        assert!(!style.apply(key,value),"illegal radii cannot claim support: {key}: {value}");
        assert_eq!(style,before,"a rejected radius does not erase the valid declaration");
    }
}

#[test]
fn corner_overflow_clips_raised_descendants_and_affine_hits_with_the_same_mask() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,60.0,&[("border-top-left-radius","30px"),("overflow","hidden"),
            ("transform","scale(1.25)"),("transform-origin","0 0")]);
        tree.replay(&parse_ops(concat!(
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f0\x1ey\x1f3\x1ftop\x1f0\x1e",
            "y\x1f3\x1fwidth\x1f100px\x1ey\x1f3\x1fheight\x1f80px\x1ey\x1f3\x1fbackground\x1fblue\x1ey\x1f3\x1fz-index\x1f5\x1ep\x1f3\x1fonClick\x1f1",
        )));
        let layout = layout(&mut tree,dpi);
        let frame = render(&tree,&layout);
        for (local,color,hit) in [([21.0,21.0],[255;4],None),([98.0,21.0],[0,0,255,255],Some(3)),
            ([50.0,50.0],[0,0,255,255],Some(3))] {
            let world = layout.transform(2).point(local.map(|value|value*dpi));
            assert_eq!(at(&frame,1.0,world[0],world[1]),color,"transformed corner clipping: dpi={dpi} world={world:?}");
            assert_eq!(layout.hit_test(&tree,world[0],world[1]),hit);
        }
    }
}

#[test]
fn corner_border_and_inset_shadow_keep_the_owner_hollow_and_the_square_corners_square() {
    for dpi in [1.0,1.5,2.0] {
        for declarations in [vec![("border-top-left-radius","30px"),("background","transparent"),("border","4px solid red")],
            vec![("border-top-left-radius","30px"),("background","transparent"),("box-shadow","inset 0 0 0 4px red")]] {
            let mut tree = page(80.0,60.0,&declarations);
            let layout = layout(&mut tree,dpi);
            let frame = render(&tree,&layout);
            for (x,y,color) in [(21.0,21.0,[255;4]),(98.0,21.0,[255,0,0,255]),
                (35.0,25.0,[255,0,0,255]),(60.0,45.0,[255;4])] {
                assert_eq!(at(&frame,dpi,x,y),color,"corner border/shadow dpi={dpi} at=({x},{y}) declaration={declarations:?}");
            }
        }
    }
}

#[test]
fn corner_em_values_use_final_font_size_and_longhands_revoke_only_their_pending_corner() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,60.0,&[("font-size","10px"),("border-radius","2em 0 / 1em 0"),
            ("border-bottom-right-radius","0"),("font-size","20px")]);
        let first = layout(&mut tree,dpi);
        let painted = paint(&tree,&first,&mut FontSystem::new());
        let shape = painted.order.iter().find_map(|op| match op {
            PaintOp::PushRoundedClip(clip) if clip.effect.is_none() => Some(clip.radii().0), _ => None,
        }).expect("em corner emits the resolved curve");
        assert_eq!(shape, [[40.0*dpi,20.0*dpi],[0.0,0.0],[0.0,0.0],[0.0,0.0]],
            "em uses the final font size on both axes, not a zero-length placeholder");
        assert_eq!(first.hit_test(&tree,24.0*dpi,22.0*dpi),None,"em resolves to 40x20 using the final font");
        assert_eq!(first.hit_test(&tree,35.0*dpi,30.0*dpi),Some(2),"finite ellipse has an interior");
        assert_eq!(first.hit_test(&tree,98.0*dpi,78.0*dpi),Some(2),"longhand reset revokes this corner's pending em");
        set(&mut tree,2,"font-size","10px");
        let smaller = layout(&mut tree,dpi);
        assert_eq!(smaller.hit_test(&tree,35.0*dpi,23.0*dpi),Some(2),"font change recomputes em without accumulating DPI");
    }
}

#[test]
fn inherited_corner_values_are_typed_and_not_implicitly_inherited_or_scaled_twice() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,60.0,&[("border-top-left-radius","30px 20px"),("border-top-right-radius","50% 40%")]);
        tree.replay(&parse_ops(concat!(
            "c\x1f3\x1fbutton\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f0\x1ey\x1f3\x1ftop\x1f0\x1e",
            "y\x1f3\x1fwidth\x1f40px\x1ey\x1f3\x1fheight\x1f30px\x1ey\x1f3\x1fbackground\x1fblue\x1ep\x1f3\x1fonClick\x1f1\x1e",
            "y\x1f3\x1fborder-top-left-radius\x1finherit\x1ey\x1f3\x1fborder-top-right-radius\x1finherit",
        )));
        let inherited = layout(&mut tree,dpi);
        assert_ne!(inherited.hit_test(&tree,21.0*dpi,21.0*dpi),Some(3));
        assert_ne!(inherited.hit_test(&tree,58.0*dpi,21.0*dpi),Some(3));
        assert_eq!(inherited.hit_test(&tree,35.0*dpi,32.0*dpi),Some(3));
        set(&mut tree,3,"border-radius","unset");
        let reset = layout(&mut tree,dpi);
        assert_eq!(reset.hit_test(&tree,21.0*dpi,21.0*dpi),Some(3),"unset clears all corners instead of borrowing the parent's curve");
    }
}

#[test]
fn colored_curved_border_joins_have_no_missing_arc_and_no_double_blending() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,60.0,&[("background","transparent"),("border-radius","30px 0 0 0"),
            ("border-top","4px solid rgba(255,0,0,.5)"),("border-left","4px solid rgba(0,0,255,.5)"),
            ("border-right","4px solid transparent"),("border-bottom","4px solid transparent")]);
        let layout = layout(&mut tree,dpi);
        let frame = render(&tree,&layout);
        for (x,y,expected) in [(42.0,22.0,[255,128,128,255]),(22.0,42.0,[128,128,255,255]),
            (35.0,25.0,[255,128,128,255]),(25.0,35.0,[128,128,255,255])] {
            let actual=at(&frame,dpi,x,y);
            assert!(actual.iter().zip(expected).all(|(actual,expected)|actual.abs_diff(expected)<=1),
                "curved edge wedge: dpi={dpi} at=({x},{y}) actual={actual:?} expected={expected:?}");
        }
        assert_eq!(at(&frame,dpi,50.0,45.0),[255;4],"colored border stays hollow");
    }
}

#[test]
fn zero_width_complex_border_emits_no_effect_or_colored_edge_fringe() {
    let mut tree = page(80.0,60.0,&[("border-top-left-radius","30px")]);
    let layout = layout(&mut tree,1.0);
    let painted = paint(&tree,&layout,&mut FontSystem::new());
    assert!(!painted.order.iter().any(|op| matches!(op,PaintOp::PushRoundedClip(clip) if clip.effect.is_some())),
        "zero border width has no colored ring, even at antialiased corners");
}

#[test]
fn uniform_round_box_with_different_edge_colors_keeps_its_curved_ring() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,60.0,&[("background","transparent"),("border-radius","30px"),
            ("border-top","4px solid rgba(255,0,0,.5)"),("border-left","4px solid rgba(0,0,255,.5)"),
            ("border-right","4px solid transparent"),("border-bottom","4px solid transparent")]);
        let layout = layout(&mut tree,dpi);
        let frame = render(&tree,&layout);
        assert_eq!(at(&frame,dpi,21.0,21.0),[255;4],"uniform radius is not lost when edge colors differ");
        for (x,y,expected) in [(35.0,25.0,[255,128,128,255]),(25.0,35.0,[128,128,255,255])] {
            let actual=at(&frame,dpi,x,y);
            assert!(actual.iter().zip(expected).all(|(actual,expected)|actual.abs_diff(expected)<=1),
                "uniform colored arc: dpi={dpi} actual={actual:?} expected={expected:?}");
        }
    }
}

#[test]
fn outline_follows_independent_corner_radii_without_changing_layout_or_hits() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,60.0,&[("background","transparent"),("border-top-left-radius","30px"),
            ("outline","4px solid red"),("outline-offset","0")]);
        let layout = layout(&mut tree,dpi);
        let frame = render(&tree,&layout);
        assert_eq!(at(&frame,dpi,101.0,21.0),[255,0,0,255],"square top-right outline corner is not rounded away");
        assert_eq!(at(&frame,dpi,18.0,18.0),[255;4],"rounded top-left outline does not fill the corner");
        assert_eq!(layout.hit_test(&tree,101.0*dpi,21.0*dpi),None,"outline cannot extend activation area");
        assert_eq!(layout.rects[&2].w,80.0*dpi);
        assert_eq!(layout.rects[&2].h,60.0*dpi);
    }
}

#[test]
fn corner_transition_has_a_real_midpoint_without_mutating_author_longhands() {
    for dpi in [1.0,1.5,2.0] {
        let mut tree = page(80.0,60.0,&[("border-top-left-radius","0"),("transition","border-radius 100ms linear")]);
        let mut transitions = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let start = Instant::now();
        let mut resolve = |tree: &Tree,ms| {
            let mut frame = tree.clone();
            frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light,180.0,140.0,dpi,
                &Default::default(),Default::default(),&mut transitions,&mut animations,start+Duration::from_millis(ms));
            frame
        };
        resolve(&tree,0);
        set(&mut tree,2,"border-top-left-radius","30px");
        resolve(&tree,0);
        let frame = resolve(&tree,50);
        let layout = VLayout::build_with_font(&frame,180.0*dpi,140.0*dpi,Some(&mut FontSystem::new())).unwrap();
        assert_eq!(layout.hit_test(&frame,22.0*dpi,22.0*dpi),None,"middle radius is visible before completion");
        assert_eq!(layout.hit_test(&frame,28.0*dpi,24.0*dpi),Some(2),"middle radius is not the final 30px target");
        assert_eq!(tree.get(2).unwrap().inline_style.iter().find(|(key,_)|key=="border-top-left-radius").unwrap().1,"30px");
        resolve(&tree,100);
        assert_eq!(transitions.deadline(),None);
    }
}
