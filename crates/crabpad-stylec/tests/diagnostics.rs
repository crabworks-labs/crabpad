use crabpad_stylec::compile;

#[test]
fn unsupported_author_selectors_are_reported_even_when_supported_rules_exist() {
    for (source, selector) in [
        (".valid { width: 20px }\n.card::before { content: 'x' }", ".card::before"),
        (".valid { width: 20px }\n.card:has(.child) { color: red }", ".card:has(.child)"),
    ] {
        let error = compile(source).expect_err("unsupported selectors cannot silently disappear from a successful author build");
        assert!(error.contains("CSS_UNSUPPORTED_SELECTOR") && error.contains(selector) && error.contains("2:"),
            "diagnostic names the source line and selector: {error}");
    }
}

#[test]
fn invalid_author_selectors_and_declarations_are_reported_without_a_success_table() {
    let error = compile(".valid { width: 20px }\n.invalid > { height: 10px }\n.broken { missing-colon; color: blue }")
        .expect_err("invalid author syntax cannot masquerade as a successful build");
    assert!(error.contains("CSS_INVALID_SELECTOR") && error.contains("2:"), "{error}");
    assert!(error.contains("CSS_INVALID_DECLARATION") && error.contains("3:"), "{error}");
}

#[test]
fn css_locations_keep_original_lines_through_comments_and_media_groups() {
    let error = compile(concat!(
        "/* first\nsecond */\n",
        "@media (min-width: 300px) {\n",
        "  .good { width: 20px }\n",
        "  .bad > { height: 10px }\n",
        "}\n",
    )).expect_err("a nested invalid selector is diagnosed");
    assert!(error.contains("CSS_INVALID_SELECTOR") && error.contains(".bad >") && error.contains("5:3"), "{error}");
}
