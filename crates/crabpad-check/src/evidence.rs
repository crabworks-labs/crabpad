//! 归档本轮 verify 原始日志、结论与打包对账；缺件、账目不配平或覆写均拒绝。
//! 证据移出 target，红轮也留底但明确标注，不冒充全绿。

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use super::{fail, walk_files, Repo};

pub(crate) fn sha256_file(path: &Path) -> Result<(String, u64), String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut h = crate::sha256::Sha256::new();
    let mut total = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        total += n as u64;
    }
    let digest = h.finish();
    Ok((digest.iter().map(|b| format!("{b:02x}")).collect(), total))
}

struct Src {
    verify: PathBuf,
    release_exe: PathBuf,
    pkg_dir: PathBuf,
    pkg_zip: PathBuf,
    release_checksums: PathBuf,
    zip_sha256: String,
}

impl Src {
    fn of(repo: &Repo) -> Result<Src, String> {
        let release = repo.target.join("release");
        let release_checksums = release.join("SHA256SUMS.txt");
        let text = std::fs::read_to_string(&release_checksums)
            .map_err(|error| format!("读取发布校验清单 {} 失败：{error}", release_checksums.display()))?;
        let mut names = std::collections::HashSet::new();
        let mut zip = None;
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let (hash, name) = line.split_once("  ")
                .ok_or_else(|| format!("发布校验清单条目无效：{line:?}"))?;
            if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                || !name.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                || !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'-'))
                || !names.insert(name) {
                return Err(format!("发布校验清单条目无效或重复：{name:?}"));
            }
            if let Some(package) = name.strip_suffix(".zip") {
                if zip.is_some() { return Err("发布校验清单包含多个 ZIP，不能确定本轮目录包".into()); }
                zip = Some((package, name, hash));
            }
        }
        let (package, name, hash) = zip.ok_or("发布校验清单缺少 ZIP 条目；请先完成正式发布")?;
        Ok(Src {
            verify: repo.target.join("verify"),
            release_exe: release.join("crabpad.exe"),
            pkg_dir: repo.target.join("dist-app").join(package),
            pkg_zip: release.join(name),
            zip_sha256: hash.to_ascii_lowercase(),
            release_checksums,
        })
    }
}

pub fn archive(repo: &Repo, args: &[String]) -> i32 {
    let Some(label) = args.first().map(|s| s.trim()) else {
        return fail("✗ archive-evidence 需要批次标签：crabpad-check archive-evidence <YYYY-MM-DD-批次N>");
    };
    if !label_safe(label) {
        return fail(format!("✗ 批次标签不可用 {label:?}——只许字母数字与 . _ -，且不得含路径分隔（防写到目录外）"));
    }
    let dest = repo.root.join(".tmp").join("test-evidence").join(label);
    let verdict_path = repo.target.join("verify").join("verdict.txt");
    let verdict = match super::read_lenient(&verdict_path) {
        Ok(v) => v,
        Err(e) => {
            return fail(format!(
                "✗ 读不到结论表 {}（{e}）——先跑 npm run verify：证据只能来自真跑过的一轮",
                verdict_path.display()
            ))
        }
    };
    let gates = gate_rows(&verdict);
    if gates.is_empty() {
        return fail(format!(
            "✗ 结论表里没有一行闸门结论（形如 `01 闸门名 PASS 311 ms logs/01-gate.txt` 的编号行）：{}",
            verdict_path.display()
        ));
    }
    let log_dir = repo.target.join("verify").join("logs");
    let logs = match walk_files(&log_dir) {
        Ok(v) => v,
        Err(e) => {
            return fail(format!(
                "✗ 读不到日志留底目录 {}（{e}）——verdict.txt 与 logs/ 必须成对在场",
                log_dir.display()
            ))
        }
    };
    if logs.len() != gates.len() {
        return fail(format!(
            "✗ 闸门账目对不上：结论表 {n} 条、日志留底 {m} 个（{}）——有一步没落盘，\
             归档出来的批次目录会缺归因行；先修 crabpad-sdk CLI 的 verify 留底接线再重跑",
            log_dir.display(), n = gates.len(), m = logs.len()
        ));
    }
    let src = match Src::of(repo) {
        Ok(src) => src,
        Err(error) => return fail(format!("✗ {error}")),
    };
    let mut missing_pkg: Vec<String> = Vec::new();
    for name in ["crabpad.exe", "assets.manifest.json"] {
        if !src.pkg_dir.join(name).is_file() { missing_pkg.push(name.to_string()); }
    }
    if !src.pkg_zip.is_file() {
        missing_pkg.push(format!("{}（发布 ZIP）", src.pkg_zip.display()));
    }
    if !missing_pkg.is_empty() {
        return fail(format!(
            "✗ 打包件不齐（{}）：{} 与 {}——收口三件套少一件就不是「已收口」，先跑 npm run package（或 npm run release）",
            missing_pkg.join(", "), src.pkg_dir.display(), src.pkg_zip.display()
        ));
    }
    if dest.is_dir() && std::fs::read_dir(&dest).map(|mut d| d.next().is_some()).unwrap_or(false) {
        return fail(format!(
            "✗ 批次目录已存在且非空：{}——证据不可覆写，重跑请换标签（例如追加 -r2）",
            dest.display()
        ));
    }

    let mut rows: Vec<String> = Vec::new();
    let mut copied = 0usize;
    for file in walk_files(&src.verify).unwrap_or_default() {
        let rel = match file.strip_prefix(&src.verify) {
            Ok(r) => r,
            Err(_) => {
                rows.push(format!("  ✗ 相对路径算不出来：{}", file.display()));
                continue;
            }
        };
        let to = dest.join(rel);
        if let Err(e) = copy_file(&file, &to) {
            rows.push(format!("  ✗ 拷贝失败 {rel:?}：{e}"));
            continue;
        }
        copied += 1;
    }
    if let Err(error) = copy_file(&src.release_checksums, &dest.join("release-SHA256SUMS.txt")) {
        rows.push(format!("  ✗ 拷贝发布校验清单失败：{error}"));
    } else { copied += 1; }
    let package = match package_rows(&src, &mut rows) {
        Ok(s) => s,
        Err(e) => {
            rows.push(format!("  ✗ {e}"));
            String::new()
        }
    };
    if !package.is_empty() {
        if let Err(e) = std::fs::write(dest.join("package.txt"), package) {
            rows.push(format!("  ✗ 写 package.txt 失败：{e}"));
        }
    }
    if !rows.is_empty() {
        for r in &rows { println!("{r}"); }
        return fail(format!(
            "✗ archive-evidence: 归档不完整（{} 处问题）——{} 已写入的文件不要当本轮证据引用",
            rows.len(), dest.display()
        ));
    }

    let mut manifest = String::new();
    for file in walk_files(&dest).unwrap_or_default() {
        let rel = file.strip_prefix(&dest).unwrap_or(Path::new(""));
        let (hex, size) = match sha256_file(&file) {
            Ok(v) => v,
            Err(e) => { return fail(format!("✗ archive-evidence: 算哈希失败 {rel:?}：{e}")) }
        };
        manifest.push_str(&format!("{hex}  {size}  {}\n", rel.display().to_string().replace('\\', "/")));
    }
    if let Err(e) = std::fs::write(dest.join("checksums.txt"), manifest) {
        return fail(format!("✗ archive-evidence: 写 checksums.txt 失败：{e}"));
    }
    let total = walk_files(&dest).map(|v| v.len()).unwrap_or(copied + 1);
    println!(
        "archive-evidence: {}（{} 个文件 = 本轮 verify 留底 {} 份 + 闸门日志 {} 份 + package.txt + checksums.txt）",
        dest.display(), total, copied, logs.len()
    );
    let passed = gates.iter().filter(|line| gate_status(line) == Some("PASS")).count();
    let red = gates.len() - passed;
    println!(
        "archive-evidence: 本轮 {} 道闸 / 通过 {} / 失败 {}{}",
        gates.len(), passed, red,
        if red > 0 { " ← 含红，引用本目录时须带上失败项" } else { "" }
    );
    println!("archive-evidence: 该目录在 .gitignore 的 .tmp 之下（本地留底；不随仓库分发）");
    0
}

/// SDK `app-verify` 的结论表：每道闸一行
/// `<两位序号> <闸门名> <PASS|FAIL|SKIPPED> <毫秒> ms  logs/<日志>`；
/// 表头、`verdict:` 汇总和缩进的失败归因行都不是闸门。
fn gate_rows(verdict: &str) -> Vec<&str> {
    verdict.lines().filter(|line| gate_status(line).is_some()).collect()
}

fn gate_status(line: &str) -> Option<&str> {
    if line.chars().next().is_some_and(char::is_whitespace) {
        return None;
    }
    let mut words = line.split_whitespace();
    let index = words.next()?;
    if index.len() != 2 || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    for word in words.by_ref() {
        if !matches!(word, "PASS" | "FAIL" | "SKIPPED") {
            continue;
        }
        let ms = words.next()?;
        let unit = words.next()?;
        let log = words.next()?;
        return (ms.bytes().all(|b| b.is_ascii_digit()) && unit == "ms" && log.starts_with("logs/"))
            .then_some(word);
    }
    None
}

fn label_safe(label: &str) -> bool {
    if label.is_empty() || label == "." || label == ".." { return false; }
    if label.chars().any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) { return false; }
    Path::new(label).components().all(|c| matches!(c, Component::Normal(_)))
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("建目录 {}: {e}", dir.display()))?;
    }
    std::fs::copy(from, to).map_err(|e| format!("{}→{}: {e}", from.display(), to.display()))?;
    Ok(())
}

fn package_rows(src: &Src, rows: &mut Vec<String>) -> Result<String, String> {
    let pkg_exe = src.pkg_dir.join("crabpad.exe");
    let zip = &src.pkg_zip;
    let manifest = src.pkg_dir.join("assets.manifest.json");
    let (rel_hex, rel_size) = sha256_file(&src.release_exe).map_err(|e| format!("读 release exe 失败：{e}"))?;
    let (exe_hex, exe_size) = sha256_file(&pkg_exe).map_err(|e| format!("读打包 exe 失败：{e}"))?;
    let (zip_hex, zip_size) = sha256_file(zip).map_err(|e| format!("读 zip 失败：{e}"))?;
    if zip_hex != src.zip_sha256 {
        rows.push(format!("  ✗ 发布 ZIP 与 SHA256SUMS 不一致：{} expected={} actual={zip_hex}", zip.display(), src.zip_sha256));
    }
    let (man_hex, man_size) = sha256_file(&manifest).map_err(|e| format!("读资产清单失败：{e}"))?;
    let same = bytes_equal(&src.release_exe, &pkg_exe);
    match &same {
        Ok(true) => {}
        Ok(false) => rows.push("  ✗ 打包 exe 与 target/release/crabpad.exe 不相同——「验的是 A、发的是 B」".to_string()),
        Err(e) => rows.push(format!("  ✗ 逐字节比对失败：{e}")),
    }
    let package_name = src.pkg_dir.file_name().unwrap_or_default().to_string_lossy();
    let zip_name = zip.file_name().unwrap_or_default().to_string_lossy();
    Ok(format!(
        "crabpad.exe            sha256={rel_hex} size={rel_size}\n\
         {package_name}/crabpad.exe sha256={exe_hex} size={exe_size} 与 release 逐字节相同={}\n\
         {zip_name}             sha256={zip_hex} size={zip_size}\n\
         发布 ZIP 校验值         sha256={}\n\
         assets.manifest.json   sha256={man_hex} size={man_size}\n",
        same.map(|b| if b { "true" } else { "false" }).unwrap_or("读失败"), src.zip_sha256
    ))
}

fn bytes_equal(a: &Path, b: &Path) -> Result<bool, String> {
    let mut fa = std::fs::File::open(a).map_err(|e| format!("{}: {e}", a.display()))?;
    let mut fb = std::fs::File::open(b).map_err(|e| format!("{}: {e}", b.display()))?;
    let (mut ba, mut bb) = ([0u8; 64 * 1024], [0u8; 64 * 1024]);
    loop {
        let na = read_full(&mut fa, &mut ba)?;
        let nb = read_full(&mut fb, &mut bb)?;
        if na != nb { return Ok(false); }
        if na == 0 { return Ok(true); }
        if ba[..na] != bb[..nb] { return Ok(false); }
    }
}

fn read_full(f: &mut std::fs::File, buf: &mut [u8]) -> Result<usize, String> {
    let mut got = 0usize;
    while got < buf.len() {
        match f.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("crabpad-evidence-{tag}"));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn repo_at(root: &Path) -> Repo {
        Repo {
            root: root.to_path_buf(), target: root.join("target"), bundles: root.join("target").join("bundles"),
            appshell: super::super::resolve_dispatch_source(root), ui_src: root.join("ui").join("src"), ledger: root.join("docs").join("ledger.md"),
        }
    }

    const PACKAGE: &str = "crabpad-app-v2.3.4-test+fixture";

    fn seeded(tag: &str) -> PathBuf {
        let root = scratch(tag);
        let verify = root.join("target").join("verify");
        let logs = verify.join("logs");
        let release = root.join("target/release");
        let package = root.join("target/dist-app").join(PACKAGE);
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::create_dir_all(&release).unwrap();
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(
            verify.join("verdict.txt"),
            "# CrabPad verify verdict\napplication: X\nbuild: fixture\nfinished: 2026-12-23T00:00:00.000Z\nelapsed_ms: 1000\ndeadline_ms: none\n\n01 桥通道                        PASS        400 ms  logs/1-step.txt\n02 整壳装载                      PASS        600 ms  logs/2-step.txt\n03 组件场景表                    FAIL       2000 ms  logs/3-step.txt\n   shot-ui: failed=[about]\n\nverdict: FAIL  gates=3 passed=2 failed=1 skipped=0\n",
        ).unwrap();
        for n in 1..=3 {
            std::fs::write(logs.join(format!("{n}-step.txt")), format!("raw output {n}\n")).unwrap();
        }
        std::fs::write(release.join("crabpad.exe"), b"IDENTICAL-BYTES").unwrap();
        std::fs::write(package.join("crabpad.exe"), b"IDENTICAL-BYTES").unwrap();
        std::fs::write(package.join("assets.manifest.json"), b"{\"files\":[]}").unwrap();
        let zip = release.join(format!("{PACKAGE}.zip"));
        std::fs::write(&zip, b"ZIP").unwrap();
        let checksum = sha256_file(&zip).unwrap().0;
        std::fs::write(release.join("SHA256SUMS.txt"), format!("# release fixture\n{checksum}  {PACKAGE}.zip\n")).unwrap();
        root
    }

    #[test]
    fn archive_copies_the_batch_and_locks_self_consistency() {
        let root = seeded("ok");
        let repo = repo_at(&root);
        assert_eq!(archive(&repo, &["2026-10-23-批次15".to_string()]), 0);
        let dest = root.join(".tmp").join("test-evidence").join("2026-10-23-批次15");
        let files = walk_files(&dest).unwrap();
        let names: Vec<String> = files.iter().map(|f| f.strip_prefix(&dest).unwrap().display().to_string().replace('\\', "/")).collect();
        assert!(names.contains(&"verdict.txt".to_string()), "{names:?}");
        assert!(names.contains(&"logs/1-step.txt".to_string()), "{names:?}");
        assert!(names.contains(&"package.txt".to_string()), "{names:?}");
        let pkg = std::fs::read_to_string(dest.join("package.txt")).unwrap();
        assert!(pkg.contains("逐字节相同=true"), "{pkg}");
        assert!(pkg.contains(PACKAGE) && !pkg.contains("crabpad-vline"), "归档必须点名本轮版本化成品：{pkg}");
        assert!(names.contains(&"release-SHA256SUMS.txt".to_string()), "发布清单必须随原始证据归档");
        let sums = std::fs::read_to_string(dest.join("checksums.txt")).unwrap();
        assert!(sums.contains("logs/1-step.txt"), "{sums}");
        assert!(names.contains(&"checksums.txt".to_string()), "{names:?}");
        assert!(!sums.contains("checksums.txt"), "{sums}");
        assert_eq!(sums.lines().count() + 1, names.len(), "{sums}\n{names:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_refuses_a_zip_changed_after_release_publication() {
        let root = seeded("zip-drift");
        std::fs::write(root.join("target/release").join(format!("{PACKAGE}.zip")), b"SIP").unwrap();
        assert_eq!(archive(&repo_at(&root), &["zip-drift".into()]), 1, "发布 ZIP 与 SHA256SUMS 不一致必须失败，不能重新计算后当作通过");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_uses_the_published_name_even_when_legacy_copies_exist() {
        let root = seeded("legacy-copies");
        let legacy = root.join("target/dist-app/crabpad-vline");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("crabpad.exe"), b"STALE-EXE").unwrap();
        std::fs::write(legacy.join("assets.manifest.json"), b"STALE-MANIFEST").unwrap();
        std::fs::write(root.join("target/dist-app/crabpad-vline.zip"), b"STALE-ZIP").unwrap();
        assert_eq!(archive(&repo_at(&root), &["published-name".into()]), 0);
        let package = std::fs::read_to_string(root.join(".tmp/test-evidence/published-name/package.txt")).unwrap();
        assert!(package.contains(PACKAGE) && !package.contains("crabpad-vline"), "{package}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn release_manifest_requires_one_plain_unique_zip() {
        let root = seeded("release-manifest");
        let repo = repo_at(&root);
        let hash = "a".repeat(64);
        for text in [String::new(), "malformed".into(), format!("{hash}  ../outside.zip\n"),
            format!("{hash}  C:outside.zip\n"), format!("{hash}  one.zip\n{hash}  two.zip\n"),
            format!("{hash}  same.zip\n{hash}  same.zip\n"), "invalid  one.zip\n".into(),
            format!("{hash}  installer.exe\n")] {
            std::fs::write(root.join("target/release/SHA256SUMS.txt"), &text).unwrap();
            assert!(Src::of(&repo).is_err(), "无效发布清单不能选择一个看起来存在的旧 ZIP：{text:?}");
            assert_eq!(archive(&repo, &["invalid-manifest".into()]), 1);
            assert!(!root.join(".tmp/test-evidence/invalid-manifest").exists());
        }
        std::fs::remove_file(root.join("target/release/SHA256SUMS.txt")).unwrap();
        assert!(Src::of(&repo).err().unwrap().contains("读取发布校验清单"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_reads_the_selected_target_instead_of_the_default() {
        let root = seeded("selected-target");
        let selected = root.join("selected-output");
        std::fs::rename(root.join("target"), &selected).unwrap();
        let mut repo = repo_at(&root);
        repo.target = selected;
        repo.bundles = repo.target.join("bundles");
        assert_eq!(archive(&repo, &["selected-target".into()]), 0);
        assert!(root.join(".tmp/test-evidence/selected-target/checksums.txt").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_refuses_a_missing_verdict_table() {
        let root = scratch("no-verdict");
        let repo = repo_at(&root);
        assert_eq!(archive(&repo, &["2026-10-23-批次15".to_string()]), 1);
        assert!(!root.join(".tmp").join("test-evidence").join("2026-10-23-批次15").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_refuses_when_log_files_do_not_match_gate_rows() {
        let root = seeded("short-logs");
        std::fs::remove_file(root.join("target/verify/logs/3-step.txt")).unwrap();
        let repo = repo_at(&root);
        assert_eq!(archive(&repo, &["2026-10-23-批次15".to_string()]), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_refuses_an_incomplete_package() {
        let zip = format!("{PACKAGE}.zip");
        for (i, gone) in ["crabpad.exe", "assets.manifest.json", zip.as_str()].iter().enumerate() {
            let root = seeded(&format!("no-pkg-{i}"));
            let file = if i == 2 { root.join("target/release").join(gone) }
                else { root.join("target/dist-app").join(PACKAGE).join(gone) };
            std::fs::remove_file(file).unwrap_or_else(|e| panic!("缺 {gone} 这轮没能构造：{e}"));
            let repo = repo_at(&root);
            assert_eq!(archive(&repo, &["2026-10-23-批次15".to_string()]), 1, "缺 {gone} 必须拒");
            assert!(!root.join(".tmp").join("test-evidence").join("2026-10-23-批次15").exists(), "判据 ③ 必须在任何写入之前拒：缺 {gone} 却留了半份批次目录");
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn archive_refuses_to_overwrite_existing_evidence() {
        let root = seeded("twice");
        let repo = repo_at(&root);
        let label = "2026-10-23-批次15".to_string();
        assert_eq!(archive(&repo, &[label.clone()]), 0);
        assert_eq!(archive(&repo, &[label]), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_flags_a_package_that_differs_from_the_tested_binary() {
        let root = seeded("drift");
        std::fs::write(root.join("target/dist-app").join(PACKAGE).join("crabpad.exe"), b"OTHER-BYTES").unwrap();
        let repo = repo_at(&root);
        assert_eq!(archive(&repo, &["2026-10-23-批次15".to_string()]), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn batch_labels_cannot_escape_the_evidence_dir() {
        for bad in ["..", "../../elsewhere", "a/b", "a\\b", "C:x", "", ".", "  ", "*"] {
            assert!(!label_safe(bad.trim()), "标签 {bad:?} 不该被接受");
        }
        assert!(label_safe("2026-10-23-批次15"));
        assert!(label_safe("batch-15_r2"));
    }

    #[test]
    fn gate_rows_count_only_conclusions_not_notes() {
        let v = "# CrabPad verify verdict\napplication: X\n\n01 甲 PASS    12 ms  logs/1-a.txt\n02 乙 FAIL  2000 ms  logs/2-b.txt\n   detail: 03 丙 PASS 1 ms logs/3-c.txt\nverdict: FAIL  gates=2 passed=1 failed=1 skipped=0\n";
        let rows = gate_rows(v);
        assert_eq!(rows.len(), 2);
        assert_eq!(gate_status(rows[0]), Some("PASS"));
        assert_eq!(gate_status(rows[1]), Some("FAIL"));
        assert_eq!(gate_rows("nothing here").len(), 0);
        assert!(gate_rows("PASS  old-prefix  exit=0\n").is_empty(), "旧前缀行不是 SDK 结论表的格式");
    }

    #[test]
    fn bytes_equal_detects_length_and_content_drift() {
        let root = scratch("cmp");
        let a = root.join("a.bin");
        let b = root.join("b.bin");
        std::fs::write(&a, [7u8; 200_000]).unwrap();
        std::fs::write(&b, [7u8; 200_000]).unwrap();
        assert!(bytes_equal(&a, &b).unwrap());
        std::fs::write(&b, [7u8; 199_999]).unwrap();
        assert!(!bytes_equal(&a, &b).unwrap(), "只差一个尾字节也必须判不相同");
        std::fs::write(&b, [7u8; 200_000]).unwrap();
        let mut same = std::fs::read(&a).unwrap();
        same[199_999] = 8;
        std::fs::write(&b, &same).unwrap();
        assert!(!bytes_equal(&a, &b).unwrap());
        assert!(bytes_equal(&a, &root.join("不存在.bin")).is_err(), "读不到≠不相同：归因要说「读失败」");
        let _ = std::fs::remove_dir_all(&root);
    }
}
