//! 归档本轮 verify 原始日志、结论与打包对账；缺件、账目不配平或覆写均拒绝。
//! 证据移出 target，红轮也留底但明确标注，不冒充全绿。

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use super::assets::sha256_file;
use super::{fail, walk_files, Repo};

struct Src {
    verify: PathBuf,
    release_exe: PathBuf,
    pkg_dir: PathBuf,
    pkg_zip: PathBuf,
}

impl Src {
    fn of(repo: &Repo) -> Src {
        let dist = repo.target.join("dist-app");
        Src {
            verify: repo.target.join("verify"),
            release_exe: repo.target.join("release").join("crabpad.exe"),
            pkg_dir: dist.join("crabpad-vline"),
            pkg_zip: dist.join("crabpad-vline.zip"),
        }
    }
}

pub fn archive(repo: &Repo, args: &[String]) -> i32 {
    let Some(label) = args.first().map(|s| s.trim()) else {
        return fail("✗ archive-evidence 需要批次标签：crabpad-tools archive-evidence <YYYY-MM-DD-批次N>");
    };
    if !label_safe(label) {
        return fail(format!("✗ 批次标签不可用 {label:?}——只许字母数字与 . _ -，且不得含路径分隔（防写到目录外）"));
    }
    let src = Src::of(repo);
    let dest = repo.root.join(".tmp").join("test-evidence").join(label);
    let verdict_path = src.verify.join("verdict.txt");
    let verdict = match super::read_lenient(&verdict_path) {
        Ok(v) => v,
        Err(e) => {
            return fail(format!(
                "✗ 读不到结论表 {}（{e}）——先跑 node packages/crabpad-sdk/crabpad/check/verify.cjs：证据只能来自真跑过的一轮",
                verdict_path.display()
            ))
        }
    };
    let gates = gate_lines(&verdict);
    if gates.is_empty() {
        return fail(format!("✗ 结论表里没有一行闸门结论（PASS/FAIL 前缀）：{}", verdict_path.display()));
    }
    let log_dir = src.verify.join("logs");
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
             归档出来的批次目录会缺归因行；先修 verify.cjs 的留底接线再重跑",
            log_dir.display(), n = gates.len(), m = logs.len()
        ));
    }
    let mut missing_pkg: Vec<String> = Vec::new();
    for name in ["crabpad.exe", "assets.manifest.json"] {
        if !src.pkg_dir.join(name).is_file() { missing_pkg.push(name.to_string()); }
    }
    if !src.pkg_zip.is_file() {
        missing_pkg.push("crabpad-vline.zip（在 dist-app 目录下，与 crabpad-vline\\ 同级）".to_string());
    }
    if !missing_pkg.is_empty() {
        return fail(format!(
            "✗ 打包件不齐（{}）：{} 与 {}——收口三件套少一件就不是「已收口」，先跑 packages/crabpad-sdk/crabpad/package/package-app.cjs",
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
    let red = gates.iter().filter(|l| l.starts_with("FAIL ")).count();
    println!(
        "archive-evidence: 本轮 {} 道闸 / 通过 {} / 失败 {}{}",
        gates.len(), gates.len() - red, red,
        if red > 0 { " ← 含红，引用本目录时须带上失败项" } else { "" }
    );
    println!("archive-evidence: 该目录在 .gitignore 的 .tmp 之下（本地留底；不随仓库分发）");
    0
}

fn gate_lines(verdict: &str) -> Vec<&str> {
    verdict.lines().filter(|l| l.starts_with("PASS ") || l.starts_with("FAIL ")).collect()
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
    let (man_hex, man_size) = sha256_file(&manifest).map_err(|e| format!("读资产清单失败：{e}"))?;
    let same = bytes_equal(&src.release_exe, &pkg_exe);
    match &same {
        Ok(true) => {}
        Ok(false) => rows.push("  ✗ 打包 exe 与 target/release/crabpad.exe 不相同——「验的是 A、发的是 B」".to_string()),
        Err(e) => rows.push(format!("  ✗ 逐字节比对失败：{e}")),
    }
    Ok(format!(
        "crabpad.exe            sha256={rel_hex} size={rel_size}\n\
         crabpad-vline/crabpad.exe sha256={exe_hex} size={exe_size} 与 release 逐字节相同={}\n\
         crabpad-vline.zip      sha256={zip_hex} size={zip_size}\n\
         assets.manifest.json   sha256={man_hex} size={man_size}\n",
        same.map(|b| if b { "true" } else { "false" }).unwrap_or("读失败")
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
            appshell: root.join(super::super::DISPATCH_SOURCE), ui_src: root.join("ui").join("src"), ledger: root.join("docs").join("ledger.md"),
        }
    }

    fn seeded(tag: &str) -> PathBuf {
        let root = scratch(tag);
        let verify = root.join("target").join("verify");
        let logs = verify.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::create_dir_all(root.join("target/release")).unwrap();
        std::fs::create_dir_all(root.join("target").join("dist-app").join("crabpad-vline")).unwrap();
        std::fs::write(
            verify.join("verdict.txt"),
            "verify: repo=X exe=有 tools_exe=有\nPASS  check-bridge 桥通道  exit=0  0.4s\nPASS  check-app 整壳装载  exit=0  0.6s\nFAIL  shot-ui 组件场景表  exit=1  2.0s\n     | shot-ui: failed=[about]\n总计: 3 项 / 通过 2 / 失败 1\n",
        ).unwrap();
        for n in 1..=3 {
            std::fs::write(logs.join(format!("{n}-step.txt")), format!("raw output {n}\n")).unwrap();
        }
        std::fs::write(root.join("target/release/crabpad.exe"), b"IDENTICAL-BYTES").unwrap();
        std::fs::write(root.join("target").join("dist-app").join("crabpad-vline").join("crabpad.exe"), b"IDENTICAL-BYTES").unwrap();
        std::fs::write(root.join("target").join("dist-app").join("crabpad-vline").join("assets.manifest.json"), b"{\"files\":[]}").unwrap();
        std::fs::write(root.join("target").join("dist-app").join("crabpad-vline.zip"), b"ZIP").unwrap();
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
        let sums = std::fs::read_to_string(dest.join("checksums.txt")).unwrap();
        assert!(sums.contains("logs/1-step.txt"), "{sums}");
        assert!(names.contains(&"checksums.txt".to_string()), "{names:?}");
        assert!(!sums.contains("checksums.txt"), "{sums}");
        assert_eq!(sums.lines().count() + 1, names.len(), "{sums}\n{names:?}");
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
        for (i, gone) in ["crabpad.exe", "assets.manifest.json", "crabpad-vline.zip"].iter().enumerate() {
            let root = seeded(&format!("no-pkg-{i}"));
            let in_dir = root.join("target").join("dist-app").join("crabpad-vline").join(gone);
            std::fs::remove_file(if in_dir.exists() { in_dir } else { root.join("target").join("dist-app").join(gone) })
                .unwrap_or_else(|e| panic!("缺 {gone} 这轮没能构造：{e}"));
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
        std::fs::write(root.join("target").join("dist-app").join("crabpad-vline").join("crabpad.exe"), b"OTHER-BYTES").unwrap();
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
        let v = "verify: repo=X exe=有\nPASS  a  exit=0\nFAIL  b  exit=1\n     | 归因行\n总计: 2 项\n";
        assert_eq!(gate_lines(v).len(), 2);
        assert_eq!(gate_lines("nothing here").len(), 0);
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
