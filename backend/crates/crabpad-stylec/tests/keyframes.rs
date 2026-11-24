use crabpad_stylec::compile;

#[test]
fn consecutive_same_name_definitions_keep_a_boundary_including_an_empty_last_definition() {
    let table = compile("@keyframes pulse { from { opacity: 0 } to { opacity: 1 } } @keyframes pulse { to { opacity: .2 } }").unwrap();
    assert_eq!(table.matches("@keyframes\tpulse\n").count(), 2, "separate definitions cannot merge adjacent stop rows");
    let empty = compile("@keyframes pulse { to { opacity: 1 } } @keyframes pulse { invalid { opacity: 0 } }").unwrap();
    assert!(empty.ends_with("@keyframes\tpulse\n"), "an empty later definition still replaces the earlier rule");
}

#[test]
fn keyframe_names_keep_case_and_invalid_names_fail_closed() {
    let table = compile("@keyframes Pulse { from { opacity: 0 } to { opacity: 1 } }").unwrap();
    assert!(table.starts_with("@keyframes\tPulse\n@Pulse\t0"));
    for name in ["none", "initial", "inherit", "1pulse", "--", "a b", "a\tb", "pulse()"] {
        assert!(compile(&format!("@keyframes {name} {{ to {{ opacity: 1 }} }}")).is_err(), "invalid keyframes name: {name:?}");
    }
}

#[test]
fn keyframe_important_declarations_are_ignored_without_rejecting_the_valid_stop() {
    let table = compile("@keyframes pulse { from { opacity: .2 !important; opacity: .4; animation-timing-function: linear } to { opacity: 1 } }").unwrap();
    assert!(table.contains("@pulse\t0\topacity\t.4\tanimation-timing-function\tlinear"));
    assert!(!table.contains(".2"));
    assert_eq!(compile(".a { opacity: .2 !important }").unwrap(), "1000\t,,,a,,,\t!opacity\t.2\n", "normal important rules retain explicit cascade priority");
}

#[test]
fn keyframe_parser_treats_quoted_braces_as_data_and_keeps_later_rules() {
    let table = compile("@keyframes pulse { from { content: \"}\"; opacity: 0 } to { opacity: 1 } } .later { color: red }").unwrap();
    assert!(table.contains("@pulse\t10000\topacity\t1"));
    assert!(table.contains("later"));
}

#[test]
fn keyframe_source_limits_are_errors_not_partial_green_tables() {
    let huge_name = "a".repeat(129);
    assert!(compile(&format!("@keyframes {huge_name} {{ to {{ opacity: 1 }} }}")).is_err());
    let definitions = (0..129).map(|index| format!("@keyframes a{index} {{ to {{ opacity: 1 }} }}")).collect::<String>();
    assert!(compile(&definitions).is_err(), "definition cap must fail closed");
    let stops = (0..1025).map(|_| "50% { opacity: .5 }").collect::<String>();
    assert!(compile(&format!("@keyframes pulse {{ {stops} }}")).is_err(), "stop cap must fail closed");
}
