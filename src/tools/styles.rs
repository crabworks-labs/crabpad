//! 第十五批 C：CSS 规则表编译（原 `tools/vue-nativec/compile-styles.mjs` 的 Rust 直译）。
//!
//! 产物两份，职责不同：
//! 1. `target/native-styles.json` —— 覆盖率报告（`coverage-sheet` 子命令读它做对账）；
//! 2. `crates/crabpad-runtime/src/vline/native-styles.tbl` —— 运行期真源，`cssrules.rs` 用 `include_str!` 烘进
//!    exe，32 帧像素回归按它出图。
//!
//! **移植验收口径 = `.tbl` 与 node 版逐字节相同**（先 `cmp` 过才接调用方）。
//! 因此这里刻意保留若干「看起来像 bug」的照抄行为（清单见 `css.rs` 头部），
//! 编码委托 crabpad-stylec：保留 !important 优先级与有界 @media 条件，
//! 不支持的条件可读拒编；其它报告字段继续保留原解析来源和覆盖口径。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use regex::Regex;

use super::css;
#[cfg(test)]
use super::css::Compound;
#[cfg(test)]
use crabpad_stylec::table::comb_code;
use super::{fail, read_lenient, walk_files, Repo};

#[cfg(test)]
use crabpad_stylec::table::{chain_code, clean, spec_of};

/// `<style …>…</style>` 块（保序、可多块）。
///
/// 模式表都在「每个源文件一次」的热路上，故一次性编译（`OnceLock`）——
/// node 的字面量正则由引擎缓存，口径不变。
fn re_style_blocks() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?s)<style[^>]*>(.*?)</style>").unwrap())
}

fn re_class_static() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| Regex::new(r#"\sclass="([^"]*)""#).unwrap())
}

fn re_class_static_sq() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| Regex::new(r"\sclass='([^']*)'").unwrap())
}

fn re_class_bind() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| Regex::new(r#":class="([^"]*)""#).unwrap())
}

/// `:class` 表达式里的字符串字面量（对应 JS `/'([^']*)|"([^"]*)"/g`）。
fn re_quoted() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| Regex::new(r#"'([^']*)'|"([^"]*)""#).unwrap())
}

fn style_blocks(src: &str) -> Vec<String> {
    re_style_blocks().captures_iter(src).map(|c| c[1].to_string()).collect()
}

/// 静态 class 使用点：`class="…"`、`:class="'a b'"`、`:class="{ 'a': x }"`。
fn used_classes(src: &str, out: &mut BTreeSet<String>) {
    for cap in re_class_static().captures_iter(src) {
        add_tokens(&cap[1], out);
    }
    for cap in re_class_static_sq().captures_iter(src) {
        add_tokens(&cap[1], out);
    }
    for cap in re_class_bind().captures_iter(src) {
        for m in re_quoted().captures_iter(&cap[1]) {
            // 对象键（'a': b）与字符串字面量都按 class 取，过短/动态的交给 add_tokens 筛掉
            add_tokens(m.get(1).or_else(|| m.get(2)).map(|x| x.as_str()).unwrap_or(""), out);
        }
    }
}

/// JS 的 `add()`：按空白切 token（保留边界空串），动态表达式一律不猜，
/// 只收 `/^[A-Za-z_][\w-]*$/`（JS 的 `\w` 在此为 ASCII）。
fn add_tokens(s: &str, out: &mut BTreeSet<String>) {
    for tok in split_ws(s) {
        if tok.is_empty() {
            continue;
        }
        if tok.chars().any(|c| "[]{}()$?+*/\\".contains(c)) {
            continue;
        }
        let mut ch = tok.chars();
        let Some(first) = ch.next() else { continue };
        if !(first.is_ascii_alphabetic() || first == '_') {
            continue;
        }
        if ch.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            out.insert(tok.clone());
        }
    }
}

/// 对应 JS `split(/[\s]+/)`：边界会产生空 token，故不用 `split_terminator`。
fn split_ws(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if css::is_ws_js(c) {
            out.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(c);
    }
    out.push(cur);
    out
}

/// JSON 字段名 = node 版产物逐字节相同的口径，故一律「snake_case + serde rename」，
/// 不吃 Rust 命名警告，也不改输出键名。
#[derive(serde::Serialize)]
struct JsonChainSeg<'a> {
    combinator: &'a str,
    tag: &'a str,
    id: &'a str,
    classes: &'a [String],
    attrs: &'a [String],
    pseudos: &'a [String],
    #[serde(rename = "pseudoElements")]
    pseudo_elements: &'a [String],
}

#[derive(serde::Serialize)]
struct JsonDecl {
    prop: String,
    value: String,
    important: bool,
}

#[derive(serde::Serialize)]
struct JsonRule<'a> {
    selector: &'a str,
    chain: Vec<JsonChainSeg<'a>>,
    media: &'a str,
    decls: &'a [JsonDecl],
    src: &'a str,
    table: Option<String>,
}

#[derive(serde::Serialize)]
struct JsonKeyframe {
    progress: u32,
    decls: Vec<JsonDecl>,
}

#[derive(serde::Serialize)]
struct JsonAt<'a> {
    name: &'a str,
    prelude: &'a str,
    media: &'a str,
    src: &'a str,
    keyframes: Vec<JsonKeyframe>,
    #[serde(skip_serializing_if = "Option::is_none")]
    table: Option<String>,
}

#[derive(serde::Serialize)]
struct Report<'a> {
    #[serde(rename = "generatedAt")]
    generated_at: String,
    sources: Vec<String>,
    rules: Vec<JsonRule<'a>>,
    #[serde(rename = "atRules")]
    at_rules: Vec<JsonAt<'a>>,
    stats: StatsJson,
    coverage: CoverageJson<'a>,
    /// 移植新增：被静默丢弃的声明/规则记账（原来只写在没人看的注释里）
    dropped: DroppedJson,
}

#[derive(serde::Serialize)]
struct StatsJson {
    rules: usize,
    #[serde(rename = "atRules")]
    at_rules: usize,
    #[serde(rename = "mediaScoped")]
    media_scoped: usize,
    classes: usize,
    props: usize,
}

#[derive(serde::Serialize)]
struct CoverageJson<'a> {
    #[serde(rename = "usedClasses")]
    used_classes: usize,
    #[serde(rename = "declaredClasses")]
    declared_classes: usize,
    unmapped: Vec<&'a str>,
    #[serde(rename = "unusedDeclared")]
    unused_declared: Vec<&'a str>,
}

#[derive(serde::Serialize)]
struct DroppedJson {
    #[serde(rename = "importantDecls")]
    important_decls: usize,
    #[serde(rename = "mediaRules")]
    media_rules: usize,
    #[serde(rename = "emptyDeclBlocks")]
    empty_decl_blocks: usize,
}

/// `node tools/vue-nativec/compile-styles.mjs [repoRoot] [outJson]` 的等价入口。
pub fn run(repo: &Repo, args: &[String]) -> i32 {
    let root = match args.first().filter(|s| !s.is_empty()) {
        Some(s) => {
            let p = PathBuf::from(s);
            if p.is_absolute() { p } else { std::env::current_dir().unwrap_or_default().join(p) }
        }
        None => repo.root.clone(),
    };
    let out_json = args
        .get(1)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let p = PathBuf::from(s);
            if p.is_absolute() { p } else { std::env::current_dir().unwrap_or_default().join(p) }
        })
        .unwrap_or_else(|| repo.target.join("native-styles.json"));
    let ui_src = root.join("ui").join("src");
    if !ui_src.is_dir() {
        return fail(format!("找不到前端源码目录: {}", ui_src.display()));
    }

    let files = match walk_files(&ui_src) {
        Ok(v) => v,
        Err(e) => return fail(format!("遍历 {} 失败: {e}", ui_src.display())),
    };
    let css_file = ui_src.join("styles.css");
    let mut sources: Vec<(String, String)> = Vec::new();
    if css_file.is_file() {
        match read_src(&css_file) {
            Ok(t) => sources.push(("ui/src/styles.css".to_string(), t)),
            Err(e) => return fail(e),
        }
    }
    for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "vue")) {
        match read_src(f) {
            Ok(text) => {
                for (i, block) in style_blocks(&text).iter().enumerate() {
                    let rel = relative_to(&root, f).replace('\\', "/");
                    sources.push((format!("{rel}#style{i}"), block.clone()));
                }
            }
            Err(e) => return fail(e),
        }
    }

    let mut rules: Vec<css::Rule> = Vec::new();
    let mut at_rules: Vec<css::AtRule> = Vec::new();
    // 规则/ at 规则各自记来源（JS 用 `{...rule, src}` 展开，两份数组必须同序）
    let mut rule_src: Vec<String> = Vec::new();
    let mut at_src: Vec<String> = Vec::new();
    for (file, css_src) in &sources {
        let parsed = css::parse_css(css_src);
        for r in parsed.rules {
            rule_src.push(file.clone());
            rules.push(r);
        }
        for a in parsed.at_rules {
            at_src.push(file.clone());
            at_rules.push(a);
        }
    }

    let mut keyframe_tables = Vec::new();
    for at in &at_rules {
        if at.name == "@keyframes" {
            if keyframe_tables.iter().filter(|table: &&Option<String>| table.is_some()).count() >= 128 {
                return fail("keyframes 超过 128 定义上限");
            }
            match crabpad_stylec::keyframe_rows(at).and_then(|table|crabpad_stylec::conditional_rows(&at.media,&table)) {
                Ok(table) => keyframe_tables.push(Some(table)),
                Err(error) => return fail(error),
            }
        } else if at.name=="@media" {
            let condition=if at.media.is_empty() {at.prelude.clone()} else {format!("{} && {}",at.media,at.prelude)};
            if let Err(error)=crabpad_stylec::media::encode(&condition) {return fail(error);}
            keyframe_tables.push(None);
        } else { keyframe_tables.push(None); }
    }

    let stats = css::summarize(&rules, &at_rules);
    let declared: BTreeSet<String> = stats.classes.iter().map(|(c, _)| c.clone()).collect();

    let mut used: BTreeSet<String> = BTreeSet::new();
    for f in files.iter().filter(|f| f.extension().is_some_and(|e| e == "vue" || e == "ts")) {
        match read_src(f) {
            Ok(text) => used_classes(&text, &mut used),
            Err(e) => return fail(e),
        }
    }
    let unmapped: Vec<String> = used.iter().filter(|c| !declared.contains(*c)).cloned().collect();
    let unused_declared: Vec<String> = declared.iter().filter(|c| !used.contains(*c)).cloned().collect();

    let decl_index: Vec<Vec<JsonDecl>> = rules
        .iter()
        .map(|r| {
            r.decls
                .iter()
                .map(|d| JsonDecl { prop: d.prop.clone(), value: d.value.clone(), important: d.important })
                .collect()
        })
        .collect();
    let mut rule_tables=Vec::new();
    for rule in &rules {
        let table=crabpad_stylec::table::rule_row(rule).map(|row|format!("{row}\n"));
        let table=match table.map(|table|crabpad_stylec::conditional_rows(&rule.media,&table)).transpose() {
            Ok(table)=>table,Err(error)=>return fail(error),
        };
        rule_tables.push(table);
    }
    let dropped_important: usize = 0;
    let dropped_media: usize = 0;
    let dropped_empty: usize = rules.iter().filter(|r| r.decls.is_empty()).count();

    let report = Report {
        generated_at: iso8601_utc_now(),
        sources: sources.iter().map(|s| s.0.clone()).collect(),
        rules: rules
            .iter()
            .enumerate()
            .map(|(i, r)| JsonRule {
                selector: &r.selector,
                chain: r
                    .chain
                    .iter()
                    .map(|c| JsonChainSeg {
                        combinator: &c.combinator,
                        tag: &c.tag,
                        id: &c.id,
                        classes: &c.classes,
                        attrs: &c.attrs,
                        pseudos: &c.pseudos,
                        pseudo_elements: &c.pseudo_elements,
                    })
                    .collect(),
                media: &r.media,
                decls: &decl_index[i],
                src: &rule_src[i],
                table: rule_tables[i].clone(),
            })
            .collect(),
        at_rules: at_rules
            .iter()
            .enumerate()
            .map(|(i, a)| JsonAt { name: &a.name, prelude: &a.prelude, media: &a.media, src: &at_src[i],
                keyframes: a.keyframes.iter().map(|stop| JsonKeyframe { progress: stop.progress,
                    decls: stop.decls.iter().map(|decl| JsonDecl { prop: decl.prop.clone(), value: decl.value.clone(), important: decl.important }).collect(),
                }).collect(), table: keyframe_tables[i].clone(),
            })
            .collect(),
        stats: StatsJson {
            rules: stats.rules,
            at_rules: stats.at_rules,
            media_scoped: stats.media_scoped,
            classes: stats.classes.len(),
            props: stats.props.len(),
        },
        coverage: CoverageJson {
            used_classes: used.len(),
            declared_classes: declared.len(),
            unmapped: unmapped.iter().map(String::as_str).collect(),
            unused_declared: unused_declared.iter().map(String::as_str).collect(),
        },
        dropped: DroppedJson {
            important_decls: dropped_important,
            media_rules: dropped_media,
            empty_decl_blocks: dropped_empty,
        },
    };
    let json = match serde_json::to_string_pretty(&report) {
        Ok(v) => v,
        Err(e) => return fail(format!("序列化覆盖率报告失败: {e}")),
    };
    if let Some(dir) = out_json.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&out_json, json) {
        return fail(format!("写 {} 失败: {e}", out_json.display()));
    }

    // ---- 产物 ②：Rust 侧消费的规则表（TSV，零依赖、确定性）----
    let tbl = root.join("crates/crabpad-runtime/src/vline/native-styles.tbl");
    let mut lines: Vec<String> = vec![
        "# native-styles.tbl — 由 crabpad-tools styles（原 tools/vue-nativec/compile-styles.mjs）生成，请勿手改".to_string(),
        format!("# 源: {}", report.sources.join(", ")),
        "# 行: specificity \\t chain \\t prop \\t value \\t ...".to_string(),
        "# chain 段: comb,tag,id,classes,pseudos,pseudoElements,attrs（comb: \"\"|d|c|a|s）；段间 |".to_string(),
        "# 值可能是 var(--x) / calc() / clamp()：消费方须先按主题解 :root 变量再求值".to_string(),
    ];
    for table in keyframe_tables.iter().flatten() { lines.push(table.trim_end().to_string()); }
    let tbl_rules=rule_tables.iter().flatten().count();
    let tbl_skipped_empty=rule_tables.iter().filter(|table|table.is_none()).count();
    for table in rule_tables.iter().flatten() { lines.push(table.trim_end().to_string()); }
    if let Err(e) = std::fs::write(&tbl, format!("{}\n", lines.join("\n"))) {
        return fail(format!("写 {} 失败: {e}", tbl.display()));
    }

    let mut names: Vec<&str> = Vec::new();
    for a in &at_rules {
        if !names.contains(&a.name.as_str()) {
            names.push(&a.name);
        }
    }
    println!("vue-nativec A.1 · 规则表");
    println!("  源文件      {}（styles.css + SFC <style>）", sources.len());
    println!("  规则        {}（其中条件规则 {}）", stats.rules, stats.media_scoped);
    println!("  at 规则     {}  {}", at_rules.len(), names.join(" "));
    println!("  声明 class  {}   模板用 class {}", declared.len(), used.len());
    println!(
        "  属性分布    {}",
        stats.props.iter().take(12).map(|(p, n)| format!("{p}×{n}")).collect::<Vec<_>>().join(" ")
    );
    let head: Vec<&str> = unmapped.iter().take(40).map(String::as_str).collect();
    println!(
        "  ⚠ 未映射    {}  {}{}",
        unmapped.len(),
        head.join(" "),
        if unmapped.len() > 40 { " …" } else { "" }
    );
    let head2: Vec<&str> = unused_declared.iter().take(20).map(String::as_str).collect();
    println!(
        "  · 仅声明未用 {}  {}{}",
        unused_declared.len(),
        head2.join(" "),
        if unused_declared.len() > 20 { " …" } else { "" }
    );
    println!("  规则表      {tbl_rules} 条 / 关键帧 {} 定义（含有界媒体条件）→ {}", keyframe_tables.iter().flatten().count(), tbl.display());
    println!("  产物        {}", out_json.display());
    println!(
        "  · 丢弃记账: !important 声明 {dropped_important} 条 / \
         媒体条件规则 {dropped_media} 条不进表 / 空声明块 {tbl_skipped_empty} 条"
    );
    0
}

fn read_src(p: &Path) -> Result<String, String> {
    read_lenient(p).map_err(|e| format!("读 {} 失败: {e}", p.display()))
}

fn relative_to(root: &Path, p: &Path) -> String {
    let r: Vec<_> = root.components().collect();
    let c: Vec<_> = p.components().collect();
    let mut i = 0;
    while i < r.len() && i < c.len() && r[i] == c[i] {
        i += 1;
    }
    c[i..]
        .iter()
        .map(|x| x.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(std::path::MAIN_SEPARATOR_STR)
}

/// `new Date().toISOString()`：`YYYY-MM-DDTHH:MM:SS.mmmZ`（UTC，不引 chrono）。
fn iso8601_utc_now() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_secs() as i64, d.subsec_millis()))
        .unwrap_or((0, 0));
    let (y, m, day) = civil_from_days(d.0.div_euclid(86_400));
    let tod = d.0.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", tod / 3600, (tod % 3600) / 60, tod % 60, d.1)
}

/// Howard Hinnant `civil_from_days`（proleptic Gregorian，UTC）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { y + 1 } else { y }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(sel: &str) -> Vec<Compound> {
        css::parse_selector(sel)
    }

    #[test]
    fn specificity_matches_the_documented_weights() {
        assert_eq!(spec_of(&chain("#a .b.c div")), 1_002_001);
        assert_eq!(spec_of(&chain("div")), 1);
        assert_eq!(spec_of(&chain(".x")), 1_000);
    }

    fn test_table(src: &str) -> String {
        css::parse_css(src).rules.iter()
            .filter(|r| r.media.is_empty() && !r.decls.is_empty())
            .map(|r| {
                let mut row = vec![spec_of(&r.chain).to_string(), chain_code(&r.chain)];
                for d in &r.decls {
                    row.push(clean(&d.prop));
                    row.push(clean(&d.value));
                }
                row.join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn universal_selector_encodes_explicitly_with_zero_specificity() {
        assert_eq!(chain_code(&chain("*")), ",*,,,,,");
        for (selector, expected) in [("*", 0), ("*.foo", 1_000), (".foo *", 1_000), ("div *", 1)] {
            assert_eq!(spec_of(&chain(selector)), expected, "{selector}");
        }
        assert_eq!(chain_code(&chain(".foo *")), ",,,foo,,,|d,*,,,,,");
    }

    #[test]
    fn universal_selector_real_app_reset_round_trips_into_runtime_style() {
        use crate::vline::{cssrules::{Key, StyleSheet}, style::{BoxSizing, Style}};
        let parsed = css::parse_css(include_str!("../../ui/src/styles.css"));
        let reset = parsed.rules.iter().find(|r| r.selector == "*")
            .expect("真实全局 reset 必须被 CSS 解析器保留");
        assert_eq!(reset.chain.len(), 1);
        assert_eq!(reset.chain[0].tag, "*");
        let table = test_table(include_str!("../../ui/src/styles.css"));
        assert!(table.lines().any(|row| row.starts_with("0\t,*,,,,,\tmargin\t0\tpadding\t0\tbox-sizing\tborder-box")));
        let sheet = StyleSheet::parse(&table);
        for path in [vec![Key::root("light")], vec![Key::root("dark"), Key::new("section", &[])]] {
            let mut style = Style::default();
            style.apply("box-sizing", "content-box");
            style.apply("margin", "9px");
            style.apply("padding", "7px");
            assert!(sheet.apply_path(&sheet.theme_vars("light"), &path, &mut style) >= 3);
            assert_eq!(style.box_sizing, Some(BoxSizing::BorderBox));
            assert_eq!([style.margin.top, style.margin.right, style.margin.bottom, style.margin.left], [0.0; 4]);
            assert_eq!([style.padding.top, style.padding.right, style.padding.bottom, style.padding.left], [0.0; 4]);
        }
    }

    #[test]
    fn universal_selector_descendant_round_trip_does_not_match_foo_itself() {
        use crate::vline::cssrules::{Key, StyleSheet};
        let sheet = StyleSheet::parse(&test_table(".foo * { padding: 3px }"));
        assert_eq!(sheet.len(), 1);
        assert_eq!(sheet.match_count(&[Key::new("div", &["foo"])]), 0, ".foo 自身不是后代");
        assert_eq!(sheet.match_count(&[Key::new("div", &[]), Key::new("span", &[])]), 0, "不可越出 .foo 子树");
        assert_eq!(sheet.match_count(&[Key::new("div", &["foo"]), Key::new("span", &[])]), 1);
        assert_eq!(sheet.match_count(&[Key::new("div", &["foo"]), Key::new("i", &[]), Key::new("span", &[])]), 1);
    }

    #[test]
    fn universal_selector_zero_specificity_does_not_override_tag_or_class() {
        use crate::vline::{cssrules::{Key, StyleSheet}, style::Style};
        let sheet = StyleSheet::parse(&test_table("div { padding: 4px } .foo { padding: 5px } * { padding: 0 }"));
        for (key, expected) in [(Key::new("div", &[]), 4.0), (Key::new("div", &["foo"]), 5.0), (Key::new("span", &[]), 0.0)] {
            let mut style = Style::default();
            style.apply("padding", "9px");
            sheet.apply_path(&std::collections::HashMap::new(), &[key], &mut style);
            assert_eq!(style.padding.top, expected);
        }
    }

    #[test]
    fn chain_encodes_attrs_with_percent_comma_and_first_combinator_empty() {
        // 段字段序 = comb,tag,id,classes,pseudos,pseudoElements,attrs；首段 comb 恒空。
        // 主题靠 `:root[data-theme='dark']` 区分，attrs 不入编码则三座主题块塌成同一条。
        assert_eq!(
            chain_code(&chain(":root[data-theme='dark'] .x")),
            ",,,,:root,,data-theme='dark'|d,,,x,,,"
        );
        // attrs 里的 `,` 必须转义，否则与字段分隔符冲突（消费方按 7 段切）
        assert_eq!(chain_code(&chain("[data-a='x,y']")), ",,,,,,data-a='x%2Cy'");
    }

    #[test]
    fn unknown_combinator_falls_back_to_descendant_code() {
        assert_eq!(comb_code(""), "");
        assert_eq!(comb_code(" "), "d");
        assert_eq!(comb_code("!"), "d");
    }

    #[test]
    fn clean_collapses_only_tab_cr_lf_then_trims() {
        assert_eq!(clean(" a\tb\nc\r\n "), "a b c");
        // U+00A0 不在 JS 的 [\t\r\n] 里：中间原样保留，两端由 trim 处理
        assert_eq!(clean("\u{a0}a\u{a0}b"), "a\u{a0}b");
    }

    #[test]
    fn used_classes_skips_dynamic_expressions_and_keeps_object_keys() {
        let mut set = BTreeSet::new();
        used_classes("<i class=\"a b\" :class=\"{ 'cx': on }\" :class=\"`d ${e}`\">", &mut set);
        assert!(set.contains("a") && set.contains("b") && set.contains("cx"), "{set:?}");
        assert!(!set.contains("d"), "模板串插值不可静态判定");
    }

    #[test]
    fn style_blocks_preserves_order_and_count() {
        let blocks = style_blocks("<style>.a{color:red}</style>x<style scoped>.b{color:blue}</style>");
        assert_eq!(blocks.len(), 2);
        assert!(blocks[1].starts_with(".b"));
    }

    #[test]
    fn split_ws_keeps_boundary_empty_tokens_like_js() {
        assert_eq!(split_ws(" a b "), vec!["", "a", "b", ""]);
    }

    #[test]
    fn product_styles_emits_keyframe_bodies_and_boundaries_into_the_consumable_table() {
        let tmp = std::env::temp_dir().join(format!("product-keyframes-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("ui/src")).unwrap();
        std::fs::create_dir_all(tmp.join("crates/crabpad-runtime/src/vline")).unwrap();
        std::fs::write(tmp.join("ui/src/styles.css"), "@keyframes Pulse { from { opacity: 0 } to { opacity: 1 } } .a { animation: Pulse 100ms }").unwrap();
        let repo = Repo { root: tmp.clone(), target: tmp.join("target"), bundles: tmp.join("target/bundles"),
            appshell: tmp.join("src/appshell.rs"), ui_src: tmp.join("ui/src"), ledger: tmp.join("ledger.md") };
        let report = tmp.join("report.json");
        assert_eq!(run(&repo, &[tmp.to_string_lossy().into_owned(), report.to_string_lossy().into_owned()]), 0);
        let table = std::fs::read_to_string(tmp.join("crates/crabpad-runtime/src/vline/native-styles.tbl")).unwrap();
        assert!(table.contains("@keyframes\tPulse\n@Pulse\t0\topacity\t0\n@Pulse\t10000\topacity\t1\n"));
        let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(report).unwrap()).unwrap();
        assert_eq!(json["atRules"][0]["keyframes"][1]["progress"], 10000);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn iso8601_matches_known_epoch() {
        // 999_999_999 s = 2001-09-09T01:46:39Z（UNIX 秒彩蛋）
        let (y, m, d) = civil_from_days(999_999_999 / 86_400);
        assert_eq!((y, m, d), (2001, 9, 9));
    }
}
