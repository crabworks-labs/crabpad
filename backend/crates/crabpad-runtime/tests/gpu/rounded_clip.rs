use cosmic_text::FontSystem;
use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{parse_ops, Tree, VLayout, paint::{paint, PaintOp}, sheet::ThemeKind};

fn fixture(dpi: f32, extra: &str) -> (Tree,VLayout) {
    let mut tree=Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1ey\x1f2\x1fwidth\x1f60px\x1ey\x1f2\x1fheight\x1f60px\x1ey\x1f2\x1fborder-radius\x1f20px\x1ey\x1f2\x1foverflow\x1fhidden\x1e",
        "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f0\x1ey\x1f3\x1ftop\x1f0\x1ey\x1f3\x1fwidth\x1f60px\x1ey\x1f3\x1fheight\x1f60px\x1ey\x1f3\x1fbackground\x1fred\x1ep\x1f3\x1fonClick\x1f1\x1e",
        "c\x1f4\x1fdiv\x1ei\x1f4\x1f2\x1f-\x1ey\x1f4\x1fposition\x1fabsolute\x1ey\x1f4\x1fleft\x1f0\x1ey\x1f4\x1ftop\x1f0\x1ey\x1f4\x1fwidth\x1f60px\x1ey\x1f4\x1fheight\x1f60px\x1ey\x1f4\x1fbackground\x1fblue\x1ep\x1f4\x1fonClick\x1f1\x1e",
        "c\x1f5\x1fdiv\x1ei\x1f5\x1f1\x1f-\x1ey\x1f5\x1fposition\x1fabsolute\x1ey\x1f5\x1fleft\x1f90px\x1ey\x1f5\x1ftop\x1f20px\x1ey\x1f5\x1fwidth\x1f20px\x1ey\x1f5\x1fheight\x1f20px\x1ey\x1f5\x1fbackground\x1f#00ff00\x1ep\x1f5\x1fonClick\x1f1"
    )));
    tree.replay(&parse_ops(extra));
    tree.resolve_native_styles_scaled(ThemeKind::Light,140.0,120.0,dpi);
    let layout=VLayout::build(&tree,140.0*dpi,120.0*dpi).unwrap();
    (tree,layout)
}

fn render(tree:&Tree,layout:&VLayout)->(u32,u32,Vec<u8>) {
    let mut font=FontSystem::new();
    let painted=paint(tree,layout,&mut font);
    assert!(painted.texts.is_empty()&&painted.images.is_empty());
    let mut renderer=Renderer::new_offscreen(layout.viewport.0 as u32,layout.viewport.1 as u32);
    renderer.set_clear([0.0;4]);
    let mut scene=Scene::new(&mut font);
    scene.set_background(&painted.quads); scene.set_shadows(&painted.shadows);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().map(|op|match *op {
        PaintOp::Quad(i)=>SceneDraw::Quad(i),PaintOp::Shadow(i)=>SceneDraw::Shadow(i),
        PaintOp::Text(i)=>SceneDraw::Text(i),PaintOp::Image(i)=>SceneDraw::Image(i),
        PaintOp::Clip(c)=>SceneDraw::Clip(c),
        PaintOp::PushOpacity(a)=>SceneDraw::PushOpacity(a),PaintOp::PopOpacity=>SceneDraw::PopOpacity,
        PaintOp::PushTransform(m)=>SceneDraw::PushTransform(m),PaintOp::PopTransform=>SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(c)=>SceneDraw::PushRoundedClip(c),PaintOp::PopRoundedClip=>SceneDraw::PopRoundedClip,
    }).collect());
    renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    renderer.read_offscreen()
}

fn at(frame:&(u32,u32,Vec<u8>),dpi:f32,x:f32,y:f32)->[u8;4] {
    let i=(((y*dpi) as u32*frame.0+(x*dpi) as u32)*4) as usize;
    frame.2[i..i+4].try_into().unwrap()
}

#[test]
fn rounded_overflow_clips_corners_pixels_and_hits_but_restores_siblings() {
    let mut failures=Vec::new();
    for dpi in [1.0,1.5,2.0] {
        for extra in ["","y\x1f4\x1fz-index\x1f4","y\x1f2\x1fz-index\x1f0\x1ey\x1f3\x1fz-index\x1f-2\x1ey\x1f4\x1fz-index\x1f-1"] {
            let (tree,layout)=fixture(dpi,extra);
            let frame=render(&tree,&layout);
            for (x,y,color,hit) in [(21.0,21.0,[0;4],None),(50.0,50.0,[0,0,255,255],Some(4)),(99.0,29.0,[0,255,0,255],Some(5))] {
                let actual=at(&frame,dpi,x,y);
                let actual_hit=layout.hit_test(&tree,x*dpi,y*dpi);
                let deep=layout.hit_test_deep(&tree,x*dpi,y*dpi).filter(|id|*id!=1);
                if actual!=color||actual_hit!=hit||deep!=hit {
                    failures.push(format!("dpi={dpi} extra={extra:?} point=({x},{y}) pixel={actual:?}/{color:?} hit={actual_hit:?} deep={deep:?}/{hit:?} frame={}x{}",frame.0,frame.1));
                }
            }
        }
    }
    assert!(failures.is_empty(),"rounded overflow failures: {failures:#?}");
}

#[test]
fn square_percentage_radius_resizes_paint_shadow_clipping_and_hit_together() {
    for dpi in [1.0, 1.5, 2.0] {
        for size in [16.0, 40.0] {
            let extra = format!(concat!(
                "y\x1f2\x1fwidth\x1f{}px\x1ey\x1f2\x1fheight\x1f{}px\x1e",
                "y\x1f2\x1fborder-radius\x1f50%\x1ey\x1f2\x1fbackground\x1fred\x1e",
                "y\x1f2\x1fbox-shadow\x1finset 0 0 0 1px blue\x1ep\x1f2\x1fonClick\x1f1\x1e",
                "r\x1f3\x1er\x1f4"
            ), size, size);
            let (tree, layout) = fixture(dpi, &extra);
            let painted = paint(&tree, &layout, &mut FontSystem::new());
            let own = painted.quads.iter().find(|quad| quad.color == [1.0, 0.0, 0.0, 1.0]).expect("circle background");
            assert_eq!(own.uv[1], size * dpi / 2.0, "percentage follows the used square, once per DPI");
            assert_eq!(painted.shadows.len(), 1);
            assert_eq!(painted.shadows[0].params[1], size * dpi / 2.0, "inset uses the same owner curve");
            let frame = render(&tree, &layout);
            assert_eq!(at(&frame, dpi, 20.5, 20.5), [0; 4], "circle corner dpi={dpi} size={size}");
            assert_eq!(at(&frame, dpi, 20.0 + size / 2.0, 20.0 + size / 2.0), [255, 0, 0, 255]);
            assert_eq!(layout.hit_test(&tree, 20.5 * dpi, 20.5 * dpi), None, "corner is not an activation target");
            assert_eq!(layout.hit_test(&tree, (20.0 + size / 2.0) * dpi, (20.0 + size / 2.0) * dpi), Some(2));
        }
        let (tree, layout) = fixture(dpi, "y\x1f2\x1fborder-radius\x1f50%");
        let frame = render(&tree, &layout);
        assert_eq!(at(&frame, dpi, 21.0, 21.0), [0; 4], "percentage also clips descendants");
        assert_eq!(layout.hit_test(&tree, 21.0 * dpi, 21.0 * dpi), None);
        assert_eq!(layout.hit_test(&tree, 50.0 * dpi, 50.0 * dpi), Some(4));
    }
}

#[test]
fn percentage_radius_transition_retains_percentage_until_used_geometry() {
    use crabpad_runtime::vline::animation::{AnimationTimeline, TransitionTimeline};
    use std::time::{Duration, Instant};
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture(dpi, concat!(
            "r\x1f3\x1er\x1f4\x1ey\x1f2\x1fwidth\x1f40px\x1ey\x1f2\x1fheight\x1f40px\x1e",
            "y\x1f2\x1fbackground\x1fred\x1ey\x1f2\x1fborder-radius\x1f0%\x1e",
            "y\x1f2\x1ftransition\x1fborder-radius 200ms linear"
        ));
        let start = Instant::now();
        let mut timeline = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let resolve = |tree: &mut Tree, timeline: &mut TransitionTimeline, animations: &mut AnimationTimeline, now| {
            tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 140.0, 120.0, dpi,
                &Default::default(), Default::default(), timeline, animations, now);
            let layout = VLayout::build(tree, 140.0 * dpi, 120.0 * dpi).unwrap();
            let painted = paint(tree, &layout, &mut FontSystem::new());
            painted.quads.into_iter().find(|quad| quad.color == [1.0, 0.0, 0.0, 1.0]).unwrap().uv[1]
        };
        assert_eq!(resolve(&mut tree, &mut timeline, &mut animations, start), 0.0);
        tree.replay(&parse_ops("y\x1f2\x1fborder-radius\x1f50%"));
        assert_eq!(resolve(&mut tree, &mut timeline, &mut animations, start), 0.0);
        assert_eq!(resolve(&mut tree, &mut timeline, &mut animations, start + Duration::from_millis(100)), 10.0 * dpi,
            "midpoint radius uses 25% of the box, not a DPI-scaled percentage");
        assert_eq!(resolve(&mut tree, &mut timeline, &mut animations, start + Duration::from_millis(200)), 20.0 * dpi);
        assert!(timeline.deadline().is_none(), "finished radius transition returns to idle");
    }
}

#[test]
fn inherited_percentage_radius_uses_child_box_and_unset_clears_it() {
    for dpi in [1.0, 1.5, 2.0] {
        let (mut tree, _) = fixture(dpi, concat!(
            "y\x1f2\x1fborder-radius\x1f50%\x1er\x1f4\x1e",
            "y\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fborder-radius\x1finherit"
        ));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 140.0, 120.0, dpi);
        let layout = VLayout::build(&tree, 140.0 * dpi, 120.0 * dpi).unwrap();
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        let own = painted.quads.iter().find(|quad| quad.color == [1.0, 0.0, 0.0, 1.0]).unwrap();
        assert_eq!(own.uv[1], 10.0 * dpi, "inherited percentage remains relative to the child");
        tree.replay(&parse_ops("y\x1f3\x1fborder-radius\x1funset"));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 140.0, 120.0, dpi);
        let layout = VLayout::build(&tree, 140.0 * dpi, 120.0 * dpi).unwrap();
        let painted = paint(&tree, &layout, &mut FontSystem::new());
        let own = painted.quads.iter().find(|quad| quad.color == [1.0, 0.0, 0.0, 1.0]).unwrap();
        assert_eq!(own.uv[1], 0.0, "radius does not inherit implicitly");
    }
}

#[test]
fn rounded_mask_is_applied_once_after_overlapping_contents_are_composited() {
    let (tree,layout)=fixture(1.0,"");
    let frame=render(&tree,&layout);
    let edge=at(&frame,1.0,25.0,26.0);
    assert_eq!(edge[0],0,"opaque blue completely covers red before mask: {edge:?}");
    assert_eq!(edge[1],0);
    assert_eq!(edge[2],edge[3],"mask output remains premultiplied blue: {edge:?}");
    assert!(edge[3]>0&&edge[3]<255,"curved edge needs actual coverage, not rectangular scissor: {edge:?}");
    assert_eq!(at(&frame,1.0,21.0,21.0),[0;4]);
}

#[test]
fn rounded_clip_does_not_create_a_new_stacking_context_or_clip_visible_overflow() {
    for dpi in [1.0,1.5,2.0] {
        let extra=concat!(
            "y\x1f4\x1fz-index\x1f8\x1ey\x1f5\x1fleft\x1f35px\x1ey\x1f5\x1ftop\x1f35px\x1ey\x1f5\x1fz-index\x1f4"
        );
        let (tree,layout)=fixture(dpi,extra);
        assert!(!crabpad_runtime::vline::paint::creates_stacking_context(tree.get(2).unwrap()),"overflow clipping alone is not a stacking context");
        let frame=render(&tree,&layout);
        assert_eq!(at(&frame,dpi,45.0,45.0),[0,0,255,255],"high-z descendant keeps external frame ownership");
        assert_eq!(layout.hit_test(&tree,45.0*dpi,45.0*dpi),Some(4));
        let (tree,layout)=fixture(dpi,"y\x1f2\x1foverflow\x1fvisible");
        let frame=render(&tree,&layout);
        assert_eq!(at(&frame,dpi,21.0,21.0),[0,0,255,255],"border radius alone cannot clip descendants");
        assert_eq!(layout.hit_test(&tree,21.0*dpi,21.0*dpi),Some(4));
    }
}

#[test]
fn rounded_raised_siblings_do_not_apply_the_same_edge_mask_twice() {
    for extra in [
        "y\x1f3\x1fz-index\x1f1\x1ey\x1f4\x1fz-index\x1f2",
        "y\x1f2\x1fz-index\x1f0\x1ey\x1f3\x1fz-index\x1f-2\x1ey\x1f4\x1fz-index\x1f-1",
    ] {
        let (tree,layout)=fixture(1.0,extra);
        let frame=render(&tree,&layout);
        let edge=at(&frame,1.0,25.0,26.0);
        assert_eq!(edge[0],0,"later opaque blue must cover red before their shared ancestor mask: extra={extra:?} pixel={edge:?}");
        assert_eq!(edge[2],edge[3]);
        assert!(edge[3]>0&&edge[3]<255);
    }
}

#[test]
fn rounded_nested_raised_siblings_share_each_ancestor_mask_without_reapplying_inner_edge() {
    let (tree,layout)=fixture(1.0,concat!(
        "y\x1f2\x1fwidth\x1f90px\x1ey\x1f2\x1fheight\x1f90px\x1e",
        "r\x1f3\x1er\x1f4\x1e",
        "c\x1f6\x1fdiv\x1fi\x1f-\x1ei\x1f6\x1f2\x1f-\x1ey\x1f6\x1fposition\x1fabsolute\x1ey\x1f6\x1fleft\x1f10px\x1ey\x1f6\x1ftop\x1f10px\x1ey\x1f6\x1fwidth\x1f60px\x1ey\x1f6\x1fheight\x1f60px\x1ey\x1f6\x1fborder-radius\x1f20px\x1ey\x1f6\x1foverflow\x1fhidden\x1e",
        "i\x1f3\x1f6\x1f-\x1ei\x1f4\x1f6\x1f-\x1ey\x1f3\x1fz-index\x1f1\x1ey\x1f4\x1fz-index\x1f2"
    ));
    let frame=render(&tree,&layout);
    let edge=at(&frame,1.0,35.0,36.0);
    assert_eq!(edge[0],0,"nested same-mask runs must composite red/blue before the inner mask: {edge:?}");
    assert_eq!(edge[2],edge[3]);
    assert!(edge[3]>0&&edge[3]<255);
}

#[test]
fn nested_rounded_clips_restore_outer_boundary_and_plain_sibling() {
    for dpi in [1.0,1.5,2.0] {
        let (tree,layout)=fixture(dpi,concat!(
            "r\x1f3\x1er\x1f4\x1e",
            "c\x1f6\x1fdiv\x1ei\x1f6\x1f2\x1f-\x1ey\x1f6\x1fposition\x1fabsolute\x1ey\x1f6\x1fleft\x1f10px\x1ey\x1f6\x1ftop\x1f10px\x1ey\x1f6\x1fwidth\x1f40px\x1ey\x1f6\x1fheight\x1f40px\x1ey\x1f6\x1fborder-radius\x1f15px\x1ey\x1f6\x1foverflow\x1fhidden\x1e",
            "c\x1f7\x1fdiv\x1ei\x1f7\x1f6\x1f-\x1ey\x1f7\x1fposition\x1fabsolute\x1ey\x1f7\x1fleft\x1f-20px\x1ey\x1f7\x1ftop\x1f-20px\x1ey\x1f7\x1fwidth\x1f90px\x1ey\x1f7\x1fheight\x1f90px\x1ey\x1f7\x1fbackground\x1fblue\x1ey\x1f7\x1fz-index\x1f3\x1ep\x1f7\x1fonClick\x1f1"
        ));
        let frame=render(&tree,&layout);
        for (x,y,color) in [(31.0,31.0,[0;4]),(50.0,50.0,[0,0,255,255]),(21.0,21.0,[0;4]),(99.0,29.0,[0,255,0,255])] {
            assert_eq!(at(&frame,dpi,x,y),color,"nested masks dpi={dpi} point={x},{y}");
        }
        assert_ne!(layout.hit_test(&tree,31.0*dpi,31.0*dpi),Some(7));
        assert_eq!(layout.hit_test(&tree,50.0*dpi,50.0*dpi),Some(7));
    }
}

#[test]
fn rounded_mask_coalescing_keeps_trace_ranges_and_split_groups_valid() {
    let (tree,layout)=fixture(1.0,"y\x1f3\x1fz-index\x1f1\x1ey\x1f4\x1fz-index\x1f2");
    let mut trace=Vec::new();
    let mut font=FontSystem::new();
    let painted=crabpad_runtime::vline::paint::paint_with_form_traced(&tree,&layout,&mut font,None,Some(&mut trace));
    for id in [3,4] {
        let (start,end)=crabpad_runtime::vline::paint::trace_range_of(&trace,id).unwrap();
        assert!(start<end&&end<=painted.order.len());
        assert!(painted.order[start..end].iter().any(|op|matches!(op,PaintOp::Quad(_))),"trace of{id} must still contain its paint");
    }
    let (base,raised)=painted.split_raised();
    for part in [base,raised] {
        let mut depth=0;
        for op in part.order {
            match op {PaintOp::PushRoundedClip(_)=>depth+=1,PaintOp::PopRoundedClip=>{assert!(depth>0);depth-=1},_=>{}}
        }
        assert_eq!(depth,0,"editor split cannot cut a mask scope");
    }
}

#[test]
fn rounded_disabled_raised_node_outside_ancestor_curve_cannot_block_background_input() {
    let (tree,layout)=fixture(1.0,concat!(
        "y\x1f5\x1fleft\x1f0\x1ey\x1f5\x1ftop\x1f0\x1ey\x1f5\x1fwidth\x1f140px\x1ey\x1f5\x1fheight\x1f120px\x1ey\x1f5\x1fz-index\x1f-1\x1e",
        "y\x1f4\x1fz-index\x1f9\x1ep\x1f4\x1fdisabled\x1ftrue"
    ));
    assert_eq!(layout.hit_test(&tree,21.0,21.0),Some(5),"clipped disabled raised box must not block a visible background target");
    assert_eq!(layout.hit_test(&tree,50.0,50.0),None,"visible disabled region still blocks activation");
}

#[test]
fn rounded_clip_tracks_padding_box_transform_and_opacity() {
    for dpi in [1.0,1.5,2.0] {
        let (tree,layout)=fixture(dpi,concat!(
            "y\x1f2\x1fbox-sizing\x1fborder-box\x1ey\x1f2\x1fborder\x1f4px solid #00ff00\x1ey\x1f2\x1fpadding\x1f6px\x1e",
            "y\x1f2\x1ftransform\x1frotate(90deg)\x1ey\x1f2\x1ftransform-origin\x1fcenter\x1ey\x1f2\x1fopacity\x1f0.5\x1ey\x1f4\x1fz-index\x1f4"
        ));
        let frame=render(&tree,&layout);
        assert_eq!(at(&frame,dpi,25.0,25.0),[0;4],"rotation cannot drop the corner mask dpi={dpi}");
        let center=at(&frame,dpi,50.0,50.0);
        assert!(center[0]==0&&center[1]==0&&center[2].abs_diff(128)<=1&&center[3].abs_diff(128)<=1,"contents group alpha dpi={dpi} actual={center:?}");
        assert_eq!(layout.hit_test(&tree,21.0*dpi,21.0*dpi),None);
    }
}
