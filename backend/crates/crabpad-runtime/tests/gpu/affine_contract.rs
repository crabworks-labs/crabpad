use crabpad_runtime::render::{Renderer, Scene, SceneDraw};
use crabpad_runtime::vline::{parse_ops, Tree, VLayout, paint::{paint, PaintOp}, sheet::ThemeKind};
use cosmic_text::FontSystem;

fn fixture(transform: &str, origin: &str, dpi: f32) -> (Tree, VLayout) {
    let mut tree = Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ey\x1f1\x1fwidth\x1f128px\x1ey\x1f1\x1fheight\x1f128px\x1ey\x1f1\x1fbackground\x1fwhite\x1e",
        "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f40px\x1ey\x1f2\x1ftop\x1f40px\x1ey\x1f2\x1fwidth\x1f20px\x1ey\x1f2\x1fheight\x1f10px\x1ey\x1f2\x1fbackground\x1fred\x1ep\x1f2\x1fonClick\x1f1"
    )));
    tree.replay(&parse_ops(&format!("y\x1f2\x1ftransform\x1f{transform}\x1ey\x1f2\x1ftransform-origin\x1f{origin}")));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 128.0, 128.0, dpi);
    let layout = VLayout::build(&tree, 128.0 * dpi, 128.0 * dpi).unwrap();
    (tree, layout)
}

fn render(tree: &Tree, layout: &VLayout) -> (u32, u32, Vec<u8>) {
    let mut font = FontSystem::new();
    let painted = paint(tree, layout, &mut font);
    assert!(painted.texts.is_empty() && painted.images.is_empty());
    let mut renderer = Renderer::new_offscreen(layout.viewport.0 as u32, layout.viewport.1 as u32);
    let mut scene = Scene::new(&mut font);
    scene.set_background(&painted.quads);
    scene.set_shadows(&painted.shadows);
    renderer.upload(&mut scene);
    renderer.set_draw_order(painted.order.iter().map(|op| match *op {
        PaintOp::Quad(i) => SceneDraw::Quad(i), PaintOp::Shadow(i) => SceneDraw::Shadow(i),
        PaintOp::Text(i) => SceneDraw::Text(i), PaintOp::Image(i) => SceneDraw::Image(i),
        PaintOp::PushOpacity(a) => SceneDraw::PushOpacity(a), PaintOp::PopOpacity => SceneDraw::PopOpacity,
        PaintOp::PushTransform(matrix) => SceneDraw::PushTransform(matrix),
        PaintOp::PopTransform => SceneDraw::PopTransform,
        PaintOp::PushRoundedClip(clip) => SceneDraw::PushRoundedClip(clip), PaintOp::PopRoundedClip => SceneDraw::PopRoundedClip,
        PaintOp::Clip(c) => SceneDraw::Clip(c),
    }).collect());
    renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    renderer.read_offscreen()
}

fn sample(pixels: &[u8], width: u32, x: f32, y: f32, dpi: f32) -> [u8; 4] {
    let i = (((y * dpi) as u32 * width + (x * dpi) as u32) * 4) as usize;
    pixels[i..i + 4].try_into().unwrap()
}

#[test]
fn affine_lists_origin_dpi_pixels_bounds_and_inverse_hit_agree() {
    let mut failures = Vec::new();
    for dpi in [1.0, 1.5, 2.0] {
        for (transform, origin, bounds, inside, outside) in [
            ("translate(10px,5px) translateX(7px)", "0 0", [57.0,45.0,20.0,10.0], [70.0,50.0], [48.0,42.0]),
            ("rotate(90deg)", "0 0", [30.0,40.0,10.0,20.0], [35.0,50.0], [45.0,45.0]),
            ("rotate(90deg)", "center", [45.0,35.0,10.0,20.0], [50.0,38.0], [42.0,42.0]),
            ("scale(2,3)", "left top", [40.0,40.0,40.0,30.0], [70.0,65.0], [35.0,35.0]),
            ("scale(-1,1)", "0 0", [20.0,40.0,20.0,10.0], [25.0,45.0], [55.0,45.0]),
            ("skewX(45deg)", "0 0", [40.0,40.0,30.0,10.0], [55.0,45.0], [42.0,48.0]),
            ("matrix(1,0.5,0.5,1,5,2)", "0 0", [45.0,42.0,25.0,20.0], [57.5,52.0], [46.0,60.0]),
            ("translate(10px,5px) rotate(90deg)", "0 0", [40.0,45.0,10.0,20.0], [45.0,55.0], [55.0,45.0]),
            ("rotate(90deg) translate(10px,5px)", "0 0", [25.0,50.0,10.0,20.0], [30.0,60.0], [55.0,45.0]),
        ] {
            let (tree, layout) = fixture(transform, origin, dpi);
            let json: serde_json::Value = serde_json::from_str(&layout.rects_json_at(128.0*dpi,128.0*dpi,dpi)).unwrap();
            let actual: Vec<_> = json["rects"]["2"].as_array().unwrap().iter().map(|n| n.as_f64().unwrap() as f32).collect();
            if !actual.iter().zip(bounds).all(|(&a,b)| (a-b).abs() < 0.02) {
                failures.push(format!("{transform} origin={origin} dpi={dpi}: DOMRect actual={actual:?} expected={bounds:?}"));
            }
            let (w,h,pixels) = render(&tree,&layout);
            for (point, expected_color, expected_hit) in [(inside,[255,0,0,255],Some(2)),(outside,[255;4],None)] {
                let color = sample(&pixels,w,point[0],point[1],dpi);
                let hit = layout.hit_test(&tree,point[0]*dpi,point[1]*dpi);
                let deep = layout.hit_test_deep(&tree,point[0]*dpi,point[1]*dpi);
                let deep = deep.filter(|id| *id != 1);
                if color != expected_color || hit != expected_hit || deep != expected_hit {
                    failures.push(format!("{transform} origin={origin} dpi={dpi} point={point:?}: pixel={color:?}/{expected_color:?} click={hit:?} deep={deep:?}/{expected_hit:?} frame={w}x{h}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "affine failures: {failures:#?}");
}

#[test]
fn affine_slanted_clip_intersections_cannot_be_replaced_with_an_aabb() {
    let mut failures=Vec::new();
    for dpi in [1.0,1.5,2.0] {
        let (mut tree,_)=fixture("skewX(45deg)","0 0",dpi);
        tree.replay(&parse_ops(concat!(
            "y\x1f2\x1fwidth\x1f40px\x1ey\x1f2\x1fheight\x1f30px\x1ey\x1f2\x1fbackground\x1ftransparent\x1ey\x1f2\x1foverflow\x1fhidden\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f-30px\x1ey\x1f3\x1ftop\x1f-20px\x1ey\x1f3\x1fwidth\x1f100px\x1ey\x1f3\x1fheight\x1f80px\x1ey\x1f3\x1fbackground\x1fred\x1ep\x1f3\x1fonClick\x1f1\x1e",
            "y\x1f3\x1ftransform\x1fskewX(-45deg)\x1ey\x1f3\x1ftransform-origin\x1f30px 20px\x1ey\x1f3\x1fopacity\x1f0.5"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light,128.0,128.0,dpi);
        let layout=VLayout::build(&tree,128.0*dpi,128.0*dpi).unwrap();
        let (w,h,pixels)=render(&tree,&layout);
        for (point,expected,hit) in [([65.0,55.0],[255,127,127,255],Some(3)),
            ([45.0,65.0],[255;4],None),([95.0,45.0],[255;4],None),([105.0,65.0],[255;4],None)] {
            let actual=sample(&pixels,w,point[0],point[1],dpi);
            let actual_hit=layout.hit_test(&tree,point[0]*dpi,point[1]*dpi);
            if !actual.iter().zip(expected).all(|(&a,b)|a.abs_diff(b)<=1) || actual_hit!=hit {
                failures.push(format!("slanted clip dpi={dpi} point={point:?} pixel={actual:?}/{expected:?} hit={actual_hit:?}/{hit:?} frame={w}x{h}"));
            }
        }
    }
    assert!(failures.is_empty(),"slanted clip failures: {failures:#?}");
}

#[test]
fn affine_overflow_visible_outside_original_viewport_is_not_culled_before_transform() {
    let mut failures=Vec::new();
    for dpi in [1.0,1.5,2.0] {
        let (mut tree,_)=fixture("rotate(90deg)","0 0",dpi);
        tree.replay(&parse_ops(concat!(
            "y\x1f2\x1fbackground\x1ftransparent\x1ey\x1f2\x1fopacity\x1f0.5\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f-20px\x1ey\x1f3\x1ftop\x1f-60px\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f15px\x1ey\x1f3\x1fbackground\x1fred\x1ep\x1f3\x1fonClick\x1f1"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light,128.0,128.0,dpi);
        let layout=VLayout::build(&tree,128.0*dpi,128.0*dpi).unwrap();
        assert!(layout.rects[&3].y<0.0,"source ink is above untransformed viewport");
        let (w,h,pixels)=render(&tree,&layout);
        let actual=sample(&pixels,w,90.0,30.0,dpi);
        let hit=layout.hit_test(&tree,90.0*dpi,30.0*dpi);
        if !actual.iter().zip([255,127,127,255]).all(|(&a,b)|a.abs_diff(b)<=1) || hit!=Some(3) {
            failures.push(format!("offscreen source dpi={dpi} pixel={actual:?} expected=half-red hit={hit:?}/Some(3) frame={w}x{h}"));
        }
    }
    assert!(failures.is_empty(),"offscreen transform failures: {failures:#?}");
}

#[test]
fn affine_scroll_moves_contents_along_local_axes_and_recomputes_descendant_origins() {
    for dpi in [1.0,1.5,2.0] {
        let (mut tree,_)=fixture("rotate(90deg)","0 0",dpi);
        tree.replay(&parse_ops(concat!(
            "y\x1f2\x1fwidth\x1f40px\x1ey\x1f2\x1fheight\x1f30px\x1ey\x1f2\x1fbackground\x1ftransparent\x1ey\x1f2\x1foverflow-y\x1fauto\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f40px\x1ey\x1f3\x1fheight\x1f100px\x1ey\x1f3\x1fbackground\x1fred\x1ep\x1f3\x1fonClick\x1f1\x1ey\x1f3\x1ftransform\x1fscale(1,1.5)\x1ey\x1f3\x1ftransform-origin\x1f0 0"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light,128.0,128.0,dpi);
        let mut layout=VLayout::build(&tree,128.0*dpi,128.0*dpi).unwrap();
        let before=layout.visual_rect(3).unwrap();
        let mut offsets=std::collections::HashMap::from([(2,10.0*dpi)]);
        layout.apply_scroll(&tree,&mut offsets);
        let after=layout.visual_rect(3).unwrap();
        assert!((after.x-before.x-10.0*dpi).abs()<0.001 && (after.y-before.y).abs()<0.001,"local down-scroll is frame +x dpi={dpi} before={before:?} after={after:?}");
        let (w,_,pixels)=render(&tree,&layout);
        assert_eq!(sample(&pixels,w,20.0,50.0,dpi),[255,0,0,255]);
        assert_eq!(layout.hit_test(&tree,20.0*dpi,50.0*dpi),Some(3));
        assert_eq!(sample(&pixels,w,5.0,50.0,dpi),[255;4],"scrolled contents still clip to transformed viewport");
    }
}

#[test]
fn affine_geometry_feedback_preserves_local_border_client_and_content_boxes() {
    for dpi in [1.0,1.5,2.0] {
        let (mut tree,_)=fixture("rotate(90deg)","0 0",dpi);
        tree.replay(&parse_ops("y\x1f2\x1fbox-sizing\x1fborder-box\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f60px\x1ey\x1f2\x1fborder\x1f2px solid red\x1ey\x1f2\x1fpadding\x1f3px 5px"));
        tree.resolve_native_styles_scaled(ThemeKind::Light,128.0,128.0,dpi);
        let layout=VLayout::build(&tree,128.0*dpi,128.0*dpi).unwrap();
        let data:serde_json::Value=serde_json::from_str(&layout.rects_json_at(128.0*dpi,128.0*dpi,dpi)).unwrap();
        assert_eq!(data["rects"]["2"][2],60.0);
        assert_eq!(data["rects"]["2"][3],100.0);
        assert_eq!(data["sizes"]["2"],serde_json::json!([100.0,60.0,96.0,56.0,5.0,3.0,86.0,50.0]),"untransformed CSS sizes dpi={dpi}");
    }
}

#[test]
fn affine_text_image_shadow_and_border_share_the_exact_raster_mapping() {
    use crabpad_runtime::render::{Asset, ImageSpec, LineSpec, QuadInstance, ShadowInstance};
    use crabpad_runtime::vline::transform::Affine;
    let mut font=FontSystem::new();
    let mut renderer=Renderer::new_offscreen(160,160);
    renderer.set_clear([0.0;4]);
    let mut scene=Scene::new(&mut font);
    scene.set_background(&[QuadInstance::rounded(20.0,20.0,30.0,18.0,4.0,[1.0,0.0,0.0,1.0]),
        QuadInstance::ring(20.0,60.0,25.0,20.0,3.0,2.0,[0.0,1.0,0.0,1.0])]);
    scene.set_shadows(&[ShadowInstance {rect:[52.0,15.0,40.0,35.0],color:[0.0,0.0,1.0,0.7],
        caster:[60.0,20.0,24.0,24.0],clip:[60.0,20.0,24.0,24.0],params:[3.0,3.0,5.0,0.0]}]);
    scene.set_lines(&renderer.queue,&mut font,&mut cosmic_text::SwashCache::new(),&mut renderer.atlas,
        &[LineSpec {text:"Rust",origin:[25.0,90.0],color:[0.7,0.2,0.9,1.0],spans:&[],font_size:16.0,
            line_height:20.0,weight:cosmic_text::Weight::NORMAL,family:&[],shaped:None}]);
    let asset=Asset::Raster {w:2,h:2,rgba:std::sync::Arc::from([255,120,20,255,20,80,255,255,200,255,20,255,20,255,200,255])};
    scene.set_images(&renderer.queue,&mut renderer.images,&[ImageSpec {key:"affine-raster",rect:[70.0,65.0,22.0,18.0],alpha:1.0,asset:Some(&asset)}]);
    renderer.upload(&mut scene);
    renderer.ensure_offscreen();
    let primitives=vec![SceneDraw::Quad(0),SceneDraw::Shadow(0),SceneDraw::Quad(1),SceneDraw::Image(0),SceneDraw::Text(0)];
    for opacity in [false,true] {
        let mut order=Vec::new();
        if opacity {order.push(SceneDraw::PushOpacity(0.5));}
        order.extend(primitives.iter().copied());
        if opacity {order.push(SceneDraw::PopOpacity);}
        renderer.set_draw_order(order.clone());
        renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
        let (w,h,base)=renderer.read_offscreen();
        assert!(base.chunks_exact(4).filter(|p|p[3]>0).count()>800,"fixture must contain all primitive families");
        let mut rotated=vec![SceneDraw::PushTransform(Affine([0.0,1.0,-1.0,0.0,160.0,0.0]))];
        rotated.extend(order); rotated.push(SceneDraw::PopTransform);
        renderer.set_draw_order(rotated);
        renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
        let (_,_,actual)=renderer.read_offscreen();
        let mut mismatches=0;
        let mut max_delta=0;
        for y in 0..h {
            for x in 0..w {
                let source=((y*w+x)*4) as usize;
                let destination=((x*w+(w-1-y))*4) as usize;
                for channel in 0..4 {
                    let delta=base[source+channel].abs_diff(actual[destination+channel]);
                    if delta>1 {mismatches+=1;}
                    max_delta=max_delta.max(delta);
                }
            }
        }
        assert_eq!(mismatches,0,"all streams must rotate identically, opacity={opacity}, max_delta={max_delta}, frame={w}x{h}");
    }
}

#[test]
fn affine_text_filter_matches_independent_premultiplied_bilinear_oracle_without_atlas_bleed() {
    use crabpad_runtime::render::LineSpec;
    use crabpad_runtime::vline::transform::Affine;
    let mut font=FontSystem::new();
    let mut renderer=Renderer::new_offscreen(128,128);
    renderer.set_clear([0.0;4]);
    let mut scene=Scene::new(&mut font);
    let spec=|text,origin,color| LineSpec {text,origin,color,spans:&[],font_size:24.0,line_height:32.0,
        weight:cosmic_text::Weight::NORMAL,family:&[],shaped:None};
    scene.set_lines(&renderer.queue,&mut font,&mut cosmic_text::SwashCache::new(),&mut renderer.atlas,
        &[spec("H",[40.0,40.0],[1.0;4]),spec("WWWW",[0.0,0.0],[1.0,0.0,1.0,1.0])]);
    renderer.upload(&mut scene);
    renderer.set_draw_order(vec![SceneDraw::Text(0)]);
    renderer.ensure_offscreen(); renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    let (w,h,base)=renderer.read_offscreen();
    assert!(base.chunks_exact(4).filter(|p|p[3]>0).count()>70);
    let angle=18.0f32.to_radians();
    let (sin,cos)=angle.sin_cos();
    let scale=1.3;
    let matrix=Affine([cos*scale,sin*scale,-sin*scale,cos*scale,
        50.0-scale*(cos*50.0-sin*50.0),50.0-scale*(sin*50.0+cos*50.0)]);
    renderer.set_draw_order(vec![SceneDraw::PushTransform(matrix),SceneDraw::Text(0),SceneDraw::PopTransform]);
    renderer.draw(renderer.offscreen_view()); renderer.poll_wait();
    let (_,_,actual)=renderer.read_offscreen();
    let pixel=|x:i32,y:i32,c:usize| -> f32 {
        if x<0 || y<0 || x>=w as i32 || y>=h as i32 {0.0}
        else {base[((y as u32*w+x as u32)*4) as usize+c] as f32}
    };
    let mut mismatches=0;
    let mut max_delta=0;
    for y in 0..h {
        for x in 0..w {
            let dx=(x as f32+0.5-50.0)/scale;
            let dy=(y as f32+0.5-50.0)/scale;
            let u=cos*dx+sin*dy+50.0-0.5;
            let v=-sin*dx+cos*dy+50.0-0.5;
            let ix=u.floor() as i32; let iy=v.floor() as i32;
            let fx=u-ix as f32; let fy=v-iy as f32;
            for c in 0..4 {
                let top=pixel(ix,iy,c)*(1.0-fx)+pixel(ix+1,iy,c)*fx;
                let bottom=pixel(ix,iy+1,c)*(1.0-fx)+pixel(ix+1,iy+1,c)*fx;
                let expected=(top*(1.0-fy)+bottom*fy).round() as u8;
                let delta=actual[((y*w+x)*4) as usize+c].abs_diff(expected);
                max_delta=max_delta.max(delta);
                if delta>1 {mismatches+=1;}
            }
        }
    }
    assert_eq!(mismatches,0,"rotated glyph differs from independent bilinear oracle: max_delta={max_delta} frame={w}x{h}; taps outside its glyph rectangle must be transparent, not neighboring atlas glyphs");
}

#[test]
fn affine_singular_transform_does_not_paint_or_hit() {
    let mut failures = Vec::new();
    for dpi in [1.0,1.5,2.0] {
        let (tree,layout) = fixture("scale(0,1)","center",dpi);
        let (w,h,pixels) = render(&tree,&layout);
        let color = sample(&pixels,w,50.0,45.0,dpi);
        let hit = layout.hit_test(&tree,50.0*dpi,45.0*dpi);
        if color != [255;4] || hit.is_some() {
            failures.push(format!("dpi={dpi}: pixel={color:?} expected=white hit={hit:?} expected=None frame={w}x{h}"));
        }
    }
    assert!(failures.is_empty(), "singular affine failures: {failures:#?}");
}

#[test]
fn affine_nested_clip_opacity_and_raised_child_stay_in_their_coordinate_space() {
    let mut failures = Vec::new();
    for dpi in [1.0,1.5,2.0] {
        let (mut tree,_) = fixture("rotate(90deg)","0 0",dpi);
        tree.replay(&parse_ops(concat!(
            "y\x1f2\x1fwidth\x1f30px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1fbackground\x1fblue\x1ey\x1f2\x1fopacity\x1f0.5\x1ey\x1f2\x1foverflow\x1fhidden\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fposition\x1fabsolute\x1ey\x1f3\x1fleft\x1f20px\x1ey\x1f3\x1ftop\x1f10px\x1ey\x1f3\x1fwidth\x1f25px\x1ey\x1f3\x1fheight\x1f20px\x1ey\x1f3\x1fbackground\x1f#00ff00\x1ey\x1f3\x1fz-index\x1f5\x1ep\x1f3\x1fonClick\x1f1"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light,128.0,128.0,dpi);
        let layout=VLayout::build(&tree,128.0*dpi,128.0*dpi).unwrap();
        let (w,h,pixels)=render(&tree,&layout);
        for (point,expected,expected_hit) in [([35.0,45.0],[127,127,255,255],Some(2)),([25.0,65.0],[127,255,127,255],Some(3)),([15.0,65.0],[255;4],None),([25.0,75.0],[255;4],None)] {
            let color=sample(&pixels,w,point[0],point[1],dpi);
            let hit=layout.hit_test(&tree,point[0]*dpi,point[1]*dpi);
            if !color.iter().zip(expected).all(|(&a,b)|a.abs_diff(b)<=1) || hit!=expected_hit {
                failures.push(format!("dpi={dpi} point={point:?}: pixel={color:?}/{expected:?} hit={hit:?}/{expected_hit:?} frame={w}x{h}"));
            }
        }
    }
    assert!(failures.is_empty(),"affine nested failures: {failures:#?}");
}
