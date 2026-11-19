use image_runtime::render::image::{Asset, ImageStore, Roots};
use std::path::PathBuf;
use std::sync::Arc;

fn asset(bytes: usize) -> Asset {
    Asset::Raster { w: 1, h: 1, rgba: Arc::from(vec![0u8; bytes]) }
}

#[test]
fn changing_roots_cannot_reuse_a_previous_generation() {
    let mut store = ImageStore::new(Roots { data_root: Some(PathBuf::from("first")), exe_dir: None });
    store.note("pending.png");
    store.insert("same.png".into(), Ok(asset(4)));
    store.set_roots(Roots { data_root: Some(PathBuf::from("second")), exe_dir: None });
    assert!(store.asset("same.png").is_none(), "cached same src belongs to the old root");
    assert!(store.take_requests().is_empty(), "pending old requests must be discarded");
    assert_eq!(store.used_bytes(), 0);
    assert!(store.note("same.png"));
}

#[test]
fn replacing_an_asset_accounts_only_for_current_bytes() {
    let mut store = ImageStore::new(Roots::default());
    store.insert("same.png".into(), Ok(asset(4)));
    store.insert("same.png".into(), Ok(asset(8)));
    assert_eq!(store.used_bytes(), 8, "replacement cannot accumulate evicted bytes");
    store.insert("same.png".into(), Err("new generation failed".into()));
    assert_eq!(store.used_bytes(), 0, "failed replacement releases the old decoded asset");
}
