//! 独立运行时控件矩阵入口；输入校验与渲染断言分别由本例的两个模块负责。
#[path = "controls/fixture.rs"]
mod fixture;
#[path = "controls/matrix.rs"]
mod matrix;

fn main() {
    let mut args = std::env::args().skip(1);
    let token = args.next().expect("controls fixture token");
    let negative = args.next();
    assert!(args.next().is_none(), "unexpected controls arguments");
    let negative = fixture::NegativeControl::parse(negative.as_deref()).unwrap();
    let fixture = fixture::Fixture::load(&token, negative).unwrap();
    std::thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || matrix::verify(fixture).unwrap())
        .unwrap().join().unwrap();
}
