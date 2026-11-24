//! Coordinate adapter regression, deliberately independent of fonts and product CSS.
//!
//! The upstream Taffy tree below is a REFERENCE built from the same fixture facts,
//! not a capture of VLayout's private Taffy instance or of the product screenshot.
//! The regression assertions exercise the real Tree -> resolve -> VLayout path.

use std::collections::BTreeMap;

use cosmic_text::{FontSystem, fontdb};
use crabpad_runtime::vline::{AbsRect, Tree, VLayout, parse_ops, sheet::ThemeKind};
use taffy::{AvailableSpace, Dimension, LengthPercentage, LengthPercentageAuto, NodeId, TaffyTree};

#[derive(Clone, Copy)]
struct BoxSpec {
    id: u32,
    parent: u32,
    x: f32,
    y: f32,
    width: Option<f32>,
    height: Option<f32>,
    absolute: bool,
    column: bool,
    border: f32,
    padding: f32,
    grow: f32,
    scroll: bool,
}

impl BoxSpec {
    fn new(id: u32, parent: u32) -> Self {
        Self {
            id, parent, x: 0.0, y: 0.0, width: None, height: None,
            absolute: false, column: false, border: 0.0, padding: 0.0,
            grow: 0.0, scroll: false,
        }
    }
}

struct Reference {
    raw: taffy::Layout,
    rounded: taffy::Layout,
    absolute: [f32; 2],
    legacy_sum: [f32; 2],
}

struct Sample {
    layout: VLayout,
    reference: BTreeMap<u32, Reference>,
}

// Taffy 0.14 util::sys::round: negative half ties go toward +infinity.
// f32::round() has a different contract and is not a suitable oracle here.
fn snap(value: f32) -> f32 {
    (value + 0.5).floor()
}

fn near(actual: f32, expected: f32, context: &str) {
    assert!((actual - expected).abs() < 0.001,
        "{context}: actual={actual:.6} expected={expected:.6}");
}

fn meeting_specs(integer_phase: bool, nested: bool) -> Vec<BoxSpec> {
    // Logical lengths: DPI 2 produces the brief's exact physical fixture.
    let (top, header_h, body_h, footer_h, border) = if integer_phase {
        (144.0, 46.0, 436.0, 56.0, 2.0)
    } else {
        (144.8, 45.8, 436.4, 55.0, 1.0)
    };
    let mut specs = vec![BoxSpec {
        width: Some(1080.0), height: Some(720.0), ..BoxSpec::new(1, 0)
    }];
    if nested {
        // Two fractional containing-block origins exercise both axes and depth.
        for (id, parent) in [(8, 1), (9, 8)] {
            specs.push(BoxSpec {
                x: 0.3, y: 0.3, absolute: true,
                width: Some(1080.0), height: Some(720.0), ..BoxSpec::new(id, parent)
            });
        }
    }
    specs.extend([
        BoxSpec {
            x: 160.0, y: top, width: Some(760.0),
            height: Some(border * 2.0 + header_h + body_h + footer_h),
            absolute: true, column: true, border,
            ..BoxSpec::new(2, if nested { 9 } else { 1 })
        },
        BoxSpec { height: Some(header_h), ..BoxSpec::new(3, 2) },
        BoxSpec { height: Some(body_h), ..BoxSpec::new(4, 2) },
        BoxSpec { padding: 14.0, grow: 1.0, scroll: true, ..BoxSpec::new(5, 4) },
        // Fixed non-text overflow also makes the panel's content origin observable.
        BoxSpec { width: Some(20.0), height: Some(1000.0), ..BoxSpec::new(7, 5) },
        BoxSpec { height: Some(footer_h), ..BoxSpec::new(6, 2) },
    ]);
    specs
}

fn sample(specs: &[BoxSpec], dpi: f32, transforms: &[(u32, &str)]) -> Sample {
    let mut tree = Tree::new();
    let mut upstream = TaffyTree::<()>::new();
    let mut ids = BTreeMap::<u32, NodeId>::new();
    let mut ops = Vec::new();
    for spec in specs {
        let id = spec.id;
        ops.push(format!("c\x1f{id}\x1f{}", if spec.parent == 0 { "ROOT" } else { "div" }));
        if spec.parent != 0 {
            ops.push(format!("i\x1f{id}\x1f{}\x1f-", spec.parent));
        }
        let css_dim = |value: Option<f32>| value.map_or("auto".into(), |v| format!("{v}px"));
        for (key, value) in [
            ("display", "flex".into()),
            ("box-sizing", "border-box".into()),
            ("position", if spec.absolute { "absolute" } else { "relative" }.into()),
            ("left", format!("{}px", spec.x)), ("top", format!("{}px", spec.y)),
            ("width", css_dim(spec.width)), ("height", css_dim(spec.height)),
            ("flex-direction", if spec.column { "column" } else { "row" }.into()),
            ("flex-grow", spec.grow.to_string()), ("flex-shrink", "0".into()),
            ("align-items", "stretch".into()), ("justify-content", "flex-start".into()),
            ("min-width", "0".into()), ("min-height", "0".into()), ("margin", "0".into()),
            ("border", format!("{}px solid #000", spec.border)),
            ("padding", format!("{}px", spec.padding)),
            ("overflow", if spec.scroll { "auto" } else { "visible" }.into()),
        ] {
            ops.push(format!("y\x1f{id}\x1f{key}\x1f{value}"));
        }
        // Independent direct upstream construction, without runtime conversion code.
        let dimension = |value: Option<f32>| value.map_or(Dimension::auto(), |v| Dimension::length(v * dpi));
        let edges = |value: f32| taffy::Rect {
            left: LengthPercentage::length(value * dpi), right: LengthPercentage::length(value * dpi),
            top: LengthPercentage::length(value * dpi), bottom: LengthPercentage::length(value * dpi),
        };
        let overflow = if spec.scroll { taffy::Overflow::Scroll } else { taffy::Overflow::Visible };
        let tid = upstream.new_leaf(taffy::Style {
            display: taffy::Display::Flex,
            box_sizing: taffy::BoxSizing::BorderBox,
            position: if spec.absolute { taffy::Position::Absolute } else { taffy::Position::Relative },
            inset: taffy::Rect {
                left: LengthPercentageAuto::length(spec.x * dpi),
                top: LengthPercentageAuto::length(spec.y * dpi),
                right: LengthPercentageAuto::auto(), bottom: LengthPercentageAuto::auto(),
            },
            size: taffy::Size { width: dimension(spec.width), height: dimension(spec.height) },
            min_size: taffy::Size {
                width: LengthPercentageAuto::length(0.0), height: LengthPercentageAuto::length(0.0),
            },
            flex_direction: if spec.column { taffy::FlexDirection::Column } else { taffy::FlexDirection::Row },
            flex_grow: spec.grow, flex_shrink: 0.0,
            align_items: Some(taffy::AlignItems::STRETCH),
            justify_content: Some(taffy::JustifyContent::FLEX_START),
            border: edges(spec.border), padding: edges(spec.padding),
            overflow: taffy::Point { x: overflow, y: overflow },
            ..Default::default()
        }).expect("upstream reference node");
        ids.insert(id, tid);
        if spec.parent != 0 {
            upstream.add_child(ids[&spec.parent], tid).expect("upstream reference parent");
        }
    }
    for &(id, transform) in transforms {
        ops.push(format!("y\x1f{id}\x1ftransform\x1f{transform}"));
    }
    tree.replay(&parse_ops(&ops.join("\x1e")));
    tree.resolve_native_styles_scaled(ThemeKind::Light, 1080.0, 720.0, dpi);
    assert!(tree.nodes.iter().flatten().all(|node| node.text.is_empty()), "fixture has no text measurement");
    let mut font = FontSystem::new_with_locale_and_db("en-US".into(), fontdb::Database::new());
    assert_eq!(font.db().faces().count(), 0, "no system or bundled fonts loaded");
    let layout = VLayout::build_with_font(&tree, 1080.0 * dpi, 720.0 * dpi, Some(&mut font))
        .expect("real runtime layout");
    assert_eq!(font.db().faces().count(), 0, "layout must remain font-free");
    upstream.compute_layout(ids[&1], taffy::Size {
        width: AvailableSpace::Definite(1080.0 * dpi), height: AvailableSpace::Definite(720.0 * dpi),
    }).expect("upstream reference layout");
    let mut reference = BTreeMap::<u32, Reference>::new();
    for spec in specs {
        let raw = *upstream.unrounded_layout(ids[&spec.id]);
        let rounded = *upstream.layout(ids[&spec.id]).unwrap();
        let (parent_raw, parent_legacy) = reference.get(&spec.parent)
            .map_or(([0.0; 2], [0.0; 2]), |parent| (parent.absolute, parent.legacy_sum));
        reference.insert(spec.id, Reference {
            raw, rounded,
            absolute: [parent_raw[0] + raw.location.x, parent_raw[1] + raw.location.y],
            legacy_sum: [parent_legacy[0] + rounded.location.x, parent_legacy[1] + rounded.location.y],
        });
    }
    Sample { layout, reference }
}

fn trace(sample: &Sample, case: &str, dpi: f32) {
    println!("case={case} dpi={dpi} viewport={:?}; upstream values are REFERENCE, not product/private capture", sample.layout.viewport);
    for (&id, reference) in &sample.reference {
        println!("node={id} reference_raw_local={:?} reference_raw_size={:?} reference_abs={:?} reference_rounded_local={:?} reference_rounded_size={:?} legacy_sum={:?} actual={:?} content={:?}",
            reference.raw.location, reference.raw.size, reference.absolute,
            reference.rounded.location, reference.rounded.size, reference.legacy_sum,
            sample.layout.rects[&id], sample.layout.content_rects[&id]);
    }
}

fn assert_reference_boxes(sample: &Sample, case: &str, dpi: f32) {
    for (&id, reference) in &sample.reference {
        let actual = sample.layout.rects[&id];
        let expected = AbsRect {
            x: snap(reference.absolute[0]), y: snap(reference.absolute[1]),
            w: reference.rounded.size.width, h: reference.rounded.size.height,
        };
        assert_eq!(actual, expected, "{case} dpi={dpi} node={id}: cumulative physical origin and Taffy edge size must share a phase");
        let lay = &reference.rounded;
        let content = sample.layout.content_rects[&id];
        let expected_content = AbsRect {
            x: expected.x + lay.border.left + lay.padding.left,
            y: expected.y + lay.border.top + lay.padding.top,
            w: (expected.w - lay.border.left - lay.border.right - lay.padding.left
                - lay.padding.right - lay.scrollbar_size.width).max(0.0),
            h: (expected.h - lay.border.top - lay.border.bottom - lay.padding.top
                - lay.padding.bottom - lay.scrollbar_size.height).max(0.0),
        };
        assert_eq!(content, expected_content, "{case} dpi={dpi} node={id}: content origin follows the corrected border box without a second parent offset");
    }
}

#[test]
fn meeting_panel_footer_shared_edge_is_nonoverlapping_at_every_dpi() {
    for dpi in [1.0, 1.5, 2.0] {
        let sample = sample(&meeting_specs(false, false), dpi, &[]);
        trace(&sample, "meeting-shared-edge", dpi);
        // Validate the brief's fixture facts against actual upstream computation.
        near(sample.reference[&2].absolute[1], 144.8 * dpi, "reference dialog top");
        near(sample.reference[&4].raw.location.y, 46.8 * dpi, "reference body local top");
        near(sample.reference[&4].absolute[1], 191.6 * dpi, "reference body absolute top");
        near(sample.reference[&4].raw.size.height, 436.4 * dpi, "reference body height");
        near(sample.reference[&6].absolute[1], 628.0 * dpi, "reference footer top");
        let panel = sample.layout.rects[&5];
        let footer = sample.layout.rects[&6];
        println!("shared-edge dpi={dpi} panel_bottom={} footer_top={} overlap={}", panel.y + panel.h, footer.y, panel.y + panel.h - footer.y);
        // Exact existing product contract; neither tolerance nor geometry is relaxed.
        assert!(panel.y + panel.h <= footer.y + 0.5,
            "meeting panel/footer overlap: dpi={dpi} viewport={:?} panel={panel:?} footer={footer:?} panel_bottom={} footer_top={} (allowed +0.5 physical px)",
            sample.layout.viewport, panel.y + panel.h, footer.y);
        assert_reference_boxes(&sample, "meeting-shared-edge", dpi);
    }
}

#[test]
fn integer_phase_is_an_exact_positive_control_at_every_dpi() {
    for dpi in [1.0, 1.5, 2.0] {
        let sample = sample(&meeting_specs(true, false), dpi, &[]);
        trace(&sample, "integer-phase", dpi);
        assert_reference_boxes(&sample, "integer-phase", dpi);
        let panel = sample.layout.rects[&5];
        assert_eq!(panel.y + panel.h, sample.layout.rects[&6].y);
    }
}

#[test]
fn nested_fractional_origins_snap_once_on_both_axes_at_every_dpi() {
    for dpi in [1.0, 1.5, 2.0] {
        let sample = sample(&meeting_specs(false, true), dpi, &[]);
        trace(&sample, "nested-fractional", dpi);
        assert_reference_boxes(&sample, "nested-fractional", dpi);
        let panel = sample.layout.rects[&5];
        assert!(panel.y + panel.h <= sample.layout.rects[&6].y + 0.5);
    }
}

#[test]
fn negative_half_layout_coordinates_use_taffys_tie_direction() {
    let specs = [
        BoxSpec { width: Some(1080.0), height: Some(720.0), ..BoxSpec::new(1, 0) },
        BoxSpec {
            x: -0.5, y: -1.5, absolute: true,
            width: Some(20.0), height: Some(20.0), ..BoxSpec::new(2, 1)
        },
    ];
    let sample = sample(&specs, 1.0, &[]);
    trace(&sample, "negative-half", 1.0);
    assert_eq!(sample.layout.rects[&2].x, 0.0);
    assert_eq!(sample.layout.rects[&2].y, -1.0);
    assert_reference_boxes(&sample, "negative-half", 1.0);
}

#[test]
fn fractional_pixel_and_percentage_transforms_stay_outside_layout_rounding() {
    for dpi in [1.0, 1.5, 2.0] {
        let specs = meeting_specs(false, true);
        let plain = sample(&specs, dpi, &[]);
        for (case, parent_css, parent_shift) in [
            ("pixel", "translate(0.125px, -0.375px)", [0.125 * dpi, -0.375 * dpi]),
            ("percent", "translate(-12.5%, 25%)", [-plain.layout.rects[&2].w * 0.125, plain.layout.rects[&2].h * 0.25]),
        ] {
            let moved = sample(&specs, dpi, &[(2, parent_css), (5, "translate(-0.25px, 0.125px)")]);
            for id in [1, 8, 9, 2, 3, 4, 5, 7, 6] {
                let mut shift = if [1, 8, 9].contains(&id) { [0.0; 2] } else { parent_shift };
                if [5, 7].contains(&id) { shift[0] -= 0.25 * dpi; shift[1] += 0.125 * dpi; }
                let context = format!("transform={case} dpi={dpi} node={id}");
                for (before, after) in [
                    (plain.layout.rects[&id], moved.layout.rects[&id]),
                    (plain.layout.content_rects[&id], moved.layout.content_rects[&id]),
                ] {
                    near(after.x, before.x + shift[0], &format!("{context} x"));
                    near(after.y, before.y + shift[1], &format!("{context} y"));
                    assert_eq!((after.w, after.h), (before.w, before.h), "{context}: transform cannot resize or reflow");
                }
            }
            println!("transform={case} dpi={dpi} parent_shift={parent_shift:?}: fractional subtree/content shifts preserved");
        }
    }
}
