use crabpad_runtime::vline::{Tree, VLayout, parse_ops, sheet::ThemeKind, paint::paint};

#[test]
fn css_unsupported_property_inventory_uses_names_not_empty_value_validation() {
    let sheet = crabpad_runtime::vline::cssrules::StyleSheet::parse(concat!(
        "1000\t,,,demo,,,\tletter-spacing\t2px\ttext-decoration-line\tunderline\tvisibility\thidden\twidth\t20px\n",
        "1000\t,,,demo,,,\tdefinitely-unknown\t1px\n",
    ));
    assert_eq!(sheet.unsupported_props(), [("definitely-unknown".to_string(), 1)],
        "valid native properties cannot be called unknown because an empty test value is invalid");
    let invalid = crabpad_runtime::vline::cssrules::StyleSheet::parse(concat!(
        "1000\t,,,demo,,,\tletter-spacing\tnot-a-length\ttext-decoration-line\tunknown-line\n",
        "1000\t,,,demo,,,\tdefinitely-unknown\tinherit\n",
    ));
    assert_eq!(invalid.unsupported_props(), [("definitely-unknown".to_string(), 1)],
        "invalid values are a different diagnostic from unknown property names");
    assert_eq!(invalid.rule_effectiveness(), (1, 2),
        "legacy name-coverage must neither validate values nor recognize unknown CSS-wide keywords");
}

#[test]
fn unequal_border_colors_do_not_collapse_to_the_last_edge_color() {
    for dpi in [1.0, 1.5, 2.0] {
        let mut tree = Tree::new();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
            "y\x1f2\x1fwidth\x1f80px\x1ey\x1f2\x1fheight\x1f60px\x1ey\x1f2\x1fborder-top\x1f2px solid red\x1e",
            "y\x1f2\x1fborder-right\x1f3px solid green\x1ey\x1f2\x1fborder-bottom\x1f4px solid blue\x1ey\x1f2\x1fborder-left\x1f5px solid yellow",
        )));
        tree.resolve_native_styles_scaled(ThemeKind::Light, 400.0, 300.0, dpi);
        let mut font = cosmic_text::FontSystem::new();
        let layout = VLayout::build_with_font(&tree, 400.0*dpi, 300.0*dpi, Some(&mut font)).unwrap();
        let painted = paint(&tree, &layout, &mut font);
        for (color, side, expected) in [([1.0,0.0,0.0,1.0], 3, 2.0),
            ([0.0,128.0/255.0,0.0,1.0], 2, 3.0), ([0.0,0.0,1.0,1.0], 3, 4.0), ([1.0,1.0,0.0,1.0], 2, 5.0)] {
            assert!(painted.quads.iter().any(|quad| quad.color == color && quad.rect[side] == expected*dpi),
                "border edge color/width is independent: dpi={dpi} color={color:?} thickness={expected}");
        }
    }
}

#[test]
fn border_color_transitions_reach_the_painted_edges_without_overriding_other_sides() {
    use crabpad_runtime::vline::animation::{AnimationTimeline, TransitionTimeline};
    use std::time::{Duration, Instant};
    for dpi in [1.0, 1.5, 2.0] {
        for property in ["border-color", "border-top-color"] {
            let mut tree = Tree::new();
            tree.replay(&parse_ops(concat!(
                "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e",
                "y\x1f2\x1fwidth\x1f80px\x1ey\x1f2\x1fheight\x1f60px\x1ey\x1f2\x1fborder\x1f2px solid red",
            )));
            tree.replay(&parse_ops(&format!("y\x1f2\x1ftransition\x1f{property} 100ms linear")));
            if property == "border-top-color" {
                tree.replay(&parse_ops("y\x1f2\x1fborder-bottom-color\x1fgreen"));
            }
            let mut transitions = TransitionTimeline::default();
            let mut animations = AnimationTimeline::default();
            let start = Instant::now();
            let mut frame = tree.clone();
            frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 300.0, dpi,
                &Default::default(), Default::default(), &mut transitions, &mut animations, start);
            tree.replay(&parse_ops(&format!("y\x1f2\x1f{property}\x1fblue")));
            for (ms, expected) in [(0, [1.0,0.0,0.0,1.0]), (50, [0.5,0.0,0.5,1.0]), (100, [0.0,0.0,1.0,1.0])] {
                let mut frame = tree.clone();
                frame.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light, 400.0, 300.0, dpi,
                    &Default::default(), Default::default(), &mut transitions, &mut animations, start + Duration::from_millis(ms));
                let layout = VLayout::build(&frame, 400.0*dpi, 300.0*dpi).unwrap();
                let painted = paint(&frame, &layout, &mut cosmic_text::FontSystem::new());
                assert!(painted.quads.iter().any(|quad| quad.color == expected),
                    "{property} reaches the actual edge drawing: dpi={dpi} ms={ms} expected={expected:?} actual={:?}",
                    painted.quads.iter().map(|quad| quad.color).collect::<Vec<_>>());
                if property == "border-top-color" {
                    assert!(painted.quads.iter().any(|quad| quad.color == [0.0,128.0/255.0,0.0,1.0]),
                        "top color transition cannot overwrite the bottom edge");
                }
            }
            assert_eq!(transitions.deadline(), None);
        }
    }
}
