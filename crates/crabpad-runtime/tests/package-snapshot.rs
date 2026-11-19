use crabpad_runtime::package::PackageSnapshot;
use crabpad_runtime::sha256::sha256_hex;
use std::path::PathBuf;

fn fixture() -> PathBuf {
    let root = std::env::temp_dir().join(format!("native-package-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(root.join("fonts")).unwrap();
    let assets = [
        ("app.cjs", b"/*! crabpad-build-id: test */\nvar VLINE={};".as_slice()),
        ("author.tbl", b"".as_slice()), ("components.tbl", b"".as_slice()),
        ("build-id.txt", b"test\n".as_slice()), ("fonts/OFL.txt", b"test-only font fixture".as_slice()),
        ("fonts/NotoSansSC-Regular.ttf", b"not-a-font".as_slice()),
        ("fonts/NotoSansSC-Bold.ttf", b"not-a-font".as_slice()),
    ];
    let mut entries = Vec::new();
    for (name, bytes) in assets {
        std::fs::write(root.join(name), bytes).unwrap();
        entries.push(serde_json::json!({ "path": name, "size": bytes.len(), "sha256": sha256_hex(bytes) }));
    }
    std::fs::write(root.join("assets.manifest.json"), serde_json::json!({ "buildId": "test", "runtimeAbi": 1, "styleAbi": 2, "assets": entries }).to_string()).unwrap();
    root
}

#[test]
fn exact_snapshot_rejects_bad_assets_and_keeps_verified_bytes() {
    let root = fixture();
    let snapshot = PackageSnapshot::load(&root).unwrap();
    std::fs::write(root.join("app.cjs"), "unverified replacement").unwrap();
    assert!(snapshot.bundle.ends_with("var VLINE={};"));
    assert!(PackageSnapshot::load(&root).err().unwrap().contains("hash mismatch"));
}

#[test]
fn abi_traversal_duplicates_and_required_assets_fail_closed() {
    for fault in ["abi", "traversal", "duplicate", "missing"] {
        let root = fixture();
        let file = root.join("assets.manifest.json");
        let mut manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        match fault {
            "abi" => manifest["runtimeAbi"] = 999.into(),
            "traversal" => manifest["assets"][0]["path"] = "../escape.cjs".into(),
            "duplicate" => { let entry = manifest["assets"][0].clone(); manifest["assets"].as_array_mut().unwrap().push(entry); }
            "missing" => { manifest["assets"].as_array_mut().unwrap().remove(0); }
            _ => unreachable!(),
        }
        std::fs::write(file, manifest.to_string()).unwrap();
        assert!(PackageSnapshot::load(&root).is_err(), "must reject {fault}");
    }
}

#[test]
fn old_style_abi_cannot_silently_load_media_and_important_tables() {
    let root=fixture();
    let file=root.join("assets.manifest.json");
    let mut manifest:serde_json::Value=serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    manifest["styleAbi"]=1.into();
    std::fs::write(file,manifest.to_string()).unwrap();
    let error=PackageSnapshot::load(&root).err().expect("old style ABI must fail");
    assert!(error.contains("runtime/style ABI mismatch"),"{error}");
}

#[test]
fn hash_correct_garbage_font_is_not_a_loadable_font() {
    let snapshot = PackageSnapshot::load(&fixture()).unwrap();
    let mut font = cosmic_text::FontSystem::new();
    assert!(snapshot.load_fonts(&mut font).unwrap_err().contains("no loadable face"));
}
