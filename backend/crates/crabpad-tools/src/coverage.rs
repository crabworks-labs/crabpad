//! 桥命令、可达性、台账和 CSS 注册对账。
//! 保留旧归档的 degraded / broken / typo 与读取失败归因；新派发面按真实函数头提取。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::{fail, read_lenient, walk_files, Repo};

const EXPECT_OLD: usize = 75;
const EXPECT_NEW: usize = 81;

#[derive(Clone, Copy, PartialEq)]
enum Stop {
    AnyFn,
    FnIndent4,
}

fn is_blank(c: char) -> bool {
    c == ' ' || c == '\t' || c == '\r' || c == '\n' || c.is_whitespace()
}

fn region(lines: &[String], start_needle: &str, stop: Stop) -> Vec<String> {
    let mut out = Vec::new();
    let mut on = false;
    for ln in lines {
        if !on {
            if ln.contains(start_needle) && matches_fn_head(ln, Stop::AnyFn) {
                on = true;
            }
            continue;
        }
        if matches_fn_head(ln, stop) {
            break;
        }
        out.push(ln.clone());
    }
    out
}

fn matches_fn_head(ln: &str, stop: Stop) -> bool {
    let blanks = ln.chars().take_while(|c| is_blank(*c)).count();
    if matches!(stop, Stop::FnIndent4) && blanks > 4 {
        return false;
    }
    let rest = ln.trim_start();
    if rest.starts_with("fn ") || rest.starts_with("pub fn ") {
        return true;
    }
    let Some(rest) = rest.strip_prefix("pub(") else { return false };
    let Some((scope, head)) = rest.split_once(") ") else { return false };
    let scope = scope.trim();
    let valid = matches!(scope, "crate" | "super" | "self")
        || scope.strip_prefix("in ").is_some_and(|path| {
            !path.is_empty() && path.split("::").all(|part| {
                !part.is_empty() && part.chars().all(ident_char)
            })
        });
    valid && head.starts_with("fn ")
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphabetic() || c.is_ascii_digit() || c == '_'
}

fn top_arm_names(lines: &[String]) -> Vec<String> {
    let mut indent = None::<usize>;
    for ln in lines {
        if let Some(n) = ready_arm_indent(ln) {
            indent = Some(n);
            break;
        }
    }
    let Some(indent) = indent else { return Vec::new() };
    let mut got: Vec<String> = Vec::new();
    for ln in lines {
        let Some(names) = arm_names(ln, indent) else { continue };
        for n in names {
            if !got.iter().any(|x| *x == n) {
                got.push(n);
            }
        }
    }
    got
}

fn ready_arm_indent(ln: &str) -> Option<usize> {
    let n = ln.chars().take_while(|c| *c == ' ').count();
    if n == 0 || !ln[n..].starts_with("\"ready\"") {
        return None;
    }
    let rest = &ln[n + "\"ready\"".len()..];
    let trimmed = rest.trim_start_matches([' ', '\t']);
    if trimmed.starts_with("=>") {
        Some(n)
    } else {
        None
    }
}

/// 只取顶层 => 左侧的名字；分组臂收全，臂内载荷不算命令。
fn arm_names(ln: &str, indent: usize) -> Option<Vec<String>> {
    let chars: Vec<char> = ln.chars().collect();
    let mut i = 0usize;
    while i < chars.len() && chars[i] == ' ' {
        i += 1;
    }
    if i != indent {
        return None;
    }
    let mut names = Vec::new();
    loop {
        if chars.get(i) != Some(&'"') {
            return None;
        }
        i += 1;
        let start = i;
        match chars.get(i) {
            Some(c) if c.is_ascii_alphabetic() => {}
            _ => return None,
        }
        i += 1;
        while i < chars.len() && ident_char(chars[i]) {
            i += 1;
        }
        if chars.get(i) != Some(&'"') {
            return None;
        }
        i += 1;
        names.push(chars[start..i - 1].iter().collect::<String>());
        let mut j = i;
        while j < chars.len() && (chars[j] == ' ' || chars[j] == '\t') {
            j += 1;
        }
        if chars.get(j) == Some(&'|') {
            i = j + 1;
            while i < chars.len() && (chars[i] == ' ' || chars[i] == '\t') {
                i += 1;
            }
            continue;
        }
        if chars[j..].starts_with(&['=', '>'][..]) {
            return Some(names);
        }
        return None;
    }
}

fn send_name(cmd: &str) -> String {
    let mut ch = cmd.chars();
    let first = ch.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    format!("send{first}{}", ch.as_str())
}

fn has_word(hay: &str, needle: &str) -> bool {
    let hc: Vec<char> = hay.chars().collect();
    let nc: Vec<char> = needle.chars().collect();
    if nc.is_empty() || hc.len() < nc.len() {
        return false;
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    for s in 0..=(hc.len() - nc.len()) {
        if hc[s..s + nc.len()] != nc[..] {
            continue;
        }
        let before_ok = s == 0 || !word(hc[s - 1]);
        let after_ok = s + nc.len() == hc.len() || !word(hc[s + nc.len()]);
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

fn ui_files_with(ui_src: &Path, text: &str) -> Vec<String> {
    let mut hits = Vec::new();
    let files = match walk_files(ui_src) {
        Ok(v) => v,
        Err(_) => return hits,
    };
    for p in files {
        let ext = p.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
        if ext != "ts" && ext != "vue" {
            continue;
        }
        match read_lenient(&p) {
            Ok(src) => {
                if has_word(&src, text) {
                    hits.push(relative_posix(ui_src, &p));
                }
            }
            Err(_) => continue,
        }
    }
    hits.sort();
    hits
}

fn relative_posix(base: &Path, p: &Path) -> String {
    let b: Vec<_> = base.components().collect();
    let c: Vec<_> = p.components().collect();
    let mut i = 0;
    while i < b.len() && i < c.len() && b[i] == c[i] {
        i += 1;
    }
    c[i..]
        .iter()
        .map(|x| x.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/")
}

fn implemented_commands(appshell: &Path, note: &mut Vec<String>) -> Vec<String> {
    let src = match read_lenient(appshell) {
        Ok(s) => s,
        Err(e) => {
            note.push(format!("✗ 读不到新架构派发面 {appshell:?}: {e}"));
            return Vec::new();
        }
    };
    let lines: Vec<String> = src.lines().map(|l| l.to_string()).collect();
    let commands = top_arm_names(&region(&lines, "fn bridge_command", Stop::FnIndent4));
    if commands.is_empty() {
        note.push(format!("✗ 新架构派发面 {appshell:?} 提取口径失效：期望 bridge_command 顶层命令臂，实得 0 条"));
    }
    commands
}

fn old_bridge_candidates(repo: &Repo, explicit: Option<&str>) -> Vec<PathBuf> {
    let cand = match explicit {
        Some(s) if !s.trim().is_empty() => PathBuf::from(s.trim()),
        _ => return vec![repo.root.join("src").join("bridge.rs")],
    };
    if cand.is_dir() {
        return vec![cand.join("src").join("bridge.rs"), cand.join("bridge.rs")];
    }
    vec![cand]
}

fn explicit_old_bridge(explicit_arg: Option<&str>) -> bool {
    explicit_arg.map(|s| !s.trim().is_empty()).unwrap_or(false)
        || std::env::var("CRABPAD_OLD_BRIDGE").map(|v| !v.trim().is_empty()).unwrap_or(false)
}

fn old_bridge_env() -> Option<String> {
    std::env::var("CRABPAD_OLD_BRIDGE").ok().filter(|v| !v.trim().is_empty())
}

fn resolve_old_bridge(cands: &[PathBuf]) -> PathBuf {
    resolve_candidate(cands, "fn parse_inbound")
}

fn resolve_candidate(cands: &[PathBuf], marker: &str) -> PathBuf {
    for p in cands {
        if p.exists() && read_lenient(p).map(|s| s.contains(marker)).unwrap_or(false) {
            return p.clone();
        }
    }
    for p in cands {
        if p.exists() {
            return p.clone();
        }
    }
    cands.first().cloned().unwrap_or_default()
}

struct OldDenominator {
    cmds: Vec<String>,
    read_error: Option<String>,
    path: PathBuf,
}

fn old_commands(path: &Path) -> OldDenominator {
    let mut read_error = None;
    let mut cmds = Vec::new();
    if path.exists() {
        match read_lenient(path) {
            Ok(src) => {
                let lines: Vec<String> = src.lines().map(|l| l.to_string()).collect();
                cmds = top_arm_names(&region(&lines, "fn parse_inbound", Stop::AnyFn));
            }
            Err(e) => read_error = Some(e.to_string()),
        }
    }
    OldDenominator { cmds, read_error, path: path.to_path_buf() }
}

const DOMAINS: &[(&str, &[&str])] = &[
    ("窗口/生命周期", &["ready", "windowMin", "windowMax", "windowClose", "windowDrag", "reload"]),
    ("文件", &["fileOpen", "fileSave", "fileSaveAs", "fileReopen", "fileReinterpret", "fileClose"]),
    ("编辑/大文件", &["readLines", "writeSlice", "readImage", "imagePaste", "searchFile", "searchFileExtract"]),
    ("查找替换", &["searchInFiles", "replaceInFiles", "searchCancel"]),
    ("设置/会话", &[
        "settingsGet", "settingsPut", "sessionSave", "sessionLoad", "backupSave", "backupRead", "backupClear",
    ]),
    ("工作区", &["workspaceList", "workspaceOpen", "workspaceEntries", "cacheInfo"]),
    ("插件", &["pluginList", "pluginSetEnabled", "pluginUninstall"]),
    ("格式化", &["formatTextReq"]),
    ("会议", &[
        "meetingStart", "meetingPause", "meetingResume", "meetingStop", "meetingCancel", "meetingStatus",
        "meetingNotes", "meetingRecordOn", "meetingRecordOff", "meetingSummarize", "meetingList", "meetingOpen",
        "meetingSearch", "meetingDelete", "meetingRecoveryStatus", "meetingRecover", "meetingArchive",
        "meetingReveal", "meetingAudioMerge", "meetingSettingsGet", "meetingSettingsSet", "meetingProfilesGet",
        "meetingProfileSave", "meetingProfileDelete", "meetingTranslateSeg", "meetingRetrySeg",
        "meetingUpdateTranscript", "meetingStorageMigrate", "meetingExportDocx",
    ]),
    ("会议草稿族", &[
        "meetingCreateDraft", "meetingStartDraft", "meetingUpdateParticipants", "meetingRename", "meetingModeOn", "meetingModeOff",
    ]),
];

pub fn bridge(repo: &Repo, args: &[String]) -> i32 {
    let root = args
        .first()
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            let p = PathBuf::from(s);
            if p.is_absolute() { p } else { std::env::current_dir().unwrap_or_default().join(p) }
        })
        .unwrap_or_else(|| repo.root.clone());
    let root = crabpad_host::paths::normalize_repo_root(root);
    let old_path = root.join("src").join("bridge.rs");
    let mut old: Vec<String> = Vec::new();
    if old_path.exists() {
        match read_lenient(&old_path) {
            Ok(src) => {
                let lines: Vec<String> = src.lines().map(|l| l.to_string()).collect();
                old = top_arm_names(&region(&lines, "fn parse_inbound", Stop::AnyFn));
            }
            Err(e) => println!("读不到 {}: {e}", old_path.display()),
        }
    } else {
        println!("⚠ 旧宿主 bridge.rs 不在工作树（{}），本次只统计新架构命令面", old_path.display());
    }

    let mut notes = Vec::new();
    let new_lines = implemented_commands(&root.join(super::DISPATCH_SOURCE), &mut notes);
    if !notes.is_empty() {
        for note in notes { println!("{note}"); }
        return 1;
    }
    if !old.is_empty() {
        println!("老架构入站命令（bridge.rs parse_inbound）: {}", old.len());
    }
    println!("新架构已分派（{} bridge_command）: {}", super::DISPATCH_SOURCE, new_lines.len());

    let done: Vec<&String> = old.iter().filter(|c| new_lines.contains(c)).collect();
    let missing: Vec<&String> = old.iter().filter(|c| !new_lines.contains(c)).collect();
    let extra: Vec<&String> = new_lines.iter().filter(|c| !old.contains(c)).collect();
    if !old.is_empty() {
        let pct = 100.0_f64 * done.len() as f64 / (old.len().max(1) as f64);
        println!("\n已实现 {} / {}  ({:.1}%)", done.len(), old.len(), pct);
        println!("未实现 {}", missing.len());
    }
    if !extra.is_empty() {
        let listed = extra.iter().map(|s| format!("'{}'", s)).collect::<Vec<_>>().join(", ");
        println!("新架构自有（老架构无，需逐一判是否对等）: [{listed}]");
    }

    println!("\n按域：");
    let mut claimed: BTreeSet<String> = BTreeSet::new();
    let base: Vec<String> = if old.is_empty() { new_lines.clone() } else { old.clone() };
    let in_base = |c: &str| base.iter().any(|b| b.as_str() == c);
    let in_new = |c: &str| new_lines.iter().any(|n| n.as_str() == c);
    for (dom, cmds) in DOMAINS {
        let hit: Vec<&str> = cmds.iter().copied().filter(|c| in_base(c)).collect();
        let ok_n = hit.iter().filter(|c| in_new(c)).count();
        for h in &hit { claimed.insert((*h).to_string()); }
        let flag = if !hit.is_empty() && ok_n == hit.len() { "✓" } else if hit.is_empty() { " " } else { "·" };
        let un = hit.iter().copied().filter(|c| !in_new(c)).collect::<Vec<_>>().join(" ");
        let tail = if ok_n != hit.len() { format!("  未实现: {un}") } else { String::new() };
        println!("  {flag} {dom:<12} {ok_n}/{}{tail}", hit.len());
    }
    let rest: Vec<&String> = missing.into_iter().filter(|c| !claimed.contains(*c)).collect();
    if !rest.is_empty() {
        println!("\n未归类未实现 {}: {}", rest.len(), rest.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" "));
    }
    0
}

pub fn reach(repo: &Repo, args: &[String]) -> i32 {
    let mut notes = Vec::new();
    let impl_cmds = implemented_commands(&repo.appshell, &mut notes);
    if let Some(n) = notes.first() {
        println!("{n}");
        return 1;
    }
    let explicit_arg = args.first().map(|s| s.as_str());
    let cands = old_bridge_candidates(repo, explicit_arg.or(old_bridge_env().as_deref()));
    let old_bridge = resolve_old_bridge(&cands);
    let OldDenominator { mut cmds, read_error, path } = old_commands(&old_bridge);

    let exists = path.exists();
    let explicit = explicit_old_bridge(explicit_arg);
    let degraded = cmds.is_empty() && !exists && !explicit;
    let broken = cmds.is_empty() && exists;
    let typo = cmds.is_empty() && !exists && explicit;
    if typo {
        println!("✗ 你显式指定的老架构路径不存在：{}", path.display());
        println!("  这不是「已归档到仓库外」的降级态（那是未指定路径时的仓库事实），而是本次传入的路径有误。");
        println!("  请核对第一个参数 / CRABPAD_OLD_BRIDGE 指向的是旧宿主 bridge.rs 或含 src/bridge.rs 的归档根目录后重跑；本次结果不可引用。");
        return 1;
    }
    if degraded {
        println!(
            "跳过：找不到老架构权威面 {}（融合后该文件已归档到仓库外，Git HEAD 可恢复；本次以新架构命令面为分母）",
            path.display()
        );
        cmds = impl_cmds.clone();
        cmds.sort();
    } else if broken {
        println!("✗ 老架构权威面 {} 存在，但从中提取不到任何入站命令：", path.display());
        if let Some(reason) = read_error {
            println!("  读取失败：{reason}");
            println!("  这多半不是旧宿主 bridge.rs（例如给的是目录名），也可能是权限/设备问题——先核对路径指向的对象。");
        }
        println!("  期望在 `fn parse_inbound` 区间内找到顶层命令臂（形如 \"cmdName\" => ...），实得 0 条。");
        println!("  这不是降级态而是缺陷——要么该文件不是旧宿主 bridge.rs，要么提取口径（top_arm_names）已失效。");
        println!("  请核对文件来源与口径后重跑，不要引用本次结果。");
        return 1;
    }
    println!();
    println!("== 桥命令 UI 可达性（机械事实）==");
    let old_label = if degraded { "不可用（bridge.rs 已归档，未校验）".to_string() } else { format!("{}", cmds.len()) };
    println!("老架构入站命令: {old_label}   新架构已分派: {}", impl_cmds.len());
    if !degraded && cmds.len() != EXPECT_OLD {
        println!("  ⚠ 老架构分母 {} ≠ 台账 {EXPECT_OLD}：提取口径或台账数字需核对（口径权威 = coverage-bridge）", cmds.len());
    }
    if !impl_cmds.is_empty() && impl_cmds.len() != EXPECT_NEW {
        println!("  ⚠ 新架构分母 {} ≠ 台账 {EXPECT_NEW}：先跑 coverage-bridge 核对，再同步台账与 EXPECT_NEW", impl_cmds.len());
    }
    println!();
    println!("{:<22}{:<8}{:<20}调用文件", "命令", "宿主臂", "前端发送函数");
    println!("{}", "-".repeat(96));
    for c in &cmds {
        let has_arm = impl_cmds.contains(c);
        let f = send_name(c);
        let files = ui_files_with(&repo.ui_src, &f);
        let callers: Vec<&String> = files.iter().filter(|f| !f.ends_with("bridge/client.ts")).collect();
        let note = if callers.is_empty() { "（无调用点）".to_string() } else { callers.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ") };
        let arm = if has_arm { "有" } else { "—" };
        println!("{c:<22}{arm:<8}{f:<20}{note}");
    }
    println!();
    println!("判定提示（工具不代答）：");
    println!("  1) 「有臂 + 有调用点」仍可能被前置门控挡住（例：FindPanel 只在");
    println!("     大文件标签上发 searchFile；而大文件标签需要宿主发 fileLarge）。");
    println!("  2) 本表只证「调用点写在哪个源文件」，**不证该文件在原生壳里真生效**：");
    println!("     bundle 是压缩产物、无模块路径标记，逐组件可达性须按 crabpad.js");
    println!("     的 import 面 + `ui/native/components/editor-shim.js` 与 `packages/crabpad-sdk/vue-native/runtime/host-shims.js` 的覆盖度另判。");
    println!("     （曾有一列「【桩】」按 `stubs/<Name>.vue` 是否存在来判不可达——该判据");
    println!("      已收缴：桩从未进过任何 bundle，见 packages/crabpad-sdk/crabpad/build/build-ui.cjs 注。）");
    if degraded {
        println!("  3) **本次为降级态**：命令清单取自新架构 bridge_command，故「宿主臂」一列");
        println!("     全为「有」属定义使然、不含信息；老架构分母与 EXPECT_OLD 比对已跳过。");
        println!("     要恢复老侧校验（不必把归档文件拷回工作树）：");
        println!("       git show HEAD:src/bridge.rs > <归档目录>/src/bridge.rs");
        println!("       target\\release\\crabpad-tools.exe coverage-reach <归档目录>   # 或 bridge.rs 文件本身");
        println!("       # 也可用环境变量：CRABPAD_OLD_BRIDGE=<归档目录|文件>");
    }
    0
}

fn enum_variants(bridge: Option<&Path>) -> (Vec<String>, Option<String>) {
    let Some(path) = bridge else { return (Vec::new(), None) };
    if !path.exists() { return (Vec::new(), None); }
    let src = match read_lenient(path) {
        Ok(s) => s,
        Err(e) => return (Vec::new(), Some(e.to_string())),
    };
    let lines: Vec<&str> = src.lines().collect();
    let Some(start) = lines.iter().position(|l| starts_pub_enum_inbound(l)) else { return (Vec::new(), None) };
    let mut got: Vec<String> = Vec::new();
    for l in lines[start + 1..].iter() {
        if l.starts_with('}') { break; }
        if let Some(name) = variant_at_indent4(l) {
            if !got.contains(&name) { got.push(name); }
        }
    }
    (got.into_iter().map(|v| send_name_upper_first_lower0(&v)).collect(), None)
}

fn send_name_upper_first_lower0(v: &str) -> String {
    let mut ch = v.chars();
    let first = ch.next().map(|c| c.to_lowercase().to_string()).unwrap_or_default();
    format!("{first}{}", ch.as_str())
}

fn starts_pub_enum_inbound(l: &str) -> bool {
    let rest = match l.strip_prefix("pub enum Inbound") { Some(r) => r, None => return false };
    !rest.chars().next().map(ident_char).unwrap_or(false)
}

fn variant_at_indent4(l: &str) -> Option<String> {
    let chars: Vec<char> = l.chars().collect();
    let mut i = 0;
    while i < chars.len() && is_blank(chars[i]) { i += 1; }
    if i != 4 { return None; }
    if !chars.get(i).map(|c| c.is_ascii_uppercase()).unwrap_or(false) { return None; }
    let start = i;
    i += 1;
    while i < chars.len() && ident_char(chars[i]) { i += 1; }
    Some(chars[start..i].iter().collect())
}

pub fn ledger_complete(repo: &Repo, args: &[String]) -> i32 {
    let explicit_arg = args.first().map(|s| s.as_str()).filter(|s| !s.trim().is_empty());
    let cands = old_bridge_candidates(repo, explicit_arg.or(old_bridge_env().as_deref()));
    let bridge = resolve_candidate(&cands, "enum Inbound");
    let explicit = explicit_old_bridge(explicit_arg);
    let expect = EXPECT_OLD;
    let (cmds, read_error) = enum_variants(Some(&bridge));
    if cmds.is_empty() {
        let exists = bridge.exists();
        if exists {
            println!("✗ 旧宿主 {} 存在，但从中提取不到 `enum Inbound` 变体：", bridge.display());
            if let Some(reason) = read_error {
                println!("  读取失败：{reason}");
                println!("  这多半不是旧宿主 bridge.rs（例如给的是目录名或空文件），也可能是权限/设备问题。");
            }
            println!("  这不是降级态而是缺陷——要么该文件不是旧宿主 bridge.rs，要么变体提取口径已失效。");
            println!("  请核对文件来源后重跑；本次结果不可引用。");
            return 1;
        }
        if explicit {
            println!("✗ 你显式指定的归档路径不可用：{}", bridge.display());
            println!("  期望它是旧宿主 bridge.rs，或含 `src/bridge.rs` 的归档根目录。这不是「已归档到仓库外」的降级态（那是未提供指向时的仓库事实），而是本次传入的路径有误。");
            println!("  请核对第一个参数 / CRABPAD_OLD_BRIDGE 后重跑；本次结果不可引用。");
            return 1;
        }
        println!(
            "跳过：找不到旧宿主 src/bridge.rs（{}）；融合后该文件已归档到仓库外，Git HEAD 可恢复。需要逐条核对时把归档目录作为第 1 个参数传入，例如：",
            bridge.display()
        );
        println!("  git show HEAD:src/bridge.rs > <归档目录>/src/bridge.rs");
        println!("  target\\release\\crabpad-tools.exe ledger-complete <归档目录>");
        println!("       # 也可用环境变量：CRABPAD_OLD_BRIDGE=<归档目录|文件>");
        println!("⚠ **本次未做任何台账完整性校验**（exit=0 仅表示本工具正常退出，不得当作「75 条已逐条核对」的结论引用）");
        return 0;
    }
    println!("== 台账完整性（命令面）==\n老架构入站命令（enum Inbound 变体）: {}", cmds.len());
    if cmds.len() != expect {
        println!("  ⚠ 与台账分母 {expect} 不一致：先核对提取口径");
    }
    let text = match read_lenient(&repo.ledger) {
        Ok(t) => t,
        Err(e) => return fail(format!("✗ 读不到台账 {}: {e}", repo.ledger.display())),
    };
    let missing: Vec<&String> = cmds.iter().filter(|c| !text.contains(&format!("`{c}`"))).collect();
    println!("台账中已提及: {} / {}", cmds.len() - missing.len(), cmds.len());
    if !missing.is_empty() {
        println!("  ✗ 未提及（{} 条，逐一结论缺失）:", missing.len());
        for c in missing { println!("     - {c}"); }
        return 1;
    }
    println!("  ✓ {expect} 条命令全部在台账中逐一出现");
    0
}

pub fn sheet(repo: &Repo, _args: &[String]) -> i32 {
    let sheet_path = repo.root.join("backend/crates/crabpad-runtime/src/vline/product_sheet.rs");
    let rep_path = repo.target.join("native-styles.json");
    let sheet = match read_lenient(&sheet_path) {
        Ok(s) => s,
        Err(e) => return fail(format!("✗ 读不到 {}: {e}", sheet_path.display())),
    };
    let reg = registered_classes(&sheet);
    let raw = match read_lenient(&rep_path) {
        Ok(s) => s,
        Err(e) => {
            println!("✗ 读不到 {}: {e}", rep_path.display());
            println!("  先跑 crabpad-tools styles 生成该报告。");
            return 1;
        }
    };
    let value: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => return fail(format!("✗ 解析 {} 失败: {e}", rep_path.display())),
    };
    let mut cls: Vec<(String, usize)> = Vec::new();
    if let Some(rules) = value.get("rules").and_then(|r| r.as_array()) {
        for r in rules {
            if let Some(chain) = r.get("chain").and_then(|c| c.as_array()) {
                for seg in chain {
                    if let Some(cs) = seg.get("classes").and_then(|c| c.as_array()) {
                        for c in cs.iter().filter_map(|x| x.as_str()) {
                            match cls.iter_mut().find(|x| x.0 == c) {
                                Some(x) => x.1 += 1,
                                None => cls.push((c.to_string(), 1)),
                            }
                        }
                    }
                }
            }
        }
    }
    let declared: BTreeSet<String> = cls.iter().map(|(c, _)| c.clone()).collect();
    let mut missing: Vec<(String, usize)> = cls.iter().filter(|(c, _)| !reg.contains(c)).cloned().collect();
    missing.sort_by(|a, b| b.1.cmp(&a.1));
    let hit: usize = declared.iter().filter(|c| reg.contains(*c)).count();

    println!("sheet.rs 注册 class : {}", reg.len());
    println!("CSS 声明 class     : {}", declared.len());
    println!("已覆盖             : {hit}");
    println!("未覆盖             : {}", missing.len());
    println!();
    println!("=== 老 CSS 有规则、新引擎未覆盖（按规则数排序，前 40）===");
    for (c, n) in missing.iter().take(40) { println!("  {c:<30} rules={n}"); }

    let mut text: Vec<(String, String)> = Vec::new();
    if let Ok(files) = walk_files(&repo.ui_src) {
        for f in files {
            let ext = f.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
            if ext != "vue" && ext != "ts" { continue; }
            if let Ok(t) = read_lenient(&f) { text.push((f.to_string_lossy().to_string(), t)); }
        }
    }
    println!();
    println!("=== 前 25 个缺口 class 的归属组件 ===");
    for (c, n) in missing.iter().take(25) {
        let owners = owners_of(&text, c);
        let head = owners.iter().take(4).map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
        println!("  {c:<26} rules={n:<3} <- {head}");
    }
    0
}

fn registered_classes(sheet: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let chars: Vec<char> = sheet.chars().collect();
    let at = |k: usize| chars.get(k).copied();
    let name_char = |c: Option<char>| matches!(c, Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '-');
    for prefix in ["has", "under"] {
        let p: Vec<char> = prefix.chars().collect();
        for s in 0..chars.len() {
            if chars[s..(s + p.len()).min(chars.len())] != p[..] { continue; }
            if at(s + p.len()) != Some('(') || at(s + p.len() + 1) != Some('"') { continue; }
            let start = s + p.len() + 2;
            let mut i = start;
            while name_char(at(i)) { i += 1; }
            if at(i) == Some('"') && i > start { out.insert(chars[start..i].iter().collect()); }
        }
    }
    out
}

fn owners_of(text: &[(String, String)], class: &str) -> Vec<String> {
    let quote = |c: char| c == '"' || c == '\'' || c.is_whitespace();
    let mut out: BTreeSet<String> = BTreeSet::new();
    for (path, t) in text {
        let hc: Vec<char> = t.chars().collect();
        let nc: Vec<char> = class.chars().collect();
        if nc.is_empty() || hc.len() < nc.len() { continue; }
        for s in 0..=(hc.len() - nc.len()) {
            if hc[s..s + nc.len()] != nc[..] { continue; }
            let before = s > 0 && quote(hc[s - 1]);
            let after = s + nc.len() < hc.len() && quote(hc[s + nc.len()]);
            if before && after {
                let base = Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                out.insert(base);
                break;
            }
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ls(s: &str) -> Vec<String> { s.lines().map(|l| l.to_string()).collect() }

    #[test]
    fn top_arm_names_probes_indent_from_ready_arm() {
        let lines = ls("    fn parse_inbound(t: &str) {\n        match t {\n            \"ready\" => Ok(A),\n                \"deeper\" => Ok(B),\n            \"a\" | \"b\" => Ok(C),\n            \"c\" => {\n                Ok(D(\"payload\"))\n            }\n        }\n    }\n    fn other() {}");
        assert_eq!(top_arm_names(&lines), vec!["ready", "a", "b", "c"]);
    }

    #[test]
    fn arm_bodies_string_payloads_are_not_commands() {
        let lines = ls("        \"ready\" => Ok(A),\n        \"stop\" => {\n            self.ev(\"pause\"); self.ev(\"resume\")\n        }\n    }");
        assert_eq!(top_arm_names(&lines), vec!["ready", "stop"]);
    }

    #[test]
    fn region_stops_at_next_fn_at_any_indent() {
        let lines = ls("pub fn parse_inbound(x: &str) {\n    \"a\" => 1,\n        fn nested() {}\n    \"b\" => 2,\n}\nfn next() {}");
        let got = region(&lines, "fn parse_inbound", Stop::AnyFn);
        assert_eq!(got, vec!["    \"a\" => 1,".to_string()]);
    }

    #[test]
    fn fn_indent4_stop_lets_deeply_nested_fn_pass() {
        let lines = ls("fn bridge_command(x: &str) {\n        \"a\" => 1,\n        fn inner() {}\n            \"b\" => 2,\n}\nfn next() {}");
        let got = region(&lines, "fn bridge_command", Stop::FnIndent4);
        assert_eq!(got.len(), 4, "8 缩进的 fn 不算收口：{got:?}");
        assert_eq!(top_arm_names(&got), Vec::<String>::new());
    }

    #[test]
    fn ready_indent_requires_spaces_only_and_arrow() {
        assert_eq!(ready_arm_indent("   \"ready\"  => Ok(1)"), Some(3));
        assert_eq!(ready_arm_indent("  \"readyX\" => Ok(1)"), None);
        assert_eq!(ready_arm_indent("  ready\" => Ok(1)"), None);
    }

    #[test]
    fn send_name_follows_the_documented_convention() {
        assert_eq!(send_name("fileOpen"), "sendFileOpen");
        assert_eq!(send_name("ready"), "sendReady");
    }

    #[test]
    fn word_boundary_is_unicode_aware_like_python() {
        assert!(has_word("sendFileOpen()", "sendFileOpen"));
        assert!(!has_word("xsendFileOpen", "sendFileOpen"));
        assert!(!has_word("sendFileOpen2", "sendFileOpen"));
        assert!(!has_word("我sendFileOpen", "sendFileOpen"));
    }

    #[test]
    fn enum_variant_scan_requires_four_blanks_and_capital() {
        assert_eq!(variant_at_indent4("    Ready,").as_deref(), Some("Ready"));
        assert_eq!(variant_at_indent4("      Ready,"), None);
        assert_eq!(variant_at_indent4("   Ready,"), None);
        assert_eq!(variant_at_indent4("    ready,"), None);
        assert!(starts_pub_enum_inbound("pub enum Inbound {"));
        assert!(!starts_pub_enum_inbound("pub enum InboundX {"));
        assert!(!starts_pub_enum_inbound("  pub enum Inbound {"));
    }

    #[test]
    fn registered_classes_reads_both_helpers_and_skips_empty() {
        let s = r#"has("panel")(x); under("sif-panel")(y); has("")("#;
        let reg = registered_classes(s);
        assert!(reg.contains("panel") && reg.contains("sif-panel"), "{reg:?}");
        assert!(!reg.contains(""), "空引号名不算注册");
    }

    #[test]
    fn owners_need_quotes_or_space_on_both_sides() {
        let text = vec![("a.vue".to_string(), r#"<div class="x-y">x-y</div>"#.to_string())];
        assert_eq!(owners_of(&text, "x-y"), vec!["a.vue".to_string()]);
        assert!(owners_of(&text, "div").is_empty());
    }

    #[test]
    fn domain_table_is_the_frozen_71_entries_without_duplicates() {
        let total: usize = DOMAINS.iter().map(|(_, c)| c.len()).sum();
        let uniq: BTreeSet<&str> = DOMAINS.iter().flat_map(|(_, c)| c.iter().copied()).collect();
        assert_eq!(total, 71, "域表 71 条（窗口 6/文件 6/编辑 6/查找 3/设置 7/工作区 4/插件 3/格式化 1/会议 29/草稿族 6）");
        assert_eq!(uniq.len(), total, "跨域重复的命令名会让「未归类」账目失真");
    }

    #[test]
    fn current_dispatch_scope_stops_before_the_next_scoped_method() {
        let lines = ls("// fn bridge_command decoy\n    pub(super) fn bridge_command(&mut self) {\n        match t {\n            \"ready\" => 1,\n            \"a\" | \"b\" => 2,\n        }\n    }\n    pub(in crate::appshell) fn after(&self) {\n            \"decoy\" => 3,\n    }");
        assert_eq!(top_arm_names(&region(&lines, "fn bridge_command", Stop::FnIndent4)), vec!["ready", "a", "b"]);
        for head in ["pub(crate) fn a() {}", "pub(super) fn a() {}", "pub(self) fn a() {}", "pub(in crate::appshell) fn a() {}"] {
            assert!(matches_fn_head(head, Stop::AnyFn), "{head}");
        }
        for bad in ["// fn a() {}", "pub pub fn a() {}", "pub() fn a() {}", "pub(wrong) fn a() {}"] {
            assert!(!matches_fn_head(bad, Stop::AnyFn), "{bad}");
        }
    }

    #[test]
    fn missing_or_comment_only_current_dispatch_is_a_failure() {
        let root = std::env::temp_dir().join(format!("crabpad-dispatch-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("bridge.rs");
        std::fs::write(&file, "// fn bridge_command\n// no actual dispatch\n").unwrap();
        let mut notes = Vec::new();
        assert!(implemented_commands(&file, &mut notes).is_empty());
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("提取口径失效"));
        notes.clear();
        assert!(implemented_commands(&root.join("missing.rs"), &mut notes).is_empty());
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("读不到"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
