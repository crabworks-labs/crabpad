use super::*;
use crate::input::{next_char_boundary, prev_char_boundary};

#[test]
fn hover_chain_diff_keeps_shared_ancestors() {
    assert_eq!(hover_chain_events(&[1, 2, 3], &[1, 2, 3]), vec![]);
    assert_eq!(hover_chain_events(&[1, 2, 4], &[1, 2, 5]), vec![(4, "mouseleave"), (5, "mouseenter")]);
    assert_eq!(
        hover_chain_events(&[1, 2, 3], &[1, 2, 3, 7]),
        vec![(7, "mouseenter")],
        "进入子节点只派发新增层"
    );
    assert_eq!(
        hover_chain_events(&[1, 2, 3, 7], &[1, 2]),
        vec![(7, "mouseleave"), (3, "mouseleave")],
        "离开从叶到根"
    );
}

#[test]
fn hover_path_is_root_first() {
    let mut tree = crate::vline::tree::Tree::product();
    tree.replay(&crate::vline::tree::parse_ops(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fnav\x1ei\x1f2\x1f1\x1f-\x1ec\x1f3\x1fdiv\x1ei\x1f3\x1f2\x1f-",
    ));
    assert_eq!(hover_path(&tree, 3), vec![1, 2, 3]);
    assert_eq!(hover_path(&tree, 1), vec![1]);
}

#[test]
fn frame_scheduler_gates_idle_frames() {
    let mut s = FrameScheduler::default();
    assert!(!s.take_frame(), "无请求 = 空转帧必须被跳过");
    s.mark_dirty();
    assert!(s.take_frame());
    assert!(!s.take_frame(), "脏位必须被消费，不得连放两帧");
    s.mark_blink_due();
    assert!(s.take_frame());
    assert!(!s.take_frame());
    s.mark_timer_due();
    assert!(s.take_frame(), "JS 定时器到点同样放行一帧（组件内延时到期）");
    assert!(!s.take_frame(), "定时器位也必须一次消费");
    assert_eq!(s.composed, 3);
    assert_eq!(s.skipped, 4);
}

#[test]
fn timer_wait_ms_normalizes_js_probe() {
    assert_eq!(timer_wait_ms("-1"), None, "无待执行定时器");
    assert_eq!(timer_wait_ms(""), None, "探针失败回空串 = 无待办");
    assert_eq!(timer_wait_ms("NaN"), None);
    assert_eq!(timer_wait_ms("abc"), None);
    assert_eq!(timer_wait_ms("0"), Some(TIMER_MIN_WAIT_MS), "已到点也得住手 16ms");
    assert_eq!(timer_wait_ms("7"), Some(TIMER_MIN_WAIT_MS), "低于帧预算 → 钳到 16ms");
    assert_eq!(timer_wait_ms("300"), Some(301), "1ms 余量：due 恰在边界时不早醒");
    assert_eq!(timer_wait_ms(" 250 "), Some(251), "回串带空白也要认");
    assert_eq!(timer_wait_ms("0.5"), Some(TIMER_MIN_WAIT_MS), "单调时钟的小数剩余不能被当作无任务");
    assert_eq!(timer_wait_ms("25.25"), Some(27), "小数向上取整后保留原1ms余量");
    assert_eq!(timer_wait_ms("Infinity"), None, "非有限截止不创建唤醒");
    assert_eq!(timer_wait_ms("214748364700"), Some(2147483648), "超大值有界且保留余量");
}

#[test]
fn blink_phase_is_500ms_two_phase() {
    assert!(blink_phase_on(0, 0));
    assert!(blink_phase_on(0, BLINK_HALF_MS - 1));
    assert!(!blink_phase_on(0, BLINK_HALF_MS));
    assert!(blink_phase_on(0, 2 * BLINK_HALF_MS));
    assert!(blink_phase_on(1200, 1200));
    assert!(!blink_phase_on(1200, 1700));
    assert!(blink_phase_on(5000, 4990));
}

#[test]
fn blink_gate_requires_foreground_editor_focus() {
    assert!(blink_gate(false, true, true, true, false), "编辑区有焦点才闪");
    assert!(!blink_gate(true, true, true, true, false), "shot 脚本态不闪");
    assert!(!blink_gate(false, false, true, true, false), "窗口失焦不闪");
    assert!(!blink_gate(false, true, false, true, false), "焦点在 chrome/接层不闪");
    assert!(!blink_gate(false, true, true, false, false), "无标签无光标");
    assert!(blink_gate(false, true, false, false, true), "表单焦点也闪（无标签）");
    assert!(!blink_gate(true, true, false, false, true), "shot 态表单 caret 恒亮不闪");
    assert!(!blink_gate(false, false, false, false, true), "失焦表单不闪");
}

#[test]
fn shot_caret_belongs_to_the_focused_input_not_svg() {
    use crate::render::QuadInstance;
    use crate::vline::paint::{Painted, PaintOp};
    let unrelated = QuadInstance::solid(32.2, 20.0, 2.0, 1.0, [0.0; 4]);
    let caret = QuadInstance::solid(910.0, 140.0, 2.0, 30.0, [1.0; 4]);
    let mut painted = Painted { quads: vec![unrelated, caret], order: vec![PaintOp::Quad(0), PaintOp::Quad(1)], ..Painted::default() };
    let ranges = vec![(1, 0, 1), (7, 1, 2)];
    assert_eq!(shot_form_caret(&painted, &ranges, 7), Some(caret.rect), "outside SVG width=2 must not be read as input caret");
    assert_eq!(shot_form_caret(&painted, &ranges, 8), None, "missing input range must fail closed");
    painted.order.pop();
    assert_eq!(shot_form_caret(&painted, &vec![(7, 0, 1)], 7), None, "scanline is not a caret");
    painted.order = vec![PaintOp::Quad(1), PaintOp::Quad(1)];
    assert_eq!(shot_form_caret(&painted, &vec![(7, 0, 2)], 7), None, "ambiguous caret evidence must not select the first candidate");
}

#[test]
fn form_caret_boundaries_are_utf8_safe() {
    let s = "a中🙂b";
    assert_eq!(prev_char_boundary(s, 0), 0);
    assert_eq!(prev_char_boundary(s, 1), 0);
    assert_eq!(prev_char_boundary(s, 4), 1);
    assert_eq!(prev_char_boundary(s, 8), 4);
    assert_eq!(prev_char_boundary(s, s.len()), 8);
    assert_eq!(next_char_boundary(s, 0), 1);
    assert_eq!(next_char_boundary(s, 1), 4);
    assert_eq!(next_char_boundary(s, 4), 8);
    assert_eq!(next_char_boundary(s, s.len()), s.len());
    assert_eq!(prev_char_boundary(s, 999), 8);
    assert_eq!(next_char_boundary(s, 999), s.len());
}

#[test]
fn browser_key_names_match_dom_keyboard_event() {
    let named = |k| browser_key_name(&Key::Named(k));
    assert_eq!(named(NamedKey::Enter), "Enter");
    assert_eq!(named(NamedKey::Backspace), "Backspace");
    assert_eq!(named(NamedKey::ArrowLeft), "ArrowLeft");
    assert_eq!(browser_key_name(&Key::Character("a".into())), "a");
}

#[test]
fn blink_ticker_fires_only_on_phase_flip() {
    let mut t = BlinkTicker::default();
    let mut flips = 0;
    for step in 0..100 {
        if t.tick(0, step * 100) {
            flips += 1;
        }
    }
    assert_eq!(flips, 20, "10s = 20 个 500ms 相位边界 = 20 帧（2 帧/秒，其余 80 拍吞掉）");
    assert!(t.tick(9_000, 9_100));
}

#[test]
fn plugin_language_table_from_manifests() {
    let reg = crate::plugins::PluginRegistry::load_at(
        Some(crate::paths::workspace_root().join("ui/public/plugins")),
        None,
        |_| true,
    );
    assert_eq!(reg.lang_for_ext("rs"), Some("rust"));
    assert_eq!(reg.lang_for_ext("MD"), Some("markdown"));
    assert_eq!(reg.lang_for_ext("yml"), Some("yaml"));
    assert_eq!(reg.lang_for_ext("toml"), Some("ini"), "旧内置映射的 toml→ini 已数据化");
    assert_eq!(reg.lang_for_ext("exe"), None);
    assert_eq!(reg.lang_display_for_ext("rs"), Some("Rust"));
    assert_eq!(reg.lang_display_for_ext("ps1"), Some("PowerShell"));
    assert!(reg.monarch_json_for_ext("rs").is_some());
    assert!(reg.monarch_json_for_ext("svg").is_some());
}
