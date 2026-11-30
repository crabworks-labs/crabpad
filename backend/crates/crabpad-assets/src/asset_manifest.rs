//! 热修 §6.3 资产对账：`assets.manifest.json`（每资产 sha256 + size + 整包 buildId）。
//!
//! 拦的是什么：exe 与 bundle 是**分开的外置文件**，用户/开发都可能只覆盖其中一个
//! （最常发生：换了新 exe 忘带新 bundle）。错位 bundle 的故障模式是 JS 级静默错乱
//! （nodeOp 表与宿主契约不匹配时既不崩也不报错），排查成本极高；花一次 sha256
//! 校验换掉它，且报错文案必须可理解、可行动（「整套覆盖」而不是「加载失败」）。
//!
//! 清单缺席 = 源码树/开发布局（`cargo run`、`--shot` 都走这里），**跳过校验**——
//! 校验只在打包目录里生效，不给开发链路加负担。

use serde::Deserialize;
use std::path::Path;

use crate::sha256::sha256_hex;

/// 清单文件名（打包目录固定，与 §6.2 目录布局一致）
pub const MANIFEST_FILE: &str = "assets.manifest.json";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AssetEntry {
    /// 相对打包目录的路径（`app-full-bundle.cjs`，也可含子目录）
    pub path: String,
    /// 十六进制小写 sha256
    pub sha256: String,
    /// 字节数（仅作快速预检与人工对账；判定仍以 sha256 为准）
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Manifest {
    #[serde(rename = "buildId", default)]
    pub build_id: String,
    #[serde(default)]
    pub assets: Vec<AssetEntry>,
}

impl Manifest {
    /// 未知字段忽略（清单可以比这份代码更富，向后兼容）
    pub fn parse(text: &str) -> Result<Manifest, String> {
        serde_json::from_str(text).map_err(|e| format!("{e}"))
    }

    /// 按文件名查条目：大小写不敏感，且清单里写子目录（`assets/x.cjs`）也能命中
    /// （Windows 文件系统本就大小写不敏感，别在这里制造第三种口径）。
    pub fn find(&self, name: &str) -> Option<&AssetEntry> {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let want = base.to_ascii_lowercase();
        self.assets.iter().find(|a| {
            let p = a.path.rsplit(['/', '\\']).next().unwrap_or("");
            p.to_ascii_lowercase() == want
        })
    }

    /// 校验一份已读入内存的资产。`Ok(())` = 与清单一致，可以加载。
    pub fn verify_bytes(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let Some(entry) = self.find(name) else {
            return Err(format!(
                "资产清单 {MANIFEST_FILE}（buildId={}）里没有 {name}——清单与程序要求的资产不同代。",
                if self.build_id.is_empty() { "未填" } else { self.build_id.as_str() }
            ));
        };
        if entry.size != 0 && entry.size as usize != bytes.len() {
            return Err(format!(
                "{name} 字节数与清单不符（清单 {}，实际 {}）。",
                entry.size,
                bytes.len()
            ));
        }
        let got = sha256_hex(bytes);
        if got != entry.sha256.to_ascii_lowercase() {
            return Err(format!(
                "{name} 的 sha256 与清单不符（清单 {}…，实际 {}…）。",
                short(&entry.sha256),
                short(&got)
            ));
        }
        Ok(())
    }
}

fn short(hex: &str) -> String {
    hex.chars().take(12).collect()
}

/// 对 `bundle` 做打包目录资产对账。返回 `Some(文案)` = 不合格，**不得加载**。
///
/// 三种跳过（都返回 None）：拿不到所在目录 / 所在目录没有清单 / 清单本身读不到。
/// 「有清单但读不动」与「没有清单」不能混为一谈——前者是打包事故，必须拦。
pub fn verify_bundle(bundle: &std::path::Path) -> Option<String> {
    let dir = bundle.parent()?;
    let manifest_path = dir.join(MANIFEST_FILE);
    if !manifest_path.exists() {
        return None;
    }
    let text = match std::fs::read_to_string(&manifest_path) {
        Ok(t) => t,
        Err(e) => return Some(format!("{MANIFEST_FILE} 读取失败：{e}")),
    };
    let manifest = match Manifest::parse(&text) {
        Ok(m) => m,
        Err(e) => return Some(format!("{MANIFEST_FILE} 解析失败：{e}")),
    };
    let name = bundle.file_name()?.to_string_lossy().to_string();
    let bytes = match std::fs::read(bundle) {
        Ok(b) => b,
        Err(e) => return Some(format!("{name} 读取失败：{e}")),
    };
    match manifest.verify_bytes(&name, &bytes) {
        Ok(()) => None,
        Err(why) => Some(format!(
            "资产与程序版本不匹配：{why}\n\n这通常是只覆盖了 exe 或只覆盖了 bundle 造成的。\
             请用安装包整套覆盖安装目录（或把打包产物整个目录一起替换），\
             不要单独替换其中某一个文件。"
        )),
    }
}

/// 打包期生成清单并落盘（`crabpad.exe --write-manifest <dir>`，由 `packages/crabpad-sdk/crabpad/package/package-app.cjs` 调用）。
///
/// 为什么在宿主而不在打包脚本：判定端一直是这里的 `sha256_hex`，此前生成端用
/// PowerShell `Get-FileHash`——同一契约两份实现，换机器/换 PS 版本就可能「清单说
/// 自己是对的而程序读不懂」，而这正是本模块要拦的那类错位。生成与校验同源之后
/// 这类分家在结构上不可能发生。返回落盘路径供调用方打印。
pub fn write_manifest(root: &Path, build_id: &str, generated_at: &str) -> Result<String, String> {
    if !root.is_dir() {
        return Err(format!("打包目录不存在或不是目录：{}", root.display()));
    }
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    collect_assets(root, root, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let rows: Vec<String> = files
        .iter()
        .map(|(rel, bytes)| {
            format!(
                "    {{\"path\": \"{}\", \"sha256\": \"{}\", \"size\": {}}}",
                json_str(rel),
                sha256_hex(bytes),
                bytes.len()
            )
        })
        .collect();
    let text = format!(
        "{{\n  \"buildId\": \"{}\",\n  \"generatedAt\": \"{}\",\n  \"assets\": [\n{}\n  ]\n}}\n",
        json_str(build_id),
        json_str(generated_at),
        rows.join(",\n")
    );
    let path = root.join(MANIFEST_FILE);
    std::fs::write(&path, &text).map_err(|e| format!("写 {} 失败：{e}", path.display()))?;
    Ok(path.display().to_string())
}

/// 递归收集资产：`assets.manifest.json` 自身不入清单（否则每次打包都在给自己记账）。
fn collect_assets(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("读 {} 失败：{e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("读 {} 失败：{e}", dir.display()))?;
        let ft = entry.file_type().map_err(|e| format!("{}: {e}", entry.path().display()))?;
        if ft.is_dir() {
            collect_assets(root, &entry.path(), out)?;
            continue;
        }
        if !ft.is_file() {
            continue; // 符号链接等非常规项：随包布局里不该有，跳过而非中断打包
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name == MANIFEST_FILE {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(root)
            .map_err(|_| format!("{} 不在 {}", entry.path().display(), root.display()))?
            .to_string_lossy()
            .replace('\\', "/");
        let bytes = std::fs::read(entry.path()).map_err(|e| format!("读 {rel} 失败：{e}"))?;
        out.push((rel, bytes));
    }
    Ok(())
}

/// JSON 字符串字面量（只转必须转的：`"`、`\`、控制符）。路径里的中文原样留着——
/// 清单是 UTF-8 文本，旧脚本用 ASCII 编码反而会把非 ASCII 文件名写坏。
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
  "buildId": "2026-10-21T10:00:00Z+abcdef0",
  "assets": [
    {"path": "app-full-bundle.cjs", "sha256": "aa", "size": 1},
    {"path": "assets/chrome-bundle.cjs", "sha256": "bb", "size": 2},
    {"path": "fonts/NotoSansSC.woff2", "sha256": "cc", "size": 3, "buildId": "ignored"}
  ]
}"#;

    #[test]
    fn parses_and_ignores_unknown_fields() {
        let m = Manifest::parse(SAMPLE).expect("parse");
        assert_eq!(m.build_id, "2026-10-21T10:00:00Z+abcdef0");
        assert_eq!(m.assets.len(), 3);
    }

    #[test]
    fn find_is_case_insensitive_and_basename_based() {
        let m = Manifest::parse(SAMPLE).unwrap();
        assert_eq!(m.find("APP-FULL-BUNDLE.CJS").unwrap().sha256, "aa");
        // 清单带子目录、运行时按文件名查（exe 同目录布局）
        assert_eq!(m.find("chrome-bundle.cjs").unwrap().sha256, "bb");
        // 真实路径与清单路径同形也命中
        assert_eq!(m.find("fonts\\NotoSansSC.woff2").unwrap().sha256, "cc");
        assert!(m.find("app-bundle.cjs").is_none());
    }

    #[test]
    fn verify_accepts_matching_digest_and_rejects_tampering() {
        let m = Manifest {
            build_id: "b1".into(),
            assets: vec![AssetEntry {
                path: "x.cjs".into(),
                sha256: sha256_hex(b"payload"),
                size: 7,
            }],
        };
        assert_eq!(m.verify_bytes("x.cjs", b"payload"), Ok(()));
        assert_ne!(m.verify_bytes("x.cjs", b"payloaD"), Ok(()));
        // 只改 size 不改内容 = 打包脚本记账错，同样拦（宁可误报也不放过错位）
        let bad_size = Manifest {
            build_id: "b1".into(),
            assets: vec![AssetEntry { path: "x.cjs".into(), sha256: sha256_hex(b"payload"), size: 8 }],
        };
        assert!(bad_size.verify_bytes("x.cjs", b"payload").unwrap_err().contains("字节数"));
    }

    #[test]
    fn missing_entry_says_manifest_is_out_of_date() {
        let m = Manifest::parse(SAMPLE).unwrap();
        let err = m.verify_bytes("app-bundle.cjs", b"whatever").unwrap_err();
        assert!(err.contains("清单") && err.contains("app-bundle.cjs"), "{err}");
        assert!(err.contains("2026-10-21T10:00:00Z+abcdef0"), "文案要带 buildId 供人工对账");
    }

    #[test]
    fn broken_json_is_an_error_not_a_silent_pass() {
        assert!(Manifest::parse("{ not json").is_err());
    }

    /// 打包事故现场：清单存在但内容坏了 → verify_bundle 必须拦（不能当成「没有清单」）
    #[test]
    fn verify_bundle_blocks_unparsable_manifest() {
        let dir = std::env::temp_dir().join(format!("crabpad-manifest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bundle = dir.join("app-full-bundle.cjs");
        std::fs::write(&bundle, b"payload").unwrap();
        // 1) 无清单 → 跳过
        assert_eq!(verify_bundle(&bundle), None);
        // 2) 坏清单 → 拦
        std::fs::write(dir.join(MANIFEST_FILE), "{ broken").unwrap();
        let err = verify_bundle(&bundle).expect("坏清单必须拦下");
        assert!(err.contains("解析失败"), "{err}");
        // 3) 好清单且相符 → 放行，且文案指向「整套覆盖」
        let good = Manifest {
            build_id: "b".into(),
            assets: vec![AssetEntry { path: "app-full-bundle.cjs".into(), sha256: sha256_hex(b"payload"), size: 7 }],
        };
        std::fs::write(
            dir.join(MANIFEST_FILE),
            format!(
                "{{\"buildId\":\"b\",\"assets\":[{{\"path\":\"app-full-bundle.cjs\",\"sha256\":\"{}\",\"size\":7}}]}}",
                good.assets[0].sha256
            ),
        )
        .unwrap();
        assert_eq!(verify_bundle(&bundle), None);
        // 4) 换内容不换清单（错位 bundle 的真实形态）→ 拦 + 可行动文案
        std::fs::write(&bundle, b"payload v2").unwrap();
        let err = verify_bundle(&bundle).expect("错位资产必须拦下");
        assert!(err.contains("不匹配") && err.contains("整套覆盖"), "文案要能直接照做: {err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 生成端 → 判定端整链往返：同一份 `sha256_hex` 写出的清单，运行时必须逐条放行，
    /// 且清单不给自己记账、按路径升序、非 ASCII 文件名不被编码损坏。
    #[test]
    fn write_manifest_round_trips_through_the_verifier() {
        let dir = std::env::temp_dir().join(format!("crabpad-mangen-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("app-full-bundle.cjs"), b"payload").unwrap();
        std::fs::write(dir.join("assets").join("chrome-bundle.cjs"), b"chrome").unwrap();
        // 中文名：旧 PS 侧 `Set-Content -Encoding ascii` 会把这类名字写坏，这里必须原样往返
        std::fs::write(dir.join("说明.txt"), "蟹".as_bytes()).unwrap();
        // 上一代残留清单：既不能被列进新清单，也要被整体覆盖
        std::fs::write(dir.join(MANIFEST_FILE), "{\"buildId\":\"stale\",\"assets\":[]}").unwrap();

        let saved = write_manifest(&dir, "bid-7", "2026-10-22T00:00:00Z").expect("generate");
        assert!(saved.ends_with(MANIFEST_FILE), "{saved}");
        let text = std::fs::read_to_string(&dir.join(MANIFEST_FILE)).unwrap();
        let m = Manifest::parse(&text).expect("生成端产物必须被判定端解析");
        assert_eq!(m.build_id, "bid-7");
        let paths: Vec<&str> = m.assets.iter().map(|a| a.path.as_str()).collect();
        assert_eq!(paths, vec!["app-full-bundle.cjs", "assets/chrome-bundle.cjs", "说明.txt"]);
        assert!(!text.contains("stale"), "旧清单必须被整体覆盖而不是追加");

        // 逐条对账（verify_bundle 按文件名查清单，走的是加载期的同一条路）
        assert_eq!(verify_bundle(&dir.join("app-full-bundle.cjs")), None);
        assert_eq!(verify_bundle(&dir.join("assets").join("chrome-bundle.cjs")), None);
        assert_eq!(verify_bundle(&dir.join("说明.txt")), None);
        // 只改内容不改清单（错位 bundle 的真实形态）→ 拦
        std::fs::write(dir.join("app-full-bundle.cjs"), b"payloaD").unwrap();
        let err = verify_bundle(&dir.join("app-full-bundle.cjs")).expect("错位资产必须拦下");
        assert!(err.contains("sha256") && err.contains("整套覆盖"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 目录不存在 ≠ 「清单为空」：打包脚本要靠这条非零退出拦住半套产物
    #[test]
    fn write_manifest_refuses_a_missing_directory() {
        let dir = std::env::temp_dir().join("crabpad-mangen-__no_such_dir__");
        let err = write_manifest(&dir, "b", "t").expect_err("缺目录必须报错");
        assert!(err.contains("打包目录"), "{err}");
    }
}
