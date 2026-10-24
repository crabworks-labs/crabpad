//! 阶段 A.2：编译期规则表（`native-styles.tbl`）的消费引擎。
//!
//! **为什么需要它**：现行 `sheet.rs` 是手写 class 注册表，实测只覆盖 87/422 个
//! CSS 声明 class——约 4/5 的样式面没有实现（对账探针 `crabpad-tools coverage-sheet`，
//! 原 `vue-nativec/coverage-sheet.py`）。规则表把整份 `styles.css` + SFC `<style>` 编译成可匹配
//! 的表，本模块负责四步：
//!
//! 1. **主题变量**：`:root` / `:root[data-theme='dark'|'green']` 块里的 `--x`
//! 2. **值求值**：`var(--x)` 代换 + `calc()` / `clamp()`（px 数值算术）
//! 3. **选择器匹配**：tag / #id / .class / [attr] / `:root`，后代与 `>` 组合
//! 4. **层叠**：按 specificity 升序 + 源序应用（CSS 的 b/c/d 权重）
//!
//! 声明应用直接复用 `Style::apply`——它本就吃 CSS 属性名（`width`/`color`/
//! `flex-direction`… 已核实），故零新增依赖。
//!
//! 状态伪类由调用方在匹配键（`Key.attrs`）注入 `:hover`/`:focus`/
//! `:focus-within`/`:disabled` 标记参与匹配（M3.1）；`:not(...)` 的简单选择器
//! 实参同样可判。仍静态不可判的一律**不猜**：`:active`/`:checked`/`:has` 等
//! 其余伪类、`+`/`~` 兄弟组合（树里无兄弟信息）、媒体条件规则（不进表）。

use std::collections::HashMap;
use std::sync::OnceLock;

use super::style::Style;

/// 节点匹配键：选择器可静态判定的部分
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Key {
    pub tag: String,
    pub id: String,
    pub classes: Vec<String>,
    /// 属性选择器命中用；根节点应含 `":root"` 标记（供 `:root` 伪类判定）
    pub attrs: Vec<String>,
}

impl Key {
    pub fn new(tag: &str, classes: &[&str]) -> Self {
        Self {
            tag: tag.to_string(),
            id: String::new(),
            classes: classes.iter().map(|c| c.to_string()).collect(),
            attrs: Vec::new(),
        }
    }

    /// 文档根（`:root` 与主题属性挂在这里）
    pub fn root(theme: &str) -> Self {
        let mut attrs = vec![":root".to_string()];
        if theme != "light" {
            attrs.push(format!("data-theme='{theme}'"));
        }
        Self {
            tag: "html".to_string(),
            id: String::new(),
            classes: Vec::new(),
            attrs,
        }
    }
}

#[derive(Debug, Clone)]
struct Compound {
    comb: char,
    tag: String,
    id: String,
    classes: Vec<String>,
    pseudos: Vec<String>,
    attrs: Vec<String>,
}

#[derive(Debug, Clone)]
struct Rule {
    spec: u32,
    chain: Vec<Compound>,
    decls: Vec<(String, String)>,
}

pub struct StyleSheet {
    rules: Vec<Rule>,
}

impl StyleSheet {
    /// 进程内单例：规则表编进二进制（`include_str!`），解析一次
    pub fn embedded() -> &'static StyleSheet {
        static S: OnceLock<StyleSheet> = OnceLock::new();
        S.get_or_init(|| StyleSheet::parse(include_str!("native-styles.tbl")))
    }

    /// 解析 TSV 规则表（见文件头注释与 `src/tools/styles.rs` 的行格式）
    pub fn parse(src: &str) -> Self {
        let mut rules = Vec::new();
        for line in src.lines() {
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 4 {
                continue;
            }
            let Ok(spec) = f[0].trim().parse::<u32>() else {
                continue;
            };
            let chain = parse_chain(f[1]);
            if chain.is_empty() {
                continue;
            }
            let mut decls = Vec::new();
            let rest = &f[2..];
            let mut i = 0;
            while i + 1 < rest.len() {
                let prop = rest[i].trim();
                let value = rest[i + 1].trim();
                if !prop.is_empty() && !value.is_empty() {
                    decls.push((prop.to_string(), value.to_string()));
                }
                i += 2;
            }
            if !decls.is_empty() {
                rules.push(Rule { spec, chain, decls });
            }
        }
        Self { rules }
    }

    pub fn len(&self) -> usize {
        self.rules.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// 主题变量表：匹配 `:root`（含主题属性）的规则里的 `--x` 声明。
    /// 按 (specificity, 源序) 升序覆盖——CSS 里 `:root[data-theme='dark']`
    /// 的 b 权重高于裸 `:root`，故深色值胜出（顺序写反会得到浅色值）。
    pub fn theme_vars(&self, theme: &str) -> HashMap<String, String> {
        self.theme_vars_inner(theme, None)
    }

    /// A.4：带视口的主题变量表（`--dialog-top: clamp(40px,14vh,200px)` 等）。
    pub fn theme_vars_vp(&self, theme: &str, vp: Viewport) -> HashMap<String, String> {
        self.theme_vars_inner(theme, Some(vp))
    }

    fn theme_vars_inner(&self, theme: &str, vp: Option<Viewport>) -> HashMap<String, String> {
        let root = Key::root(theme);
        let mut hits: Vec<(u32, usize)> = Vec::new();
        for (i, r) in self.rules.iter().enumerate() {
            if matches_chain(&r.chain, std::slice::from_ref(&root)) {
                hits.push((r.spec, i));
            }
        }
        hits.sort_by_key(|&(s, i)| (s, i));
        let mut vars: HashMap<String, String> = HashMap::new();
        for (_, i) in hits {
            for (prop, value) in &self.rules[i].decls {
                if let Some(name) = prop.strip_prefix("--") {
                    // 主题值本身允许引用其它变量（源序已保证被引用者先落表）
                    let axis = vp.map(|_| var_axis(value));
                    let v = resolve_value_vp(&vars, value, vp, axis)
                        .unwrap_or_else(|| value.clone());
                    vars.insert(format!("--{name}"), v);
                }
            }
        }
        vars
    }

    /// 匹配 + 层叠，把声明应用进 `style`；返回应用的声明条数。
    pub fn apply_path(
        &self,
        vars: &HashMap<String, String>,
        path: &[Key],
        style: &mut Style,
    ) -> usize {
        self.apply_path_inner(vars, path, style, None)
    }

    /// A.4：带视口的应用（`min()/max()/calc()` 里的 `vw/vh/%` 可求值）。
    pub fn apply_path_vp(
        &self,
        vars: &HashMap<String, String>,
        path: &[Key],
        style: &mut Style,
        vp: Viewport,
    ) -> usize {
        self.apply_path_inner(vars, path, style, Some(vp))
    }

    fn apply_path_inner(
        &self,
        vars: &HashMap<String, String>,
        path: &[Key],
        style: &mut Style,
        vp: Option<Viewport>,
    ) -> usize {
        if path.is_empty() {
            return 0;
        }
        let mut hits: Vec<(u32, usize)> = Vec::new();
        for (i, r) in self.rules.iter().enumerate() {
            if matches_chain(&r.chain, path) {
                hits.push((r.spec, i));
            }
        }
        hits.sort_by_key(|&(s, i)| (s, i));
        let mut applied = 0;
        for (_, i) in hits {
            for (prop, value) in &self.rules[i].decls {
                if prop.starts_with("--") {
                    continue; // 变量声明不是样式属性
                }
                // 只有尺寸系属性做 `%` 的视口近似；inset 等保持未解析
                let axis = vp.and_then(|_| size_axis(prop));
                if let Some(v) = resolve_value_vp(vars, value, vp, axis) {
                    style.apply(prop, &v);
                    applied += 1;
                }
            }
        }
        applied
    }

    /// 该 class 在规则表里的声明条数（覆盖面对账用：**不依赖合成路径**）。
    ///
    /// 为何不用 `apply_path` 探：真 CSS 里不少规则是后代/子选择器限定
    /// （`.tabbar-actions .preview-toggle`），合成一条假祖先链既造不准也测不出
    /// 「表里到底有没有这个 class 的声明」。本函数直接数表，口径稳定。
    pub fn class_decl_count(&self, class: &str) -> usize {
        self.rules
            .iter()
            .filter(|r| r.chain.iter().any(|c| c.classes.iter().any(|x| x == class)))
            .map(|r| r.decls.len())
            .sum()
    }

    /// 该路径命中的所有规则条数（诊断：覆盖率对账用）
    pub fn match_count(&self, path: &[Key]) -> usize {
        self.rules
            .iter()
            .filter(|r| matches_chain(&r.chain, path))
            .count()
    }

    /// A.4 生效率口径：一条规则「完全生效」= 它所有非 `--` 声明的属性名都被
    /// `Style::apply` 认识（映射到字段，或登记为原生无消费项）。返回值 =
    /// (完全生效规则数, 规则总数)。
    pub fn rule_effectiveness(&self) -> (usize, usize) {
        let mut ok = 0;
        for r in &self.rules {
            let mut st = Style::default();
            if r.decls
                .iter()
                .filter(|(p, _)| !p.starts_with("--"))
                .all(|(p, v)| st.apply(p, v))
            {
                ok += 1;
            }
        }
        (ok, self.rules.len())
    }

    /// 未被认识的声明属性及出现次数（生效率对账的诊断明细，降序）。
    pub fn unsupported_props(&self) -> Vec<(String, usize)> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for r in &self.rules {
            for (p, _) in &r.decls {
                if p.starts_with("--") {
                    continue;
                }
                let mut st = Style::default();
                if !st.apply(p, "") {
                    *counts.entry(p.clone()).or_default() += 1;
                }
            }
        }
        let mut out: Vec<(String, usize)> = counts.into_iter().collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        out
    }

    /// **加法层**（A.3 迁移期语义）：只填 `style` 里**尚未设置**的属性。
    ///
    /// 为什么需要：手写注册表 `sheet.rs` 已覆盖 87 个 class，其渲染结果是既有
    /// `--shot-app-full` 截图回归基线（十一帧）；规则表若直接覆盖它们，基线会被一次性打乱、
    /// 无法归因。加法层让「新增的 335 个 class 生效」与「已覆盖的 87 个零变化」
    /// 两件事可分别验证。等基线在 CSS 路径上重建后，再切主从（A.4）。
    pub fn apply_path_filtered(
        &self,
        vars: &HashMap<String, String>,
        path: &[Key],
        style: &mut Style,
    ) -> usize {
        if path.is_empty() {
            return 0;
        }
        let mut hits: Vec<(u32, usize)> = Vec::new();
        for (i, r) in self.rules.iter().enumerate() {
            if matches_chain(&r.chain, path) {
                hits.push((r.spec, i));
            }
        }
        hits.sort_by_key(|&(s, i)| (s, i));
        let mut applied = 0;
        for (_, i) in hits {
            for (prop, value) in &self.rules[i].decls {
                if prop.starts_with("--") || style_field_set(style, prop) {
                    continue;
                }
                if let Some(v) = resolve_value(vars, value) {
                    style.apply(prop, &v);
                    applied += 1;
                }
            }
        }
        applied
    }
}

/// 尺寸系属性 → 百分号近似轴。`100%` 的包含块不会大于视口，故用视口轴
/// 是上界近似；inset/位移类属性返回 None（相对父盒，近似会放大到屏幕外）。
fn size_axis(prop: &str) -> Option<Axis> {
    match prop {
        "width" | "min-width" | "max-width" | "flex-basis" => Some(Axis::W),
        "height" | "min-height" | "max-height" => Some(Axis::H),
        _ => None,
    }
}

/// 主题变量值的求值轴：含 `vh` 的按高度（`--dialog-top`），其余按宽度。
fn var_axis(value: &str) -> Axis {
    if value.contains("vh") {
        Axis::H
    } else {
        Axis::W
    }
}

/// 该属性是否已有值（sheet.rs / inline style 已设过）。用 `Style` 的 pub 字段
/// 直接判（故无需改动 style.rs）；未知属性一律 false，交给 `Style::apply` 自行忽略。
fn style_field_set(s: &Style, prop: &str) -> bool {
    match prop {
        "width" => s.width.is_some(),
        "height" => s.height.is_some(),
        "min-width" => s.min_width.is_some(),
        "min-height" => s.min_height.is_some(),
        "max-width" => s.max_width.is_some(),
        "max-height" => s.max_height.is_some(),
        "padding" | "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
            s.padding.top != 0.0 || s.padding.right != 0.0 || s.padding.bottom != 0.0 || s.padding.left != 0.0
        }
        "margin" | "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
            s.margin.top != 0.0 || s.margin.right != 0.0 || s.margin.bottom != 0.0 || s.margin.left != 0.0
        }
        "gap" | "row-gap" | "column-gap" => s.gap[0] != 0.0 || s.gap[1] != 0.0,
        "flex-direction" => s.flex_direction.is_some(),
        "justify-content" => s.justify_content.is_some(),
        "align-items" => s.align_items.is_some(),
        "background" => s.background.is_some(),
        "border-color" => s.border_color.is_some(),
        "border-width" => s.border_width != 0.0,
        "border-radius" => s.border_radius != 0.0,
        "opacity" => s.opacity.is_some(),
        "color" => s.color.is_some(),
        "font-size" => s.font_size.is_some(),
        "font-family" => s.font_family.is_some(),
        "line-height" => s.line_height.is_some(),
        "text-align" => s.text_align.is_some(),
        "font-weight" => s.bold,
        _ => false,
    }
}

fn parse_chain(code: &str) -> Vec<Compound> {
    let mut out = Vec::new();
    for seg in code.split('|') {
        let f: Vec<&str> = seg.split(',').collect();
        if f.len() < 4 {
            continue;
        }
        let comb = match f[0].trim() {
            "c" => '>',
            "a" => '+',
            "s" => '~',
            "d" => 'd',
            _ => '\0',
        };
        // 伪元素规则（`::after` / `::before` / `::placeholder`…）修饰的是**生成内容**，
        // 不是元素本身；本框架无生成内容模型 → 整条规则丢弃（不猜）。
        // 若放行，`.toggle::after{width:18px;background:…}` 会把开关**旋钮**的样式
        // 套到**轨道**元素上（A.3 实测发现）。`::x` 与旧式 `:before/:after` 都要认，
        // 且两种字段位都查（编码器可能把 `::after` 归入伪类位）。
        let pe = format!(
            "{} {}",
            f.get(4).copied().unwrap_or(""),
            f.get(5).copied().unwrap_or("")
        );
        if pe.split_whitespace().any(|t| {
            t.starts_with("::")
                || matches!(
                    t,
                    ":before" | ":after" | ":first-line" | ":first-letter" | ":placeholder" | ":marker"
                )
        }) {
            return Vec::new();
        }
        let split_ws = |s: &str| -> Vec<String> {
            s.split_whitespace().map(|x| x.to_string()).collect()
        };
        out.push(Compound {
            comb,
            tag: f[1].trim().to_string(),
            id: f[2].trim().to_string(),
            classes: split_ws(f[3]),
            pseudos: split_ws(f.get(4).copied().unwrap_or("")),
            attrs: split_ws(f.get(6).copied().unwrap_or("")),
        });
    }
    out
}

/// 目标节点在最右（`path.last()`），祖先在前
fn matches_chain(chain: &[Compound], path: &[Key]) -> bool {
    if chain.is_empty() || path.is_empty() {
        return false;
    }
    go(chain, chain.len() as isize - 1, path, path.len() as isize - 1)
}

fn go(chain: &[Compound], ci: isize, path: &[Key], pi: isize) -> bool {
    if ci < 0 {
        return true;
    }
    if pi < 0 {
        return false;
    }
    let c = &chain[ci as usize];
    if !compound_matches(c, &path[pi as usize]) {
        return false;
    }
    if ci == 0 {
        return true;
    }
    match c.comb {
        '>' => pi >= 1 && go(chain, ci - 1, path, pi - 1),
        'd' | '\0' => (0..pi).rev().any(|pj| go(chain, ci - 1, path, pj)),
        // 兄弟组合静态不可判（树无兄弟信息）→ 不匹配，不猜
        _ => false,
    }
}

/// 伪类判定。**状态标记由调用方注入到 `Key.attrs`**（`:hover`/`:focus`/
/// `:focus-within`/`:disabled`）——规则表本身是静态的，运行期状态只能在
/// 匹配键上表达。M3.1 起 `:hover` 祖先链与 `:focus` 已接线；其余状态伪类
/// （`:active`/`:checked`/`:first-child`/`:has`…）仍静态不可判 → 不匹配。
fn pseudo_matches(p: &str, k: &Key) -> bool {
    if p == ":root" {
        return k.attrs.iter().any(|a| a == ":root");
    }
    if matches!(p, ":hover" | ":focus" | ":focus-within" | ":disabled") {
        return k.attrs.iter().any(|a| a == p);
    }
    if let Some(arg) = p.strip_prefix(":not(").and_then(|s| s.strip_suffix(')')) {
        return !negation_target_matches(arg, k);
    }
    false
}

/// `:not(...)` 的实参：只支持单个简单选择器（`.class` / `#id` / `:state` /
/// `[attr]` / tag）。实际样式里只有这三类用法；复合实参不猜。
fn negation_target_matches(arg: &str, k: &Key) -> bool {
    let a = arg.trim();
    if let Some(cls) = a.strip_prefix('.') {
        return k.classes.iter().any(|c| c == cls);
    }
    if let Some(id) = a.strip_prefix('#') {
        return k.id == id;
    }
    if a.starts_with(':') {
        // `:not(:disabled)` —— 只判状态标记，防止 `:not(:not(...))` 递归
        return k.attrs.iter().any(|x| x == a);
    }
    if let Some(attr) = a.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let want = attr.replace("%2C", ",");
        return k.attrs.iter().any(|x| *x == want);
    }
    !a.is_empty() && a.eq_ignore_ascii_case(&k.tag)
}

fn compound_matches(c: &Compound, k: &Key) -> bool {
    if !c.tag.is_empty() && !c.tag.eq_ignore_ascii_case(&k.tag) {
        return false;
    }
    if !c.id.is_empty() && c.id != k.id {
        return false;
    }
    for cls in &c.classes {
        if !k.classes.iter().any(|x| x == cls) {
            return false;
        }
    }
    for p in &c.pseudos {
        if !pseudo_matches(p, k) {
            return false;
        }
    }
    for a in &c.attrs {
        let want = a.replace("%2C", ",");
        if !k.attrs.iter().any(|x| *x == want) {
            return false;
        }
    }
    true
}

/// 视口上下文（A.4）：`vw`/`vh`/`%` 求值用，**逻辑 px**（与规则表同口径）。
///
/// `%` 的参照物按属性轴近似为视口尺寸：纯样式层拿不到包含块尺寸，
/// 而 `100%` 的包含块不会大于视口，故对 width/height 系属性是安全上界。
/// 对 inset（`left:calc(100% - 4px)`）不做近似——那是相对父盒的偏移，
/// 用视口会放大到屏幕外，宁可保持未解析（交给控件层既有锚定逻辑）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub w: f32,
    pub h: f32,
}

/// 视口参照轴：宽度系属性用 W，高度/纵向偏移用 H。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    W,
    H,
}

impl Viewport {
    fn axis(&self, a: Axis) -> f32 {
        match a {
            Axis::W => self.w,
            Axis::H => self.h,
        }
    }
}

/// `var(--x)` 代换（含 fallback）+ `calc()`/`clamp()` 求值；不可求值返回 `None`。
pub fn resolve_value(vars: &HashMap<String, String>, value: &str) -> Option<String> {
    resolve_value_vp(vars, value, None, None)
}

/// A.4：带视口的求值。`axis = None` 表示该属性**不近似百分号**
/// （inset 等相对父盒的量），此时含 `%` 的表达式返回 `None`（保持旧行为）；
/// `vw`/`vh` 只要有视口就照常求值。
pub fn resolve_value_vp(
    vars: &HashMap<String, String>,
    value: &str,
    vp: Option<Viewport>,
    axis: Option<Axis>,
) -> Option<String> {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    // var() 代换（嵌套 var 由外层循环兜住）
    while let Some(pos) = rest.find("var(") {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos + 4..];
        // A.31：括号配对扫描，不能取第一个 ')' —— fallback 里可能有
        // `var(--a, var(--b, x))` 这种嵌套，取首个 ')' 会把内层截断成半个
        // 表达式（截断后求值失败，整条声明被丢）。
        let end = matching_paren(tail)?;
        let inner = &tail[..end];
        let mut parts = split_args(inner).into_iter();
        let name = parts.next().unwrap_or("").trim();
        match vars.get(name) {
            Some(v) => out.push_str(v),
            None => {
                // A.31：CSS `var()` 的 fallback 语义 —— 变量缺失时用逗号后的
                // 回退值。此前缺此支持，`var(--ui-font, 'Microsoft YaHei',
                // sans-serif)` 在 `--ui-font` 未定义时整条 font-family 被丢弃，
                // body 于是无族可继承 ⇒ 字体族设置永远不生效。
                let fb: Vec<String> = parts.map(|s| s.trim().to_string()).collect();
                if fb.is_empty() {
                    return None;
                }
                out.push_str(&fb.join(", "));
            }
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    let out = out.trim().to_string();

    // A.4：长度表达式统一入口——calc / clamp / min / max，支持 vw/vh/%
    if ["calc", "clamp", "min", "max"]
        .iter()
        .any(|f| strip_fn(&out, f).is_some())
    {
        return Some(fmt_px(eval_length_expr(&out, vp, axis)?));
    }
    // 裸视口单位（`max-height:40vh`）：有视口即可定值
    if vp.is_some() && (out.ends_with("vw") || out.ends_with("vh")) {
        return Some(fmt_px(eval_length_expr(&out, vp, axis)?));
    }
    // 未求值的表达式（含 var 未解析/未知函数）→ 不可用
    if ["var(", "calc(", "clamp(", "min(", "max("]
        .iter()
        .any(|f| out.contains(f))
    {
        return None;
    }
    Some(out)
}

/// 长度表达式求值：`min()`/`max()` 逐参递归（参数可为 `calc(...)` 或裸长度）。
fn eval_length_expr(expr: &str, vp: Option<Viewport>, axis: Option<Axis>) -> Option<f32> {
    let s = expr.trim();
    if let Some(inner) = strip_fn(s, "calc") {
        return eval_px(inner.trim(), vp, axis);
    }
    if let Some(inner) = strip_fn(s, "clamp") {
        let args = split_args(inner);
        if args.len() != 3 {
            return None;
        }
        let lo = eval_length_expr(args[0], vp, axis)?;
        let val = eval_length_expr(args[1], vp, axis)?;
        let hi = eval_length_expr(args[2], vp, axis)?;
        return Some(val.max(lo).min(hi));
    }
    if let Some(inner) = strip_fn(s, "min") {
        let mut out = f32::INFINITY;
        for a in split_args(inner) {
            out = out.min(eval_length_expr(a, vp, axis)?);
        }
        return out.is_finite().then_some(out);
    }
    if let Some(inner) = strip_fn(s, "max") {
        let mut out = f32::NEG_INFINITY;
        for a in split_args(inner) {
            out = out.max(eval_length_expr(a, vp, axis)?);
        }
        return out.is_finite().then_some(out);
    }
    eval_px(s, vp, axis)
}

/// 从 `s` 起始（已跳过 `var(`）找到与开括号配对的 `)` 的下标（相对 `s`）。
///
/// 必须做深度计数：`var(--a, var(--b, x))` 里首个 `)` 属于内层 var，直接
/// 用它会把 fallback 截成 `var(--b, x` —— 求值失败后整条声明被丢弃。
fn matching_paren(s: &str) -> Option<usize> {
    let mut depth = 1usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_fn<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let s = s.trim();
    // 函数名后必须紧跟 '('：`minmax(` 不能被当成 `min(`（否则 grid 模板值
    // 会被按长度表达式误求值）。
    let rest = s.strip_prefix(name)?;
    if !rest.starts_with('(') || !s.ends_with(')') {
        return None;
    }
    Some(&rest[1..s.len() - name.len() - 1])
}

fn split_args(inner: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for (i, ch) in inner.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&inner[start..]);
    out
}

fn fmt_px(v: f32) -> String {
    if (v - v.round()).abs() < 0.01 {
        format!("{}px", v.round() as i64)
    } else {
        format!("{v}px")
    }
}

/// px 数值算术（+ - * / 与括号）。单位：px 吸收；vw/vh 需视口；
/// `%` 需视口 + 属性轴（`axis=None` 时不可用，见 `resolve_value_vp`）。
fn eval_px(expr: &str, vp: Option<Viewport>, axis: Option<Axis>) -> Option<f32> {
    let mut p = Px {
        cs: expr.chars().collect(),
        i: 0,
        vp,
        axis,
    };
    let v = p.expr()?;
    p.ws();
    if p.i != p.cs.len() {
        return None;
    }
    Some(v)
}

struct Px {
    cs: Vec<char>,
    i: usize,
    vp: Option<Viewport>,
    axis: Option<Axis>,
}

impl Px {
    fn ws(&mut self) {
        while self.i < self.cs.len() && self.cs[self.i].is_whitespace() {
            self.i += 1;
        }
    }

    fn expr(&mut self) -> Option<f32> {
        let mut v = self.term()?;
        loop {
            self.ws();
            match self.cs.get(self.i) {
                Some('+') => {
                    self.i += 1;
                    v += self.term()?;
                }
                Some('-') => {
                    self.i += 1;
                    v -= self.term()?;
                }
                _ => return Some(v),
            }
        }
    }

    fn term(&mut self) -> Option<f32> {
        let mut v = self.factor()?;
        loop {
            self.ws();
            match self.cs.get(self.i) {
                Some('*') => {
                    self.i += 1;
                    v *= self.factor()?;
                }
                Some('/') => {
                    self.i += 1;
                    let d = self.factor()?;
                    if d == 0.0 {
                        return None;
                    }
                    v /= d;
                }
                _ => return Some(v),
            }
        }
    }

    fn factor(&mut self) -> Option<f32> {
        self.ws();
        match self.cs.get(self.i) {
            Some('(') => {
                self.i += 1;
                let v = self.expr()?;
                self.ws();
                if self.cs.get(self.i) != Some(&')') {
                    return None;
                }
                self.i += 1;
                Some(v)
            }
            Some('-') => {
                self.i += 1;
                Some(-self.factor()?)
            }
            _ => {
                let start = self.i;
                while self.i < self.cs.len()
                    && (self.cs[self.i].is_ascii_digit() || self.cs[self.i] == '.')
                {
                    self.i += 1;
                }
                if start == self.i {
                    return None;
                }
                let num: String = self.cs[start..self.i].iter().collect();
                let v: f32 = num.parse().ok()?;
                // 单位：px 吸收；vw/vh 按视口比例；% 按属性轴比例
                // （axis=None 表示该属性不做百分号近似）；其它单位不支持算术
                let rest = &self.cs[self.i..];
                if rest.starts_with(&['p', 'x']) {
                    self.i += 2;
                } else if rest.starts_with(&['v', 'w']) {
                    self.i += 2;
                    return Some(v / 100.0 * self.vp?.w);
                } else if rest.starts_with(&['v', 'h']) {
                    self.i += 2;
                    return Some(v / 100.0 * self.vp?.h);
                } else if rest.first() == Some(&'%') {
                    self.i += 1;
                    return Some(v / 100.0 * self.vp?.axis(self.axis?));
                } else if self.i < self.cs.len() && self.cs[self.i].is_alphabetic() {
                    return None;
                }
                Some(v)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vline::style::Dim;

    const TBL: &str = "\
# t
1000\t,,,a,,,\twidth\t10px
2000\t,,,a b,,,\twidth\t20px
1000\t,,,a,,,\tcolor\tvar(--ink)
1000\t,,,\tx,,,\tpadding\t4px
1000\tc,,,x,,,|c,,,y,,,\twidth\t99px
1000\t,,,z,,,\theight\tvar(--missing)
";

    #[test]
    fn embedded_table_parses_all_rules() {
        let s = StyleSheet::embedded();
        assert!(s.len() > 600, "规则表应有数百条，实际 {}", s.len());
        assert!(!s.is_empty());
    }

    #[test]
    fn three_themes_resolve_distinctly() {
        let s = StyleSheet::embedded();
        let light = s.theme_vars("light");
        let dark = s.theme_vars("dark");
        let green = s.theme_vars("green");
        assert_eq!(light.get("--surface").map(String::as_str), Some("#ffffff"));
        assert_eq!(dark.get("--surface").map(String::as_str), Some("#252528"));
        assert_eq!(green.get("--surface").map(String::as_str), Some("#c7edcc"));
        // :root[data-theme] 的 b 权重高于裸 :root —— 写反会得到浅色值
        assert_ne!(light.get("--surface"), dark.get("--surface"));
        // 第四个 :root 块（字号等）应三座主题都生效
        assert!(light.contains_key("--ui-font-size"));
        assert!(dark.contains_key("--ui-font-size"));
    }

    #[test]
    fn var_substitution_and_calc_clamp() {
        let mut vars = HashMap::new();
        vars.insert("--a".to_string(), "10px".to_string());
        vars.insert("--ink".to_string(), "#e8e8ea".to_string());
        assert_eq!(resolve_value(&vars, "var(--ink)").as_deref(), Some("#e8e8ea"));
        assert_eq!(resolve_value(&vars, "calc(var(--a) - 2px)").as_deref(), Some("8px"));
        assert_eq!(resolve_value(&vars, "calc(2px * 3)").as_deref(), Some("6px"));
        assert_eq!(
            resolve_value(&vars, "clamp(4px, var(--a), 8px)").as_deref(),
            Some("8px")
        );
        // 缺失变量 / 未知单位 / 未知函数 → None（调用方跳过，不猜）
        assert_eq!(resolve_value(&vars, "var(--nope)"), None);
        assert_eq!(resolve_value(&vars, "calc(1rem + 1px)"), None);
        assert_eq!(resolve_value(&vars, "rgb(1,2,3)").as_deref(), Some("rgb(1,2,3)"));
    }

    #[test]
    fn cascade_specificity_and_source_order() {
        let s = StyleSheet::parse(TBL);
        let mut st = Style::default();
        let vars = HashMap::new();
        s.apply_path(&vars, &[Key::new("div", &["a", "b"])], &mut st);
        // .a.b (2000) 压过 .a (1000)
        assert_eq!(st.width, Some(Dim::Px(20.0)));
    }

    #[test]
    fn child_combinator_requires_direct_parent() {
        let s = StyleSheet::parse(TBL);
        let vars = HashMap::new();
        let mut direct = Style::default();
        s.apply_path(
            &vars,
            &[Key::new("div", &["x"]), Key::new("span", &["y"])],
            &mut direct,
        );
        assert_eq!(direct.width, Some(Dim::Px(99.0)));

        let mut nested = Style::default();
        s.apply_path(
            &vars,
            &[
                Key::new("div", &["x"]),
                Key::new("p", &["mid"]),
                Key::new("span", &["y"]),
            ],
            &mut nested,
        );
        assert_eq!(nested.width, None, "`>` 不得跨越中间祖先");
    }

    #[test]
    fn var_dependent_decl_skipped_when_var_missing() {
        let s = StyleSheet::parse(TBL);
        let mut st = Style::default();
        s.apply_path(&HashMap::new(), &[Key::new("i", &["z"])], &mut st);
        assert_eq!(st.height, None, "变量缺失的声明必须整条跳过");
    }

    #[test]
    fn state_pseudo_matches_only_with_injected_marker() {
        let s = StyleSheet::parse("1000\t,,,btn,:hover,\tcolor\t#ff0000\n");
        let plain = Key::new("b", &["btn"]);
        assert_eq!(s.match_count(&[plain.clone()]), 0, "无 :hover 标记不得命中");

        let mut hovered = Key::new("b", &["btn"]);
        hovered.attrs.push(":hover".to_string());
        let mut st = Style::default();
        assert_eq!(s.match_count(&[hovered.clone()]), 1);
        s.apply_path(&HashMap::new(), &[hovered], &mut st);
        assert_eq!(st.color, Some([1.0, 0.0, 0.0, 1.0]));
    }

    #[test]
    fn not_pseudo_excludes_disabled_and_classes() {
        let s = StyleSheet::parse(
            "1000\t,,,btn,:hover :not(.disabled) :not(:disabled),\tcolor\t#00ff00\n",
        );
        let vars = HashMap::new();
        let mut hovered = Key::new("b", &["btn"]);
        hovered.attrs.push(":hover".to_string());
        let mut st = Style::default();
        s.apply_path(&vars, &[hovered.clone()], &mut st);
        assert_eq!(st.color, Some([0.0, 1.0, 0.0, 1.0]), "未禁用时 :not 命中");

        // .disabled class → :not(.disabled) 失败，整条规则不应用
        let mut disabled_cls = hovered.clone();
        disabled_cls.classes.push("disabled".to_string());
        let mut st2 = Style::default();
        s.apply_path(&vars, &[disabled_cls], &mut st2);
        assert!(st2.color.is_none());

        // :disabled 状态标记 → :not(:disabled) 失败
        let mut disabled_state = hovered;
        disabled_state.attrs.push(":disabled".to_string());
        let mut st3 = Style::default();
        s.apply_path(&vars, &[disabled_state], &mut st3);
        assert!(st3.color.is_none());
    }

    #[test]
    fn unknown_pseudo_class_stays_unmatched() {
        let s = StyleSheet::parse("1000\t,,,btn,:checked,\tcolor\t#ff0000\n");
        let mut st = Style::default();
        s.apply_path(&HashMap::new(), &[Key::new("b", &["btn"])], &mut st);
        assert_eq!(s.match_count(&[Key::new("b", &["btn"])]), 0);
        assert!(st.color.is_none());
    }

    #[test]
    fn additive_layer_fills_only_unset_fields() {
        let s = StyleSheet::parse("1000\t,,,a,,,\twidth\t10px\n1000\t,,,a,,,\theight\t30px\n");
        let mut st = Style::default();
        st.width = Some(Dim::Px(99.0)); // 模拟 sheet.rs 已设
        let n = s.apply_path_filtered(&HashMap::new(), &[Key::new("d", &["a"])], &mut st);
        assert_eq!(st.width, Some(Dim::Px(99.0)), "已设属性不得被覆盖（回归基线保护）");
        assert_eq!(st.height, Some(Dim::Px(30.0)), "未设属性必须被填充");
        assert_eq!(n, 1);
    }

    #[test]
    fn pseudo_element_rules_are_dropped() {
        // `.t::after{width:18px}` 修饰的是**生成内容**（如开关旋钮），
        // 不能套到轨道元素本身——放行会把旋钮尺寸加到轨道上。
        let s = StyleSheet::parse("1000\t,,,t,,::after,\twidth\t18px\n1000\t,,,t,,,\theight\t10px\n");
        let mut st = Style::default();
        let n = s.apply_path(&HashMap::new(), &[Key::new("div", &["t"])], &mut st);
        assert_eq!(st.width, None, "::after 规则必须整条丢弃");
        assert_eq!(st.height, Some(Dim::Px(10.0)), "普通规则不受影响");
        assert_eq!(n, 1);
        assert_eq!(s.len(), 1, "伪元素规则不应进表");
    }

    /// 真样式表：A.2 对账出的「老 CSS 有规则、sheet.rs 没实现」的活缺陷类，
    /// 规则表里必须真有它们的声明——这是 335 个缺口可被覆盖的直接证据。
    #[test]
    fn real_sheet_covers_previously_unimplemented_classes() {
        let s = StyleSheet::embedded();
        for cls in [
            "tab",
            "tabbar-actions",
            "preview-toggle",
            "toggle",
            "stepper",
            "keycap",
            "print-root",
        ] {
            let n = s.class_decl_count(cls);
            assert!(n > 0, "class `{cls}` 在规则表里应有声明，实际 0 条");
        }
        // sheet.rs 覆盖不到、而真 CSS 大面积覆盖的面板类（会议/预览/跨文件查找）
        for cls in ["preview-body", "mm-result-md", "sif-bar", "mh-phase-text"] {
            assert!(s.class_decl_count(cls) > 0, "`{cls}` 应有声明");
        }
    }

    /// A.4 验收：规则生效率（全部声明属性都被认识的规则占比）≥ 95%。
    /// 这是「样式表不再被静默丢弃」的可回归指标；未达标时打印未认识属性明细。
    #[test]
    fn real_sheet_rule_effectiveness_meets_target() {
        let s = StyleSheet::embedded();
        let (ok, total) = s.rule_effectiveness();
        eprintln!(
            "[A.4] 规则生效率 {ok}/{total} = {:.1}%（目标 ≥95%）",
            ok as f32 * 100.0 / total as f32
        );
        if ok < total {
            eprintln!("[A.4] 未认识属性: {:?}", s.unsupported_props());
        }
        assert!(
            ok * 100 >= total * 95,
            "规则生效率 {ok}/{total} = {:.1}% < 95%；未认识属性: {:?}",
            ok as f32 * 100.0 / total as f32,
            s.unsupported_props()
        );
    }

    #[test]
    fn pseudo_element_rules_do_not_inflate_class_coverage() {
        // `.toggle::after` 之类的旋钮规则已剔除，但 `.toggle` 本体规则仍在
        let s = StyleSheet::embedded();
        assert!(s.class_decl_count("toggle") > 0);
        let after = StyleSheet::parse("1000\t,,,x,,::after,\twidth\t9px\n");
        assert_eq!(after.class_decl_count("x"), 0, "伪元素规则不得计入覆盖面");
    }

    #[test]
    fn real_sheet_matches_child_combinator_over_ancestor_chain() {
        let s = StyleSheet::embedded();
        let vars = s.theme_vars("dark");
        let path = [
            Key::new("div", &["app-shell"]),
            Key::new("div", &["titlebar"]),
        ];
        let mut st = Style::default();
        let n = s.apply_path_filtered(&vars, &path, &mut st);
        assert!(n > 0, "titlebar 应命中样式（真表内存在 .app-shell .titlebar 类规则）");
    }
}
