use std::{collections::HashMap, time::{Duration,Instant}};
use crabpad_runtime::vline::{Tree,StyleSet,parse_ops,cssrules::{StyleSheet,Key,Viewport},style::Style,sheet::ThemeKind,
    animation::{TransitionTimeline,AnimationTimeline}};

#[test]
fn keyframe_names_do_not_open_or_close_media_scopes() {
    for name in ["media", "endmedia"] {
        let table = format!("@media\tw<=600\n@keyframes\t{name}\n@{name}\t0\topacity\t0\n@{name}\t10000\topacity\t1\n1000\t,,,card,,,\twidth\t42px\n@endmedia\n1000\t,,,card,,,\theight\t19px\n");
        let sheet = StyleSheet::parse(&table);
        for width in [360.0, 960.0] {
            let mut style = Style::default();
            sheet.apply_path_vp(&HashMap::new(), &[Key::new("div", &["card"])], &mut style, Viewport{w:width,h:640.0});
            assert_eq!(style.width, (width < 600.0).then_some(crabpad_runtime::vline::style::Dim::Px(42.0)), "{name} {width}");
            assert_eq!(style.height, Some(crabpad_runtime::vline::style::Dim::Px(19.0)), "{name} {width}");
        }
    }
}

#[test]
fn media_rules_use_current_css_viewport_instead_of_leaking_into_every_frame() {
    let sheet = StyleSheet::parse(concat!(
        "1000\t,,,card,,,\twidth\t100px\n",
        "@media\tw<=600\n1000\t,,,card,,,\twidth\t80px\n@endmedia\n",
    ));
    for (width,expected) in [(960.0,100.0),(600.0,80.0),(360.0,80.0)] {
        let mut style = Style::default();
        sheet.apply_path_vp(&HashMap::new(),&[Key::new("div",&["card"])],&mut style,Viewport { w:width,h:640.0 });
        assert_eq!(style.width,Some(crabpad_runtime::vline::style::Dim::Px(expected)),"CSS viewport width={width}");
    }
}

#[test]
fn important_rules_beat_more_specific_normal_rules_without_losing_source_order_ties() {
    let sheet = StyleSheet::parse(concat!(
        "1000\t,,,card,,,\t!color\tred\n",
        "1000000\t,,chosen,,,,\tcolor\tblue\n",
        "1000\t,,,card,,,\t!color\tgreen\n",
    ));
    let mut key = Key::new("div",&["card"]);
    key.id = "chosen".into();
    let mut style = Style::default();
    sheet.apply_path(&HashMap::new(),&[key],&mut style);
    assert_eq!(style.color,Some([0.0,128.0/255.0,0.0,1.0]));
}

fn tree(table:&str) -> Tree {
    let mut tree = Tree::new();
    tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fclass\x1fcard"));
    tree.styles = StyleSet::new("","",table,"");
    tree
}

#[test]
fn important_styles_win_over_normal_inline_values_but_inline_important_wins_the_tie() {
    let mut tree = tree("1000\t,,,card,,,\t!color\tred\t!--foreground\tgreen\n1000\t,,,card,,,\tbackground\tvar(--foreground)\n");
    tree.replay(&parse_ops("y\x1f2\x1fcolor\x1fblue\x1ey\x1f2\x1f--foreground\x1fblue"));
    tree.resolve_native_styles_scaled(ThemeKind::Light,960.0,640.0,1.0);
    assert_eq!(tree.get(2).unwrap().style.color,Some([1.0,0.0,0.0,1.0]));
    assert_eq!(tree.get(2).unwrap().style.background,Some([0.0,128.0/255.0,0.0,1.0]));
    tree.replay(&parse_ops("y\x1f2\x1fcolor\x1fblue !important\x1ey\x1f2\x1f--foreground\x1fblue !important"));
    tree.resolve_native_styles_scaled(ThemeKind::Light,960.0,640.0,1.0);
    assert_eq!(tree.get(2).unwrap().style.color,Some([0.0,0.0,1.0,1.0]));
    assert_eq!(tree.get(2).unwrap().style.background,Some([0.0,0.0,1.0,1.0]));
}

#[test]
fn conditional_keyframes_do_not_replace_unconditional_definitions_until_the_query_matches() {
    let table = concat!(
        "@keyframes\tpulse\n@pulse\t10000\topacity\t1\n",
        "@media\tw<=600\n@keyframes\tpulse\n@pulse\t10000\topacity\t.2\n@endmedia\n",
        "1000\t,,,card,,,\tanimation\tpulse 100ms linear forwards\n",
    );
    for (width,expected) in [(960.0,1.0),(360.0,0.2)] {
        let mut tree = tree(table);
        let mut transitions = TransitionTimeline::default();
        let mut animations = AnimationTimeline::default();
        let now = Instant::now();
        tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light,width,640.0,1.0,&HashMap::new(),Default::default(),
            &mut transitions,&mut animations,now);
        tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light,width,640.0,1.0,&HashMap::new(),Default::default(),
            &mut transitions,&mut animations,now+Duration::from_millis(100));
        assert_eq!(tree.get(2).unwrap().style.opacity,Some(expected),"keyframe scope uses current viewport={width}");
    }
}

#[test]
fn reduced_motion_and_color_scheme_share_root_variables_rules_and_animation_cancellation() {
    let table=concat!(
        "1000\t,,,,:root,,\t--surface\tred\n",
        "@media\tdark\n1000\t,,,,:root,,\t--surface\tblue\n@endmedia\n",
        "@keyframes\tpulse\n@pulse\t0\topacity\t0\n@pulse\t10000\topacity\t1\n",
        "1000\t,,,card,,,\tbackground\tvar(--surface)\tanimation\tpulse 200ms linear infinite\n",
        "@media\tmotion\n1000\t,,,,:root,,\t--surface\tgreen\n1000\t,,,card,,,\tanimation\tnone\n@endmedia\n",
    );
    let mut tree=tree(table);
    let mut transitions=TransitionTimeline::default();
    let mut animations=AnimationTimeline::default();
    let now=Instant::now();
    for (dark,reduced,expected) in [(false,false,[1.0,0.0,0.0,1.0]),(true,false,[0.0,0.0,1.0,1.0]),(true,true,[0.0,128.0/255.0,0.0,1.0])] {
        tree.styles.dark=dark;
        tree.styles.reduced_motion=reduced;
        tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light,960.0,640.0,1.0,&HashMap::new(),Default::default(),
            &mut transitions,&mut animations,now);
        assert_eq!(tree.get(2).unwrap().style.background,Some(expected));
        assert_eq!(animations.deadline().is_none(),reduced,"media change must retire infinite animation work");
    }
}

#[test]
fn important_declarations_beat_keyframe_presentations_but_not_transitions() {
    let mut tree=tree(concat!(
        "@keyframes\tpulse\n@pulse\t0\topacity\t0\n@pulse\t10000\topacity\t1\n",
        "1000\t,,,card,,,\t!opacity\t.6\tanimation\tpulse 200ms linear infinite\ttransition\topacity 100ms linear\n",
    ));
    let mut transitions=TransitionTimeline::default();
    let mut animations=AnimationTimeline::default();
    let now=Instant::now();
    tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light,960.0,640.0,1.0,&HashMap::new(),Default::default(),
        &mut transitions,&mut animations,now);
    tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light,960.0,640.0,1.0,&HashMap::new(),Default::default(),
        &mut transitions,&mut animations,now+Duration::from_millis(50));
    assert_eq!(tree.get(2).unwrap().style.opacity,Some(0.6),"keyframes cannot override important author declarations");
    tree.replay(&parse_ops("y\x1f2\x1fopacity\x1f1 !important"));
    tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light,960.0,640.0,1.0,&HashMap::new(),Default::default(),
        &mut transitions,&mut animations,now+Duration::from_millis(50));
    tree.resolve_native_styles_scaled_vars_state_at(ThemeKind::Light,960.0,640.0,1.0,&HashMap::new(),Default::default(),
        &mut transitions,&mut animations,now+Duration::from_millis(100));
    assert!((tree.get(2).unwrap().style.opacity.unwrap()-0.8).abs()<0.0001,"transition still outranks important opacity");
}

#[test]
fn media_parser_rejects_invalid_programs_by_not_applying_their_rules() {
    for code in ["w<=NaN", "dark &", "dark motion", "unsupported", ""] {
        let sheet = StyleSheet::parse(&format!("@media\t{code}\n1000\t,,,card,,,\tcolor\tred\n@endmedia\n"));
        let mut style = Style::default();
        sheet.apply_path_vp(&HashMap::new(),&[Key::new("div",&["card"])],&mut style,Viewport {w:360.0,h:640.0});
        assert_eq!(style.color,None,"invalid media program cannot leak as unconditional: {code}");
    }
}
