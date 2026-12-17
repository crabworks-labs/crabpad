use crabpad_stylec::compile;

#[test]
fn media_conditions_preserve_rule_and_keyframe_scope_in_the_table() {
    let table = compile(concat!(
        ".card { width:100px } ",
        "@media screen and (max-width:600px) { .card { width:80px } ",
        "@media (prefers-reduced-motion:reduce) { @keyframes calm { to { opacity:1 } } .card { animation:none } } }",
    )).expect("bounded author media queries must compile");
    assert!(table.contains("@media\t"), "conditions cannot be dropped from the table");
    assert!(table.contains("@endmedia\n"));
    assert!(table.contains("@keyframes\tcalm"));
    assert_eq!(table.matches("@media\t").count(), table.matches("@endmedia\n").count());
}

#[test]
fn important_declarations_have_an_explicit_cascade_priority_not_a_specificity_bonus() {
    let table = compile(".card { color:red !important; width:20px } #specific { color:blue }").unwrap();
    assert!(table.contains("\t!color\tred"));
    assert!(table.contains("\twidth\t20px"));
    assert!(!table.contains("!important"));
}

#[test]
fn unsupported_media_features_and_non_media_groups_fail_instead_of_becoming_unconditional() {
    for source in [
        "@media (hover:hover) { .card { color:red } }",
        "@media (min-width:1em) { .card { color:red } }",
        "@media (max-width:NaNpx) { .card { color:red } }",
        "@media (width > 1px) { .card { color:red } }",
        "@supports (display:grid) { .card { color:red } }",
        "@layer theme { .card { color:red } }",
    ] {
        assert!(compile(source).is_err(), "must reject unsupported condition {source}");
    }
}
