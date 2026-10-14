//! 控件树 arena + ops 协议解析（V 线控件工具包核心数据结构）。
//!
//! JS 侧 nodeOps 把每次 patch 记录为结构化 ops（`\x1e` 分隔 op、`\x1f` 分隔字段），
//! Rust 侧解析回放建树。id 由 JS 侧自增分配（container id=1 起），Rust 直接用
//! Vec<Option<Node>> 下标对齐——同一 id 空间，事件回流 `VLINE.tap(id)` 按同一 id。

use crate::vline::style::Style;

/// 单个 op（parse_ops 的产物）
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// createElement（含 mount 容器：tag 为 "ROOT"）
    Create { id: u32, tag: String },
    /// createText
    CreateText { id: u32, text: String },
    /// createComment（渲染树锚点，控件层忽略但保留 id 空间）
    CreateComment { id: u32 },
    /// setElementText / setText（元素文本或文本节点内容）
    SetText { id: u32, text: String },
    /// insert（anchor None = 追加）
    Insert { child: u32, parent: u32, anchor: Option<u32> },
    /// remove
    Remove { id: u32 },
    /// patchProp（value None = 函数/对象不可序列化——事件即由此类产生）
    PatchProp { id: u32, key: String, value: Option<String> },
    /// styleProp（patchProp 的 style 对象逐键展开）
    StyleProp { id: u32, key: String, value: String },
}

pub const OP_SEP: char = '\u{1e}';
pub const FIELD_SEP: char = '\u{1f}';

/// 解析 ops 串 → Vec<Op>。畸形字段按容错处理（丢弃该 op），绝不 panic。
pub fn parse_ops(s: &str) -> Vec<Op> {
    if s.is_empty() {
        return Vec::new();
    }
    s.split(OP_SEP)
        .filter(|o| !o.is_empty())
        .filter_map(parse_op)
        .collect()
}

fn parse_op(raw: &str) -> Option<Op> {
    let f: Vec<&str> = raw.split(FIELD_SEP).collect();
    let id = || f.get(1)?.parse::<u32>().ok();
    match f.first().copied().unwrap_or("") {
        "c" => Some(Op::Create { id: id()?, tag: f.get(2).unwrap_or(&"").to_string() }),
        "t" => Some(Op::CreateText { id: id()?, text: f.get(2).unwrap_or(&"").to_string() }),
        "m" => Some(Op::CreateComment { id: id()? }),
        "s" => Some(Op::SetText { id: id()?, text: f.get(2).unwrap_or(&"").to_string() }),
        "i" => {
            let child = f.get(1)?.parse().ok()?;
            let parent = f.get(2)?.parse().ok()?;
            let anchor = match f.get(3).copied() {
                Some(a) if a != "-" => Some(a.parse().ok()?),
                _ => None,
            };
            Some(Op::Insert { child, parent, anchor })
        }
        "r" => Some(Op::Remove { id: id()? }),
        "p" => {
            let v = f.get(3).copied();
            Some(Op::PatchProp {
                id: id()?,
                key: f.get(2).unwrap_or(&"").to_string(),
                value: match v {
                    Some("-") => None,
                    Some(x) => Some(x.to_string()),
                    None => None,
                },
            })
        }
        "y" => Some(Op::StyleProp {
            id: id()?,
            key: f.get(2).unwrap_or(&"").to_string(),
            value: f.get(3).unwrap_or(&"").to_string(),
        }),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Element,
    Text,
    Comment,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub parent: Option<u32>,
    pub children: Vec<u32>,
    pub tag: String,
    pub kind: Kind,
    /// setElementText / setText 内容（元素文本或文本节点）
    pub text: String,
    pub style: Style,
    /// Inline declarations remain separate so class/theme recomputation cannot erase their priority.
    pub inline_style: Vec<(String, String)>,
    /// 该节点有事件 handler（patchProp on* 到达过）
    pub clickable: bool,
    /// 非样式属性表（patchProp 的 key/value；on* 只置 clickable 不入表——
    /// handler 是函数，JS 侧 fmt 成 "-" 无信息）。value None = 属性移除
    /// （如 `:disabled="false"` 挂上后移除时 value=null）。
    pub props: std::collections::BTreeMap<String, Option<String>>,
}

impl Node {
    fn new(kind: Kind, tag: &str) -> Self {
        Self {
            parent: None,
            children: Vec::new(),
            tag: tag.to_string(),
            kind,
            text: String::new(),
            style: Style::default(),
            inline_style: Vec::new(),
            clickable: false,
            props: std::collections::BTreeMap::new(),
        }
    }

    /// 按 key 查属性值（value None 不可写成 `n.prop("key")?`）；
    /// 从未设置过该 key 返回 None。
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props.get(key).and_then(|v| v.as_deref())
    }
}

/// 控件树：slot arena（id = 下标）。id 由 JS 侧分配，单调递增；
/// remove 置 None（MVP 不复用槽位，增长无害）。
#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub nodes: Vec<Option<Node>>,
    /// 树根（挂 mount 容器的节点 id——容器本身也是树的一部分，id 通常 = 1）
    pub root: Option<u32>,
}

impl Tree {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, id: u32) -> Option<&Node> {
        self.nodes.get(id as usize).and_then(|n| n.as_ref())
    }

    fn ensure_slot(&mut self, id: u32) -> &mut Option<Node> {
        if id as usize >= self.nodes.len() {
            self.nodes.resize(id as usize + 1, None);
        }
        &mut self.nodes[id as usize]
    }

    /// 回放一条 op（解析后的形态；顺序语义对齐 JS nodeOps 调用序）
    pub fn apply(&mut self, op: &Op) {
        match op {
            Op::Create { id, tag } => {
                if *id == 0 {
                    return;
                }
                *self.ensure_slot(*id) = Some(Node::new(Kind::Element, tag));
                if *id == 1 && self.root.is_none() {
                    self.root = Some(1); // mount 容器（JS 侧首个 create op）
                }
            }
            Op::CreateText { id, text } => {
                *self.ensure_slot(*id) = Some(Node::new(Kind::Text, ""));
                if let Some(n) = self.nodes.get_mut(*id as usize).and_then(|n| n.as_mut()) {
                    n.text = text.clone();
                }
            }
            Op::CreateComment { id } => {
                *self.ensure_slot(*id) = Some(Node::new(Kind::Comment, ""));
            }
            Op::SetText { id, text } => {
                if let Some(n) = self.nodes.get_mut(*id as usize).and_then(|n| n.as_mut()) {
                    n.text = text.clone();
                }
            }
            Op::Insert { child, parent, anchor } => {
                // 自环防御：child == parent 是无效树（JS 侧 id 撞号的历史根因——
                // mount 手写 ROOT op 未同步自增计数器，Vue createElement 复用 id=1
                // 覆盖 ROOT 后 Insert{1,1} 成环，layout DFS 无限递归栈溢出）。
                if child == parent {
                    return;
                }
                if let Some(p) = self.nodes.get_mut(*parent as usize).and_then(|n| n.as_mut()) {
                    match anchor {
                        Some(a) => {
                            if let Some(i) = p.children.iter().position(|c| *c == *a) {
                                p.children.insert(i, *child);
                            } else {
                                p.children.push(*child);
                            }
                        }
                        None => p.children.push(*child),
                    }
                }
                if let Some(c) = self.nodes.get_mut(*child as usize).and_then(|n| n.as_mut()) {
                    c.parent = Some(*parent);
                }
            }
            Op::Remove { id } => {
                // 从父节点 children 里移除（parent 指针不全——JS 侧 Insert/Create
                // 两步 ops 中间态可能缺 parent。兜底全树扫描，节点数小无性能风险）。
                for slot in self.nodes.iter_mut().flatten() {
                    slot.children.retain(|c| *c != *id);
                }
                if (*id as usize) < self.nodes.len() {
                    self.nodes[*id as usize] = None;
                }
            }
            Op::PatchProp { id, key, value } => {
                if let Some(n) = self.nodes.get_mut(*id as usize).and_then(|n| n.as_mut()) {
                    if key.starts_with("on") {
                        n.clickable = true;
                    } else {
                        n.props.insert(key.clone(), value.clone());
                    }
                }
            }
            Op::StyleProp { id, key, value } => {
                if let Some(n) = self.nodes.get_mut(*id as usize).and_then(|n| n.as_mut()) {
                    let normalized = crate::vline::style::normalize_key(key);
                    n.inline_style.retain(|(name, _)| *name != normalized);
                    if value != "-" && !value.is_empty() {
                        n.inline_style.push((normalized, value.clone()));
                        n.style.apply(key, value);
                    }
                }
            }
        }
    }

    pub fn resolve_native_styles(&mut self, theme: crate::vline::sheet::ThemeKind, width: f32, height: f32) {
        self.resolve_native_styles_scaled(theme, width, height, 1.0);
    }

    /// DPI 感知版：`scale` = 物理/逻辑比（window.scale_factor()）。
    /// 样式表派生长度量按 `scale` 放大到物理 px（见 `Style::scale_all`）；
    /// 视口仍传**物理**尺寸（与缩放后的值同口径，百分比/min() 表达式才对得上）。
    pub fn resolve_native_styles_scaled(&mut self, theme: crate::vline::sheet::ThemeKind, width: f32, height: f32, scale: f32) -> usize {
        let Some(root) = self.root else { return 0 };
        // A.3：老架构真实样式表（编译期规则表）的主题变量——三座主题各解一次
        let vars =
            crate::vline::cssrules::StyleSheet::embedded().theme_vars(Self::theme_name(theme));
        self.resolve_node(root, theme, (width, height), &[], None, 13.0 * scale, false, scale, &vars, true)
    }

    /// 返回整棵子树由**规则表**应用的声明条数（A.3 诊断：加法层实际生效量）。
    #[allow(clippy::too_many_arguments)]
    fn resolve_node(&mut self, id: u32, theme: crate::vline::sheet::ThemeKind, viewport: (f32, f32), path: &[crate::vline::cssrules::Key], inherited_color: Option<[f32; 4]>, inherited_size: f32, inherited_bold: bool, scale: f32, vars: &std::collections::HashMap<String, String>, is_root: bool) -> usize {
        let Some(node) = self.get(id) else { return 0 };
        let classes: Vec<&str> = node.prop("class").unwrap_or("").split_whitespace().collect();
        // 兼容既有口径：sheet.rs 的 `under(class)` 只看祖先 class 集合，故展平传递
        let refs: Vec<&str> = path.iter().flat_map(|k| k.classes.iter()).map(String::as_str).collect();
        let mut style = crate::vline::sheet::resolve(&node.tag, &classes, &refs, node.prop("disabled") == Some("true"), theme, viewport);

        // A.3：规则表**加法层**——只填 sheet.rs 未设的属性。必须在 scale_all 之前
        // （CSS 值是逻辑 px，与 sheet.rs 同口径，一起按期放大到物理像素）。
        let mut cur_path = path.to_vec();
        cur_path.push(Self::css_key(
            &node.tag,
            node.prop("id").unwrap_or(""),
            &classes,
            is_root,
            theme,
        ));
        let mut applied = 0usize;
        if Self::css_layer_enabled() {
            applied = crate::vline::cssrules::StyleSheet::embedded()
                .apply_path_filtered(vars, &cur_path, &mut style);
        }

        style.scale_all(scale);
        if style.color.is_none() { style.color = inherited_color; }
        if style.font_size.is_none() { style.font_size = Some(inherited_size); }
        if inherited_bold { style.bold = true; }
        if node.tag == "svg" || node.tag == "img" {
            if let Some(w) = node.prop("width").and_then(|v| v.parse::<f32>().ok()) { style.width = Some(crate::vline::style::Dim::Px(w)); }
            if let Some(h) = node.prop("height").and_then(|v| v.parse::<f32>().ok()) { style.height = Some(crate::vline::style::Dim::Px(h)); }
        }
        for (key, value) in &node.inline_style { style.apply(key, value); }
        let color = style.color;
        let size = style.font_size.unwrap_or(inherited_size);
        let bold = style.bold;
        let children = node.children.clone();
        self.nodes[id as usize].as_mut().expect("reachable node").style = style;
        for child in children {
            if self.get(child).is_some() {
                applied += self.resolve_node(child, theme, viewport, &cur_path, color, size, bold, scale, vars, false);
            }
        }
        applied
    }

    /// A.6：CSS 规则表 —— **默认开**（与 sheet.rs 的加法层关系不变：CSS 先填，
/// sheet.rs 只覆盖它自己认识的那些属性）。
///
/// 切默认的数值依据（R6/A.5 双模对账，同夹具 scale=2）：
/// - `.tabbar-row` 层开 = 1680x**68**（34 逻辑），与 `styles.css`
///   `min-height:34px` **逐位相符**；层关 = 1680x**56**（28 逻辑）——`sheet.rs`
///   里根本没有 `tabbar-row` 规则（只有 `tabbar`/`tab-strip`/`app-tabbar`，
///   且 `has()` 精确匹配），其高度一直是内容撑出来的，比设计短 6 逻辑 px。
/// - 故 CSS 表是**更忠实**的那一份；sheet.rs 退化为其上的手写覆盖层。
///
/// 逃生门：`CRABPAD_CSS_LAYER=0` 回退旧行为（用于对账/二分定位）。
fn css_layer_enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("CRABPAD_CSS_LAYER")
            .map(|v| v != "0")
            .unwrap_or(true)
    })
}

/// 主题名（CSS 规则表口径：light / dark / green）
fn theme_name(t: crate::vline::sheet::ThemeKind) -> &'static str {
    use crate::vline::sheet::ThemeKind::*;
    match t {
        Light => "light",
        Dark => "dark",
        Green => "green",
    }
}

/// 节点 → 规则表匹配键。**树根**额外挂 `:root` 标记与主题属性，
/// 否则 `:root[data-theme='dark']` 的主题变量块与根级规则全都命中不了。
fn css_key(
    tag: &str,
    id: &str,
    classes: &[&str],
    is_root: bool,
    theme: crate::vline::sheet::ThemeKind,
) -> crate::vline::cssrules::Key {
    let mut k = crate::vline::cssrules::Key {
        tag: tag.to_string(),
        id: id.to_string(),
        classes: classes.iter().map(|c| c.to_string()).collect(),
        attrs: Vec::new(),
    };
    if is_root {
        k.attrs.push(":root".to_string());
        if !matches!(theme, crate::vline::sheet::ThemeKind::Light) {
            k.attrs.push(format!("data-theme='{}'", Self::theme_name(theme)));
        }
    }
    k
}

/// 批量回放并返回实际消费的 op 数（诊断用）
    pub fn replay(&mut self, ops: &[Op]) -> usize {
        let mut n = 0usize;
        for op in ops {
            self.apply(op);
            n += 1;
        }
        n
    }

    /// 统计存活节点数（诊断/冒烟摘要）
    pub fn alive(&self) -> usize {
        self.nodes.iter().filter(|n| n.is_some()).count()
    }

    /// 文本内容（setElementText 的直观读数——冒烟断言用）
    pub fn node_text(&self, id: u32) -> String {
        self.get(id).map(|n| n.text.clone()).unwrap_or_default()
    }

    /// 首个可点击节点 id（MVP 事件回流目标定位；无 → None）
    pub fn first_clickable(&self) -> Option<u32> {
        self.nodes
            .iter()
            .enumerate()
            .find(|(_, n)| n.as_ref().map(|n| n.clickable).unwrap_or(false))
            .map(|(i, _)| i as u32)
    }

    /// 按文本找可点击节点（弹窗按钮定位：确定 / 取消 / …）
    pub fn clickable_by_text(&self, text: &str) -> Option<u32> {
        self.nodes.iter().position(|n| {
            n.as_ref()
                .map(|n| n.clickable && n.text == text)
                .unwrap_or(false)
        }).map(|i| i as u32)
    }

    /// 按文本找任意节点（属性断言定位：如「释放内存」按钮查 disabled——
    /// 该按钮在途禁用态不可点击，clickable_by_text 语义不适用）
    pub fn find_by_text(&self, text: &str) -> Option<u32> {
        self.nodes
            .iter()
            .position(|n| n.as_ref().map(|n| n.text == text).unwrap_or(false))
            .map(|i| i as u32)
    }

    /// 首个指定 tag 的节点（FileIcon 场景 svg 节点定位等）
    pub fn find_by_tag(&self, tag: &str) -> Option<u32> {
        self.nodes
            .iter()
            .position(|n| n.as_ref().map(|n| n.tag == tag).unwrap_or(false))
            .map(|i| i as u32)
    }

    /// 首个含指定 class 的节点（R1-F：真实 App.vue 的布局类定位——
    /// `.app-shell` / `.titlebar` / `.statusbar` 等，tag 是原生 HTML 不利于区分）
    pub fn find_by_class(&self, class: &str) -> Option<u32> {
        self.nodes.iter().position(|n| {
            n.as_ref()
                .map(|n| Self::class_list(n).any(|c| c == class))
                .unwrap_or(false)
        }).map(|i| i as u32)
    }

    /// 含指定 class 的全部节点 id（R1-F 诊断：同名类多实例时需逐一看 rect）
    pub fn node_ids_with_class(&self, class: &str) -> Vec<u32> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| {
                n.as_ref()
                    .map(|n| Self::class_list(n).any(|c| c == class))
                    .unwrap_or(false)
            })
            .map(|(i, _)| i as u32)
            .collect()
    }

    /// 节点的 class 属性拆词迭代（`class="a b c"` → a/b/c）
    fn class_list<'a>(n: &'a Node) -> impl Iterator<Item = &'a str> {
        n.prop("class")
            .unwrap_or("")
            .split_ascii_whitespace()
    }

    /// 从根可达的存活节点数与文本集（子树 remove 只置 None 被摘节点的槽位，
    /// 其子槽位残留——不可达即视为已销毁，冒烟断言以可达为准）。返回 (节点数, 文本列表)
    pub fn reachable(&self) -> (usize, Vec<String>) {
        let Some(root) = self.root else { return (0, vec![]) };
        let mut count = 0usize;
        let mut texts = Vec::new();
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(n) = self.get(id) else { continue };
            count += 1;
            if n.kind != Kind::Comment && !n.text.is_empty() {
                texts.push(n.text.clone());
            }
            stack.extend(n.children.iter().copied());
        }
        (count, texts)
    }

    /// 从根可达子树中是否存在指定文本
    pub fn has_reachable_text(&self, text: &str) -> bool {
        self.reachable().1.iter().any(|t| t == text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_roundtrip_mount_tree() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fpanel\x1ei\x1f3\x1f2\x1f-\x1et\x1f3\x1fhi";
        let ops = parse_ops(raw);
        assert_eq!(
            ops,
            vec![
                Op::Create { id: 1, tag: "ROOT".into() },
                Op::Insert { child: 2, parent: 1, anchor: None },
                Op::Create { id: 2, tag: "panel".into() },
                Op::Insert { child: 3, parent: 2, anchor: None },
                Op::CreateText { id: 3, text: "hi".into() },
            ]
        );
        let mut tree = Tree::new();
        tree.replay(&ops);
        assert_eq!(tree.root, Some(1));
        let panel = tree.get(2).unwrap();
        assert_eq!(panel.tag, "panel");
        assert_eq!(panel.children, vec![3]);
        assert_eq!(tree.get(3).unwrap().text, "hi");
        assert_eq!(tree.alive(), 3);
    }

    #[test]
    fn set_text_and_style_prop() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1es\x1f2\x1f+1\x1ey\x1f2\x1fbackground\x1f#3b82f6\x1ey\x1f2\x1ffontSize\x1f18px";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        let btn = tree.get(2).unwrap();
        assert_eq!(btn.text, "+1");
        assert_eq!(btn.style.background, crate::vline::style::parse_color("#3b82f6"));
        assert_eq!(btn.style.font_size, Some(18.0));
        assert_eq!(tree.node_text(2), "+1");
    }

    #[test]
    fn click_event_marks_node() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1ep\x1f2\x1fonClick\x1f-";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.first_clickable(), Some(2));
    }

    #[test]
    fn remove_detaches_from_parent() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fpanel\x1ei\x1f3\x1f2\x1f-\x1et\x1f3\x1fx\x1er\x1f3";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.get(2).unwrap().children, Vec::<u32>::new());
        assert!(tree.get(3).is_none());
        assert_eq!(tree.alive(), 2);
    }

    #[test]
    fn insert_before_anchor() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1frow\x1ei\x1f3\x1f2\x1f-\x1ec\x1f3\x1fa\x1ei\x1f4\x1f2\x1f-\x1ec\x1f4\x1fb\x1ei\x1f5\x1f2\x1f4\x1f-\x1ec\x1f5\x1fc";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.get(2).unwrap().children, vec![3, 5, 4], "anchor=4 → c 插到 b 前");
    }

    #[test]
    fn malformed_ops_are_dropped() {
        let raw = "c\x1fnotanumber\x1fROOT\x1e\x1f2\x1f1\x1f-\x1eunknown\x1f1";
        let ops = parse_ops(raw);
        assert_eq!(ops.len(), 0, "畸形 op 必须被丢弃不 panic");
        let mut tree = Tree::new();
        tree.replay(&ops);
        assert_eq!(tree.alive(), 0);
    }

    #[test]
    fn self_insert_is_ignored() {
        // JS 侧 id 撞号历史根因回归：Insert{child==parent} 必须被忽略，
        // 否则 layout DFS 成环无限递归（栈溢出不可捕获）
        let raw = "c\x1f1\x1fROOT\x1ei\x1f1\x1f1\x1f-";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        let root = tree.get(1).unwrap();
        assert!(root.children.is_empty(), "自环插入不得生效");
        assert_eq!(tree.alive(), 1);
    }

    #[test]
    fn reapply_updates_text_in_place() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1es\x1f2\x1f0/0\x1es\x1f2\x1f1/2";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.node_text(2), "1/2", "同 id 重复 setElementText 覆盖不重建");
    }

    #[test]
    fn clickable_by_text_locates_button() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1es\x1f2\x1f确定\x1ep\x1f2\x1fonClick\x1f-\x1ei\x1f3\x1f1\x1f-\x1ec\x1f3\x1fbutton\x1es\x1f3\x1f取消\x1ep\x1f3\x1fonClick\x1f-\x1ei\x1f4\x1f1\x1f-\x1et\x1f4\x1f确定";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.clickable_by_text("确定"), Some(2), "Text 节点不可点击不参与匹配");
        assert_eq!(tree.clickable_by_text("取消"), Some(3));
        assert_eq!(tree.clickable_by_text("警告"), None);
    }

    #[test]
    fn reachable_excludes_removed_subtree_stale_slots() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fpanel\x1ei\x1f3\x1f2\x1f-\x1et\x1f3\x1f警告\x1ei\x1f4\x1f2\x1f-\x1et\x1f4\x1f确定\x1er\x1f2";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        let (count, texts) = tree.reachable();
        assert_eq!(count, 1, "仅 ROOT 可达");
        assert!(texts.is_empty(), "被摘子树残槽文本不得计入：{texts:?}");
        assert!(!tree.has_reachable_text("警告"));
        assert!(tree.get(3).is_some(), "残槽仍在但不可达（断言口径=可达）");
    }

    #[test]
    fn native_sheet_resolves_danger_button_class() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fbutton",
            "s\x1f2\x1f确定",
            "p\x1f2\x1fclass\x1fbtn danger",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Dark, 960.0, 560.0);

        let button = tree.get(2).expect("button");
        assert_eq!(button.style.background, Some([1.0, 59.0 / 255.0, 48.0 / 255.0, 1.0]));
        assert_eq!(button.style.color, Some([1.0, 1.0, 1.0, 1.0]));
        assert_eq!(button.style.min_height, Some(crate::vline::style::Dim::Px(26.0)));
        assert_eq!(button.style.border_radius, 6.0);
    }

    #[test]
    fn native_sheet_recomputes_classes_and_preserves_inline_priority() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1fp\x1f2\x1fclass\x1fbtn danger\x1ey\x1f2\x1fcolor\x1f#abcdef"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Dark, 800.0, 600.0);
        assert_eq!(tree.get(2).unwrap().style.color, crate::vline::style::parse_color("#abcdef"));
        tree.replay(&parse_ops("p\x1f2\x1fclass\x1fbtn primary"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Green, 800.0, 600.0);
        let button = tree.get(2).unwrap();
        assert_eq!(button.style.background, crate::vline::style::parse_color("#1d1d1f"));
        assert_eq!(button.style.color, crate::vline::style::parse_color("#abcdef"));
        assert_eq!(tree.get(1).unwrap().style.background, crate::vline::style::parse_color("#cfedd4"));
    }

    #[test]
    fn native_sheet_unknown_class_does_not_invent_background() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1fp\x1f2\x1fclass\x1fnot-a-native-rule"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        assert_eq!(tree.get(2).unwrap().style.background, None);
    }

    #[test]
    fn native_sheet_svg_attributes_and_text_inheritance() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fsvg\x1ep\x1f2\x1fwidth\x1f48\x1ep\x1f2\x1fheight\x1f48\x1ei\x1f3\x1f1\x1f-\x1ec\x1f3\x1ftr\x1ep\x1f3\x1fclass\x1ftotal\x1ei\x1f4\x1f3\x1f-\x1ec\x1f4\x1ftd\x1fs\x1f4\x1f合计"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        assert_eq!(tree.get(2).unwrap().style.width, Some(crate::vline::style::Dim::Px(48.0)));
        assert_eq!(tree.get(2).unwrap().style.height, Some(crate::vline::style::Dim::Px(48.0)));
        assert!(tree.get(4).unwrap().style.bold, "total text inherits weight");
    }

    #[test]
    fn inline_removal_restores_class_style_and_preserves_declaration_order() {
        let mut tree = Tree::new();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1fp\x1f2\x1fclass\x1fbtn primary\x1ey\x1f2\x1fpaddingLeft\x1f2px\x1ey\x1f2\x1fpadding\x1f10px\x1ey\x1f2\x1fcolor\x1f#abcdef"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        assert_eq!(tree.get(2).unwrap().style.padding.left, 10.0);
        tree.replay(&parse_ops("y\x1f2\x1fcolor\x1f-"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        assert_eq!(tree.get(2).unwrap().style.color, crate::vline::style::parse_color("#1d1d1f"));
    }

    #[test]
    fn non_event_props_recorded_in_map() {
        // svg 场景（FileIcon）：静态属性 + innerHTML（v-html）+ style 对象三路并进；
        // on* 只置 clickable 不进 props 表
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fsvg\x1ep\x1f2\x1fviewBox\x1f0 0 24 24\x1ep\x1f2\x1fstroke-width\x1f2\x1ep\x1f2\x1finnerHTML\x1f<path d=\"M6 22\"/>\x1ep\x1f2\x1fonError\x1f-\x1ey\x1f2\x1fcolor\x1f#61afef";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        let svg = tree.get(2).expect("svg 节点");
        assert_eq!(svg.prop("viewBox"), Some("0 0 24 24"));
        assert_eq!(svg.prop("stroke-width"), Some("2"));
        assert!(svg.prop("innerHTML").unwrap().contains("M6 22"));
        assert_eq!(svg.prop("onError"), None, "on* 不入 props 表");
        assert!(svg.clickable, "on* 仍须置 clickable");
        assert_eq!(svg.style.color, crate::vline::style::parse_color("#61afef"));
    }

    #[test]
    fn prop_none_value_marks_removal() {
        // `:disabled="false"` 挂上再移除：value None 记入表（prop() 返回 None 同
        // 「从未设置」，故先设再移除后读回 None；此处验证中间态可读）
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1ep\x1f2\x1fdisabled\x1ftrue";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.get(2).unwrap().prop("disabled"), Some("true"));
        tree.replay(&parse_ops("p\x1f2\x1fdisabled\x1f-"));
        assert_eq!(tree.get(2).unwrap().prop("disabled"), None);
        assert!(tree.get(2).unwrap().props.contains_key("disabled"), "键留存（值为 None）");
    }

    #[test]
    fn find_by_text_and_tag() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fsvg\x1ei\x1f3\x1f1\x1f-\x1ec\x1f3\x1fbutton\x1es\x1f3\x1f释放内存\x1ep\x1f3\x1fonClick\x1f-";
        let mut tree = Tree::new();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.find_by_tag("svg"), Some(2));
        assert_eq!(tree.find_by_tag("canvas"), None);
        assert_eq!(tree.find_by_text("释放内存"), Some(3));
        assert_eq!(tree.find_by_text("不存在"), None);
        assert_eq!(tree.clickable_by_text("释放内存"), Some(3));
    }
}
