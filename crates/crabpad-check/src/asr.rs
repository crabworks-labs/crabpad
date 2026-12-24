//! ASR 随包资产与真实引擎闸门；合成音频仅验证装载链，内容验收另传真人 WAV。

use crate::Repo;
use std::path::PathBuf;

pub fn assets_check(_repo: &Repo, args: &[String]) -> i32 {
    let package = flag_value(args, "--package").unwrap_or_else(|| {
        crate::meeting::asr::assets::DEFAULT_PACKAGE_ID.to_string()
    });
    let root: Option<PathBuf> = flag_value(args, "--asr-root").map(PathBuf::from);
    let resolved = match root {
        Some(p) if p.is_dir() => Some(p),
        Some(p) => {
            println!("✗ --asr-root 指向的目录不存在：{}", p.display());
            return 1;
        }
        None => match crate::meeting::asr::assets::resolve_root() {
            Ok(p) => Some(p),
            Err(e) => {
                println!(" degraded：ASR 资产根缺失，不可用（未校验）——{e}");
                return 2;
            }
        },
    };
    let root = resolved.expect("上面已保证 Some");
    println!("ASR-ASSETS root: {}", root.display());
    println!("ASR-ASSETS target: {}", crate::meeting::asr::assets::runtime_target());

    let mut failures: Vec<String> = Vec::new();
    let lib = crate::meeting::asr::assets::c_api_lib_path(&root);
    println!(
        "  [{}] 运行库 {}",
        if lib.is_file() { "OK" } else { "MISS" },
        lib.display()
    );
    if !lib.is_file() {
        failures.push(format!("运行库缺失：{}", lib.display()));
    }
    match crate::meeting::asr::assets::validate_package(
        &crate::meeting::asr::assets::package_dir(&root, &package),
        "offline",
    ) {
        Ok(pkg) => println!(
            "  [OK] 模型包 {}（family={} quant={} languages={:?}）",
            pkg.id, pkg.model_family, pkg.quantization, pkg.languages
        ),
        Err(e) => {
            println!("  [FAIL] 模型包 {package}: {e}");
            failures.push(format!("模型包 {package}: {e}"));
        }
    }
    match crate::meeting::asr::assets::validate_package(
        &crate::meeting::asr::assets::vad_dir(&root),
        "vad",
    ) {
        Ok(pkg) => println!("  [OK] VAD 包 {}", pkg.id),
        Err(e) => {
            println!("  [FAIL] VAD 包: {e}");
            failures.push(format!("VAD 包: {e}"));
        }
    }
    let (pkgs, conflicts) = crate::meeting::asr::assets::discover_packages(&root);
    println!("  [OK] 发现离线包 {} 个", pkgs.len());
    for c in &conflicts {
        println!("  [WARN] {c}");
    }
    if failures.is_empty() {
        println!("ASR-ASSETS verdict: PASS (packages={} conflicts={})", pkgs.len(), conflicts.len());
        println!("边界：哈希一致 ≠ 来源可追溯 ≠ 模型质量；质量验收见设计 §8.4（真人语料）");
        0
    } else {
        println!("ASR-ASSETS verdict: FAIL (failures={})", failures.len());
        for f in &failures {
            println!("  - {f}");
        }
        1
    }
}

/// 默认正弦 1s 走装载→VAD→解码；--wav 与 --expect 才是内容级实证。
pub fn check_run(_repo: &Repo, args: &[String]) -> i32 {
    let package = flag_value(args, "--package")
        .unwrap_or_else(|| crate::meeting::asr::assets::DEFAULT_PACKAGE_ID.to_string());
    let root = match flag_value(args, "--asr-root").map(PathBuf::from) {
        Some(p) => Some(p),
        None => crate::meeting::asr::assets::resolve_root().ok(),
    };
    let root_ref = root.as_deref();
    let presence = crate::meeting::asr::assets::check_presence(root_ref);
    if !presence.bundled() {
        println!(
            " degraded：ASR 资产缺失，不可用（未校验）——{}",
            presence.missing(root_ref)
        );
        return 2;
    }
    let wav = flag_value(args, "--wav").map(PathBuf::from);
    let language = flag_value(args, "--lang").unwrap_or_else(|| "zh".to_string());
    let expect = flag_value(args, "--expect");
    match crate::meeting::asr::worker::smoke(root_ref, &package, wav.as_deref(), &language) {
        Ok(summary) => {
            if let Some(needle) = expect {
                let text_line = summary
                    .lines()
                    .find(|l| l.starts_with("text:"))
                    .unwrap_or("");
                if !text_line.contains(&needle) {
                    println!("CHECK-ASR verdict: FAIL");
                    println!("  {summary}");
                    println!("  [FAIL] 期望文本包含「{needle}」，实际：{text_line}");
                    return 1;
                }
                println!("  内容判据：text 含「{needle}」OK");
            }
            println!("CHECK-ASR verdict: PASS");
            println!("  {summary}");
            println!("边界：合成正弦仅验证装载/VAD/解码链路（覆盖缺件/错包/符号缺失/布局漂移）；");
            println!("      正弦非语音；--wav <16k单声道PCM> 可做内容级实证（真语音 CER 验收仍须标注语料）");
            0
        }
        Err(e) => {
            println!("CHECK-ASR verdict: FAIL");
            println!("  {e}");
            1
        }
    }
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned()
}
