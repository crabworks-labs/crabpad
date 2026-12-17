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
//! `:focus-within`/`:active`/`:disabled` 标记参与匹配；`:not(...)` 的简单选择器
//! 实参同样可判。仍静态不可判的一律不猜：完整伪类/兄弟组合；有界媒体条件
//! 则使用每帧视口与宿主明暗/减弱运动偏好，不把未知条件当作无条件规则。

use std::collections::HashMap;
#[cfg(any(feature = "product-compat", test))]
use std::sync::OnceLock;
use std::sync::Arc;

use super::style::Style;

/// 热路径伪类与媒体标志位掩码（替代每帧全树分配 `":hover"` / `"__nth-child=N"` 等字符串）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PseudoFlags(pub u16);

impl PseudoFlags {
    pub const ROOT: u16 = 1 << 0;
    pub const HOVER: u16 = 1 << 1;
    pub const ACTIVE: u16 = 1 << 2;
    pub const FOCUS: u16 = 1 << 3;
    pub const FOCUS_WITHIN: u16 = 1 << 4;
    pub const DISABLED: u16 = 1 << 5;
    pub const ENABLED: u16 = 1 << 6;
    pub const CHECKED: u16 = 1 << 7;
    pub const FIRST_CHILD: u16 = 1 << 8;
    pub const LAST_CHILD: u16 = 1 << 9;
    pub const ONLY_CHILD: u16 = 1 << 10;
    pub const EMPTY: u16 = 1 << 11;
    pub const MEDIA_DARK: u16 = 1 << 12;
    pub const MEDIA_REDUCED_MOTION: u16 = 1 << 13;

    #[inline]
    pub fn insert(&mut self, bit: u16) {
        self.0 |= bit;
    }

    #[inline]
    pub fn contains(self, bit: u16) -> bool {
        (self.0 & bit) != 0
    }
}

/// 节点匹配键：选择器可静态判定的部分
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Key {
    pub tag: String,
    pub id: String,
    pub classes: Vec<String>,
    /// 热路径伪类与根媒体状态位掩码
    pub pseudos: PseudoFlags,
    /// 1-based 元素兄弟序号（0 表示未知/未设置）
    pub nth_child: u32,
    /// 1-based 倒序元素兄弟序号（0 表示未知/未设置）
    pub nth_last_child: u32,
    /// 属性选择器命中用（同时向后兼容调用方手工塞入 `":hover"` 等标记的单测）
    pub attrs: Vec<String>,
    /// Shared element sibling keys from the current tree snapshot; text/comment
    /// anchors are excluded. Entries do not point back to the shared list.
    pub siblings: Option<(Arc<[Key]>, usize)>,
}

impl Key {
    pub fn new(tag: &str, classes: &[&str]) -> Self {
        Self {
            tag: tag.to_string(),
            id: String::new(),
            classes: classes.iter().map(|c| c.to_string()).collect(),
            pseudos: PseudoFlags::default(),
            nth_child: 0,
            nth_last_child: 0,
            attrs: Vec::new(),
            siblings: None,
        }
    }

    /// 文档根（`:root` 与主题属性挂在这里）
    pub fn root(theme: &str) -> Self {
        let mut attrs = Vec::new();
        if theme != "light" {
            attrs.push(format!("data-theme='{theme}'"));
        }
        let mut pseudos = PseudoFlags(PseudoFlags::ROOT);
        if theme == "dark" {
            pseudos.insert(PseudoFlags::MEDIA_DARK);
        }
        Self {
            tag: "html".to_string(),
            id: String::new(),
            classes: Vec::new(),
            pseudos,
            nth_child: 0,
            nth_last_child: 0,
            attrs,
            siblings: None,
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

#[derive(Clone, Debug)]
enum MediaOp { All, Print, Dark, Motion, Landscape, Size(char,char,f32), Not, And, Or }

#[derive(Clone, Debug)]
struct MediaCondition(Vec<MediaOp>);

impl MediaCondition {
    fn parse(code:&str) -> Option<Self> {
        if code.len()>4096 { return None; }
        let mut ops=Vec::new();
        let mut depth=0usize;
        for token in code.split_whitespace() {
            let op=match token {
                "all" | "screen" => MediaOp::All, "print" => MediaOp::Print,
                "dark" => MediaOp::Dark, "motion" => MediaOp::Motion, "landscape" => MediaOp::Landscape,
                "!" if depth>=1 => MediaOp::Not,
                "&" if depth>=2 => MediaOp::And,
                "|" if depth>=2 => MediaOp::Or,
                _ => {
                    let axis=token.chars().next()?;
                    if !matches!(axis,'w'|'h') { return None; }
                    let tail=&token[1..];
                    let (operator,value)=if let Some(value)=tail.strip_prefix(">=") { ('>',value) }
                        else if let Some(value)=tail.strip_prefix("<=") { ('<',value) }
                        else if let Some(value)=tail.strip_prefix('=') { ('=',value) } else { return None; };
                    let value=value.parse::<f32>().ok().filter(|value|value.is_finite() && *value>=0.0)?;
                    MediaOp::Size(axis,operator,value)
                },
            };
            match op { MediaOp::Not => {}, MediaOp::And|MediaOp::Or => depth-=1, _ => depth+=1 }
            ops.push(op);
            if depth>32 || ops.len()>256 { return None; }
        }
        (depth==1).then_some(Self(ops))
    }

    fn matches(&self,vp:Option<Viewport>,dark:bool,reduced_motion:bool) -> bool {
        let mut stack=Vec::<Option<bool>>::new();
        for op in &self.0 {
            match *op {
                MediaOp::Not => { let value=stack.pop().unwrap(); stack.push(value.map(|value|!value)); },
                MediaOp::And|MediaOp::Or => {
                    let (right,left)=(stack.pop().unwrap(),stack.pop().unwrap());
                    let value=match op {
                        MediaOp::And if left==Some(false) || right==Some(false) => Some(false),
                        MediaOp::Or if left==Some(true) || right==Some(true) => Some(true),
                        _ => left.zip(right).map(|(left,right)|if matches!(op,MediaOp::And) {left&&right} else {left||right}),
                    };
                    stack.push(value);
                },
                MediaOp::All => stack.push(Some(true)), MediaOp::Print => stack.push(Some(false)),
                MediaOp::Dark => stack.push(Some(dark)), MediaOp::Motion => stack.push(Some(reduced_motion)),
                MediaOp::Landscape => stack.push(vp.map(|vp|vp.w>vp.h)),
                MediaOp::Size(axis,operator,value) => stack.push(vp.map(|vp| {
                    let size=if axis=='w' {vp.w} else {vp.h};
                    match operator { '>' => size>=value, '<' => size<=value, _ => size==value }
                })),
            }
        }
        stack.pop()==Some(Some(true))
    }
}

fn media_matches(conditions:&[Option<MediaCondition>],vp:Option<Viewport>,path:&[Key]) -> bool {
    if conditions.is_empty() { return true; }
    let root=path.first();
    let dark=root.is_some_and(|key| key.pseudos.contains(PseudoFlags::MEDIA_DARK)
        || key.attrs.iter().any(|attr| attr=="__media-dark"
            || attr.starts_with("data-theme=") && attr.contains("dark")));
    let reduced_motion=root.is_some_and(|key| key.pseudos.contains(PseudoFlags::MEDIA_REDUCED_MOTION)
        || key.attrs.iter().any(|attr| attr=="__media-reduced-motion"));
    conditions.iter().all(|condition|condition.as_ref().is_some_and(|condition|condition.matches(vp,dark,reduced_motion)))
}

fn declaration(prop:&str) -> (&str,bool) {
    prop.strip_prefix('!').map_or((prop,false),|prop|(prop,true))
}

pub(crate) fn inline_declaration(value:&str) -> (&str,bool) {
    let trimmed=value.trim_end();
    if let Some(index)=trimmed.rfind('!') {
        if trimmed[index+1..].trim().eq_ignore_ascii_case("important") { return (trimmed[..index].trim_end(),true); }
    }
    (value,false)
}

#[derive(Debug, Clone)]
struct Rule {
    spec: u32,
    chain: Vec<Compound>,
    decls: Vec<(String, String)>,
    conditions: Vec<Option<MediaCondition>>,
}

#[derive(Clone, Debug, Default)]
struct RuleIndex {
    fallback: Vec<usize>,
    ids: HashMap<String, Vec<usize>>,
    classes: HashMap<String, Vec<usize>>,
    tags: HashMap<String, Vec<usize>>,
}

impl RuleIndex {
    fn new(rules: &[Rule], vars_only: bool) -> Self {
        let mut index = Self::default();
        for (id, rule) in rules.iter().enumerate() {
            if vars_only && !rule.decls.iter().any(|(prop, _)| declaration(prop).0.starts_with("--")) { continue; }
            let Some(target) = rule.chain.last() else { continue; };
            // Only mandatory terms of the rightmost compound narrow candidates.
            // Pseudos, sibling/ancestor scope and media still use the full matcher.
            let list = if !target.id.is_empty() { index.ids.entry(target.id.clone()).or_default() }
                else if let Some(class) = target.classes.first() { index.classes.entry(class.clone()).or_default() }
                else if !target.tag.is_empty() && target.tag != "*" { index.tags.entry(target.tag.to_ascii_lowercase()).or_default() }
                else { &mut index.fallback };
            list.push(id);
        }
        index
    }

    fn candidates(&self, key: &Key) -> Vec<usize> {
        let mut result = self.fallback.clone();
        if let Some(ids) = self.ids.get(&key.id) { result.extend(ids); }
        for class in &key.classes {
            if let Some(ids) = self.classes.get(class) { result.extend(ids); }
        }
        if let Some(ids) = self.tags.get(&key.tag.to_ascii_lowercase()) { result.extend(ids); }
        result.sort_unstable();
        result.dedup();
        result
    }
}

#[derive(Clone, Debug, Default)]
pub struct StyleSheet {
    rules: Vec<Rule>,
    rule_index: RuleIndex,
    variable_index: RuleIndex,
    /// `@keyframes` 定义（编译表中的 `@name\tprogress\tprop\tvalue…` 行，按定义
    /// 分组）。同名定义按 CSS「后者整体替换」语义在 collect_keyframes 里决胜。
    pub(crate) keyframes: Vec<KeyframesDef>,
    /// 是否有**非纯 `:root` 规则**里的自定义属性声明。没有（应用表就是这种：
    /// 50 条 `--x` 全在 `:root` 块）则元素级变量级联对非根节点恒无贡献，
    /// `vars_for_path` 可整段跳过——那是每个节点一次全表扫描，不能白花。
    scoped_vars: bool,
    /// Document preflight rules remain applicable outside component-class scopes.
    globals: Option<Box<StyleSheet>>,
}

/// 一条 `@keyframes` 定义：编译表相邻同名行聚合；stops 保持表内顺序（采样时排序）。
#[derive(Clone, Debug)]
pub struct KeyframesDef {
    pub name: String,
    pub stops: Vec<(u32, Vec<(String, String)>)>,
    conditions: Vec<Option<MediaCondition>>,
}

type FallbackStyles = fn(&str, &[&str], &[&str], bool, super::sheet::ThemeKind, (f32, f32)) -> Style;

#[derive(Clone, Debug)]
pub struct StyleSet {
    pub ua: Arc<StyleSheet>,
    pub components: Arc<StyleSheet>,
    pub author: Arc<StyleSheet>,
    pub theme: Arc<StyleSheet>,
    pub(crate) fallback: FallbackStyles,
    pub(crate) scoped_components: bool,
    /// Host-confirmed media environment; viewport is sampled at every resolve.
    pub dark: bool,
    pub reduced_motion: bool,
}

impl Default for StyleSet {
    fn default() -> Self { Self::new("", "", "", "") }
}

impl StyleSet {
    pub fn new(ua: &str, components: &str, author: &str, theme: &str) -> Self {
        Self {
            ua: Arc::new(StyleSheet::parse(ua)),
            components: Arc::new(StyleSheet::parse(components)),
            author: Arc::new(StyleSheet::parse(author)),
            theme: Arc::new(StyleSheet::parse(theme)),
            fallback: super::sheet::resolve,
            scoped_components: false,
            dark: false,
            reduced_motion: false,
        }
    }

    #[cfg(any(feature = "product-compat", test))]
    pub fn product() -> Self {
        static SET: OnceLock<StyleSet> = OnceLock::new();
        SET.get_or_init(|| Self {
            ua: Arc::new(StyleSheet::default()),
            components: Arc::new(StyleSheet::naive().clone()),
            author: Arc::new(StyleSheet::embedded().clone()),
            theme: Arc::new(StyleSheet::default()),
            fallback: super::product_sheet::resolve,
            scoped_components: true,
            dark: false,
            reduced_motion: false,
        }).clone()
    }
}

impl StyleSheet {
    /// 进程内单例：规则表编进二进制（`include_str!`），解析一次
    #[cfg(any(feature = "product-compat", test))]
    pub fn embedded() -> &'static StyleSheet {
        static S: OnceLock<StyleSheet> = OnceLock::new();
        S.get_or_init(|| StyleSheet::parse(include_str!("native-styles.tbl")))
    }

    /// naive-ui 规则表（`native-naive.tbl`）：构建期经 css-render 的 SSR 通道
    /// 提取，与 `embedded()` 同口径。分表的原因有两个：应用 CSS 对**全树**每个
    /// 节点匹配，naive 规则只对 `n-*` 子树有意义，合表会让每个 chrome 节点
    /// 多扫 560 条；且两张表的来源/更新节奏不同（前者随 ui/src 样式，后者随
    /// naive-ui 版本），分开才能各自对账。
    #[cfg(any(feature = "product-compat", test))]
    pub fn naive() -> &'static StyleSheet {
        static S: OnceLock<StyleSheet> = OnceLock::new();
        S.get_or_init(|| StyleSheet::parse(include_str!("native-naive.tbl")))
    }

    /// 解析 TSV 规则表（见文件头注释与 `backend/crates/crabpad-tools/src/styles.rs` 的行格式）
    pub fn parse(src: &str) -> Self {
        let mut rules = Vec::new();
        let mut keyframes: Vec<KeyframesDef> = Vec::new();
        let mut conditions:Vec<Option<MediaCondition>>=Vec::new();
        for line in src.lines() {
            let line = line.trim_end_matches(['\r', '\n']);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            if line.starts_with('@') {
                // A declared animation may itself be named "media" or "endmedia".
                // A stop has a progress and declaration pairs; control records do not.
                let named_stop = f.len() >= 4 && f.len() % 2 == 0
                    && f[1].parse::<u32>().is_ok_and(|x| x <= 10000)
                    && keyframes.last().is_some_and(|k| k.name == &f[0][1..]);
                if f[0]=="@media" && !named_stop {
                    conditions.push(if f.len()==2 && conditions.len()<16 { MediaCondition::parse(f[1]) } else { None });
                    continue;
                }
                if f[0]=="@endmedia" && !named_stop { if f.len() == 1 { conditions.pop(); } continue; }
                if f.len() == 2 && f[0] == "@keyframes" {
                    let name = f[1].trim();
                    if !name.is_empty() && name.len() <= 128 && keyframes.len() < 128 {
                        keyframes.push(KeyframesDef { name: name.to_string(), stops: Vec::new(), conditions: conditions.clone() });
                    }
                    continue;
                }
                if f.len() < 4 || f.len() > 514 || f.len() % 2 != 0 { continue; }
                let Ok(progress) = f[1].trim().parse::<u32>() else { continue };
                if progress > 10000 { continue; }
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
                let name = line[1..].split('\t').next().unwrap_or("").to_string();
                if decls.is_empty() || name.is_empty() || name.len() > 128 { continue; }
                let room = keyframes.len() < 128;
                match keyframes.last_mut() {
                    Some(def) if def.name == name && def.stops.len() < 1024 => def.stops.push((progress, decls)),
                    Some(def) if def.name == name => {},
                    _ if room => keyframes.push(KeyframesDef { name, stops: vec![(progress, decls)], conditions:conditions.clone() }),
                    _ => {},
                }
                continue;
            }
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
                rules.push(Rule { spec, chain, decls, conditions:conditions.clone() });
            }
        }
        let is_root_only = |r: &Rule| r.chain.iter().all(|c| c.pseudos.iter().any(|p| p == ":root"));
        let scoped_vars = rules
            .iter()
            .any(|r| !is_root_only(r) && r.decls.iter().any(|(p, _)| declaration(p).0.starts_with("--")));
        let global_rules: Vec<Rule> = rules.iter().filter(|rule| {
            rule.chain.first().is_some_and(|first| {
                first.tag == "body" && rule.chain.iter().all(|part| part.classes.is_empty() && part.id.is_empty())
            })
        }).cloned().collect();
        let globals = (!global_rules.is_empty()).then(|| Box::new(Self {
            scoped_vars: global_rules.iter().any(|rule| rule.decls.iter().any(|(prop, _)| declaration(prop).0.starts_with("--"))),
            rule_index: RuleIndex::new(&global_rules, false),
            variable_index: RuleIndex::new(&global_rules, true),
            rules: global_rules,
            keyframes: Vec::new(),
            globals: None,
        }));
        let rule_index = RuleIndex::new(&rules, false);
        let variable_index = RuleIndex::new(&rules, true);
        Self { rules, rule_index, variable_index, keyframes, scoped_vars, globals }
    }

    /// 后定义整体替换先定义（CSS @keyframes 同名语义）；跨表按调用顺序累积。
    pub fn collect_keyframes(&self, set: &mut super::animation::KeyframeSet) {
        self.collect_keyframes_at(set,None,&[])
    }

    pub(crate) fn collect_keyframes_at(&self,set:&mut super::animation::KeyframeSet,vp:Option<Viewport>,path:&[Key]) {
        for def in &self.keyframes {
            if media_matches(&def.conditions,vp,path) { set.insert(&def.name, &def.stops); }
        }
    }

    pub(crate) fn document_rules(&self) -> Option<&StyleSheet> {
        self.globals.as_deref()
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
        self.theme_vars_at(&Key::root(theme),vp)
    }

    pub(crate) fn theme_vars_at(&self,root:&Key,vp:Option<Viewport>) -> HashMap<String,String> {
        let mut hits: Vec<(u32, usize)> = Vec::new();
        for (i, r) in self.rules.iter().enumerate() {
            if matches_chain(&r.chain, std::slice::from_ref(root)) && media_matches(&r.conditions,vp,std::slice::from_ref(root)) {
                hits.push((r.spec, i));
            }
        }
        hits.sort_by_key(|&(s, i)| (s, i));
        let mut vars: HashMap<String, String> = HashMap::new();
        for important in [false,true] {
            for &(_,i) in &hits {
                for (prop, value) in &self.rules[i].decls {
                    let (prop,priority)=declaration(prop);
                    if priority!=important {continue;}
                    if let Some(name) = prop.strip_prefix("--") {
                        let axis = vp.map(|_| var_axis(value));
                        let v = resolve_value_vp(&vars, value, vp, axis).unwrap_or_else(|| value.clone());
                        vars.insert(format!("--{name}"), v);
                    }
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

    /// 元素级自定义属性级联：本元素命中规则里的 `--x` 声明按层叠序求值，
    /// 结果写入 `base` 的副本返回；无变量声明时返回 `None`（调用方沿用祖先
    /// 环境引用，不为每个节点复制整张表）。
    ///
    /// 为什么需要：naive-ui 把**每个实例**的主题值经 cssVars 写成组件根元素的
    /// inline `--n-*`（useTheme → `style: this.cssVars`），子树规则再以
    /// `var(--n-*)` 消费。CSS 自定义属性是**继承**的，且先于普通声明求值，
    /// 所以必须在应用本节点普通声明之前把祖先环境 + 本节点声明合成完。
    ///
    /// 变量值不做 `%` 的视口近似（`axis = None`）：自定义属性无类型，`50%` 的
    /// 参照物取决于**消费处**（`translateY(-50%)` 是自身高度），提前按视口
    /// 定值会把位移算到屏幕外。
    pub fn vars_for_path(
        &self,
        base: &HashMap<String, String>,
        path: &[Key],
        vp: Option<Viewport>,
    ) -> Option<HashMap<String, String>> {
        vars_for_sheets_path(&[self], base, path, vp)
    }

    fn apply_path_inner(
        &self,
        vars: &HashMap<String, String>,
        path: &[Key],
        style: &mut Style,
        vp: Option<Viewport>,
    ) -> usize {
        apply_sheets_path_inner(&[self], vars, path, style, vp)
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

    /// 历史 A.4 名称覆盖率：全部非 `--` 属性在台账中登记的规则数。
    /// 不校验值，也不证明登记项已有渲染/交互消费者。
    pub fn rule_effectiveness(&self) -> (usize, usize) {
        let ok = self.rules.iter().filter(|rule| rule.decls.iter()
            .filter(|(property, _)| !declaration(property).0.starts_with("--"))
            .all(|(property, _)| Style::recognizes_property(declaration(property).0))).count();
        (ok, self.rules.len())
    }

    /// 未被认识的声明属性及出现次数（生效率对账的诊断明细，降序）。
    pub fn unsupported_props(&self) -> Vec<(String, usize)> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for r in &self.rules {
            for (p, _) in &r.decls {
                let p=declaration(p).0;
                if p.starts_with("--") {
                    continue;
                }
                if !Style::recognizes_property(p) {
                    *counts.entry(p.to_string()).or_default() += 1;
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
            if matches_chain(&r.chain, path) && media_matches(&r.conditions,None,path) {
                hits.push((r.spec, i));
            }
        }
        hits.sort_by_key(|&(s, i)| (s, i));
        let mut applied = 0;
        for (_, i) in hits {
            for (prop, value) in &self.rules[i].decls {
                let (prop,_)=declaration(prop);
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

#[cfg(test)]
std::thread_local! { static MATCH_RULE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// 分表只影响扫描范围，不是 CSS cascade layer。先按 specificity，平手再按
/// 调用方给的表源序（naive → 作者）与表内源序；共享原有选择器匹配器。
fn matching_rules<'a>(
    sheets: &[&'a StyleSheet],
    path: &[Key],
    vars_only: bool,
    vp: Option<Viewport>,
) -> Vec<&'a Rule> {
    let mut hits = Vec::new();
    if path.is_empty() {
        return hits;
    }
    for sheet in sheets {
        if vars_only && !sheet.scoped_vars {
            continue;
        }
        let index = if vars_only { &sheet.variable_index } else { &sheet.rule_index };
        for id in index.candidates(path.last().unwrap()) {
            let rule = &sheet.rules[id];
            #[cfg(test)]
            MATCH_RULE_VISITS.with(|visits| visits.set(visits.get() + 1));
            if matches_chain(&rule.chain, path) && media_matches(&rule.conditions,vp,path) {
                hits.push(rule);
            }
        }
    }
    // 稳定排序：相同 specificity 保留插入顺序，即表源序 + 表内源序。
    hits.sort_by_key(|rule| rule.spec);
    hits
}

/// 与单表同一求值/应用路径；合并命中规则，绝不先应用完整 naive 再应用作者表。
pub(crate) fn apply_sheets_path_vp(
    sheets: &[&StyleSheet],
    vars: &HashMap<String, String>,
    path: &[Key],
    style: &mut Style,
    vp: Viewport,
) -> usize {
    apply_sheets_path_inner(sheets, vars, path, style, Some(vp))
}

fn apply_sheets_path_inner(
    sheets: &[&StyleSheet],
    vars: &HashMap<String, String>,
    path: &[Key],
    style: &mut Style,
    vp: Option<Viewport>,
) -> usize {
    /// 静态声明快路径判定：不含 `var(` / `calc(` / `clamp(` / `min(` / `max(` 且不以 `vw`/`vh` 结尾。
    /// 命中时可直接按 `&str` 喂给 `Style::apply`，零堆分配、零二次扫描。
    #[inline]
    fn is_static_css_value(value: &str) -> bool {
        let trimmed = value.trim();
        !trimmed.ends_with("vw")
            && !trimmed.ends_with("vh")
            && !trimmed.contains("var(")
            && !trimmed.contains("calc(")
            && !trimmed.contains("clamp(")
            && !trimmed.contains("min(")
            && !trimmed.contains("max(")
    }

    let mut applied = 0;
    let rules=matching_rules(sheets,path,false,vp);
    for important in [false,true] {
        for rule in &rules {
            for (prop, value) in &rule.decls {
                let (prop,priority)=declaration(prop);
                if priority!=important || prop.starts_with("--") { continue; }
                if is_static_css_value(value) {
                    style.apply(prop, value.trim());
                    applied += 1;
                    continue;
                }
                let axis = vp.and_then(|_| size_axis(prop));
                if let Some(v) = resolve_value_vp(vars, value, vp, axis) {
                    style.apply(prop, &v);
                    applied += 1;
                }
            }
        }
    }
    applied
}

pub(crate) fn apply_sheets_important_path(sheets:&[&StyleSheet],vars:&HashMap<String,String>,path:&[Key],style:&mut Style,vp:Viewport) {
    for rule in matching_rules(sheets,path,false,Some(vp)) {
        for (prop,value) in &rule.decls {
            let (prop,important)=declaration(prop);
            if !important || prop.starts_with("--") { continue; }
            if let Some(value)=resolve_value_vp(vars,value,Some(vp),size_axis(prop)) { style.apply(prop,&value); }
        }
    }
}

pub(crate) fn important_vars_for_sheets(sheets:&[&StyleSheet],base:&HashMap<String,String>,path:&[Key],vp:Viewport) -> Option<HashMap<String,String>> {
    let hits=matching_rules(sheets,path,true,Some(vp));
    if !hits.iter().any(|rule|rule.decls.iter().any(|(prop,_)|prop.starts_with("!--"))) { return None; }
    let mut vars=base.clone();
    for rule in hits {
        for (prop,value) in &rule.decls {
            let Some(prop)=prop.strip_prefix('!').filter(|prop|prop.starts_with("--")) else {continue};
            let value=resolve_value_vp(&vars,value,Some(vp),None).unwrap_or_else(||value.clone());
            vars.insert(prop.into(),value);
        }
    }
    Some(vars)
}

/// 元素级变量与普通声明使用同一跨表级联序；无命中不复制祖先环境。
pub(crate) fn vars_for_sheets_path(
    sheets: &[&StyleSheet],
    base: &HashMap<String, String>,
    path: &[Key],
    vp: Option<Viewport>,
) -> Option<HashMap<String, String>> {
    let hits = matching_rules(sheets, path, true, vp);
    if hits.is_empty() {
        return None;
    }
    let mut env = base.clone();
    for important in [false,true] {
        for rule in &hits {
            for (prop, value) in &rule.decls {
                let (prop,priority)=declaration(prop);
                if priority!=important { continue; }
                let Some(name) = prop.strip_prefix("--") else { continue };
                let v = resolve_value_vp(&env, value, vp, None).unwrap_or_else(|| value.clone());
                env.insert(format!("--{name}"), v);
            }
        }
    }
    Some(env)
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
        "border-radius" => s.radius_value() != super::style::Dim::Px(0.0),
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
            return Vec::new(); // 缺段不能缩成另一条有效选择器。
        }
        let comb = match f[0].trim() {
            "c" => '>',
            "a" => '+',
            "s" => '~',
            "d" => 'd',
            "" => '\0',
            _ => return Vec::new(),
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
        let c = Compound {
            comb,
            tag: f[1].trim().to_string(),
            id: f[2].trim().to_string(),
            classes: split_ws(f[3]),
            pseudos: split_ws(f.get(4).copied().unwrap_or("")),
            attrs: split_ws(f.get(6).copied().unwrap_or("")),
        };
        if c.tag.is_empty() && c.id.is_empty() && c.classes.is_empty()
            && c.pseudos.is_empty() && c.attrs.is_empty()
        {
            return Vec::new(); // 只有显式 * 才是通配，空 compound 不是。
        }
        out.push(c);
    }
    out
}

/// 目标节点在最右（`path.last()`），祖先在前
fn matches_chain(chain: &[Compound], path: &[Key]) -> bool {
    if chain.is_empty() || path.is_empty() || chain.len() > 128 { return false; }
    let mut budget = 8192;
    let pi = path.len() - 1;
    go(chain, chain.len() - 1, path, pi, &path[pi], None, &mut budget)
}

fn go(chain: &[Compound], ci: usize, path: &[Key], pi: usize, key: &Key,
    sibling: Option<(&[Key], usize)>, budget: &mut usize) -> bool {
    if *budget == 0 { return false; }
    *budget -= 1;
    let c = &chain[ci];
    if !compound_matches(c, key) { return false; }
    if ci == 0 { return true; }
    match c.comb {
        '>' => pi > 0 && go(chain, ci - 1, path, pi - 1, &path[pi - 1], None, budget),
        'd' | '\0' => (0..pi).rev().any(|parent| go(chain, ci - 1, path, parent, &path[parent], None, budget)),
        '+' | '~' => {
            let siblings = sibling.or_else(|| key.siblings.as_ref().map(|(keys, index)| (keys.as_ref(), *index)));
            let Some((keys, index)) = siblings.filter(|(keys, index)| *index < keys.len()) else { return false; };
            if c.comb == '+' {
                index > 0 && go(chain, ci - 1, path, pi, &keys[index - 1], Some((keys, index - 1)), budget)
            } else {
                (0..index).rev().any(|index| go(chain, ci - 1, path, pi, &keys[index], Some((keys, index)), budget))
            }
        },
        _ => false,
    }
}

/// 伪类判定。**状态标记由调用方注入到 `Key.attrs`**（`:hover`/`:focus`/
/// `:focus-within`/`:active`/`:disabled`）——规则表本身是静态的，运行期状态只能在
/// 匹配键上表达。Tree 也按元素兄弟位置注入 first/last/only-child；其余
/// 未接线的伪类（`:checked`/`:has`…）不匹配。
fn pseudo_matches(p: &str, k: &Key) -> bool {
    let flag = match p {
        ":root" => Some(PseudoFlags::ROOT),
        ":hover" => Some(PseudoFlags::HOVER),
        ":active" => Some(PseudoFlags::ACTIVE),
        ":focus" => Some(PseudoFlags::FOCUS),
        ":focus-within" => Some(PseudoFlags::FOCUS_WITHIN),
        ":disabled" => Some(PseudoFlags::DISABLED),
        ":enabled" => Some(PseudoFlags::ENABLED),
        ":checked" => Some(PseudoFlags::CHECKED),
        ":empty" => Some(PseudoFlags::EMPTY),
        ":first-child" => Some(PseudoFlags::FIRST_CHILD),
        ":last-child" => Some(PseudoFlags::LAST_CHILD),
        ":only-child" => Some(PseudoFlags::ONLY_CHILD),
        _ => None,
    };
    if let Some(bit) = flag {
        return k.pseudos.contains(bit) || (!k.attrs.is_empty() && k.attrs.iter().any(|a| a == p));
    }
    if let Some(expression) = p.strip_prefix(":nth-child(").and_then(|value| value.strip_suffix(')')) {
        let index = if k.nth_child > 0 {
            k.nth_child as i64
        } else if let Some(n) = k.attrs.iter().find_map(|value| value.strip_prefix("__nth-child=")?.parse::<i64>().ok()) {
            n
        } else {
            return false;
        };
        return nth_matches(expression, index);
    }
    if let Some(expression) = p.strip_prefix(":nth-last-child(").and_then(|value| value.strip_suffix(')')) {
        let index = if k.nth_last_child > 0 {
            k.nth_last_child as i64
        } else if let Some(n) = k.attrs.iter().find_map(|value| value.strip_prefix("__nth-last-child=")?.parse::<i64>().ok()) {
            n
        } else {
            return false;
        };
        return nth_matches(expression, index);
    }
    for (prefix, negate) in [(":not(", true), (":is(", false), (":where(", false)] {
        if let Some(arg) = p.strip_prefix(prefix).and_then(|value| value.strip_suffix(')')) {
            let decoded = arg.replace("%2C", ",");
            let args = split_args(&decoded);
            if args.is_empty() || args.len() > 16 || decoded.len() > 2048 { return false; }
            let Some(matches) = args.iter().map(|arg| simple_selector_matches(arg.trim(), k))
                .collect::<Option<Vec<_>>>() else { return false; };
            let matched = matches.into_iter().any(|matched| matched);
            return if negate { !matched } else { matched };
        }
    }
    false
}

fn nth_matches(expression: &str, index: i64) -> bool {
    if expression.len() > 64 || index <= 0 { return false; }
    let expression = expression.to_ascii_lowercase();
    let (a, b) = match expression.as_str() {
        "odd" => (2, 1), "even" => (2, 0),
        value => if let Some((a, b)) = value.split_once('n') {
            let a = match a { "" | "+" => Some(1), "-" => Some(-1), value => value.parse::<i64>().ok() };
            let b = if b.is_empty() { Some(0) } else { b.parse::<i64>().ok() };
            let Some((a, b)) = a.zip(b).filter(|(a, b)| a.unsigned_abs() <= 1_000_000 && b.unsigned_abs() <= 1_000_000) else { return false; };
            (a, b)
        } else {
            let Some(value) = value.parse::<i64>().ok().filter(|value| value.unsigned_abs() <= 1_000_000) else { return false; };
            (0, value)
        },
    };
    if a == 0 { index == b } else {
        let delta = index - b;
        delta % a == 0 && delta / a >= 0
    }
}

/// Bounded compound selector arguments. Unsupported syntax returns None so a
/// negation cannot turn an unknown expression into a broad matching rule.
fn simple_selector_matches(arg: &str, key: &Key) -> Option<bool> {
    if arg.is_empty() || arg.len() > 2048 { return None; }
    let mut rest = arg;
    let mut matched = true;
    let ident = |value: &str| value.chars().take_while(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
        .map(char::len_utf8).sum::<usize>();
    if let Some(value) = rest.strip_prefix('*') { rest = value; }
    else if rest.as_bytes().first().is_some_and(|ch| ch.is_ascii_alphabetic() || *ch == b'_') {
        let len = ident(rest);
        matched &= key.tag.eq_ignore_ascii_case(&rest[..len]); rest = &rest[len..];
    }
    while !rest.is_empty() {
        match rest.as_bytes()[0] {
            b'.' | b'#' => {
                let id = rest.as_bytes()[0] == b'#';
                let len = ident(&rest[1..]);
                if len == 0 { return None; }
                let value = &rest[1..1 + len];
                matched &= if id { key.id == value } else { key.classes.iter().any(|class| class == value) };
                rest = &rest[1 + len..];
            },
            b'[' => {
                let end = rest.find(']')?;
                let attr = &rest[1..end];
                if attr.is_empty() || attr.contains(['[',']']) { return None; }
                matched &= key.attrs.iter().any(|value| attr_matches(attr, value));
                rest = &rest[end + 1..];
            },
            b':' => {
                let len = ident(&rest[1..]);
                if len == 0 { return None; }
                let mut end = len + 1;
                if rest.as_bytes().get(end) == Some(&b'(') {
                    let close = rest[end + 1..].find(')')? + end + 1;
                    end = close + 1;
                }
                let pseudo = &rest[..end];
                if !matches!(pseudo, ":root" | ":hover" | ":focus" | ":focus-within" | ":active" | ":disabled" | ":enabled"
                    | ":checked" | ":empty" | ":first-child" | ":last-child" | ":only-child")
                    && !pseudo.starts_with(":nth-child(") && !pseudo.starts_with(":nth-last-child(") { return None; }
                matched &= pseudo_matches(pseudo, key); rest = &rest[end..];
            },
            _ => return None,
        }
    }
    Some(matched)
}

/// 属性选择器匹配（单/双引号归一 + 布尔属性 presence）。
///
/// 两份规则表的书写形态不同：app 表来自 `ui/src/styles.css`（`[type='text']`），
/// naive 表来自 css-in-js（`[v-placement="bottom-start"]`、`[v-overlap]`）。
/// 匹配键统一以 `name="value"` 生成，故比较前把 want 的引号剥掉再拼回。
fn attr_matches(want_raw: &str, have: &str) -> bool {
    fn normalize(raw: &str) -> String {
        let s = raw.trim();
        match s.split_once('=') {
            Some((name, value)) => {
                let v = value.trim();
                let v = v
                    .strip_prefix('"')
                    .and_then(|x| x.strip_suffix('"'))
                    .or_else(|| v.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
                    .unwrap_or(v);
                format!("{}={}", name.trim().to_ascii_lowercase(), v)
            }
            None => s.to_ascii_lowercase(),
        }
    }
    normalize(want_raw) == normalize(have)
}

fn compound_matches(c: &Compound, k: &Key) -> bool {
    if !c.tag.is_empty() && c.tag != "*" && !c.tag.eq_ignore_ascii_case(&k.tag) {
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
        if !k.attrs.iter().any(|x| attr_matches(&want, x)) {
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
/// （inset 等相对父盒的量）；支持的 px/% affine calc 保留给布局期定值，
/// 其它无法求值的数学表达式返回 `None`。`vw`/`vh` 有视口时照常求值。
pub fn resolve_value_vp(
    vars: &HashMap<String, String>,
    value: &str,
    vp: Option<Viewport>,
    axis: Option<Axis>,
) -> Option<String> {
    // var() 代换：**多轮**。变量值本身可以是另一条 `var(--x)` 声明——naive 的
    // `--n-merged-th-color: var(--n-th-color)` 就是（`--n-th-color` 由组件根
    // inline 声明）。单轮代换会把内层 `var(...)` 原样留在结果里，之后按颜色/
    // 长度解析失败、整条声明被静默丢弃（现场：NDataTable 表头/表体无底色）。
    // 上限 8 轮兜住环（A↔B 时结果不再变化即退出）。
    let mut cur: String = value.to_string();
    for _ in 0..8 {
        if !cur.contains("var(") {
            break;
        }
        let mut out = String::with_capacity(cur.len());
        let mut rest: &str = &cur;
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
        if out == cur {
            break; // 环：值不再变化
        }
        cur = out;
    }
    let out = cur.trim().to_string();

    // 相对包含块的混合长度不能按视口折成 px。仅保留解析器可完整表达的
    // affine calc；布局首遍拿到真实包含块后定值。未知单位/乘除/嵌套仍拒收。
    if out.starts_with("calc(") && out.contains('%') {
        super::style::parse_calc_inset(&out)?;
        return Some(out);
    }
    if out.contains('%') && ["min(", "max(", "clamp("].iter().any(|prefix| out.starts_with(prefix))
        && super::style::SizeMath::parse(&out).is_some() {
        return Some(out);
    }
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
    // 未求值的表达式（含 var 未解析/未知函数）→ 不可用。
    // 例外：`minmax(`/`repeat(` 是网格模板语法——`minmax(0, 1fr)` 里含有子串
    // `max(`，按残留函数拒收会把整条 `grid-template-columns` 静默丢掉（NForm
    // 的 `auto minmax(0, 1fr)` 正踩此坑）。这类值原样交给 `Style::apply`，
    // 由网格解析器自行求值内部长度。
    let grid_template = out.contains("minmax(") || out.contains("repeat(");
    let transform = out.contains("calc(") && super::transform::Transform::parse(&out).is_ok();
    if !grid_template && !transform
        && ["var(", "calc(", "clamp(", "min(", "max("]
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
    fn matching_rule_candidates_do_not_visit_unrelated_component_rules() {
        let mut source = String::new();
        for index in 0..1000 {
            source.push_str(&format!("1000\t,,,unrelated-{index},,,\twidth\t1px\t--unused\t2px\n"));
        }
        source.push_str(concat!(
            "0\t,*,,,,,\theight\t12px\n",
            "1000\t,,,wanted,,,\twidth\t18px\n",
            "2000\t,,,wanted enabled,,,\tcolor\t#123456\n",
            "1000\t,,,wanted,,,\t!--size\t27px\n",
            "1000\t,,,wanted,,,\t!padding\t2px\n"
        ));
        let sheet = StyleSheet::parse(&source);
        let path = [Key::new("div", &["wanted", "enabled"])];
        MATCH_RULE_VISITS.with(|visits| visits.set(0));
        let actual: Vec<_> = matching_rules(&[&sheet], &path, false, None).into_iter().map(|rule| rule.spec).collect();
        let visited = MATCH_RULE_VISITS.with(std::cell::Cell::get);
        assert_eq!(actual, [0, 1000, 1000, 1000, 2000], "candidate filtering preserves specificity and source order");
        assert!(visited <= 5, "matching must not rescan 1000 unrelated component selectors: actual visits={visited} expected<=5");
        let vars = vars_for_sheets_path(&[&sheet], &HashMap::new(), &path, None).unwrap();
        assert_eq!(vars["--size"], "27px");
        let mut style = Style::default();
        apply_sheets_path_inner(&[&sheet], &vars, &path, &mut style, None);
        assert_eq!(style.width, Some(Dim::Px(18.0)));
        assert_eq!(style.height, Some(Dim::Px(12.0)));
        assert_eq!(style.padding.left, 2.0);
    }

    #[test]
    fn indexed_rule_matching_is_identical_to_the_full_source_order_oracle() {
        let sheet = StyleSheet::parse(concat!(
            "1000\t,,,parent,,,|d,,,wanted,,,\twidth\t20px\n",
            "0\t,*,,,,,\tpadding\t0\n",
            "1000\t,span,,,,,\tcolor\t#112233\n",
            "2000\t,,,wanted enabled,,,:focus,\t!height\t24px\n",
            "1000\t,,,parent,,,|+,,,wanted,,,\tmargin-left\t2px\n",
            "1000\t,,,parent,,,|~,,,wanted,,,\tmargin-top\t3px\n",
            "1000\t,,target,,,,\t--size\t9px\n",
            "0\t,,,,,:is(.wanted%2C.enabled),\twidth\t33px\n",
            "0\t,,,,,:where(.wanted),\tcolor\t#445566\n",
            "0\t,,,,,:not(.unrelated),\tpadding-top\t4px\n",
            "1000\t,,,,,,data-probe%3Dx\t--mark\t1\n",
            "@media\tw<=500\n1000\t,,,wanted,,,\theight\t18px\n@endmedia\n",
            "1000\t,,,wanted,,,\t!--size\t19px\n"
        ));
        let parent = Key::new("div", &["parent"]);
        let mut wanted = Key::new("span", &["wanted", "enabled"]);
        wanted.id = "target".into();
        wanted.attrs = vec![":focus".into(), "data-probe=x".into()];
        wanted.siblings = Some((std::sync::Arc::from([parent.clone(), wanted.clone()]), 1));
        for path in [vec![parent, wanted.clone()], vec![wanted], vec![Key::new("section", &["unrelated"])]] {
            for vp in [None, Some(Viewport { w: 400.0, h: 300.0 }), Some(Viewport { w: 800.0, h: 600.0 })] {
                for vars_only in [false, true] {
                    let mut expected: Vec<_> = sheet.rules.iter().enumerate().filter(|(_, rule)|
                        (!vars_only || rule.decls.iter().any(|(prop, _)| declaration(prop).0.starts_with("--")))
                            && matches_chain(&rule.chain, &path) && media_matches(&rule.conditions, vp, &path))
                        .map(|(index, rule)| (rule.spec, index)).collect();
                    expected.sort_by_key(|(spec, _)| *spec);
                    let actual: Vec<_> = matching_rules(&[&sheet], &path, vars_only, vp).into_iter()
                        .map(|rule| sheet.rules.iter().position(|candidate| std::ptr::eq(candidate, rule)).unwrap()).collect();
                    assert_eq!(actual, expected.into_iter().map(|(_, index)| index).collect::<Vec<_>>(),
                        "indexed matching may not change pseudo/sibling/media/variable rule scope: vars={vars_only} vp={vp:?} path={path:?}");
                }
            }
        }
    }

    #[test]
    fn embedded_table_parses_all_rules() {
        let s = StyleSheet::embedded();
        assert!(s.len() > 600, "规则表应有数百条，实际 {}", s.len());
        assert!(!s.is_empty());
    }

    #[test]
    fn universal_selector_matches_explicit_star_in_table() {
        let s = StyleSheet::parse("0\t,*,,,,,\tmargin\t0\tpadding\t0\tbox-sizing\tborder-box\n");
        assert_eq!(s.len(), 1);
        for path in [vec![Key::root("light")], vec![Key::root("dark"), Key::new("section", &[])]] {
            let mut st = Style::default();
            st.apply("box-sizing", "content-box");
            st.apply("margin", "9px");
            st.apply("padding", "7px");
            assert_eq!(s.match_count(&path), 1, "显式 * 应命中任意元素");
            assert_eq!(s.apply_path(&HashMap::new(), &path, &mut st), 3);
            assert_eq!(st.box_sizing, Some(crate::vline::style::BoxSizing::BorderBox));
            assert_eq!([st.margin.top, st.margin.right, st.margin.bottom, st.margin.left], [0.0; 4]);
            assert_eq!([st.padding.top, st.padding.right, st.padding.bottom, st.padding.left], [0.0; 4]);
        }
        assert_eq!(s.match_count(&[]), 0);
    }

    #[test]
    fn universal_selector_preserves_descendant_and_child_scope_in_table() {
        let descendant = StyleSheet::parse("1000\t,,,foo,,,|d,*,,,,,\tpadding\t3px\n");
        let child = StyleSheet::parse("1000\t,,,foo,,,|c,*,,,,,\tpadding\t3px\n");
        let foo = Key::new("div", &["foo"]);
        let middle = Key::new("p", &[]);
        let leaf = Key::new("span", &[]);
        for sheet in [&descendant, &child] {
            assert_eq!(sheet.match_count(std::slice::from_ref(&foo)), 0);
            assert_eq!(sheet.match_count(&[middle.clone(), leaf.clone()]), 0);
            assert_eq!(sheet.match_count(&[foo.clone(), leaf.clone()]), 1);
        }
        let nested = [foo, middle, leaf];
        assert_eq!(descendant.match_count(&nested), 1);
        assert_eq!(child.match_count(&nested), 0);
        let compound = StyleSheet::parse("1000\t,*, ,foo,,,\tpadding\t3px\n");
        assert_eq!(compound.match_count(&[Key::new("div", &["foo"])]), 1);
        assert_eq!(compound.match_count(&[Key::new("div", &[])]), 0);
    }

    #[test]
    fn universal_selector_does_not_accept_empty_or_broken_table_chains() {
        for code in ["", ",,,", ",,,,,,", "d,,,,,,", "? ,*,,,,,", "|,*,,,,,", ",*,,,,,|", ",,,foo,,,|bad", ",,,foo,,,|d,,,,,,"] {
            let s = StyleSheet::parse(&format!("0\t{code}\tpadding\t0\n"));
            assert!(s.is_empty(), "空/坏链不得静默通配或缩短: {code:?}");
            assert_eq!(s.match_count(&[Key::new("div", &["foo"])]), 0, "{code:?}");
        }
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
    fn containing_block_calc_survives_var_resolution_without_viewport_approximation() {
        let vars = HashMap::from([
            ("--button".to_string(), "18px".to_string()),
            ("--offset".to_string(), "2px".to_string()),
        ]);
        let expr = "calc(100% - var(--button) - var(--offset))";
        let deferred = "calc(100% - 18px - 2px)";
        for vp in [None, Some(Viewport { w: 1600.0, h: 900.0 })] {
            for axis in [None, Some(Axis::W), Some(Axis::H)] {
                assert_eq!(resolve_value_vp(&vars, expr, vp, axis).as_deref(), Some(deferred),
                    "size expressions must not use viewport as a substitute containing block");
            }
            for bad in ["calc(100% * 2)", "calc(100% - 1em)", "calc(100% -)",
                "calc((100% - 2px))", "calc(100% / 0)"] {
                assert_eq!(resolve_value_vp(&vars, bad, vp, None), None, "{bad}");
            }
        }
        assert_eq!(resolve_value(&vars, "calc(2px * 3)").as_deref(), Some("6px"),
            "existing fully evaluable px arithmetic stays supported");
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
    fn cross_sheet_cascade_keeps_specific_rules_over_later_reset() {
        let naive = "2000\t,,,widget variant,,,\tpadding\tvar(--pad)\tmargin-top\t8px\n";
        let author = "0\t,*,,,,,\tpadding\t0\tmargin\t0\tbox-sizing\tborder-box\n";
        let first = StyleSheet::parse(naive);
        let second = StyleSheet::parse(author);
        let unsplit = StyleSheet::parse(&format!("{naive}{author}"));
        let path = [Key::new("div", &["widget", "variant"])];
        let vars = HashMap::from([("--pad".to_string(), "16px".to_string())]);
        let vp = Viewport { w: 800.0, h: 600.0 };
        let mut expected = Style::default();
        unsplit.apply_path_vp(&vars, &path, &mut expected, vp);
        assert_eq!(expected.padding.left, 16.0);
        assert_eq!(expected.margin.top, 8.0);
        assert_eq!(expected.box_sizing, Some(crate::vline::style::BoxSizing::BorderBox));
        let mut actual = Style::default();
        let n = apply_sheets_path_vp(&[&first, &second], &vars, &path, &mut actual, vp);
        assert_eq!(n, 5, "命中声明数不因拆表而变化");
        assert_eq!(actual, expected, "分表不得让低 specificity 作者 reset 压过组件规则");
    }

    #[test]
    fn cross_sheet_cascade_preserves_author_ties_and_higher_specificity() {
        let naive = "2000\t,,,widget variant,,,\twidth\t80px\n\
            1000\t,,,widget,,,\theight\t20px\n";
        let author = "1000\t,,,widget,,,\theight\t24px\n\
            1000\t,,,widget,,,\theight\t26px\n\
            3000\t,,,widget variant custom,,,\twidth\t120px\n";
        let first = StyleSheet::parse(naive);
        let second = StyleSheet::parse(author);
        let path = [Key::new("div", &["widget", "variant", "custom"])];
        let mut actual = Style::default();
        apply_sheets_path_vp(&[&first, &second], &HashMap::new(), &path, &mut actual,
            Viewport { w: 800.0, h: 600.0 });
        assert_eq!(actual.width, Some(Dim::Px(120.0)), "作者高 specificity 覆盖仍生效");
        assert_eq!(actual.height, Some(Dim::Px(26.0)), "同 specificity 按 naive→作者及表内源序决胜");
    }

    #[test]
    fn cross_sheet_element_vars_follow_the_same_cascade() {
        let naive = "2000\t,,,widget variant,,,\t--pad\t16px\t--gap\t8px\t--ink\t#ff0000\n";
        let author = "0\t,*,,,,,\t--pad\t0\t--gap\t0\n\
            2000\t,,,widget variant,,,\t--gap\t10px\n\
            2000\t,,,widget variant,,,\t--gap\t12px\n\
            3000\t,,,widget variant custom,,,\t--ink\t#0000ff\n";
        let first = StyleSheet::parse(naive);
        let second = StyleSheet::parse(author);
        let unsplit = StyleSheet::parse(&format!("{naive}{author}"));
        let path = [Key::new("div", &["widget", "variant", "custom"])];
        let base = HashMap::from([("--inherited".to_string(), "7px".to_string())]);
        let expected = unsplit.vars_for_path(&base, &path, None).unwrap();
        assert_eq!(expected.get("--pad").map(String::as_str), Some("16px"));
        assert_eq!(expected.get("--gap").map(String::as_str), Some("12px"));
        assert_eq!(expected.get("--ink").map(String::as_str), Some("#0000ff"));
        let actual = vars_for_sheets_path(&[&first, &second], &base, &path, None).unwrap();
        assert_eq!(actual, expected, "元素级变量不能保留另一套逐表覆盖顺序");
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

    // —— 元素级自定义属性级联（naive-ui 的 cssVars 消费路径） ——

    const VAR_TBL: &str = "\
1000\t,,,n-card,,,\t--n-color\t#ff0000
1000\t,,,n-card,,,\t--n-ink\t#123456
1000\t,,,n-card,,,\t--n-pad\tcalc(var(--n-base) * 2)
2000\t,,,n-card n-card--bordered,,,\t--n-color\t#00ff00
1000\t,,,n-card,,,\tbackground-color\tvar(--n-color)
1000\t,,,n-card,,,\tpadding\tvar(--n-pad)
1000\t,,,n-card,,,|d,,,n-card__content,,,\tcolor\tvar(--n-ink)
1000\t,,,:root,,\t--n-color\t#0000ff
";

    #[test]
    fn element_vars_merge_rules_over_ancestor_env() {
        let s = StyleSheet::parse(VAR_TBL);
        let mut base = HashMap::new();
        base.insert("--n-color".to_string(), "#0000ff".to_string());
        base.insert("--n-base".to_string(), "4px".to_string());
        let path = [Key::new("div", &["n-card", "n-card--bordered"])];
        let env = s.vars_for_path(&base, &path, None).expect("规则里有变量声明");
        assert_eq!(
            env.get("--n-color").map(String::as_str),
            Some("#00ff00"),
            "更高 specific 的元素声明压过基环境"
        );
        assert_eq!(
            env.get("--n-pad").map(String::as_str),
            Some("8px"),
            "派生变量按基环境求值"
        );
        let mut st = Style::default();
        s.apply_path(&env, &path, &mut st);
        assert_eq!(st.background, Some([0.0, 1.0, 0.0, 1.0]));
        assert_eq!(st.padding.top, 8.0);
    }

    #[test]
    fn descendant_rules_consume_ancestor_element_vars() {
        let s = StyleSheet::parse(VAR_TBL);
        let card = [Key::new("div", &["n-card"])];
        let card_env = s.vars_for_path(&HashMap::new(), &card, None).expect("根声明变量");
        let content = [
            Key::new("div", &["n-card"]),
            Key::new("div", &["n-card__content"]),
        ];
        // 子节点自身无变量声明 → 返回 None，调用方沿用祖先表引用（不复制）
        assert!(s.vars_for_path(&card_env, &content, None).is_none());
        let mut st = Style::default();
        s.apply_path(&card_env, &content, &mut st);
        assert_eq!(st.color, Some([0x12 as f32 / 255.0, 0x34 as f32 / 255.0, 0x56 as f32 / 255.0, 1.0]));
    }

    #[test]
    fn root_only_var_table_skips_per_node_scan() {
        let s = StyleSheet::parse(VAR_TBL);
        assert!(
            s.vars_for_path(&HashMap::new(), &[Key::new("i", &["n-card"])], None).is_some(),
            "非 :root 规则有变量 → 可级联"
        );
        let root_only = StyleSheet::parse("1000\t,,,:root,,\t--x\t1px\n");
        assert!(
            root_only
                .vars_for_path(&HashMap::new(), &[Key::new("i", &["n-card"])], None)
                .is_none(),
            "变量全在 :root → 非根节点不扫描"
        );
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
    fn batch30_structural_pseudos_require_markers_and_negate_them() {
        for pseudo in [":first-child", ":last-child", ":only-child"] {
            let positive = StyleSheet::parse(&format!("1000\t,,,item,{pseudo},\tpadding-top\t20px\n"));
            let negative = StyleSheet::parse(&format!("1000\t,,,item,:not({pseudo}),\tpadding-top\t5px\n"));
            let plain = Key::new("div", &["item"]);
            assert_eq!(positive.match_count(&[plain.clone()]), 0);
            assert_eq!(negative.match_count(&[plain.clone()]), 1);
            let mut marked = plain;
            marked.attrs.push(pseudo.to_string());
            assert_eq!(positive.match_count(&[marked.clone()]), 1, "{pseudo} marker must be consumed");
            assert_eq!(negative.match_count(&[marked]), 0, "negated {pseudo}");
        }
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
            "mm-capsule",
            "stepper",
            "keycap",
            "print-root",
        ] {
            let n = s.class_decl_count(cls);
            assert!(n > 0, "class `{cls}` 在规则表里应有声明，实际 0 条");
        }
        // sheet.rs 覆盖不到、而真 CSS 大面积覆盖的面板类（会议/预览/跨文件查找）
        for cls in ["preview-body", "mm-result-md", "sif-bar", "mh-phase-text", "mh-phase-dot"] {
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
        // 伪元素规则（如旧 `.toggle::after` 旋钮）不入表，本体规则照常计入
        let s = StyleSheet::embedded();
        assert!(s.class_decl_count("mm-capsule") > 0);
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

    #[test]
    fn pseudo_flags_and_nth_fields_match_without_string_attrs() {
        let s = StyleSheet::parse(concat!(
            "1000\t,,,item,:hover :nth-child(2n),\tcolor\t#00ff00\n",
            "1000\t,,,item,:active :nth-last-child(1),\twidth\t42px\n",
        ));
        let mut key = Key::new("div", &["item"]);
        key.pseudos.insert(PseudoFlags::HOVER);
        key.pseudos.insert(PseudoFlags::ACTIVE);
        key.nth_child = 2;
        key.nth_last_child = 1;
        assert!(key.attrs.is_empty(), "热路径伪类与 nth 序号不再向 attrs 分配字符串");
        let mut st = Style::default();
        s.apply_path(&HashMap::new(), &[key], &mut st);
        assert_eq!(st.color, Some([0.0, 1.0, 0.0, 1.0]));
        assert_eq!(st.width, Some(Dim::Px(42.0)));
    }
}
