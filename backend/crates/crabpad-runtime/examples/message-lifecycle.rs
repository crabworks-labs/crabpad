//! 共享运行时的真实消息清理和 36 组位置/主题/DPI GPU 矩阵。
#[path = "message-lifecycle/fixture.rs"]
mod fixture;
#[path = "message-lifecycle/lifecycle.rs"]
mod lifecycle;
#[path = "message-lifecycle/matrix.rs"]
mod matrix;

fn main() {
    let mut args = std::env::args().skip(1);
    let bundle = args.next().expect("message fixture bundle");
    let control = args.next().map(|raw| matrix::Control::parse(&raw).unwrap());
    assert!(args.next().is_none(), "unexpected message fixture arguments");
    let fixture = fixture::Fixture::load(std::path::Path::new(&bundle)).unwrap();
    std::thread::Builder::new().stack_size(32 * 1024 * 1024)
        .spawn(move || match control {
            Some(control) => matrix::verify(fixture, control).unwrap(),
            None => lifecycle::verify(fixture),
        }).unwrap().join().unwrap();
}
