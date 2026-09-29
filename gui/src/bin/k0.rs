//! K0 对拍器：重放操作脚本于 NaiveDoc（占位内核，K1 换 ropey），与 golden
//! （tools/gen-golden-cdp.mjs 产出的 Monaco 观测值）对拍。
//!
//! 用法（在仓库根或 gui/ 下）：cargo run --bin k0 -- <golden 目录>
//! 缺省目录 = ../testdata/golden（相对本 bin 的工作目录约定：gui/）。
//!
//! K0 期对拍口径：text 全等必须；undo_depth 仅打印差异（Monaco 对连续 type
//! 触发做合并，NaiveDoc 每操作一快照——该差异是给 K2 的规格输入，不判失败）；
//! selections/tokens 待 K1/K2/K4 内核能力就位后启用对拍。

use gui_poc::k0::{diff_expect, Script};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../testdata/golden"));
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("读目录失败 {dir:?}: {e}"))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json") && p.to_string_lossy().ends_with(".golden.json"))
        .collect();
    files.sort();
    if files.is_empty() {
        panic!("{dir:?} 下无 *.golden.json——先跑 tools/gen-golden-cdp.mjs 生成");
    }

    let mut pass = 0usize;
    let mut fail = 0usize;
    for f in &files {
        let raw = std::fs::read_to_string(f).unwrap_or_else(|e| panic!("读 {f:?}: {e}"));
        let script: Script = serde_json::from_str(&raw).unwrap_or_else(|e| panic!("解析 {f:?}: {e}"));
        let expect = script.expect.clone().unwrap_or_default();
        // K2 起：RopeTxn（Monaco 分组语义）替代 NaiveDoc 作对拍内核
        let mut doc = gui_poc::edit::RopeTxn::new(&script.initial);
        doc.run_ops(&script.ops);
        let (text, undo_depth) = doc.capture();
        let actual = gui_poc::k0::Expect {
            text,
            selections: None,
            undo_depth,
            tokens: None,
        };
        let (diffs, notes) = diff_expect(&actual, &expect, &script.tolerance);
        if diffs.is_empty() {
            pass += 1;
            println!("PASS  {}", script.name);
        } else {
            fail += 1;
            println!("FAIL  {}", script.name);
            for d in diffs {
                println!("      {d}");
            }
        }
        for n in notes {
            println!("      note(tolerated): {n}");
        }
        if let Some(note) = &script.note {
            println!("      note(script): {note}");
        }
    }
    println!("\nK0 对拍：{pass} pass / {fail} fail");
    std::process::exit(if fail > 0 { 1 } else { 0 });
}
