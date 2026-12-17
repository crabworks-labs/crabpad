use crabpad_runtime::render::image::{Asset, ImageContext, ImageLoader, ImageStore, Roots};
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
    assert_eq!(store.used_bytes(), 8);
    store.insert("same.png".into(), Err("new generation failed".into()));
    assert_eq!(store.used_bytes(), 0);
}

#[test]
fn contexts_reject_cross_runtime_and_stale_completions() {
    let first = ImageContext::default();
    let second = ImageContext::default();
    assert!(first.note("same.png"));
    assert!(second.note("same.png"));
    let request = first.take_requests().pop().unwrap();
    let old_key = first.cache_key("same.png");
    assert_ne!(old_key, second.cache_key("same.png"));
    assert!(!second.complete(&request, Ok(asset(4))));
    first.invalidate();
    assert!(first.note("same.png"));
    assert_ne!(old_key, first.cache_key("same.png"));
    assert!(!first.complete(&request, Ok(asset(4))));
    assert!(first.asset("same.png").is_none());
    let current = first.take_requests().pop().unwrap();
    assert!(first.complete(&current, Ok(asset(8))));
    assert!(!first.complete(&current, Ok(asset(4))), "duplicate completion cannot overwrite");
    assert_eq!(first.used_bytes(), 8);
    assert!(second.asset("same.png").is_none());
}

#[test]
fn worker_decodes_in_its_own_context_and_wakes_after_completion() {
    let context = ImageContext::default();
    let other = ImageContext::default();
    let source = "data:image/svg+xml,%3Csvg%20viewBox='0%200%2012%208'%3E%3C/svg%3E";
    context.note(source);
    let requests = context.take_requests();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = ImageLoader::spawn_scoped(context.clone(), move || { tx.send(()).unwrap(); });
    worker.submit_requests(&requests);
    rx.recv_timeout(std::time::Duration::from_secs(5)).expect("decoded image wake");
    assert_eq!(context.intrinsic(source), Some((12, 8)));
    assert!(other.asset(source).is_none());
    drop(worker);
}
