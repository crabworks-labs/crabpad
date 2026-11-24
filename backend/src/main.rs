// release 保持 Windows GUI 子系统；从父进程继承的诊断管道仍可用。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    crabpad_host::entry::run();
}
