//! 后端闸门的控制台入口；判据与测试归 crabpad-tools 库。

fn main() {
    std::process::exit(crabpad_tools::main(std::env::args().skip(1)))
}
