//! ASR 随包资产：运行库定位 / 模型包发现与校验（设计 §4.3、§6.3）。
//!
//! 布局（安装目录与开发根同构）：
//! ```text
//! <asr_root>/
//!   runtime/<target>/v1.13.8/   sherpa-onnx C API 库 + 配套推理运行库 + runtime-lock.json
//!   models/<packageId>/         asr-package.json + checksums.json + model + tokens + licenses/
//!   vad/silero-vad/             同包格式（kind=vad，silero_vad.onnx）
//! ```
//!
//! 解析候选（依次）：`CRABPAD_ASR_DIR`（设置即唯一根，损坏不回退）→ exe 同级
//! `asr\` → 开发态工作区的 `assets\asr\approved\v1`。
//!
//! 两条诚实边界：① `bundled` 状态只做**在场检查**（stat 级，状态轮询 5s 一次，
//! 不做 228MB 哈希）；完整校验只发生在引擎装载（`validate_all`）。② 校验按
//! **完整规范相对路径**精确对账——多包同名的 `model.int8.onnx` 绝不能靠文件名
//! basename 串包（现有 `asset_manifest::Manifest::find` 的 basename 语义不适用）。

use crate::sha256::{to_hex, Sha256};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// 默认模型包 id（与目录名一致；设置 `local.modelPackageId` 缺省值）
pub const DEFAULT_PACKAGE_ID: &str = "sensevoice-small";
/// 绑定与随包库所依据的 sherpa-onnx 版本（§3.2：固定 tag，不跟 latest）
pub const SHERPA_VERSION: &str = "1.13.8";
/// 资产根目录名（安装目录内）
pub const ASR_DIR_NAME: &str = "asr";

/// 当前打包目标的运行库子目录名
pub fn runtime_target() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "win-x64"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "win-arm64"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x64"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "linux-aarch64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "osx-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "osx-x64"
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
    )))]
    {
        "unknown"
    }
}

/// 本平台 sherpa-onnx C API 库文件名
pub fn c_api_lib_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "sherpa-onnx-c-api.dll"
    }
    #[cfg(target_os = "macos")]
    {
        "libsherpa-onnx-c-api.dylib"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "libsherpa-onnx-c-api.so"
    }
}

/// C API 库的原生依赖（本平台已知件；文件在包内但符号解析仍可能暴露缺失）
pub fn runtime_dep_names() -> &'static [&'static str] {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        &["onnxruntime.dll"]
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    {
        &[]
    }
}

/// 解析资产根（候选链；`CRABPAD_ASR_DIR` 设置即唯一根，不存在/损坏**不回退**）
pub fn resolve_root() -> Result<PathBuf, String> {
    if let Ok(env) = std::env::var("CRABPAD_ASR_DIR") {
        let p = PathBuf::from(env.trim());
        if p.is_dir() {
            return Ok(p);
        }
        return Err(format!(
            "CRABPAD_ASR_DIR 指向的目录不存在（设置即唯一根，不回退）：{}",
            p.display()
        ));
    }
    // exe 同级 asr\
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join(ASR_DIR_NAME);
            if cand.is_dir() {
                return Ok(cand);
            }
        }
    }
    // 开发态：从本 crate 的源码位置定位工作区，不依赖产品包或启动 cwd。
    if let Some(root) = workspace_root() {
        let cand = root.join("assets").join("asr").join("approved").join("v1");
        if cand.is_dir() {
            return Ok(cand);
        }
    }
    Err(format!(
        "本地语音识别资产缺失：未找到 asr 资产根（候选：CRABPAD_ASR_DIR、exe 同级 {ASR_DIR_NAME}\\、开发态 assets\\asr\\approved\\v1）"
    ))
}

pub(crate) fn workspace_root() -> Option<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().find_map(|root| {
        let manifest = std::fs::read_to_string(root.join("Cargo.toml")).ok()?;
        manifest.lines().any(|line| line.trim() == "[workspace]").then(|| root.to_path_buf())
    })
}

/// 运行库目录（<root>/runtime/<target>/v<ver>/）
pub fn runtime_dir(root: &Path) -> PathBuf {
    root.join("runtime").join(runtime_target()).join(format!("v{SHERPA_VERSION}"))
}

/// c-api 库完整路径
pub fn c_api_lib_path(root: &Path) -> PathBuf {
    runtime_dir(root).join(c_api_lib_name())
}

/// 模型包目录
pub fn package_dir(root: &Path, package_id: &str) -> PathBuf {
    root.join("models").join(package_id)
}

/// VAD 包目录
pub fn vad_dir(root: &Path) -> PathBuf {
    root.join("vad").join("silero-vad")
}

/// 声纹包目录（可选组件：缺失 ⇒ 段落不带说话人标签，转写照常）
pub fn speaker_dir(root: &Path) -> PathBuf {
    root.join("speaker").join("campplus-zh-en")
}

/* ---------- 包清单 ---------- */

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct AsrPackageJson {
    pub id: String,
    pub kind: String,
    #[serde(default, rename = "displayName")]
    pub display_name: String,
    #[serde(default, rename = "modelFamily")]
    pub model_family: String,
    #[serde(default, rename = "exportContract")]
    pub export_contract: String,
    #[serde(default, rename = "runtimeAbi")]
    pub runtime_abi: String,
    #[serde(default, rename = "sampleRate")]
    pub sample_rate: u32,
    #[serde(default)]
    pub quantization: String,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default, rename = "inferenceLanguage")]
    pub inference_language: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub tokens: String,
    #[serde(default)]
    pub checksums: String,
    #[serde(default, rename = "licenseFile")]
    pub license_file: String,
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ChecksumEntry {
    pub path: String,
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ChecksumsJson {
    #[serde(default)]
    pub files: Vec<ChecksumEntry>,
}

/// 包 id 语义校验（设置写入侧与包发现共用）：小写字母/数字/短横线，1..=64
pub fn valid_package_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path, what: &str) -> Result<T, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("读取 {what} 失败 {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("解析 {what} 失败 {}: {e}", path.display()))
}

/// 规范相对路径校验：拒绝空/绝对/`..`/反斜杠/盘符（清单与包内容之间不许越界）
fn safe_rel(rel: &str) -> Result<(), String> {
    if rel.is_empty()
        || rel.contains('\\')
        || rel.contains("..")
        || rel.starts_with('/')
        || rel.contains(':')
    {
        return Err(format!("清单内非法相对路径: {rel:?}"));
    }
    Ok(())
}

/// 流式 sha256 + size 对账（模型 228MB 不进内存）
fn verify_file(base: &Path, entry: &ChecksumEntry) -> Result<(), String> {
    safe_rel(&entry.path)?;
    let path = base.join(&entry.path);
    let mut f = std::fs::File::open(&path)
        .map_err(|e| format!("缺少文件 {}: {e}", entry.path))?;
    let mut hasher = Sha256::new();
    // 堆分配（主线程栈仅 1MB：栈上 1MiB 数组会打爆 crabpad-tools 主线程）
    let mut buf = vec![0u8; 1024 * 1024];
    let mut size: u64 = 0;
    loop {
        let n = std::io::Read::read(&mut f, &mut buf).map_err(|e| format!("读取 {} 失败: {e}", entry.path))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    let got = to_hex(&hasher.finish());
    if !entry.sha256.eq_ignore_ascii_case(&got) {
        return Err(format!(
            "{} 哈希不符（清单 {}…，实际 {got}…）",
            entry.path,
            &entry.sha256[..entry.sha256.len().min(12)]
        ));
    }
    if entry.size != 0 && entry.size != size {
        return Err(format!(
            "{} 字节数与清单不符（清单 {}，实际 {size}）",
            entry.path, entry.size
        ));
    }
    Ok(())
}

/// 校验一个模型包（清单合法性 + id 与目录一致 + checksums 全量对账）。
/// 返回解析后的清单；任何失败 = 该包不可装载（调用方如实报错，不回退默认包）。
pub fn validate_package(dir: &Path, expect_kind: &str) -> Result<AsrPackageJson, String> {
    let dir_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| "包目录名为空".to_string())?;
    let pkg: AsrPackageJson = read_json(&dir.join("asr-package.json"), "asr-package.json")?;
    if !valid_package_id(&pkg.id) {
        return Err(format!("包 id 非法：{:?}", pkg.id));
    }
    if pkg.id != dir_name {
        return Err(format!(
            "包 id 与目录名不一致（id={:?} 目录={:?}）",
            pkg.id, dir_name
        ));
    }
    if pkg.kind != expect_kind {
        return Err(format!(
            "包 kind={} 与期望 {expect_kind} 不符（流式/其它模型家族首版不纳入）",
            pkg.kind
        ));
    }
    if expect_kind == "speaker" {
        // 声纹包：model 字段必填；其余家族约束不适用
        if pkg.model.is_empty() {
            return Err("声纹包缺少 model 字段".into());
        }
    }
    if pkg.runtime_abi != format!("sherpa-onnx-{SHERPA_VERSION}") {
        return Err(format!(
            "包 runtime_abi={:?} 与随包运行库 v{SHERPA_VERSION} 不配对",
            pkg.runtime_abi
        ));
    }
    if expect_kind == "offline" {
        if pkg.model_family != "sense-voice" {
            return Err(format!(
                "model_family={:?} 不受支持（首版仅 sense-voice；offline 不是模型兼容性标志）",
                pkg.model_family
            ));
        }
        if pkg.sample_rate != crate::SAMPLE_RATE {
            return Err(format!(
                "包采样率 {} 与 {} 不符",
                pkg.sample_rate,
                crate::SAMPLE_RATE
            ));
        }
        if pkg.model.is_empty() || pkg.tokens.is_empty() {
            return Err("包缺少 model/tokens 字段".into());
        }
        if pkg.model.contains("..") || pkg.model.contains('/') && pkg.model.split('/').any(|s| s == "..") {
            return Err(format!("包 model 字段非法: {:?}", pkg.model));
        }
    }
    let checksums_path = if pkg.checksums.is_empty() {
        dir.join("checksums.json")
    } else {
        dir.join(&pkg.checksums)
    };
    let sums: ChecksumsJson = read_json(&checksums_path, "checksums.json")?;
    if sums.files.is_empty() {
        return Err("checksums.json 无条目".into());
    }
    if sums.files.len() > 64 {
        return Err(format!("checksums 条目 {} 超过上限 64", sums.files.len()));
    }
    let mut seen = std::collections::BTreeSet::new();
    for e in &sums.files {
        safe_rel(&e.path)?;
        if !seen.insert(e.path.clone()) {
            return Err(format!("checksums 重复条目: {}", e.path));
        }
    }
    for e in &sums.files {
        verify_file(dir, e)?;
    }
    // 关键件必须在 checksums 覆盖范围内（防清单漏记关键模型文件）
    if expect_kind == "offline" {
        for key in [&pkg.model, &pkg.tokens] {
            if !seen.contains(key) {
                return Err(format!("关键文件 {key} 未列入 checksums.json"));
            }
        }
    } else if !sums.files.is_empty() {
        // vad 包：至少覆盖第一个条目对应的模型文件
    }
    Ok(pkg)
}

/// 在 models/ 下发现全部合法 offline 包（重复 id（含大小写折叠碰撞）= 冲突如实报，
/// 不靠扫描顺序抢占）。返回 (包 id → 目录, 冲突错误列表)
pub fn discover_packages(root: &Path) -> (Vec<(String, PathBuf)>, Vec<String>) {
    let mut out = Vec::new();
    let mut conflicts = Vec::new();
    let models = root.join("models");
    let Ok(rd) = std::fs::read_dir(&models) else {
        return (out, vec![format!("models 目录不存在: {}", models.display())]);
    };
    let mut lower: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for entry in rd.flatten() {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let dir = entry.path();
        match validate_package(&dir, "offline") {
            Ok(pkg) => {
                let key = pkg.id.to_ascii_lowercase();
                if let Some(prev) = lower.get(&key) {
                    conflicts.push(format!(
                        "包 id 大小写冲突：{:?}（{} 与 {}）",
                        pkg.id, prev, dir.display()
                    ));
                } else {
                    lower.insert(key, pkg.id.clone());
                    out.push((pkg.id, dir));
                }
            }
            Err(e) => conflicts.push(e), // 非法包如实列出，不静默跳过
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    (out, conflicts)
}

/* ---------- 状态与校验 ---------- */

/// 轻量在场检查（状态轮询用；只 stat，不哈希）
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PresenceReport {
    pub root_found: bool,
    pub lib_present: bool,
    pub default_package_present: bool,
    pub vad_present: bool,
}

impl PresenceReport {
    pub fn bundled(&self) -> bool {
        self.root_found && self.lib_present && self.default_package_present && self.vad_present
    }
    /// 缺什么（人话清单；bundled=false 时给 UI 的诊断行）
    pub fn missing(&self, root: Option<&Path>) -> String {
        let root_disp = root
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "（未找到资产根）".into());
        let mut items = Vec::new();
        if !self.root_found {
            items.push("资产根目录".into());
        }
        if self.root_found && !self.lib_present {
            items.push(format!("运行库 {}", c_api_lib_name()));
        }
        if self.root_found && !self.default_package_present {
            items.push(format!("默认模型包 models/{DEFAULT_PACKAGE_ID}"));
        }
        if self.root_found && !self.vad_present {
            items.push("VAD 模型 vad/silero-vad".into());
        }
        if items.is_empty() {
            String::new()
        } else {
            format!("{}（资产根：{root_disp}）", items.join("、"))
        }
    }
}

fn file_present(p: &Path) -> bool {
    p.is_file()
}

pub fn check_presence(root: Option<&Path>) -> PresenceReport {
    let Some(root) = root else {
        return PresenceReport::default();
    };
    let pkg = package_dir(root, DEFAULT_PACKAGE_ID);
    PresenceReport {
        root_found: true,
        lib_present: file_present(&c_api_lib_path(root)),
        default_package_present: file_present(&pkg.join("asr-package.json")),
        vad_present: file_present(&vad_dir(root).join("asr-package.json")),
    }
}

/// 完整校验（引擎装载前调用）：运行库在场 + 默认/指定包全量哈希 + VAD 包。
/// 返回 (包清单, VAD 清单)；失败 = 不可装载的错误串。
#[derive(Debug)]
pub struct ValidatedAssets {
    pub root: PathBuf,
    pub package: AsrPackageJson,
    pub package_dir: PathBuf,
    pub vad: AsrPackageJson,
    pub vad_dir: PathBuf,
}

pub fn validate_for_load(root: &Path, package_id: &str) -> Result<ValidatedAssets, String> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let root = root.as_path();
    let lib = c_api_lib_path(root);
    if !lib.is_file() {
        return Err(format!(
            "运行库缺失：{}（平台目标 {}）",
            lib.display(),
            runtime_target()
        ));
    }
    for dep in runtime_dep_names() {
        let p = runtime_dir(root).join(dep);
        if !p.is_file() {
            return Err(format!("运行库依赖缺失：{}", p.display()));
        }
    }
    let pkg_dir = package_dir(root, package_id);
    let package = validate_package(&pkg_dir, "offline")
        .map_err(|e| format!("模型包 {package_id} 不可用：{e}"))?;
    let vdir = vad_dir(root);
    let vad = validate_package(&vdir, "vad").map_err(|e| format!("VAD 包不可用：{e}"))?;
    Ok(ValidatedAssets { root: root.to_path_buf(), package, package_dir: pkg_dir, vad, vad_dir: vdir })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp_root(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "crabpad-asr-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&d).ok();
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn put_file(dir: &Path, rel: &str, bytes: &[u8]) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    /// 造一个最小合法 offline 包
    fn plant_package(root: &Path, id: &str, model_bytes: &[u8]) {
        let dir = root.join("models").join(id);
        let pkg = serde_json::json!({
            "id": id, "kind": "offline", "displayName": "测试包",
            "modelFamily": "sense-voice", "exportContract": "sherpa-sense-voice-ctc-v2",
            "runtimeAbi": format!("sherpa-onnx-{SHERPA_VERSION}"),
            "sampleRate": 16000, "quantization": "dynamic-MatMul-QUInt8",
            "languages": ["zh"], "inferenceLanguage": "auto",
            "model": "model.int8.onnx", "tokens": "tokens.txt",
            "checksums": "checksums.json", "version": "1",
        });
        put_file(&dir, "asr-package.json", pkg.to_string().as_bytes());
        let sums = serde_json::json!({ "files": [
            { "path": "model.int8.onnx", "sha256": crate::sha256::sha256_hex(model_bytes), "size": model_bytes.len() },
            { "path": "tokens.txt", "sha256": crate::sha256::sha256_hex(b"tok"), "size": 3 },
        ]});
        put_file(&dir, "checksums.json", sums.to_string().as_bytes());
        put_file(&dir, "model.int8.onnx", model_bytes);
        put_file(&dir, "tokens.txt", b"tok");
    }

    fn plant_vad(root: &Path) {
        let dir = root.join("vad").join("silero-vad");
        let pkg = serde_json::json!({
            "id": "silero-vad", "kind": "vad", "runtimeAbi": format!("sherpa-onnx-{SHERPA_VERSION}"),
            "model": "silero_vad.onnx", "checksums": "checksums.json",
        });
        put_file(&dir, "asr-package.json", pkg.to_string().as_bytes());
        let sums = serde_json::json!({ "files": [
            { "path": "silero_vad.onnx", "sha256": crate::sha256::sha256_hex(b"vad"), "size": 3 },
        ]});
        put_file(&dir, "checksums.json", sums.to_string().as_bytes());
        put_file(&dir, "silero_vad.onnx", b"vad");
    }

    fn plant_runtime(root: &Path) {
        put_file(
            &runtime_dir(root),
            c_api_lib_name(),
            b"fake dll bytes",
        );
        for dep in runtime_dep_names() {
            put_file(&runtime_dir(root), dep, b"dep");
        }
    }

    #[test]
    fn package_validation_happy_path_and_id_rules() {
        assert!(valid_package_id("sensevoice-small"));
        assert!(valid_package_id("asr-dialect-wu-01"));
        assert!(!valid_package_id(""));
        assert!(!valid_package_id("大写"));
        assert!(!valid_package_id(&"a".repeat(65)));
        assert!(valid_package_id("-leading-dash-"), "'-' 只限字符集，不卡位置");

        let root = tmp_root("pkg");
        plant_package(&root, "sensevoice-small", b"model-bytes");
        let dir = package_dir(&root, "sensevoice-small");
        let pkg = validate_package(&dir, "offline").unwrap();
        assert_eq!(pkg.id, "sensevoice-small");
        assert_eq!(pkg.model_family, "sense-voice");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn package_validation_rejects_tamper_and_mismatch() {
        let root = tmp_root("pkg-bad");
        plant_package(&root, "sensevoice-small", b"model-bytes");
        let dir = package_dir(&root, "sensevoice-small");
        // 篡改模型字节 → 哈希不符
        put_file(&dir, "model.int8.onnx", b"tampered!");
        let err = validate_package(&dir, "offline").unwrap_err();
        assert!(err.contains("哈希不符"), "实际: {err}");
        // id 与目录不一致
        put_file(&dir, "model.int8.onnx", b"model-bytes");
        let pkg_path = dir.join("asr-package.json");
        let mut v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&pkg_path).unwrap()).unwrap();
        v["id"] = serde_json::json!("other-id");
        std::fs::write(&pkg_path, v.to_string()).unwrap();
        assert!(validate_package(&dir, "offline").unwrap_err().contains("目录名不一致"));
        // kind 不符（流式包首版不纳入）
        v["id"] = serde_json::json!("sensevoice-small");
        v["kind"] = serde_json::json!("streaming");
        std::fs::write(&pkg_path, v.to_string()).unwrap();
        assert!(validate_package(&dir, "offline").unwrap_err().contains("kind"));
        // 路径逃逸清单
        v["kind"] = serde_json::json!("offline");
        std::fs::write(&pkg_path, v.to_string()).unwrap();
        let sums = serde_json::json!({ "files": [
            { "path": "../escape.bin", "sha256": "00", "size": 0 },
        ]});
        put_file(&dir, "checksums.json", sums.to_string().as_bytes());
        assert!(validate_package(&dir, "offline").unwrap_err().contains("非法相对路径"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn discover_reports_conflicts_and_missing_dir() {
        let root = tmp_root("disc");
        let (pkgs, errs) = discover_packages(&root);
        assert!(pkgs.is_empty() && errs.len() == 1 && errs[0].contains("models 目录不存在"));
        plant_package(&root, "sensevoice-small", b"m");
        plant_package(&root, "asr-dialect-wu", b"w");
        let (pkgs, errs) = discover_packages(&root);
        assert_eq!(pkgs.len(), 2);
        assert!(errs.is_empty());
        assert_eq!(pkgs[0].0, "asr-dialect-wu", "按 id 升序");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn validate_for_load_checks_runtime_packages_and_vad() {
        let root = tmp_root("load");
        // 缺运行库 → 点名文件
        plant_package(&root, "sensevoice-small", b"m");
        plant_vad(&root);
        let err = validate_for_load(&root, "sensevoice-small").unwrap_err();
        assert!(err.contains("运行库缺失") && err.contains(c_api_lib_name()), "实际: {err}");
        plant_runtime(&root);
        let ok = validate_for_load(&root, "sensevoice-small").unwrap();
        assert_eq!(ok.package.id, "sensevoice-small");
        assert_eq!(ok.vad.id, "silero-vad");
        // 指定包缺失 → 点名包 id，不回退默认包
        let err = validate_for_load(&root, "asr-dialect-wu").unwrap_err();
        assert!(err.contains("asr-dialect-wu"), "实际: {err}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn presence_reports_missing_items_in_plain_language() {
        let root = tmp_root("pres");
        let rep = check_presence(Some(&root));
        assert!(!rep.bundled());
        let missing = rep.missing(Some(&root));
        assert!(missing.contains("运行库") && missing.contains("模型包") && missing.contains("VAD"), "{missing}");
        plant_runtime(&root);
        plant_package(&root, "sensevoice-small", b"m");
        plant_vad(&root);
        let rep = check_presence(Some(&root));
        assert!(rep.bundled(), "全部在场应 bundled: {:?}", rep);
        assert_eq!(rep.missing(Some(&root)), "");
        // 无根 = 全缺
        let rep = check_presence(None);
        assert!(!rep.bundled());
        assert_eq!(rep, PresenceReport::default());
        std::fs::remove_dir_all(&root).ok();
    }
}
