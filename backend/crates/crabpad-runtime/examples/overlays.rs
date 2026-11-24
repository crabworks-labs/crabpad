//! NModal/NSlider 的六组主题/DPI 原生矩阵，不代替活窗指针与键盘。
#[path = "support/component_fixture.rs"]
mod fixture;
#[path = "overlays/matrix.rs"]
mod matrix;

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("overlays fixture token");
    let mode = matrix::Mode::parse(args.next().as_deref()).unwrap();
    assert!(args.next().is_none(), "unexpected overlays arguments");
    let fixture = fixture::Fixture::load(&token, "overlays-e2e-", "overlays.cjs").unwrap();
    std::thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || matrix::verify(fixture, mode).unwrap()).unwrap().join().unwrap();
}
