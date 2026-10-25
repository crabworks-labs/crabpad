//! 第十五批 C：桶 A「纯计算工具」的 Rust 同源实现（取代 `tools/*.py`、
//! `tools/*.mjs`、`tools/prepare-fonts.ps1`）；第十五批 D 起 `check.rs` 也住这里
//! （装载预检五档，取代 `tools/check-*.cjs`）；第十五批 E 起 `evidence.rs`
//! （批次测试证据归档，`target/` 每次编译前被清空 ⇒ 收口证据必须搬到目录外）。
//!
//! **为什么要搬**：这批工具的共同特征是「读源码文本 → 算 → 打印/落一张表」，
//! 不参与运行期，但它决定的东西是运行期的真源（`native-styles.tbl` 直接烘进 exe）。
//! 原形态是三种运行时各一套（python/py、node/mjs、powershell/ps1），闸门入口
//! 十六个姿势互不相同；搬进同一个 crate 后，判据与产品代码共用一份依赖、
//! 共用一次 `cargo test`，并且——Python 那批工具里最贵的一类缺陷（GBK 控制台
//! 打印 `✓` 直接 UnicodeEncodeError、exit=1，A.23 家族）在 Rust 里**不存在**：
//! `println!` 写的是字节，不查控制台代码页，也就不会因为「这一轮全绿所以要打勾」而崩。
//!
//! 形态：`src/bin/crabpad-tools.rs` 是 console 壳（主 bin 是
//! `windows_subsystem = "windows"`，stdout 不挂控制台，工具必须是独立 bin——
//! 先例见 `src/bin/k0.rs`），逻辑全部留在这里的 `pub fn`，于是能被
//! `cargo test --lib` 覆盖；原 python 工具自身没有测试，靠外部
//! `check-coverage-tools.py` 起子进程代跑。
//!
//! 零新增依赖：只用 crate 已有的 `regex` / `serde` / `serde_json` / 自研 `sha256`。

pub mod asr;
pub mod assets;
pub mod check;
pub mod coverage;
pub mod css;
pub mod evidence;
pub mod styles;

use std::path::{Path, PathBuf};

/// 红字结论 + 非零退出的收口。`✗` 前缀照抄既有闸门输出格式——
/// `check-coverage-tools.py` 的行为探针按这些字面判归因，改掉就是弱化判据。
pub fn fail(msg: impl AsRef<str>) -> i32 {
    println!("{}", msg.as_ref());
    1
}

/// 工具眼里的仓库布局。
///
/// 原 python 用 `dirname(dirname(__file__))` 反推仓库根；这里不能照抄——exe 落在
/// `target\release\`，向上两级是 `target\`，那条路只会指向错误的根。故改成
/// 显式发现（`--root` > 从 cwd 上溯 > 从 exe 目录上溯），并把四个派生路径收在一处。
pub struct Repo {
    pub root: PathBuf,
    pub target: PathBuf,
    /// 五档 JS bundle 的产物目录（`node tools/build-ui.cjs` 生成）。
    pub bundles: PathBuf,
    pub appshell: PathBuf,
    pub ui_src: PathBuf,
    pub ledger: PathBuf,
}

impl Repo {
    fn discover(explicit: Option<&str>) -> Result<Repo, String> {
        let cwd = std::env::current_dir().map_err(|e| format!("取当前目录失败: {e}"))?;
        let root = match explicit {
            Some(p) if !p.trim().is_empty() => {
                let p = if Path::new(p).is_absolute() { PathBuf::from(p) } else { cwd.join(p) };
                if p.join("Cargo.toml").is_file() {
                    p
                } else {
                    return Err(format!("--root {} 下没有 Cargo.toml", p.display()));
                }
            }
            _ => find_cargo_root(&cwd)
                .or_else(|| std::env::current_exe().ok().and_then(|exe| find_cargo_root(&exe.parent()?.to_path_buf())))
                .ok_or_else(|| "找不到仓库根（cwd 与 exe 目录向上都没有 Cargo.toml）；用 --root <目录> 指定".to_string())?,
        };
        Ok(Repo {
            target: root.join("target"),
            bundles: root.join("target").join("bundles"),
            appshell: root.join("src").join("appshell.rs"),
            ui_src: root.join("ui").join("src"),
            ledger: root
                .join("docs")
                .join("superpowers")
                .join("specs")
                .join("2026-10-14-crabpad-parity-ledger.md"),
            root,
        })
    }
}

fn find_cargo_root(start: &Path) -> Option<PathBuf> {
    let mut cur = Some(start);
    while let Some(dir) = cur {
        if dir.join("Cargo.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

/// 读失败的归因（已含 `XxxError:` 前缀，直接进「读取失败：」那行）。
///
/// **必须区分「不存在」与「存在但读不出来」**：`Path::exists()` 对目录也返回真，
/// 而 Windows 上打开目录句柄能成功、读的时候才报错——原工具踩过两次（A.28：
/// `check-ledger-complete.py` 直接崩栈；`coverage-reach.py` 的 `except` 把原因吞掉，
/// 转而怪「提取口径失效」，把人支到错误的方向）。两种退出码都是非零，
/// 所以光断言「非零」抓不住，错的从来是**归因**。
pub struct ReadFail(pub String);

impl std::fmt::Display for ReadFail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<std::io::Error> for ReadFail {
    fn from(e: std::io::Error) -> Self {
        let name = match e.kind() {
            std::io::ErrorKind::PermissionDenied => "PermissionError",
            std::io::ErrorKind::NotFound => "FileNotFoundError",
            std::io::ErrorKind::IsADirectory => "IsADirectoryError",
            _ => "OSError",
        };
        Self(format!("{name}: {e}"))
    }
}

/// lenient 读（对应 `open(..., encoding="utf-8", errors="replace")`）。
pub fn read_lenient(path: &Path) -> Result<String, ReadFail> {
    if path.is_dir() {
        return Err(ReadFail("IsADirectoryError: 该路径是目录，不是可读文件".to_string()));
    }
    let bytes = std::fs::read(path).map_err(ReadFail::from)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// 递归列文件（对应 node 的 `walk`）：目录按 `read_dir` 的原样枚举序**就地**下钻，
/// 文件按遇见顺序入列。
///
/// 这条顺序不是洁癖：`sources` 顺序 = 规则表里同 specificity 规则的层叠顺序，
/// 换序就是换样式。Node 与 Rust 都直接透出 Windows 的目录枚举序，故实测同序
/// （验收 = 与 node 版产物 `cmp` 逐字节相同，见第十五批 C 记录）。
pub fn walk_files(dir: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut out = Vec::new();
    walk_into(dir, &mut out)?;
    Ok(out)
}

fn walk_into(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), std::io::Error> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if entry.file_type()?.is_dir() {
            walk_into(&p, out)?;
        } else {
            out.push(p);
        }
    }
    Ok(())
}

/// 子命令分派；返回值就是进程退出码。`argv` = 已摘掉程序名的参数串。
pub fn main<I: IntoIterator<Item = String>>(argv: I) -> i32 {
    let args: Vec<String> = argv.into_iter().collect();
    let sub = args.first().map(|s| s.as_str()).unwrap_or("");
    if matches!(sub, "" | "help" | "--help" | "-h") {
        usage();
        return if sub == "" { 2 } else { 0 };
    }
    let explicit_root = flag_value(&args[1..], "--root");
    let repo = match Repo::discover(explicit_root.as_deref()) {
        Ok(r) => r,
        Err(e) => {
            println!("✗ {e}");
            return 2;
        }
    };
    let tool_args = strip_flag(&args[1..], "--root");
    match sub {
        "styles" => styles::run(&repo, &tool_args),
        "coverage-bridge" => coverage::bridge(&repo, &tool_args),
        "coverage-reach" => coverage::reach(&repo, &tool_args),
        "ledger-complete" => coverage::ledger_complete(&repo, &tool_args),
        "coverage-sheet" => coverage::sheet(&repo, &tool_args),
        "prepare-fonts" => assets::fonts(&repo, &tool_args),
        "sha256-const" => assets::sha_const(&repo, &tool_args),
        "check-bridge" | "check-app" | "check-chrome" | "check-kernel" | "check-stores" => {
            check::run(&repo, sub)
        }
        "asr-assets" => asr::assets_check(&repo, &tool_args),
        "check-asr" => asr::check_run(&repo, &tool_args),
        "archive-evidence" => evidence::archive(&repo, &tool_args),
        other => {
            println!("✗ 未知子命令 {other}");
            usage();
            2
        }
    }
}

fn usage() {
    println!("用法：crabpad-tools <子命令> [参数]（在仓库根运行，或加 --root <目录>）");
    println!("  styles [repoRoot] [outJson]  CSS → native-styles.tbl + 覆盖率 JSON（原 compile-styles.mjs）");
    println!("  coverage-bridge [repoRoot]   桥命令面新老对账（原 coverage-bridge.py）");
    println!("  coverage-reach [归档目录]     桥命令 UI 可达性（原 coverage-reach.py；也读 CRABPAD_OLD_BRIDGE）");
    println!("  ledger-complete [归档目录]    台账逐条覆盖（原 check-ledger-complete.py；也读 CRABPAD_OLD_BRIDGE）");
    println!("  coverage-sheet               sheet.rs 注册 vs CSS 声明 class 对账（原 vue-nativec/coverage-sheet.py）");
    println!("  prepare-fonts                随包字体 sha256 闸门（原 prepare-fonts.ps1）");
    println!("  sha256-const                 从素数推导 SHA-256 K/H 常量（原 sha256-const.mjs）");
    println!("  check-bridge                 桥通道预检：chrome.webview 收发语义（原 check-bridge.cjs）");
    println!("  check-app                    真实 App.vue 整壳装载验收（原 check-app.cjs）");
    println!("  check-chrome                 chrome 三件套装载 + store 驱动重渲染（原 check-chrome.cjs）");
    println!("  check-kernel                 内核桥退化路径 + 真内核 rope 链路（原 check-kernel.cjs）");
    println!("  check-stores                 documents store 装载与驱动（原 check-stores.cjs）");
    println!("                               装载预检五档跑真实 bundle，缺 bundle 先跑 node tools/build-ui.cjs");
    println!("  asr-assets [--package <id>] [--asr-root <dir>]  ASR 随包资产校验（清单/哈希/版本配对）");
    println!("  check-asr [--package <id>] [--asr-root <dir>] [--wav <file>] [--lang zh|en|auto] [--expect <substr>]");
    println!("  archive-evidence <批次标签>   把 target/verify 证据搬到 docs/test-evidence/<批次>/ 并自列哈希");
}

/// 摘掉参数里的某个 flag（flag 与它的值一起摘）。
fn strip_flag(args: &[String], flag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag {
            i += 2;
        } else if args[i].starts_with(&format!("{flag}=")) {
            i += 1;
        } else {
            out.push(args[i].clone());
            i += 1;
        }
    }
    out
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
        .or_else(|| args.iter().find_map(|a| a.strip_prefix(&format!("{flag}=")).map(String::from)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_flag_takes_the_value_with_the_flag() {
        let a: Vec<String> = ["--root", "X", "pos", "--root=Y"].iter().map(|s| s.to_string()).collect();
        assert_eq!(flag_value(&a, "--root").unwrap(), "X");
        assert_eq!(strip_flag(&a, "--root"), vec!["pos".to_string()]);
    }

    #[test]
    fn directory_read_is_attributed_as_directory_not_as_missing() {
        // C14/C15 锁的那条：目录必须给出「读不出来」的原因，且不能说成「文件不存在」
        let err = read_lenient(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap_err();
        assert!(err.to_string().starts_with("IsADirectoryError"), "{err}");
    }

    #[test]
    fn missing_file_read_is_attributed_as_missing() {
        let err = read_lenient(&Path::new(env!("CARGO_MANIFEST_DIR")).join("绝无此名.xyz")).unwrap_err();
        assert!(err.to_string().starts_with("FileNotFoundError"), "{err}");
    }

    #[test]
    fn discover_accepts_an_explicit_root_with_cargo_toml() {
        let r = Repo::discover(Some(env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert!(r.appshell.ends_with("src/appshell.rs"));
        assert!(r.ledger.ends_with("2026-10-14-crabpad-parity-ledger.md"));
        assert!(Repo::discover(Some(&(env!("CARGO_MANIFEST_DIR").to_string() + "\\无此目录"))).is_err());
    }
}
