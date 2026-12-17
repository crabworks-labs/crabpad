use crabpad_runtime::vline::style::{parse_color, Style};

#[test]
fn common_named_colors_reach_author_style_values() {
    let mut style = Style::default();
    style.apply("color", "white");
    assert_eq!(style.color, Some([1.0, 1.0, 1.0, 1.0]), "white button text must not inherit dark body color");
    assert_eq!(parse_color("BLACK"), Some([0.0, 0.0, 0.0, 1.0]));
    assert_eq!(parse_color("rebeccapurple"), parse_color("#663399"));
    assert_eq!(parse_color("red"), Some([1.0, 0.0, 0.0, 1.0]));
    assert!(parse_color("made-up-color").is_none());
}

#[test]
fn named_colors_are_consumed_by_border_and_shadow_shorthands() {
    for key in ["border", "border-top", "border-right", "border-bottom", "border-left"] {
        let mut style = Style::default();
        style.apply(key, "1px solid blue");
        assert_eq!(style.border_color, parse_color("blue"), "{key} must not discard an already supported color");
    }
    for value in ["red 2px 3px", "2px 3px red"] {
        let mut style = Style::default();
        style.apply("box-shadow", value);
        assert_eq!(style.box_shadow.len(), 1);
        assert_eq!(style.box_shadow[0].color, parse_color("red").unwrap(), "{value}");
    }
}
