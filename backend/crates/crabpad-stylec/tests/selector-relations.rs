use crabpad_stylec::{css::parse_selector, table::{chain_code, spec_of}};

#[test]
fn selector_list_whitespace_must_not_turn_descendants_into_compounds() {
    for pseudo in ["is", "where", "not"] {
        let bad = format!(":{pseudo}(.group .item) {{color:red}}");
        assert!(crabpad_stylec::compile(&bad).unwrap_err().contains("CSS_UNSUPPORTED_SELECTOR"));
        assert!(crabpad_stylec::compile(&format!(":{pseudo}(.group, .item) {{color:red}}")).is_ok());
    }
    assert!(crabpad_stylec::compile(":nth-child(2n + 1) {color:red}").is_ok());
}

#[test]
fn combinators_inside_pseudo_and_attribute_arguments_do_not_split_the_selector_chain() {
    for selector in [".deck > :nth-child(2n + 1)", ".source[data-label='a + b'] + .target", ".deck :is(.a, .b)"] {
        let chain = parse_selector(selector);
        assert_eq!(chain.len(), 2, "nested content must not become a combinator: {selector}");
    }
    assert_eq!(chain_code(&parse_selector(".deck > :nth-child(2n + 1)")), ",,,deck,,,|c,,,,:nth-child(2n+1),,");
}

#[test]
fn functional_pseudo_specificity_uses_the_max_argument_and_where_has_zero_weight() {
    for (selector, expected) in [(":is(#id,.a)",1_000_000), (":not(div.a)",1_001),
        (":where(#id,.a)",0), ("section:is(.a.b,.c)",2_001), (":nth-child(2n+1)",1_000)] {
        assert_eq!(spec_of(&parse_selector(selector)),expected,"{selector}");
    }
}
