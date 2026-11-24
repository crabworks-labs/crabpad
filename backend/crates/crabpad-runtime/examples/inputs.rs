//! NInput/textarea 的六组主题/DPI 原生矩阵，不代替活窗键盘与 IME。
#[path = "support/component_fixture.rs"]
mod fixture;
#[path = "inputs/matrix.rs"]
mod matrix;

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("inputs fixture token");
    let without_input_rules = match args.next().as_deref() {
        None => false,
        Some("--without-input-rules") => true,
        Some(_) => panic!("unknown inputs negative control"),
    };
    assert!(args.next().is_none(), "unexpected inputs arguments");
    let fixture = fixture::Fixture::load(&token, "inputs-e2e-", "inputs.cjs").unwrap();
    std::thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || matrix::verify(fixture, without_input_rules).unwrap()).unwrap().join().unwrap();
}
