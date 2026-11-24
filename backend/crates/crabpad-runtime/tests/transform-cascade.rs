use crabpad_runtime::vline::{parse_ops, Tree, VLayout, Style, sheet::ThemeKind, transform::{Affine, Transform}};

fn fixture(dpi: f32, child_transform: &str, child_origin: &str) -> (Tree,VLayout) {
    let mut tree=Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
        "y\x1f2\x1fposition\x1fabsolute\x1ey\x1f2\x1fleft\x1f20px\x1ey\x1f2\x1ftop\x1f20px\x1ey\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f80px\x1e",
        "y\x1f2\x1ftransform\x1ftranslate(10px,20%) scale(2)\x1ey\x1f2\x1ftransform-origin\x1f12px 25%\x1e",
        "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f40px\x1ey\x1f3\x1fheight\x1f20px"
    )));
    tree.replay(&parse_ops(&format!("y\x1f3\x1ftransform\x1f{child_transform}\x1ey\x1f3\x1ftransform-origin\x1f{child_origin}")));
    tree.resolve_native_styles_scaled(ThemeKind::Light,400.0,300.0,dpi);
    let layout=VLayout::build(&tree,400.0*dpi,300.0*dpi).unwrap();
    (tree,layout)
}

#[test]
fn transform_css_wide_keywords_reset_prior_values_without_losing_invalid_declaration_fallback() {
    for keyword in ["initial","unset"] {
        let mut style=Style::default();
        style.apply("transform","translate(10px,20px) rotate(90deg)");
        style.apply("transform-origin","left top");
        style.apply("transform",keyword);
        style.apply("transform-origin",keyword);
        assert!(style.transform.is_none(),"{keyword} must clear the older matrix");
        assert_eq!(style.transform_origin.resolve([100.0,80.0]),[50.0,40.0],"{keyword} resets origin");
    }
    let mut style=Style::default();
    style.apply("transform","translate(3px,4px)");
    let previous=style.transform.clone();
    style.apply("transform","translate(20px) rotateY(45deg)");
    assert_eq!(style.transform,previous,"invalid whole declaration cannot erase the previous valid value");
}

#[test]
fn affine_calc_translate_uses_the_own_box_and_scales_only_pixel_terms() {
    for dpi in [1.0,1.5,2.0] {
        let mut transform = Transform::parse("translate(calc(-100% + 8px), calc(50% - 2px))").expect("valid affine calc translation").unwrap();
        transform.scale_lengths(dpi);
        assert_eq!(transform.resolve([120.0*dpi,40.0*dpi]).unwrap().point([0.0,0.0]),[-112.0*dpi,18.0*dpi]);
        assert_eq!(transform.resolve([200.0*dpi,80.0*dpi]).unwrap().point([0.0,0.0]),[-192.0*dpi,38.0*dpi]);
        let mut tree=Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "y\x1f2\x1fwidth\x1f120px\x1ey\x1f2\x1fheight\x1f40px\x1ey\x1f2\x1f--exit\x1f-100%\x1e",
            "y\x1f2\x1ftransform\x1ftranslate(calc(var(--exit) + 8px), calc(50% - 2px))"
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light,960.0,640.0,dpi);
        let computed=tree.get(2).unwrap().style.transform.as_ref().expect("CSS variables resolve before transform calc, not against viewport");
        assert_eq!(computed.resolve([120.0*dpi,40.0*dpi]).unwrap().point([0.0,0.0]),[-112.0*dpi,18.0*dpi]);
    }
    for invalid in ["translate(calc(100% * 2),0)","translate(calc(100% + calc(1px)),0)",
        "translate(calc(100% + 1em),0)","translate(calc(100% -),0)","scale(calc(1 + 1))",
        "translate(calc(100% + 3e38px + 3e38px),0)","translate(calc(100%),0) rotateY(1deg)"] {
        assert!(Transform::parse(invalid).is_err(),"unsupported whole expression must remain rejected: {invalid}");
    }
}

#[test]
fn explicit_transform_inherit_copies_computed_lengths_without_double_dpi_and_keeps_percentages() {
    for dpi in [1.0,1.5,2.0] {
        let (tree,layout)=fixture(dpi,"inherit","inherit");
        let child=&tree.get(3).unwrap().style;
        let matrix=child.transform.as_ref().expect("inherit copies computed transform").resolve([40.0*dpi,20.0*dpi]).unwrap();
        assert_eq!(matrix.point([0.0,0.0]),[10.0*dpi,4.0*dpi],"inherited percentages use child box dpi={dpi}");
        assert_eq!(child.transform_origin.resolve([40.0*dpi,20.0*dpi]),[12.0*dpi,5.0*dpi],"computed pixel length inherited exactly once dpi={dpi}");
        assert!(layout.transform(3).0.iter().all(|v|v.is_finite()));
        let (tree,_)=fixture(dpi,"unset","initial");
        assert!(tree.get(3).unwrap().style.transform.is_none());
        assert_eq!(tree.get(3).unwrap().style.transform_origin.resolve([40.0*dpi,20.0*dpi]),[20.0*dpi,10.0*dpi]);
    }
}

#[test]
fn composed_overflow_is_nonrenderable_in_geometry_hit_and_paint_not_only_json() {
    for (parent, child) in [
        ("scale(1e30)","scale(1e30)"),
        ("translateX(3e38px)","translateX(3e38px)"),
        ("scale(1e38)","none"),
    ] {
        let mut tree=Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f40px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransform-origin\x1f0 0\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f10px\x1ey\x1f3\x1ftransform-origin\x1f0 0\x1ey\x1f3\x1fbackground\x1fred\x1ep\x1f3\x1fonClick\x1f1"
        )));
        tree.replay(&parse_ops(&format!("y\x1f2\x1ftransform\x1f{parent}\x1ey\x1f3\x1ftransform\x1f{child}")));
        tree.resolve_native_styles(ThemeKind::Light,200.0,100.0);
        let mut font=cosmic_text::FontSystem::new();
        let layout=VLayout::build_with_font(&tree,200.0,100.0,Some(&mut font)).unwrap();
        let painted=crabpad_runtime::vline::paint::paint(&tree,&layout,&mut font);
        assert!(!painted.quads.iter().any(|q|q.color[0]>0.9 && q.color[1]<0.1),
            "nonrepresentable child cannot send visible or nonfinite quads to GPU: {parent}/{child}");
        assert_ne!(layout.hit_test(&tree,1.0,1.0),Some(3),"nonrepresentable descendant cannot receive input: {parent}/{child}");
        assert!(serde_json::from_str::<serde_json::Value>(&layout.rects_json(200.0,100.0)).is_ok());
    }
}

#[test]
fn finite_css_values_cannot_publish_nonfinite_composed_geometry() {
    let mut tree=Tree::new();
    tree.replay(&parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ey\x1f2\x1fwidth\x1f40px\x1ey\x1f2\x1fheight\x1f20px\x1ey\x1f2\x1ftransform\x1fscale(1e30)\x1ey\x1f2\x1ftransform-origin\x1f1e30px 1e30px\x1e",
        "c\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-\x1ey\x1f3\x1fwidth\x1f20px\x1ey\x1f3\x1fheight\x1f10px\x1ey\x1f3\x1ftransform\x1fscale(1e30)"
    )));
    tree.resolve_native_styles(ThemeKind::Light,200.0,100.0);
    let layout=VLayout::build(&tree,200.0,100.0).unwrap();
    let json=layout.rects_json(200.0,100.0);
    assert!(serde_json::from_str::<serde_json::Value>(&json).is_ok(),"no NaN/Infinity in DOM geometry: {json}");
    assert!(layout.transform(2).0.iter().all(|v|v.is_finite()),"unrepresentable transform must become nonrenderable finite geometry");
    assert_eq!(layout.hit_test_deep(&tree,5.0,5.0),Some(1));
    let transform=Transform::parse("scale(0)").unwrap().unwrap().resolve([10.0,10.0]).unwrap();
    assert_ne!(transform,Affine::IDENTITY,"singular does not mean missing declaration");
}
