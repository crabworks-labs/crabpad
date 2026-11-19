use crabpad_runtime::vline::host::VlineHost;

fn button_id(ops: &str) -> u32 {
    ops.split('\u{1e}').find_map(|op| {
        let fields: Vec<_> = op.split('\u{1f}').collect();
        (fields.len() >= 3 && fields[0] == "c" && fields[2] == "button")
            .then(|| fields[1].parse().expect("button id"))
    }).expect("real Vue button in host operations")
}

fn run(bundle: &std::path::Path) {
    let first = VlineHost::new(bundle);
    let second = VlineHost::new(bundle);
    let initial = first.take();
    let other = second.take();
    let id = button_id(&initial);
    assert!(initial.contains("Runtime count: 0"), "{initial}");
    assert!(other.contains("Runtime count: 0"), "{other}");
    first.tap(id, "click", 10.0, 10.0);
    let changed = first.take();
    assert!(changed.contains("Runtime count: 1"), "{changed}");
    assert!(second.take().is_empty(), "another runtime must not receive the update");
    assert!(!first.diag().contains("Error"));
    assert_eq!(first.call_str_ret("timerWaitMs", ""), "-1");
    first.unmount();
    second.unmount();
    assert_eq!(first.call_str_ret("timerWaitMs", ""), "-1");
    println!("runtime-isolation: PASS Vue/no-product-services/state/timers/unmount");
}

fn main() {
    let bundle = std::path::PathBuf::from(std::env::args().nth(1).expect("bundle path"));
    std::thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || run(&bundle)).unwrap().join().unwrap();
}
