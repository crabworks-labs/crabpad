use crabpad_runtime::dev::DevRevision;
use crabpad_runtime::package::PackageSnapshot;
use std::collections::BTreeMap;

fn package(identity: &str) -> PackageSnapshot {
    PackageSnapshot { build_id: "generation".into(), bundle: String::new(), author_styles: String::new(), component_styles: String::new(),
        files: BTreeMap::from([("dev.json".into(), identity.as_bytes().to_vec())]) }
}

#[test]
fn development_revision_rejects_invalid_identity_and_cross_session_updates() {
    for invalid in [r#"{}"#, r#"{"sessionId":"a","revision":0}"#, r#"{"sessionId":"../a","revision":1}"#,
        r#"{"sessionId":"a","revision":1.5}"#, r#"{"sessionId":"a","revision":9007199254740992}"#] {
        assert!(DevRevision::from_package(&package(invalid)).is_err(), "invalid identity: {invalid}");
    }
    let current = DevRevision { session_id: "session-a".into(), revision: 3 };
    assert!(current.validate_next(&DevRevision { session_id: "session-b".into(), revision: 4 }).is_err());
    for revision in [1, 2, 3] {
        assert!(current.validate_next(&DevRevision { session_id: "session-a".into(), revision }).is_err());
    }
    assert!(current.validate_next(&DevRevision { session_id: "session-a".into(), revision: 5 }).is_ok(), "failed build gaps do not make newer revisions stale");
}
