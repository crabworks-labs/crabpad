use crabpad_runtime::dev::measurement_request;
use serde_json::json;

#[test]
fn measurement_requests_require_the_explicit_gate_and_bounded_identity() {
    let request = json!({ "op": "measure", "id": "idle-start" });
    assert_eq!(measurement_request(&request, true).unwrap(), "idle-start");
    assert!(measurement_request(&request, false).unwrap_err().contains("disabled"));
    for value in [
        json!({ "op": "measure" }),
        json!({ "op": "measure", "id": "" }),
        json!({ "op": "measure", "id": "../idle" }),
        json!({ "op": "measure", "id": "line\nbreak" }),
        json!({ "op": "measure", "id": "x".repeat(65) }),
        json!({ "op": "measure", "id": 1 }),
        json!({ "op": "measure", "id": "idle", "unexpected": true }),
        json!({ "op": "update", "id": "idle" }),
    ] {
        assert!(measurement_request(&value, true).is_err(), "invalid read-only request: {value}");
    }
}
