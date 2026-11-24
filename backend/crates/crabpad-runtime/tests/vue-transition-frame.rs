use std::time::{Duration, Instant};
use crabpad_runtime::vline::{VlineApp, sheet::ThemeKind};

#[test]
fn host_frame_clock_is_installed_before_author_timers_and_advances_only_when_driven() {
    use crabpad_runtime::vline::host::{FrameClock, VlineHost};
    let clock = FrameClock::frozen();
    let host = VlineHost::from_source_with_clock(r#"
        const mountedAt = __vlineNowMs();
        globalThis.VLINE = { take(){return ''}, probe(){return JSON.stringify([mountedAt, __vlineNowMs()])} };
    "#, |_| {}, clock.clone());
    assert_eq!(host.call_str_ret("probe", ""), "[0,0]");
    let origin = clock.now();
    clock.advance(Duration::from_millis(16));
    assert_eq!(host.call_str_ret("probe", ""), "[0,16]");
    assert_eq!(clock.now(), origin + Duration::from_millis(16));
    clock.advance(Duration::from_millis(16));
    assert_eq!(host.call_str_ret("probe", ""), "[0,32]");
}

#[test]
fn native_frame_feedback_reports_logical_motion_time_without_rewriting_author_styles() {
    let mut app = VlineApp::from_source(r#"
        let ops = '', frames = [];
        const op = (...fields) => { ops += fields.join('\x1f') + '\x1e' };
        globalThis.VLINE = {
          mount() { op('c',1,'ROOT');op('c',2,'div');op('i',2,1,'-');
            op('y',2,'width','100px');op('y',2,'height','30px');
            op('y',2,'opacity','0');op('y',2,'transition','opacity 100ms linear 20ms');op('p',2,'__nativeFrameObserver','true');return '' },
          target() { op('y',2,'opacity','1');return '' },
          take() { const raw=ops;ops='';return raw },
          setRects(raw) { frames.push(JSON.parse(raw));return '' },
          probe() { return JSON.stringify(frames) },
          diag() { return '{"error":"","warn":""}' },unmount() { return '' }
        };
    "#, None, None);
    let start = Instant::now();
    let frame = |app: &mut VlineApp, now: Instant| {
        let mut tree = app.tree().clone();
        assert_eq!(app.resolve_frame_styles(&mut tree, ThemeKind::Light, 200.0, 100.0, 2.0,
            &Default::default(), Default::default(), Some(now)), 0);
        let layout = crabpad_runtime::vline::VLayout::build(&tree, 400.0, 200.0).unwrap();
        let raw = app.frame_rects_json_at(&tree, &layout, 400.0, 200.0, 2.0, Some(now));
        app.set_rects(&raw);
    };
    frame(&mut app, start);
    app.call_void("target");
    frame(&mut app, start);
    frame(&mut app, start + Duration::from_millis(50));
    frame(&mut app, start + Duration::from_millis(120));
    let frames: Vec<serde_json::Value> = serde_json::from_str(&app.call_str_ret("probe")).unwrap();
    let at = |index: usize| &frames[index]["frames"]["2"];
    assert_eq!(at(0)["transitions"], serde_json::json!([]));
    assert_eq!(at(1)["transitions"][0]["name"], "opacity");
    assert_eq!(at(1)["transitions"][0]["remainingMs"], 120.0);
    assert_eq!(at(2)["transitions"][0]["remainingMs"], 70.0);
    assert_eq!(at(3)["transitions"], serde_json::json!([]));
    assert_eq!(at(0)["box"][2], 100.0, "frame geometry remains in logical CSS units");
    assert_eq!(app.tree().get(2).unwrap().prop("style"), None);
    assert_eq!(app.css_deadline(), None);
}

#[test]
fn group_frame_boxes_exclude_author_translations_and_keep_parent_coordinates() {
    use crabpad_runtime::vline::{Tree, VLayout, parse_ops};
    for dpi in [1.0, 1.5, 2.0] {
        for parent in ["none", "scale(2)", "rotate(90deg)"] {
            let mut tree = Tree::new();
            tree.replay(&parse_ops(&format!("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1e\
                y\x1f1\x1ftransform\x1f{parent}\x1ey\x1f2\x1fposition\x1fabsolute\x1e\
                y\x1f2\x1fleft\x1f10px\x1ey\x1f2\x1ftop\x1f20px\x1e\
                y\x1f2\x1fwidth\x1f100px\x1ey\x1f2\x1fheight\x1f30px\x1e\
                y\x1f2\x1ftransform\x1ftranslate(7px, 9px)")));
            tree.resolve_native_styles_scaled(ThemeKind::Light, 200.0, 100.0, dpi);
            let layout = VLayout::build(&tree, 200.0 * dpi, 100.0 * dpi).unwrap();
            let rect = layout.flow_rect(&tree, 2).unwrap();
            let actual = [rect.x / dpi, rect.y / dpi, rect.w / dpi, rect.h / dpi];
            for (actual, expected) in actual.into_iter().zip([10.0, 20.0, 100.0, 30.0]) {
                assert!((actual - expected).abs() <= 0.5 / dpi, "flow box actual={actual} expected={expected} dpi={dpi} parent={parent}");
            }
        }
    }
}
