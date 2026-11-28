use super::*;

/// Exercise the real AppShell coordinate route. The JS endpoint only records
/// what actually crossed the boundary; the matching AppFull test checks what
/// PreviewPane does with those targets and how many times the delegate fires.
#[test]
fn preview_delegated_press_sends_the_presented_element_not_the_listener_or_text() {
    let mut shell = AppShell::new(None).with_store(AppStore::in_memory());
    let mut chrome = VlineApp::from_source(r#"
        globalThis.VLINE = {
            mount(){return ''}, take(){return ''}, drainActs(){return '[]'}, calls:[],
            tap(id,json){VLINE.calls.push([id,JSON.parse(json).type]);return 1},
            report(){return JSON.stringify(VLINE.calls)}, diag(){return '{}'}, unmount(){}
        }"#, None, None);
    chrome.tree_mut().styles = crate::vline::cssrules::StyleSet::default();
    chrome.tree_mut().replay(&crate::vline::parse_ops(concat!(
        "c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fonClick\x1f-\x1e",
        "c\x1f3\x1fli\x1ei\x1f3\x1f2\x1f-\x1et\x1f4\x1fnested\x1ei\x1f4\x1f3\x1f-\x1e",
        "c\x1f5\x1fdiv\x1ei\x1f5\x1f2\x1f-\x1ep\x1f5\x1fclass\x1fremote-img\x1e",
        "y\x1f3\x1fheight\x1f30px\x1ey\x1f5\x1fheight\x1f30px\x1ey\x1f2\x1fwidth\x1f160px"
    )));
    let mut tree = chrome.tree().clone();
    tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 200.0, 130.0);
    let layout = VLayout::build(&tree, 200.0, 130.0).unwrap();
    let points = [4, 5].map(|id| {
        let r = layout.rects[&id];
        let p = [r.x + 1.0, r.y + 1.0];
        assert_eq!(layout.hit_test_deep(&tree, p[0], p[1]), Some(id));
        assert_eq!(layout.hit_test(&tree, p[0], p[1]), Some(2));
        p
    });
    shell.chrome = Some(chrome);
    shell.chrome_layout = Some(layout);
    shell.chrome_hit_tree = Some(tree);
    for point in points {
        shell.mouse = point;
        shell.on_mouse_button(ElementState::Pressed, MouseButton::Left);
        shell.on_mouse_button(ElementState::Released, MouseButton::Left);
    }
    assert_eq!(shell.chrome.as_ref().unwrap().call_str_ret("report"),
        r#"[[3,"click"],[5,"click"]]"#);
}
