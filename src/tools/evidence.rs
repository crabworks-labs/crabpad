//! 第十五批 E：批次测试证据归档（用户诉求「单元测试我希望单独存档」的落点）。
//!
//! **为什么要有这一步**：全部运行期证据都落在 `target/`，而 `build-all.ps1` 的 ⓪ 步
//! 每次编译前把 `target/` 整体清空（第十二批定下的规矩，防陈旧 BMP/PNG 与上一代
//! dist-app 骗过目检）。规矩的另一面是「收口那一轮的证据跟着产物一起没了」——
//! 于是「本轮 32 帧 fails=0」只剩一句口头结论，既不能复盘，也不能对账。
//! 本模式把那批一次性产物搬到 `.tmp/test-evidence/<批次>/`（在 `target/` 之外、
//! 在 `.gitignore` 的 `.tmp` 之下：本地留底，不随仓库分发；2026-11-19 起文档树
//! 不再保存批次证据，需要长期留证由人决定搬出）。
//!
//! **三条 fail-closed 判据**（缺件不能是静默绿，A.26/A.27 同一口径）：
//! ① 没有 `target/verify/verdict.txt` ⇒ 拒绝归档。证据必须来自**这一轮**真跑过的闸门，
//!    不能从记忆里的「上次全绿」拼出来。
//! ② `verdict.txt` 里的闸门行数 ≠ `logs/` 里的留底文件数 ⇒ 拒绝。这条锁的是
//!    `verify.cjs` 的 tee 接线本身：只写结论表不写日志（或反过来）都会在这里塌，
//!    而不是等半年后发现批次目录里缺了归因行。
//! ③ 打包件缺失 ⇒ 拒绝。收口三件套（exe / zip / 资产清单）少一件就不是「已收口」。
//! ④ 目标批次目录已存在且非空 ⇒ 拒绝（证据不可覆写；要重跑就换标签）。
//!
//! **本 agent 沙箱里的跑法**（环境事实，不是本模式的缺陷）：新构建的 exe 对部分目录
//! 没有写权限 ⇒ 直跑若在拷贝阶段逐条打「拒绝访问 (os error 5)」并以 `exit=1`
//! 收口（拒绝是对的，别为了跑通改成静默）。要留底就跑进一个临时根：`.tmp/evroot/`
//! 放一份 `Cargo.toml` 与 `.tmp/` 真目录，`target/` 用目录 junction 指回仓库 `target/`，
//! 加 `--root .tmp/evroot` 跑一次，产物已落在 `.tmp/test-evidence/<批次>/`
//!（清单记相对路径，搬动不改哈希，按 `checksums.txt` 逐文件复核）。
//!
//! 零新增依赖：哈希与文件遍历复用 [`super::assets::sha256_file`] 与 [`super::walk_files`]。

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use super::assets::sha256_file;
use super::{fail, walk_files, Repo};

/// 一次归档所需的全部输入路径（拆出来便于测试用临时根）。
struct Src {
    verify: PathBuf,
    release_exe: PathBuf,
    /// `target/dist-app/crabpad-vline/`——目录包
    pkg_dir: PathBuf,
    /// `target/dist-app/crabpad-vline.zip`——zip 是目录的**同级**产物
    /// （package-app.ps1 的落点口径，别把它当目录内文件找，找不到就是一条假红）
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
        return fail(format!(
            "✗ 批次标签不可用 {label:?}——只许字母数字与 . _ -，且不得含路径分隔（防写到目录外）"
        ));
    }
    let src = Src::of(repo);
    let dest = repo.root.join(".tmp").join("test-evidence").join(label);

    let verdict_path = src.verify.join("verdict.txt");
    let verdict = match super::read_lenient(&verdict_path) {
        Ok(v) => v,
        Err(e) => {
            return fail(format!(
                "✗ 读不到结论表 {}（{e}）——先跑 node tools/verify.cjs：证据只能来自真跑过的一轮",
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
            log_dir.display(),
            n = gates.len(),
            m = logs.len()
        ));
    }
    let mut missing_pkg: Vec<String> = Vec::new();
    for name in ["crabpad.exe", "assets.manifest.json"] {
        if !src.pkg_dir.join(name).is_file() {
            missing_pkg.push(name.to_string());
        }
    }
    if !src.pkg_zip.is_file() {
        missing_pkg.push("crabpad-vline.zip（在 dist-app 目录下，与 crabpad-vline\\ 同级）".to_string());
    }
    if !missing_pkg.is_empty() {
        return fail(format!(
            "✗ 打包件不齐（{}）：{} 与 {}——收口三件套少一件就不是「已收口」，先跑 tools/package-app.ps1",
            missing_pkg.join(", "),
            src.pkg_dir.display(),
            src.pkg_zip.display()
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
        for r in &rows {
            println!("{r}");
        }
        return fail(format!(
            "✗ archive-evidence: 归档不完整（{} 处问题）——{} 已写入的文件不要当本轮证据引用",
            rows.len(),
            dest.display()
        ));
    }

    // 清单本身最后写：它哈希的是「这一批除了自己以外的全部文件」。
    let mut manifest = String::new();
    for file in walk_files(&dest).unwrap_or_default() {
        let rel = file.strip_prefix(&dest).unwrap_or(Path::new(""));
        let (hex, size) = match sha256_file(&file) {
            Ok(v) => v,
            Err(e) => {
                return fail(format!("✗ archive-evidence: 算哈希失败 {rel:?}：{e}"))
            }
        };
        // 正斜杠：清单要能被 grep/对比工具跨平台读，反斜杠在 shell 里还得转义
        manifest.push_str(&format!("{hex}  {size}  {}\n", rel.display().to_string().replace('\\', "/")));
    }
    if let Err(e) = std::fs::write(dest.join("checksums.txt"), manifest) {
        return fail(format!("✗ archive-evidence: 写 checksums.txt 失败：{e}"));
    }
    // 三个数各管一件事：只印「留底 N 个」会把「搬了多少文件」说成「有多少闸门日志」，
    // 而判据 ② 对账的正是后者——数字与口径必须同名，否则读数的人会拿总数当闸数。
    let total = walk_files(&dest).map(|v| v.len()).unwrap_or(copied + 1);
    println!(
        "archive-evidence: {}（{} 个文件 = 本轮 verify 留底 {} 份 + 闸门日志 {} 份 + package.txt + checksums.txt）",
        dest.display(),
        total,
        copied,
        logs.len()
    );
    // 含红的轮次也照归档（「说不清的红」正是没归档造成的），但必须在结论里点名：
    // 不能让人把一份带 FAIL 的批次目录当「全绿」引用。
    let red = gates.iter().filter(|l| l.starts_with("FAIL ")).count();
    println!(
        "archive-evidence: 本轮 {} 道闸 / 通过 {} / 失败 {}{}",
        gates.len(),
        gates.len() - red,
        red,
        if red > 0 { " ← 含红，引用本目录时须带上失败项" } else { "" }
    );
    println!("archive-evidence: 该目录在 .gitignore 的 docs 之下（本地留底；要进版本库请 git add -f）");
    0
}

/// 结论表里的闸门行（`PASS `/`FAIL ` 前缀）——行数就是本轮跑了几道闸。
/// `verify.cjs` 的归因行以 `     | ` 起头、首行是 `verify: repo=…`、末行是 `总计:`，
/// 三者都不该计入，否则与 `logs/` 的文件数恒差几行。
fn gate_lines(verdict: &str) -> Vec<&str> {
    verdict
        .lines()
        .filter(|l| l.starts_with("PASS ") || l.starts_with("FAIL "))
        .collect()
}

/// 标签只许做目录名：挡掉 `..`、路径分隔与前导点目录（否则会写到 test-evidence 外面）。
fn label_safe(label: &str) -> bool {
    if label.is_empty() || label == "." || label == ".." {
        return false;
    }
    if label.chars().any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return false;
    }
    Path::new(label)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("建目录 {}: {e}", dir.display()))?;
    }
    std::fs::copy(from, to).map_err(|e| format!("{}→{}: {e}", from.display(), to.display()))?;
    Ok(())
}

/// 收口对账三行：打包 exe 与 release exe 是否逐字节相同、两者的哈希、zip 的哈希。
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

/// 流式逐字节比对（16MB 量级，两份一起读进内存再比会白占 32MB）。
fn bytes_equal(a: &Path, b: &Path) -> Result<bool, String> {
    let mut fa = std::fs::File::open(a).map_err(|e| format!("{}: {e}", a.display()))?;
    let mut fb = std::fs::File::open(b).map_err(|e| format!("{}: {e}", b.display()))?;
    let (mut ba, mut bb) = ([0u8; 64 * 1024], [0u8; 64 * 1024]);
    loop {
        let na = read_full(&mut fa, &mut ba)?;
        let nb = read_full(&mut fb, &mut bb)?;
        if na != nb {
            return Ok(false);
        }
        if na == 0 {
            return Ok(true);
        }
        if ba[..na] != bb[..nb] {
            return Ok(false);
        }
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

    /// 一次性临时根（TEMP/TMP 由跑测试的约定指到仓库内 target/tmp——新构建的测试
    /// 进程对 `%LOCALAPPDATA%` 无写权限，见 AGENTS「构建缓存注意」）。
    fn scratch(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("crabpad-evidence-{tag}"));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn repo_at(root: &Path) -> Repo {
        Repo {
            root: root.to_path_buf(),
            target: root.join("target"),
            bundles: root.join("target").join("bundles"),
            appshell: root.join("src").join("appshell.rs"),
            ui_src: root.join("ui").join("src"),
            ledger: root.join("docs").join("ledger.md"),
        }
    }

    /// 造一轮「全绿且账目对得上」的最小现场：3 条闸门结论 + 3 个日志 + 打包三件套。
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
        )
        .unwrap();
        for n in 1..=3 {
            std::fs::write(logs.join(format!("{n}-step.txt")), format!("raw output {n}\n")).unwrap();
        }
        std::fs::write(root.join("target/release/crabpad.exe"), b"IDENTICAL-BYTES").unwrap();
        std::fs::write(root.join("target").join("dist-app").join("crabpad-vline").join("crabpad.exe"), b"IDENTICAL-BYTES").unwrap();
        std::fs::write(root.join("target").join("dist-app").join("crabpad-vline").join("assets.manifest.json"), b"{\"files\":[]}").unwrap();
        // zip 落在目录**同级**——与 package-app.ps1 的真实布局一致（fixture 摆错位置，
        // 判据 ③ 会对着一个从不存在的路径「通过」，那条闸等于没装）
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
        // 整棵树搬过来：日志、结论表、截图目录都在
        assert!(names.contains(&"verdict.txt".to_string()), "{names:?}");
        assert!(names.contains(&"logs/1-step.txt".to_string()), "{names:?}");
        assert!(names.contains(&"package.txt".to_string()), "{names:?}");
        let pkg = std::fs::read_to_string(dest.join("package.txt")).unwrap();
        assert!(pkg.contains("逐字节相同=true"), "{pkg}");
        let sums = std::fs::read_to_string(dest.join("checksums.txt")).unwrap();
        // 清单用正斜杠（跨平台可 grep），且每条判据文件都在场
        assert!(sums.contains("logs/1-step.txt"), "{sums}");
        assert!(names.contains(&"checksums.txt".to_string()), "{names:?}");
        // checksums.txt 不列自己：写它之后没人再改，列了就是循环引用
        assert!(!sums.contains("checksums.txt"), "{sums}");
        assert_eq!(sums.lines().count() + 1, names.len(), "{sums}\n{names:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_refuses_a_missing_verdict_table() {
        // 判据 ①：没跑过闸门就没有证据可言
        let root = scratch("no-verdict");
        let repo = repo_at(&root);
        assert_eq!(archive(&repo, &["2026-10-23-批次15".to_string()]), 1);
        assert!(!root.join(".tmp").join("test-evidence").join("2026-10-23-批次15").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_refuses_when_log_files_do_not_match_gate_rows() {
        // 判据 ②：锁 verify.cjs 的 tee 接线——少写一份日志＝批次目录缺归因行
        let root = seeded("short-logs");
        std::fs::remove_file(root.join("target/verify/logs/3-step.txt")).unwrap();
        let repo = repo_at(&root);
        assert_eq!(archive(&repo, &["2026-10-23-批次15".to_string()]), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_refuses_an_incomplete_package() {
        // 判据 ③：打包件不齐就不是「已收口」（第十二批「缺了就跳过」的同族缺陷）。
        // 三件套逐个缺一次——`remove_file` 的 unwrap 同时证明 fixture 摆的位置
        // 与 `Src::of` 找的位置是同一个（摆错了这里先炸，而不是让闸门空过）。
        for (i, gone) in ["crabpad.exe", "assets.manifest.json", "crabpad-vline.zip"].iter().enumerate() {
            let root = seeded(&format!("no-pkg-{i}"));
            let in_dir = root.join("target").join("dist-app").join("crabpad-vline").join(gone);
            std::fs::remove_file(if in_dir.exists() { in_dir } else { root.join("target").join("dist-app").join(gone) })
                .unwrap_or_else(|e| panic!("缺 {gone} 这轮没能构造：{e}"));
            let repo = repo_at(&root);
            assert_eq!(archive(&repo, &["2026-10-23-批次15".to_string()]), 1, "缺 {gone} 必须拒");
            assert!(
                !root.join(".tmp").join("test-evidence").join("2026-10-23-批次15").exists(),
                "判据 ③ 必须在任何写入之前拒：缺 {gone} 却留了半份批次目录"
            );
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn archive_refuses_to_overwrite_existing_evidence() {
        // 判据 ④：证据不可覆写
        let root = seeded("twice");
        let repo = repo_at(&root);
        let label = "2026-10-23-批次15".to_string();
        assert_eq!(archive(&repo, &[label.clone()]), 0);
        assert_eq!(archive(&repo, &[label]), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn archive_flags_a_package_that_differs_from_the_tested_binary() {
        // 「验的是 A、发的是 B」是收口最贵的一种错，必须红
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
        // 首行的 `verify: repo=…` 与 `总计:` 行不能进闸门账目，否则与 logs/ 恒差两行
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
