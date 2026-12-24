//! 业务专项校验 CLI 入口；判据与测试归 crabpad-check 库。

fn main() {
    std::process::exit(crabpad_check::main(std::env::args().skip(1)))
}
