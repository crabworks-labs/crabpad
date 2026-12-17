//! 控件树 arena + ops 协议解析（V 线控件工具包核心数据结构）。
//!
//! JS 侧 nodeOps 把每次 patch 记录为结构化 ops（`\x1e` 分隔 op、`\x1f` 分隔字段），
//! Rust 侧解析回放建树。id 由 JS 侧自增分配（container id=1 起），Rust 直接用
//! Vec<Option<Node>> 下标对齐——同一 id 空间，事件回流 `VLINE.tap(id)` 按同一 id。

use crate::vline::style::{LineHeight, Style};

struct AnimationFrame<'a> {
    timeline: &'a mut super::animation::TransitionTimeline,
    animations: &'a mut super::animation::AnimationTimeline,
    keyframes: &'a super::animation::KeyframeSet,
    now: std::time::Instant,
}

struct AnimatedStyles {
    target: Style,
    presented: Style,
    rendered: bool,
}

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
    /// 程序性聚焦请求（`el.focus()`——真实 DOM 无对应 DOM 变更 op，
    /// 由宿主在下一帧消费为表单焦点/光标）
    FocusRequest { id: u32 },
}

pub const OP_SEP: char = '\u{1e}';
pub const FIELD_SEP: char = '\u{1f}';

/// 解析期指针状态：悬停/聚焦节点，以及主键仍按住的目标 id。
/// 只描述**运行期可变的交互状态**；静态选择器信息仍在节点自身 props 里。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerState {
    pub hover: Option<u32>,
    pub focus: Option<u32>,
    pub active: Option<u32>,
}

/// 解析期展开后的匹配状态：hover/focus/active 沿祖先链展开，结构首尾按父节点
/// 一次扫描元素子项，避免逐节点回溯或重复扫描兄弟。
#[derive(Debug, Default)]
struct StyleState {
    hover_chain: std::collections::HashSet<u32>,
    focus_chain: std::collections::HashSet<u32>,
    active_chain: std::collections::HashSet<u32>,
    focus_self: Option<u32>,
    first_children: std::collections::HashSet<u32>,
    last_children: std::collections::HashSet<u32>,
    sibling_keys: std::collections::HashMap<u32, (std::sync::Arc<[crate::vline::cssrules::Key]>, usize)>,
}

impl StyleState {
    fn prepare_keys(&mut self, tree: &Tree, theme: crate::vline::sheet::ThemeKind) {
        for node in tree.nodes.iter().flatten() {
            let ids: Vec<u32> = node.children.iter().copied()
                .filter(|id| tree.get(*id).is_some_and(|node| node.kind == Kind::Element)).collect();
            let keys: std::sync::Arc<[crate::vline::cssrules::Key]> = ids.iter().enumerate().map(|(index, id)| {
                let node = tree.get(*id).unwrap();
                let classes: Vec<&str> = node.prop("class").unwrap_or("").split_whitespace().collect();
                let mut key = Tree::css_key(node, &classes, false, theme);
                self.decorate(&mut key, tree, *id);
                key.nth_child = (index + 1) as u32;
                key.nth_last_child = (ids.len() - index) as u32;
                key
            }).collect::<Vec<_>>().into();
            for (index, id) in ids.iter().enumerate() { self.sibling_keys.insert(*id, (keys.clone(), index)); }
        }
    }

    fn decorate(&self, key: &mut crate::vline::cssrules::Key, tree: &Tree, id: u32) {
        use crate::vline::cssrules::PseudoFlags;
        let Some(node) = tree.get(id) else { return; };
        if self.hover_chain.contains(&id) { key.pseudos.insert(PseudoFlags::HOVER); }
        if self.active_chain.contains(&id) { key.pseudos.insert(PseudoFlags::ACTIVE); }
        if self.focus_self == Some(id) { key.pseudos.insert(PseudoFlags::FOCUS); }
        if self.focus_chain.contains(&id) { key.pseudos.insert(PseudoFlags::FOCUS_WITHIN); }
        if node.prop("disabled").is_some_and(|value| value != "false") { key.pseudos.insert(PseudoFlags::DISABLED); }
        else { key.pseudos.insert(PseudoFlags::ENABLED); }
        if node.prop("checked").is_some_and(|value| value != "false")
            || node.tag == "option" && node.prop("selected").is_some_and(|value| value != "false") {
            key.pseudos.insert(PseudoFlags::CHECKED);
        }
        let first = self.first_children.contains(&id);
        let last = self.last_children.contains(&id);
        if first { key.pseudos.insert(PseudoFlags::FIRST_CHILD); }
        if last { key.pseudos.insert(PseudoFlags::LAST_CHILD); }
        if first && last { key.pseudos.insert(PseudoFlags::ONLY_CHILD); }
        if node.text.is_empty() && node.children.iter().all(|child| tree.get(*child).is_none_or(|child|
            child.kind == Kind::Comment || child.kind == Kind::Text && child.text.is_empty())) {
            key.pseudos.insert(PseudoFlags::EMPTY);
        }
    }

    fn from_pointer(tree: &Tree, pointer: PointerState) -> Self {
        let mut first_children = std::collections::HashSet::new();
        let mut last_children = std::collections::HashSet::new();
        for node in tree.nodes.iter().flatten() {
            let mut elements = node.children.iter().copied()
                .filter(|id| tree.get(*id).is_some_and(|n| n.kind == Kind::Element));
            if let Some(first) = elements.next() {
                first_children.insert(first);
                last_children.insert(elements.last().unwrap_or(first));
            }
        }
        // 文档根没有元素兄弟；与浏览器 :first/last/only-child 的根语义一致。
        if let Some(root) = tree.root.filter(|id| tree.get(*id).is_some_and(|n| n.kind == Kind::Element)) {
            first_children.insert(root);
            last_children.insert(root);
        }
        Self {
            sibling_keys: std::collections::HashMap::new(),
            first_children,
            last_children,
            hover_chain: pointer
                .hover
                .map(|id| tree.ancestors_inclusive(id))
                .unwrap_or_default(),
            focus_chain: pointer
                .focus
                .map(|id| tree.ancestors_inclusive(id))
                .unwrap_or_default(),
            active_chain: pointer
                .active
                .filter(|id| crate::input::PointerTracker::connected(tree, *id))
                .map(|id| tree.ancestors_inclusive(id))
                .unwrap_or_default(),
            focus_self: pointer.focus,
        }
    }
}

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
        "q" => Some(Op::FocusRequest { id: id()? }),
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
    /// 仅 innerHTML SVG 保留已级联变量，供有界 markup 解析消费；其它节点不复制环境。
    pub(crate) svg_vars: Option<std::collections::HashMap<String, String>>,
    /// 该节点是**左键按下目标**（`on & ON_PRESS != 0`）。
    /// 热修 §13：旧口径是「任意 on* 到达过」，于是只挂了 `@contextmenu` 的编辑器
    /// 容器、只挂 `@mouseenter` 的标题、只挂 `@keydown` 的 div 全都算命中目标——
    /// 点编辑区任何一处都命中 `.editor-host-split` 并把它的 contextmenu handler
    /// 当点击派发（合成事件没有 clientX/Y → 菜单开在 (0,0)，观感 = 「点哪都开第一
    /// 个菜单」），且路由 2 派发后即 return，编辑器永远收不到点击。
    pub clickable: bool,
    /// patchProp 登记的 on* 事件位掩码（派发时按类型精确取一个 handler）
    pub on: u32,
    /// 非样式属性表（patchProp 的 key/value；on* 只置 clickable 不入表——
    /// handler 是函数，JS 侧 fmt 成 "-" 无信息）。value None = 属性移除
    /// （如 `:disabled="false"` 挂上后移除时 value=null）。
    pub props: std::collections::BTreeMap<String, Option<String>>,
}

/// patchProp 的 `on*` 键 → 位。未收录的名字落 `ON_OTHER`（只登记，不构成按下目标）。
pub const ON_CLICK: u32 = 1 << 0;
pub const ON_MOUSEDOWN: u32 = 1 << 1;
pub const ON_MOUSEUP: u32 = 1 << 2;
pub const ON_DBLCLICK: u32 = 1 << 3;
pub const ON_CONTEXTMENU: u32 = 1 << 4;
pub const ON_MOUSEENTER: u32 = 1 << 5;
pub const ON_MOUSELEAVE: u32 = 1 << 6;
pub const ON_MOUSEMOVE: u32 = 1 << 7;
pub const ON_KEYDOWN: u32 = 1 << 8;
pub const ON_KEYUP: u32 = 1 << 9;
pub const ON_INPUT: u32 = 1 << 10;
pub const ON_CHANGE: u32 = 1 << 11;
pub const ON_WHEEL: u32 = 1 << 12;
pub const ON_FOCUS: u32 = 1 << 13;
pub const ON_BLUR: u32 = 1 << 14;
pub const ON_OTHER: u32 = 1 << 31;

/// 构成「左键按下目标」的事件集合。`mouseup` 计入：只挂 mouseup 的节点确实是
/// 点击目标（浏览器会派发），派发时按 `press_event` 取实际存在的那个。
pub const ON_PRESS: u32 = ON_CLICK | ON_MOUSEDOWN | ON_MOUSEUP | ON_DBLCLICK;

/// `onClick` → `ON_CLICK`…（大小写不敏感；非 on* 键由调用方挡掉）
pub fn on_bit(key: &str) -> u32 {
    let name = key.get(2..).unwrap_or("");
    let lower = name.as_bytes();
    let eq = |s: &str| {
        lower.len() == s.len()
            && lower
                .iter()
                .zip(s.bytes())
                .all(|(a, b)| a.eq_ignore_ascii_case(&b))
    };
    match () {
        _ if eq("click") => ON_CLICK,
        _ if eq("mousedown") => ON_MOUSEDOWN,
        _ if eq("mouseup") => ON_MOUSEUP,
        _ if eq("dblclick") => ON_DBLCLICK,
        _ if eq("contextmenu") => ON_CONTEXTMENU,
        _ if eq("mouseenter") => ON_MOUSEENTER,
        _ if eq("mouseleave") => ON_MOUSELEAVE,
        _ if eq("mousemove") => ON_MOUSEMOVE,
        _ if eq("keydown") => ON_KEYDOWN,
        _ if eq("keyup") => ON_KEYUP,
        _ if eq("input") => ON_INPUT,
        _ if eq("change") => ON_CHANGE,
        _ if eq("wheel") => ON_WHEEL,
        _ if eq("focus") => ON_FOCUS,
        _ if eq("blur") => ON_BLUR,
        _ => ON_OTHER,
    }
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
            svg_vars: None,
            clickable: false,
            on: 0,
            props: std::collections::BTreeMap::new(),
        }
    }

    /// 按 key 查属性值（value None 不可写成 `n.prop("key")?`）；
    /// 从未设置过该 key 返回 None。
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props.get(key).and_then(|v| v.as_deref())
    }
}

/// 以 `root` 为根的整棵子树 id（含根本身）。环防御：见过即停。
fn subtree_ids(nodes: &[Option<Node>], root: u32) -> Vec<u32> {
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![root];
    let mut out = Vec::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        out.push(id);
        if let Some(Some(node)) = nodes.get(id as usize) {
            stack.extend(node.children.iter().copied());
        }
    }
    out
}

/// 控件树：slot arena（id = 下标）。id 由 JS 侧分配，单调递增；
/// remove 置 None（MVP 不复用槽位，增长无害——被 remove 的子树由
/// `sweep_detached` 在批末按可达性回收）。
#[derive(Clone, Debug)]
pub struct Tree {
    pub styles: crate::vline::cssrules::StyleSet,
    pub images: crate::render::image::ImageContext,
    pub nodes: Vec<Option<Node>>,
    /// 树根（挂 mount 容器的节点 id——容器本身也是树的一部分，id 通常 = 1）
    pub root: Option<u32>,
    /// 每次回放变更 op 时单调递增，供帧级样式/布局/绘制缓存做 O(1) 脏检查。
    revision: u64,
    /// `remove` 摘下的子树 id（含根本身），批末由 `sweep_detached` 按可达性回收。
    pending_sweep: Vec<u32>,
    /// 程序性聚焦请求（`el.focus()` → `q` op）。宿主下一帧取走并设为表单焦点；
    /// 不是 DOM 状态（真实浏览器里 focus 也不在 DOM 树上），故不进 Node。
    pending_focus: Option<u32>,
}

impl Default for Tree {
    fn default() -> Self {
        let (styles, images) = (crate::vline::cssrules::StyleSet::default(), crate::render::image::ImageContext::default());
        Self { styles, images, nodes: Vec::new(), root: None, revision: 0, pending_sweep: Vec::new(), pending_focus: None }
    }
}

/// viewBox 第 `index` 个数（2=宽、3=高）；缺失/非有限或非正数 → None。
fn svg_viewbox_dim(view_box: Option<&str>, index: usize) -> Option<f32> {
    view_box?
        .split_whitespace()
        .nth(index)?
        .parse::<f32>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.0)
}

impl Tree {
    /// CSS `line-height` 是**继承属性**：从 `id`（含自身）沿祖先找最近一条
    /// 显式声明。文本叶子节点没有自身声明——naive 的菜单行靠
    /// `line-height: var(--n-option-height)` 居中文字，文本叶不继承就量成
    /// `字号×1.4` 顶在行首（2026-10-31 菜单「文字不居中」根因）。
    pub fn text_line_height(&self, id: u32) -> f32 {
        let size = self.get(id).and_then(|node| node.style.font_size).unwrap_or(13.0).max(1.0);
        self.inherited_line_height(id).unwrap_or(size * 1.4).max(size)
    }

    pub fn used_user_select(&self, id: u32) -> crate::vline::style::UserSelect {
        use crate::vline::style::UserSelect;
        let mut chain = Vec::new();
        let mut cursor = Some(id);
        for _ in 0..self.nodes.len() {
            let Some(id) = cursor else { break };
            let Some(node) = self.get(id) else { break };
            chain.push(id);
            cursor = node.parent;
        }
        let mut used = UserSelect::Text;
        for id in chain.into_iter().rev() {
            let node = self.get(id).unwrap();
            if node.kind != Kind::Element { continue; }
            used = match node.style.user_select.unwrap_or_default() {
                UserSelect::Auto => match used { UserSelect::None | UserSelect::All => used, _ => UserSelect::Text },
                value => value,
            };
        }
        used
    }

    pub fn inherited_line_height(&self, id: u32) -> Option<f32> {
        let size = self.get(id).and_then(|node| node.style.font_size).unwrap_or(13.0).max(1.0);
        let mut cur = id;
        for _ in 0..32 {
            let Some(n) = self.get(cur) else { break };
            if let Some(v) = n.style.line_height {
                return match v {
                    LineHeight::Px(px) => Some(px),
                    LineHeight::Number(ratio) => Some(ratio * size),
                    // 正常解析已定值；未 resolve 的工具树仍按声明节点字号求长度。
                    LineHeight::Em(em) => Some(em * n.style.font_size.unwrap_or(13.0)),
                };
            }
            cur = n.parent?;
        }
        None
    }
}

impl Tree {
    /// 主题名（CSS 规则表口径：light / dark / green）。
    /// 关联到 `Tree` 上是因为 `vline::tree` 是私有模块——宿主只能经
    /// `pub use tree::Tree` 这条公开路径拿到它。**这是唯一一份映射**，
    /// 宿主侧（含像素断言）一律调它，不得再各写一份 match。
    pub fn theme_name(t: crate::vline::sheet::ThemeKind) -> &'static str {
        use crate::vline::sheet::ThemeKind::*;
        match t {
            Light => "light",
            Dark => "dark",
            Green => "green",
        }
    }

    pub fn with_resources(styles: crate::vline::cssrules::StyleSet, images: crate::render::image::ImageContext) -> Self {
        Self { styles, images, nodes: Vec::new(), root: None, revision: 0, pending_sweep: Vec::new(), pending_focus: None }
    }

    /// 树内容版本号（每次 `apply` 非空变更或显式 `bump_revision` 递增）。
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    #[cfg(any(feature = "product-compat", test))]
    pub fn product() -> Self {
        Self::with_resources(crate::vline::cssrules::StyleSet::product(), crate::render::image::legacy_context().clone())
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, id: u32) -> Option<&Node> {
        self.nodes.get(id as usize).and_then(|n| n.as_ref())
    }

    /// 取走程序性聚焦请求（每帧至多消费一个；后到的请求覆盖先到的）。
    pub fn take_focus_request(&mut self) -> Option<u32> {
        self.pending_focus.take()
    }

    /// 自身 + 祖先链（M3.1 状态展开）。环/断链防御：父指针最多走节点总数步。
    pub fn ancestors_inclusive(&self, id: u32) -> std::collections::HashSet<u32> {
        let mut out = std::collections::HashSet::new();
        let mut cur = Some(id);
        while let Some(n) = cur {
            if !out.insert(n) || out.len() > self.nodes.len() {
                break;
            }
            cur = self.get(n).and_then(|x| x.parent);
        }
        out
    }

    fn ensure_slot(&mut self, id: u32) -> &mut Option<Node> {
        if id as usize >= self.nodes.len() {
            self.nodes.resize(id as usize + 1, None);
        }
        &mut self.nodes[id as usize]
    }

    /// 回放一条 op（解析后的形态；顺序语义对齐 JS nodeOps 调用序）
    pub fn apply(&mut self, op: &Op) {
        self.revision = self.revision.wrapping_add(1);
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
            Op::FocusRequest { id } => {
                self.pending_focus = Some(*id);
            }
            Op::Remove { id } => {
                // 从父节点 children 里移除（parent 指针不全——JS 侧 Insert/Create
                // 两步 ops 中间态可能缺 parent。兜底全树扫描，节点数小无性能风险）。
                for slot in self.nodes.iter_mut().flatten() {
                    slot.children.retain(|c| *c != *id);
                }
                if (*id as usize) < self.nodes.len() {
                    // 子树登记待回收：JS 侧 `remove(el)` 只报根 id，Vue 卸载 `v-if`
                    // 分支不会逐个报子孙。真机 AppFull 实测：连点 6 个菜单后
                    // `.menu-item` 存活数 11 → 46（僵尸节点无 rect，还污染按 class
                    // 定位的断言与命中测试），故必须连子树一起收。
                    // 不当场抹掉——move 语义是「同批 ops 里先 remove 再 insert」，
                    // 批末 `sweep_detached` 按可达性回收（插回来的子树自然存活）。
                    let kids = subtree_ids(&self.nodes, *id);
                    self.pending_sweep.extend(kids);
                }
            }
            Op::PatchProp { id, key, value } => {
                if let Some(n) = self.nodes.get_mut(*id as usize).and_then(|n| n.as_mut()) {
                    if key.starts_with("on") {
                        if value.as_deref() == Some("0") {
                            n.on &= !on_bit(key);
                        } else {
                            n.on |= on_bit(key);
                        }
                        n.clickable = (n.on & ON_PRESS) != 0;
                    } else {
                        n.props.insert(key.clone(), value.clone());
                    }
                }
            }
            Op::StyleProp { id, key, value } => {
                if let Some(n) = self.nodes.get_mut(*id as usize).and_then(|n| n.as_mut()) {
                    let normalized = crate::vline::style::normalize_key(key);
                    if value != "-" && !value.is_empty()
                        && crate::vline::diagnostics::declaration_capability(&normalized,
                            crate::vline::cssrules::inline_declaration(value).0).0 == "invalid" {
                        return;
                    }
                    if (normalized.starts_with("outline") || normalized == "transition" || normalized.starts_with("transition-")
                        || normalized == "animation" || normalized.starts_with("animation-"))
                        && value != "-" && !value.is_empty()
                        && !value.contains("var(") && !value.contains("calc(")
                        && !crate::vline::style::Style::default().apply(key, value) {
                        return;
                    }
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
    /// `width/height` 是**逻辑**视口（调用方已除过 scale），与 CSS 值同口径——
    /// A.4 的 `vw/vh/%` 表达式在 `scale_all` 之前求值，必须用逻辑视口。
    pub fn resolve_native_styles_scaled(&mut self, theme: crate::vline::sheet::ThemeKind, width: f32, height: f32, scale: f32) -> usize {
        self.resolve_native_styles_scaled_vars(theme, width, height, scale, &std::collections::HashMap::new())
    }

    /// A.30：带**运行期变量覆盖**的解析（设置驱动字号/字体族的接线口）。
    ///
    /// 样式表里 `--ui-font-size` 定义在 `:root`（`native-styles.tbl:9`，编译期常量
    /// 13px），`body`/多处规则以 `font-size: var(--ui-font-size)` 消费它。
    /// 用户改「界面字号」时不可能改编译期规则表，只能在**解析前**把变量表里的
    /// 该键换成设置值——这是 CSS 自定义属性在运行期覆盖的原生等价物。
    ///
    /// `overrides` 的键含 `--` 前缀（如 `--ui-font-size`），值按 CSS 值原样给
    /// （如 `"15px"`）。覆盖发生在主题变量解出之后、规则求值之前，故
    /// `calc(var(--ui-font-size) - 1px)` 这类派生量会跟着一起变。
    pub fn resolve_native_styles_scaled_vars(
        &mut self,
        theme: crate::vline::sheet::ThemeKind,
        width: f32,
        height: f32,
        scale: f32,
        overrides: &std::collections::HashMap<String, String>,
    ) -> usize {
        self.resolve_native_styles_scaled_vars_state(
            theme,
            width,
            height,
            scale,
            overrides,
            PointerState::default(),
        )
    }

    /// 带**指针状态**的解析。`hover`/`focus`/`active` 是节点 id；解析时把
    /// `:hover`、`:active`（目标及其相连祖先）、`:focus`、`:focus-within`、
    /// `:disabled` 标记注入各节点匹配键，供规则表伪类判定。调用方在主键
    /// 释放/取消时清空 active；状态变化必须触发重新解析（编译期规则 + 运行期状态）。
    pub fn resolve_native_styles_scaled_vars_state(
        &mut self,
        theme: crate::vline::sheet::ThemeKind,
        width: f32,
        height: f32,
        scale: f32,
        overrides: &std::collections::HashMap<String, String>,
        pointer: PointerState,
    ) -> usize {
        self.resolve_styles(theme, width, height, scale, overrides, pointer, &mut None)
    }

    fn resolve_styles(
        &mut self,
        theme: crate::vline::sheet::ThemeKind,
        width: f32,
        height: f32,
        scale: f32,
        overrides: &std::collections::HashMap<String, String>,
        pointer: PointerState,
        animation: &mut Option<AnimationFrame<'_>>,
    ) -> usize {
        let Some(root) = self.root else { return 0 };
        // A.4：视口上下文（**逻辑** px——规则表值同为逻辑口径；`scale_all` 前求值）。
        // 入参 width/height 已是逻辑尺寸（调用方除过 scale），不可再除一次。
        // `--dialog-top: clamp(40px,14vh,200px)` 这类变量需要它才能定值。
        let vp = crate::vline::cssrules::Viewport {
            w: width.max(1.0),
            h: height.max(1.0),
        };
        // A.3：老架构真实样式表（编译期规则表）的主题变量——三座主题各解一次
        let mut vars = std::collections::HashMap::new();
        let mut media_root=crate::vline::cssrules::Key::root(Self::theme_name(theme));
        if self.styles.dark { media_root.pseudos.insert(crate::vline::cssrules::PseudoFlags::MEDIA_DARK); }
        if self.styles.reduced_motion { media_root.pseudos.insert(crate::vline::cssrules::PseudoFlags::MEDIA_REDUCED_MOTION); }
        for sheet in [&self.styles.ua, &self.styles.components, &self.styles.author, &self.styles.theme] {
            vars.extend(sheet.theme_vars_at(&media_root,Some(vp)));
        }
        // A.30：设置覆盖（字号/字体族）——必须在规则求值前落地
        for (k, v) in overrides {
            vars.insert(k.clone(), v.clone());
        }
        // 根继承字号 = `--ui-font-size` 的解析值（**逻辑** px）× DPI。
        // 此前写死 `13.0 * scale`，与样式表缺省恰好同值故看不出来；一旦用户
        // 改界面字号，写死值会让「没有显式 font-size 的节点」全部停在 13px。
        let inherited = vars
            .get("--ui-font-size")
            .map(|v| crate::vline::style::parse_px(v) * scale)
            .filter(|v| *v > 0.0)
            .unwrap_or(13.0 * scale);
        let mut state = StyleState::from_pointer(self, pointer);
        state.prepare_keys(self, theme);
        self.resolve_node(root, theme, (width, height), &[], None, inherited, false, scale, &vars, true, &state, animation)
    }

    pub fn resolve_native_styles_scaled_vars_state_at(
        &mut self,
        theme: crate::vline::sheet::ThemeKind,
        width: f32,
        height: f32,
        scale: f32,
        overrides: &std::collections::HashMap<String, String>,
        pointer: PointerState,
        timeline: &mut super::animation::TransitionTimeline,
        animations: &mut super::animation::AnimationTimeline,
        now: std::time::Instant,
    ) -> usize {
        let now = timeline.begin(now);
        let mut keyframes = super::animation::KeyframeSet::default();
        let vp=crate::vline::cssrules::Viewport {w:width.max(1.0),h:height.max(1.0)};
        let mut media_root=crate::vline::cssrules::Key::root(Self::theme_name(theme));
        if self.styles.dark { media_root.pseudos.insert(crate::vline::cssrules::PseudoFlags::MEDIA_DARK); }
        if self.styles.reduced_motion { media_root.pseudos.insert(crate::vline::cssrules::PseudoFlags::MEDIA_REDUCED_MOTION); }
        for sheet in [&self.styles.ua, &self.styles.components, &self.styles.author, &self.styles.theme] {
            sheet.collect_keyframes_at(&mut keyframes,Some(vp),std::slice::from_ref(&media_root));
        }
        animations.begin(now);
        let count = self.resolve_styles(theme, width, height, scale, overrides, pointer,
            &mut Some(AnimationFrame { timeline, animations, keyframes: &keyframes, now }));
        timeline.finish(now);
        animations.finish(now);
        count
    }

    /// 返回整棵子树由**规则表**应用的声明条数（A.3 诊断：加法层实际生效量）。
    #[allow(clippy::too_many_arguments)]
    fn resolve_node(&mut self, id: u32, theme: crate::vline::sheet::ThemeKind, viewport: (f32, f32), path: &[crate::vline::cssrules::Key], inherited_color: Option<[f32; 4]>, inherited_size: f32, inherited_bold: bool, scale: f32, vars: &std::collections::HashMap<String, String>, is_root: bool, state: &StyleState, animation: &mut Option<AnimationFrame<'_>>) -> usize {
        self.resolve_node_family(id, theme, viewport, path, inherited_color, inherited_size, None, inherited_bold, scale, vars, is_root, state, animation, None)
    }

    /// A.31：带字体族继承的解析（`font-family` 与 `color`/`font-size` 同为**可继承**属性，
    /// 故族列表必须沿 DFS 往下传；否则只有显式声明 `font-family` 的节点生效，
    /// `body` 上的声明无法覆盖整棵 chrome 树）。
    #[allow(clippy::too_many_arguments)]
    fn resolve_node_family(&mut self, id: u32, theme: crate::vline::sheet::ThemeKind, viewport: (f32, f32), path: &[crate::vline::cssrules::Key], inherited_color: Option<[f32; 4]>, inherited_size: f32, inherited_family: Option<&[String]>, inherited_bold: bool, scale: f32, vars: &std::collections::HashMap<String, String>, is_root: bool, state: &StyleState, animation: &mut Option<AnimationFrame<'_>>, animated_parent: Option<&AnimatedStyles>) -> usize {
        let Some(node) = self.get(id) else { return 0 };
        let classes: Vec<&str> = node.prop("class").unwrap_or("").split_whitespace().collect();
        // 兼容既有口径：sheet.rs 的 `under(class)` 只看祖先 class 集合，故展平传递
        let refs: Vec<&str> = path.iter().flat_map(|k| k.classes.iter()).map(String::as_str).collect();
        let style_set = self.styles.clone();
        let mut style = (style_set.fallback)(&node.tag, &classes, &refs, node.prop("disabled") == Some("true"), theme, viewport);
        // CSS 初始值是 content-box；作者通用 *{box-sizing:border-box} 随后正常覆盖。
        // 不在 Style::default 改 Taffy 缺省，保留未走 CSS resolve 的旧构造树语义。
        style.box_sizing = Some(crate::vline::style::BoxSizing::ContentBox);
        // SVG 展示属性是低优先级声明；随后规则/inline 可覆盖，不能在 paint 再抢回。
        if matches!(node.tag.as_str(), "svg" | "g" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon") {
            for key in ["color", "fill", "stroke", "stroke-width", "fill-opacity", "stroke-opacity", "opacity", "visibility"] {
                if let Some(value) = node.prop(key) { style.apply(key, value); }
            }
        }

        // A.30：**根节点字号必须由 `--ui-font-size` 决定**。
        //
        // `sheet::resolve` 对 `ROOT`/`OVL` 写死 `font_size = Some(13.0)`，而 CSS
        // 加法层与继承都是「未设才填」语义 —— 于是这个写死值把整条链堵死：
        // 用户改界面字号后，chrome 全部文本仍停在 13px（实测症状）。
        // 清空后走「CSS 规则 → inherited_size」的正常链路；无覆盖时
        // `inherited_size` 缺省仍是 `13.0 * scale`，与旧行为逐位等价。
        if is_root {
            style.font_size = None;
        }

        // A.3：规则表**加法层**——只填 sheet.rs 未设的属性。必须在 scale_all 之前
        // （CSS 值是逻辑 px，与 sheet.rs 同口径，一起按期放大到物理像素）。
        let mut cur_path = path.to_vec();
        cur_path.push(Self::css_key(node, &classes, is_root, theme));
        if is_root {
            if self.styles.dark || theme==crate::vline::sheet::ThemeKind::Dark {
                cur_path.last_mut().unwrap().pseudos.insert(crate::vline::cssrules::PseudoFlags::MEDIA_DARK);
            }
            if self.styles.reduced_motion {
                cur_path.last_mut().unwrap().pseudos.insert(crate::vline::cssrules::PseudoFlags::MEDIA_REDUCED_MOTION);
            }
        }
        // 运行期状态标记：hover/active 命中各自目标及祖先链，focus-within 同理。
        if let Some(key) = cur_path.last_mut() {
            state.decorate(key, self, id);
            if let Some((keys, index)) = state.sibling_keys.get(&id) {
                key.siblings = Some((keys.clone(), *index));
                key.nth_child = (*index + 1) as u32;
                key.nth_last_child = (keys.len() - *index) as u32;
            } else if is_root {
                key.nth_child = 1;
                key.nth_last_child = 1;
            }
        }
        let mut applied = 0usize;
        // 调用方传**逻辑**视口（见 resolve_native_styles_scaled 注释）
        let vp = crate::vline::cssrules::Viewport {
            w: viewport.0.max(1.0),
            h: viewport.1.max(1.0),
        };

        // —— 元素级自定义属性级联 ——
        //
        // naive-ui 每个实例的主题值写成组件根元素的 inline `--n-*`（cssVars），
        // 子树规则全以 `var(--n-*)` 消费。CSS 里同一元素的自定义属性是**一并**
        // 计算的：inline 值与规则声明互相可见。故顺序为「祖先环境 + inline `--`
        // →（此环境上）规则 `--` → inline 再求值（inline 优先级恒高于样式表）」。
        // 若把 inline 放到规则之后，`.n-data-table` 的
        // `--n-merged-td-color: var(--n-td-color)` 看不到同元素 inline 的
        // `--n-td-color`（现场：表头/表体整片无底色，只有文字）。
        // 无变量声明的节点沿用祖先表引用（`None`），不为每个节点复制整张表。
        let mut env_owned: Option<std::collections::HashMap<String, String>> = None;
        let has_inline_vars = node.inline_style.iter().any(|(k, _)| k.starts_with("--"));
        if has_inline_vars {
            let mut e = vars.clone();
            for (k, v) in &node.inline_style {
                if !k.starts_with("--") {
                    continue;
                }
                let (v,_)=crate::vline::cssrules::inline_declaration(v);
                let r = crate::vline::cssrules::resolve_value_vp(&e, v, Some(vp), None)
                    .unwrap_or_else(|| v.to_string());
                e.insert(k.clone(), r);
            }
            env_owned = Some(e);
        }
        // Component rules keep their scope; body preflight is a separate parsed
        // subset so inherited document defaults also reach ordinary descendants.
        let component_enabled = !style_set.scoped_components || Self::naive_layer_enabled();
        let in_components = component_enabled
            && (!style_set.scoped_components || Self::in_naive_scope(&cur_path));
        let component_sheet = if in_components {
            Some(style_set.components.as_ref())
        } else if component_enabled {
            style_set.components.document_rules()
        } else {
            None
        };
        let css_enabled = !style_set.scoped_components || Self::css_layer_enabled();
        let sheets: Vec<&crate::vline::cssrules::StyleSheet> = [
            Some(style_set.ua.as_ref()),
            component_sheet,
            css_enabled.then_some(style_set.author.as_ref()),
            Some(style_set.theme.as_ref()),
        ].into_iter().flatten().collect();
        // 两张表是扫描分区，不是互相覆盖的 cascade layer；变量也须按跨表
        // specificity 决胜，同权重才取 naive → 作者的既有源序。
        if let Some(e) = crate::vline::cssrules::vars_for_sheets_path(
            &sheets, env_owned.as_ref().unwrap_or(vars), &cur_path, Some(vp),
        ) {
            env_owned = Some(e);
        }
        if has_inline_vars {
            let mut e = env_owned.take().unwrap_or_else(|| vars.clone());
            for (k, v) in &node.inline_style {
                if !k.starts_with("--") {
                    continue;
                }
                let (v,_)=crate::vline::cssrules::inline_declaration(v);
                let r = crate::vline::cssrules::resolve_value_vp(&e, v, Some(vp), None)
                    .unwrap_or_else(|| v.to_string());
                e.insert(k.clone(), r);
            }
            env_owned = Some(e);
        }
        if let Some(e)=crate::vline::cssrules::important_vars_for_sheets(&sheets,env_owned.as_ref().unwrap_or(vars),&cur_path,vp) {
            env_owned=Some(e);
        }
        if node.inline_style.iter().any(|(key,value)|key.starts_with("--") && crate::vline::cssrules::inline_declaration(value).1) {
            let mut e=env_owned.take().unwrap_or_else(||vars.clone());
            for (key,value) in &node.inline_style {
                let (value,important)=crate::vline::cssrules::inline_declaration(value);
                if !key.starts_with("--") || !important {continue;}
                let value=crate::vline::cssrules::resolve_value_vp(&e,value,Some(vp),None).unwrap_or_else(||value.to_string());
                e.insert(key.clone(),value);
            }
            env_owned=Some(e);
        }
        let env: &std::collections::HashMap<String, String> =
            env_owned.as_ref().unwrap_or(vars);

        if !style_set.scoped_components || Self::css_authority_enabled() {
            // A.4：规则表是**权威层**——覆盖 sheet.rs 手写兜底；跨表命中
            // 声明合并排序，作者低权重 * reset 不得抹掉 naive 组件的 padding/margin。
            applied += crate::vline::cssrules::apply_sheets_path_vp(
                &sheets, env, &cur_path, &mut style, vp,
            );
        } else {
            // 逃生门保持旧加法语义：naive 仍正常应用，作者只填尚未设置的属性。
            if let Some(components) = component_sheet {
                applied += components.apply_path_vp(env, &cur_path, &mut style, vp);
            }
            if css_enabled {
                applied += style_set.author.apply_path_filtered(env, &cur_path, &mut style);
            }
        }

        // 覆盖层挂载根（OVL）不是文档 body：`css_key` 为继承把根映射成 `body`，
        // 但 `body{background:var(--chrome)}` 会把整片 chrome 盖死——下拉/对话框
        // 必须叠在原画面上。只摘底色，color/font 继承照旧。
        if is_root && node.tag == "OVL" {
            style.background = None;
        }
        // 热修 §12：**属性/内联尺寸必须在 `scale_all` 之前落地**。CSS 口径的
        // 长度全是逻辑 px，和规则表同批放大到物理像素；此前放在放大之后，
        // `width="16"`（FileIcon）与 `padding-left`（侧栏缩进）按物理 px 生效，
        // 200% 屏上图标只剩 8 逻辑 px、描边不足 1 px——正是「图标没画出来」的
        // 第二个成因（第一个见 `editor_rect_from`：编辑器层盖住了图标列）。
        if node.tag == "svg" || node.tag == "img" {
            if let Some(w) = node.prop("width").and_then(|v| v.parse::<f32>().ok()) { style.width = Some(crate::vline::style::Dim::Px(w)); }
            if let Some(h) = node.prop("height").and_then(|v| v.parse::<f32>().ok()) { style.height = Some(crate::vline::style::Dim::Px(h)); }
        }
        // inline 普通声明：优先级最高（CSS inline > 样式表），且可引用变量
        // （naive 的 `style` 偶有 `var(--n-*)`）。`--x` 已进 env，此处跳过。
        for (key, value) in &node.inline_style {
            let (value,important)=crate::vline::cssrules::inline_declaration(value);
            if key.starts_with("--") || important { continue; }
            let v = crate::vline::cssrules::resolve_value(env, value)
                .unwrap_or_else(|| value.to_string());
            style.apply(key, &v);
        }
        crate::vline::cssrules::apply_sheets_important_path(&sheets,env,&cur_path,&mut style,vp);
        for (key,value) in &node.inline_style {
            let (value,important)=crate::vline::cssrules::inline_declaration(value);
            if key.starts_with("--") || !important {continue;}
            let value=crate::vline::cssrules::resolve_value(env,value).unwrap_or_else(||value.to_string());
            style.apply(key,&value);
        }
        if node.tag == "svg" {
            if let (Some(w), Some(h)) = (svg_viewbox_dim(node.prop("viewBox"), 2), svg_viewbox_dim(node.prop("viewBox"), 3)) {
                style.intrinsic_ratio = Some(w / h).filter(|ratio| ratio.is_finite() && *ratio > 0.0);
                // 只有两轴都 auto 才用裸图标的 viewBox 回退。单轴声明（含百分比）
                // 留另一轴 auto，由 Taffy 在已声明轴定值后按比例求解；内联声明已合并。
                if matches!(style.width, None | Some(crate::vline::style::Dim::Auto))
                    && matches!(style.height, None | Some(crate::vline::style::Dim::Auto)) {
                    style.width = Some(crate::vline::style::Dim::Px(w));
                    style.height = Some(crate::vline::style::Dim::Px(h));
                }
            }
        }
        // 第十一批：`<img>` 是替换元素，尺寸链「属性/CSS → 内禀 → 塌成 0」。
        // 布局层叶子只在有文本时能自测尺寸（`auto` 两维 = 0），而 paint 对 0 尺寸
        // 盒早退——若把装载请求放在 paint 里，未解码的图永远发不出请求，也就永远
        // 等不到尺寸（自锁死）。所以**注册与补齐都放在解析期**：树里出现 src 即登记
        // 解码请求，内禀尺寸到货后在下一轮解析补进 `auto` 的那一边。
        if node.tag == "img" {
            if let Some(src) = node.prop("src") {
                self.images.note(src);
                let natural = self.images.intrinsic(src);
                style.image_size = natural.map(|(w, h)| [w as f32, h as f32]);
                Self::apply_img_intrinsic(&mut style, natural);
            }
        }
        // Target inheritance is independent of the animated parent. Presentation
        // inherits the parent's sampled values, including em-dependent geometry.
        let animated = animation.as_mut().map(|frame| {
            let parent = animated_parent.map(|parent| &parent.target);
            let base = inherited_size / scale;
            let target = Self::finish_style(style.clone(), parent,
                parent.map_or(inherited_color, |parent| parent.color),
                parent.and_then(|parent| parent.font_size).unwrap_or(base),
                parent.and_then(|parent| parent.font_family.as_deref()).or(inherited_family),
                parent.map_or(inherited_bold, |parent| parent.bold), 1.0, None);
            let rendered = animated_parent.is_none_or(|parent| parent.rendered)
                && target.display != Some(crate::vline::style::DisplayKind::None);
            let observable = rendered && node.kind == Kind::Element;
            // CSS cascade: animations beat normal declarations, transitions beat
            // animations, so apply the animation sample first.
            let keyframes = frame.keyframes.for_environment(&target.animation.names, env, vp);
            let animation_sample = frame.animations.present(id, &target,
                keyframes.as_ref().unwrap_or(frame.keyframes), frame.now, observable);
            let sample = frame.timeline.present(id, &target, frame.now, observable);
            let parent = animated_parent.map(|parent| &parent.presented);
            let font_size = sample.font_size().or_else(|| animation_sample.font_size());
            let mut presented = if sample.is_empty() && animation_sample.is_empty() && animated_parent.is_none_or(|parent| parent.target == parent.presented) {
                target.clone()
            } else {
                Self::finish_style(style.clone(), parent,
                    parent.map_or(inherited_color, |parent| parent.color),
                    parent.and_then(|parent| parent.font_size).unwrap_or(base),
                    parent.and_then(|parent| parent.font_family.as_deref()).or(inherited_family),
                    parent.map_or(inherited_bold, |parent| parent.bold), 1.0, font_size)
            };
            animation_sample.apply(&mut presented);
            // Important declarations outrank keyframes, but transition presentation
            // remains the highest priority. Reapply only the important declarations.
            crate::vline::cssrules::apply_sheets_important_path(&sheets,env,&cur_path,&mut presented,vp);
            for (key,value) in &node.inline_style {
                let (value,important)=crate::vline::cssrules::inline_declaration(value);
                if !important || key.starts_with("--") {continue;}
                let value=crate::vline::cssrules::resolve_value(env,value).unwrap_or_else(||value.to_string());
                presented.apply(key,&value);
            }
            sample.apply(&mut presented);
            AnimatedStyles { target, presented, rendered }
        });
        let style = if let Some(animated) = &animated {
            let mut style = animated.presented.clone();
            style.scale_all(scale);
            style
        } else {
            Self::finish_style(style, node.parent.and_then(|id| self.get(id)).map(|parent| &parent.style),
                inherited_color, inherited_size, inherited_family, inherited_bold, scale, None)
        };
        let color = style.color;
        let size = style.font_size.unwrap_or(inherited_size);
        let bold = style.bold;
        let family = style.font_family.clone();
        let children = node.children.clone();
        // M3.2：<select> 只显示选中项标签（option 子树不进布局/绘制）。
        // 标签由 JS 在 take() 前以 `__selectedLabel` prop 推来；解析期落到
        // node.text，复用既有文本测量/绘制管线。
        let select_label = if node.tag == "select" {
            node.prop("__selectedLabel").map(str::to_string)
        } else {
            None
        };
        let svg_vars = (node.tag == "svg" && node.prop("innerHTML").is_some()).then(|| env.clone());
        let target = self.nodes[id as usize].as_mut().expect("reachable node");
        target.style = style;
        target.svg_vars = svg_vars;
        if let Some(text) = select_label {
            target.text = text;
        }
        for child in children {
            if self.get(child).is_some() {
                applied += self.resolve_node_family(
                    child, theme, viewport, &cur_path, color, size, family.as_deref(), bold, scale, env, false, state, animation, animated.as_ref(),
                );
            }
        }
        applied
    }

    fn finish_style(mut style: Style, parent: Option<&Style>, color: Option<[f32; 4]>, size: f32,
        family: Option<&[String]>, bold: bool, scale: f32, font_size: Option<f32>) -> Style {
        style.resolve_em_presented(size, scale, font_size);
        style.scale_all(scale);
        style.resolve_user_select_inheritance(parent);
        style.resolve_size_inheritance(parent);
        style.resolve_transform_inheritance(parent);
        style.resolve_object_inheritance(parent);
        style.resolve_radius_inheritance(parent);
        style.resolve_decoration_inheritance(parent);
        style.transition.resolve_inheritance(parent.map(|parent| &parent.transition));
        style.animation.resolve_inheritance(parent.map(|parent| &parent.animation));
        if style.color.is_none() { style.color = color; }
        if let Some(parent) = parent {
            style.visibility = style.visibility.or(parent.visibility);
            style.text_align = style.text_align.or(parent.text_align);
            style.white_space = style.white_space.or(parent.white_space);
            style.overflow_wrap_anywhere = style.overflow_wrap_anywhere.or(parent.overflow_wrap_anywhere);
            style.letter_spacing = style.letter_spacing.or(parent.letter_spacing);
            style.fill = style.fill.or(parent.fill);
            style.stroke = style.stroke.or(parent.stroke);
            style.stroke_width = style.stroke_width.or(parent.stroke_width);
            style.fill_opacity = style.fill_opacity.or(parent.fill_opacity);
            style.stroke_opacity = style.stroke_opacity.or(parent.stroke_opacity);
        }
        if style.font_size.is_none() { style.font_size = Some(size); }
        if style.font_family.is_none() { style.font_family = family.map(<[String]>::to_vec); }
        if bold { style.bold = true; }
        style
    }

    /// `<img>` 内禀尺寸补全（第十一批）。口径 = **逻辑 px**，和属性/内联样式同批
    /// 被 `scale_all` 放大（200% 屏上 64x64 的内禀图标该占 64 逻辑 px，不是 32）。
    /// 声明优先，只在「未声明或 `auto`」的那一边动手：
    /// - 两端都缺 → 取内禀尺寸；
    /// - 一端 `Px` → 另一边按内禀比例推（保比例，等价浏览器 `auto` 语义）；
    /// - 一端 `Percent`（此处无法定值，要等布局）→ 另一边取内禀值兜底，
    ///   避免 `auto` 高度测成 0 而整图消失（比例略偏，`fill` 下本就拉伸）。
    /// 未解码 → `natural=None`，两维保持 `auto`，解码完成后的重解析自然补上。
    fn apply_img_intrinsic(style: &mut Style, natural: Option<(u32, u32)>) {
        use crate::vline::style::Dim;
        let Some((nw, nh)) = natural.filter(|(nw, nh)| *nw != 0 && *nh != 0) else {
            return;
        };
        let (nw, nh) = (nw as f32, nh as f32);
        let open = |d: Option<Dim>| matches!(d, None | Some(Dim::Auto));
        match (style.width, style.height) {
            (Some(Dim::Px(w)), h) if open(h) => style.height = Some(Dim::Px(w * nh / nw)),
            (w, Some(Dim::Px(h))) if open(w) => style.width = Some(Dim::Px(h * nw / nh)),
            (Some(Dim::Percent(_)), h) if open(h) => style.height = Some(Dim::Px(nh)),
            (w, Some(Dim::Percent(_))) if open(w) => style.width = Some(Dim::Px(nw)),
            (w, h) if open(w) && open(h) => {
                style.width = Some(Dim::Px(nw));
                style.height = Some(Dim::Px(nh));
            }
            _ => {}
        }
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

/// A.4 逃生门：`CRABPAD_CSS_AUTHORITY=0` 回到加法层（只填 sheet.rs 未设属性），
/// 供切换期逐帧二分定位。
fn css_authority_enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("CRABPAD_CSS_AUTHORITY")
            .map(|v| v != "0")
            .unwrap_or(true)
    })
}

/// naive-ui 规则层开关（`CRABPAD_NAIVE_LAYER=0` 关闭，供「原生组件出问题时
/// 判断是规则表还是宿主链路」的二分之一）。默认开。
fn naive_layer_enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("CRABPAD_NAIVE_LAYER")
            .map(|v| v != "0")
            .unwrap_or(true)
    })
}

/// 节点是否在 naive 子树内（自身或祖先带 `n-` 前缀 class）。naive 的 BEM 类
/// 一律以 `n-` 开头（`n-button` / `n-card__content`），组件根带 n- 后其普通
/// 子元素也由 naive 规则覆盖，故按**整条祖先链**判定。
fn in_naive_scope(path: &[crate::vline::cssrules::Key]) -> bool {
    // `v-binder-*`：vueuc Follower 的两层壳（container/content）被 Teleport 挂到
    // 文档根，祖先链上**没有** `n-` 类；但其子树是 naive 浮层（`n-select-menu` /
    // `n-popover`），且定位/箭头规则就写在壳上（`[v-placement] > .n-popover-shared`）。
    // 不把壳算进作用域，浮层整层零样式。
    path.iter().any(|k| {
        k.classes
            .iter()
            .any(|c| c.starts_with("n-") || c.starts_with("v-binder-"))
    })
}

/// 主题名映射已上移为 `Tree::theme_name`（唯一一份；宿主经公开路径可达）。
/// 节点 → 规则表匹配键。**树根**额外挂 `:root` 标记与主题属性，
/// 否则 `:root[data-theme='dark']` 的主题变量块与根级规则全都命中不了。
///
/// A.31：原生树根的语义位置是文档 `body`（不是标签字面量 `ROOT`）。规则表里
/// `body { background/color/font-family/font-size }` 是整棵 chrome 的继承来源；
/// 若根 tag 仍写 `ROOT`，这些选择器永远不命中，字体族/背景/文字色的继承链
/// 从根上就断了。`html` 与 `body` 在源样式里只有 height/overflow 重叠规则，
/// 故映射为 `body` 不丢声明；`:root` 标记保留，主题变量仍按文档根解析。
fn css_key(
    node: &Node,
    classes: &[&str],
    is_root: bool,
    theme: crate::vline::sheet::ThemeKind,
) -> crate::vline::cssrules::Key {
    let mut k = crate::vline::cssrules::Key {
        tag: if is_root { "body".to_string() } else { node.tag.clone() },
        id: node.prop("id").unwrap_or("").to_string(),
        classes: classes.iter().map(|c| c.to_string()).collect(),
        pseudos: crate::vline::cssrules::PseudoFlags::default(),
        nth_child: 0,
        nth_last_child: 0,
        attrs: Vec::new(),
        siblings: None,
    };
    // 属性选择器：规则表里有 `[type="…"]`（app）与 `[v-placement="…"]` /
    // `[v-overlap]`（naive 浮层，Follower 经 setAttribute 写入）两类。属性键
    // 一律以 `k="v"` 形态入键（匹配端做引号归一，单/双引号两种写法都命中）；
    // 空值 = 布尔属性（presence），移除（None）不产生键。
    // 含空白的值跳过：attrs 段以空格分隔（TSV 编码），且这类属性对样式无意义。
    for (name, value) in &node.props {
        let style_irrelevant = name == "class" || name == "style" || name.starts_with("on");
        if style_irrelevant {
            continue;
        }
        match value {
            Some(v) if v.is_empty() => k.attrs.push(name.clone()),
            Some(v) if !v.chars().any(char::is_whitespace) => {
                k.attrs.push(format!("{name}=\"{v}\""))
            }
            Some(_) => {}
            None => {}
        }
    }
    if is_root {
        k.pseudos.insert(crate::vline::cssrules::PseudoFlags::ROOT);
        if !matches!(theme, crate::vline::sheet::ThemeKind::Light) {
            k.attrs.push(format!("data-theme=\"{}\"", Tree::theme_name(theme)));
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
        self.sweep_detached();
        n
    }

    /// 批末回收 `remove` 子树：仍从树根可达的（move 语义下被重新 insert 回来的）
    /// 保留，其余槽位置 None。
    ///
    /// 为什么不在 `apply` 里直接抹子树：Vue 的 keyed move 就是「同批 ops 先
    /// `remove(el)` 再 `insert(el, …)`」，当场抹掉会让整棵被移动的 subtree 隐身
    /// （`packages/crabpad-sdk/vue-native/runtime/renderer-ops.js` 头部注释记录过这个坑），批末按可达性判定才两头都对。
    pub fn sweep_detached(&mut self) -> usize {
        if self.pending_sweep.is_empty() {
            return 0;
        }
        let mut live = std::collections::HashSet::new();
        if let Some(root) = self.root {
            let mut stack = vec![root];
            while let Some(id) = stack.pop() {
                // 环/断链防御：ops 异常时 children 可能成环，见过即停
                if !live.insert(id) {
                    continue;
                }
                if let Some(node) = self.get(id) {
                    stack.extend(node.children.iter().copied());
                }
            }
        }
        let mut freed = 0usize;
        for id in std::mem::take(&mut self.pending_sweep) {
            if live.contains(&id) {
                continue;
            }
            if let Some(slot) = self.nodes.get_mut(id as usize) {
                if slot.take().is_some() {
                    freed += 1;
                }
            }
        }
        freed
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

    /// 按文本找可点击节点（弹窗按钮定位：确定 / 取消 / …）。
    ///
    /// 标签在哪一层：原生写法 `<button>确定</button>` 的文本经 setElementText 折叠
    /// 进按钮自身；naive `NButton` 的点击目标是根 `button.n-button`，文字在包装层
    /// `span.n-button__content`。只看自身文本会让后者永远定位不到（真机弹窗按钮
    /// 点不动、闸门 `ok=None`），故改按**子树唯一标签**判定（见 `subtree_label`）。
    pub fn clickable_by_text(&self, text: &str) -> Option<u32> {
        self.nodes
            .iter()
            .enumerate()
            .find(|(i, n)| {
                let Some(n) = n.as_ref() else {
                    return false;
                };
                *i != 0 && n.clickable && self.subtree_label(*i as u32, 0).as_deref() == Some(text)
            })
            .map(|(i, _)| i as u32)
    }

    /// 该节点子树的**唯一**文本标签：全部非空文本相同才算数。
    ///
    /// 为什么要「唯一」而不是拼接：按钮里常有装饰性后代（图标、边框层、naive 的
    /// `__content` 包装 span），拼接会让带图标的按钮对不上号；而标题+正文的卡片
    /// 含两段不同文本，拼接后是一个谁都不理的字符串——按唯一性判，容器不会冒充
    /// 按钮，包装层里的按钮标签又能定位到点击目标。
    fn subtree_label(&self, id: u32, depth: u32) -> Option<String> {
        let Some(n) = self.get(id) else {
            return None;
        };
        if depth > 16 {
            return None;
        }
        let mut label: Option<String> = if n.text.is_empty() {
            None
        } else {
            Some(n.text.clone())
        };
        for &c in &n.children {
            let Some(child) = self.subtree_label(c, depth + 1) else {
                continue;
            };
            match &label {
                None => label = Some(child),
                Some(s) if *s == child => {}
                Some(_) => return None, // 两段不同文本 = 容器，不是单一标签
            }
        }
        label
    }

    /// 左键按下应派发的事件名（热修 §13：一次派发**一个** handler，不再把节点上
    /// 所有 on* 全跑一遍）。浏览器一次按下 = mousedown→mouseup→click，宿主只取
    /// 实际挂着的那个：优先 mousedown（菜单标题 `.menu-title` 用 `@mousedown.prevent`），
    /// 其次 click（窗口按钮/标签/面板控件），再次 mouseup。非按下目标 → None。
    pub fn press_event(&self, id: u32) -> Option<&'static str> {
        let on = self.get(id)?.on;
        if on & ON_MOUSEDOWN != 0 {
            Some("mousedown")
        } else if on & (ON_CLICK | ON_DBLCLICK) != 0 {
            Some("click")
        } else if on & ON_MOUSEUP != 0 {
            Some("mouseup")
        } else {
            None
        }
    }

    /// 一次左键按下要派发的**全部**按压事件，按浏览器顺序 mousedown→mouseup→click，
    /// 只保留该节点实际挂着的那些；非按下目标 → 空。
    ///
    /// 分工：`press_event`（主事件）供宿主路由判据，本链供**派发**。单事件口径在
    /// 「mousedown 记按下态、click 才动作」的组件上等于永远点不动——naive 的
    /// `.n-base-selection` 与 `NButton` 两个 handler 同时挂（`handleMouseDown` 只管
    /// 焦点/激活态，`handleTriggerClick` 才 openMenu），真机 `--vline-ui naiveselect`
    /// 点击无响应即此。派发缺失事件在 JS 侧是 no-op（`VLINE.tap` 返回 0），故按链
    /// 全发不会误触发别的 handler。
    pub fn press_chain(&self, id: u32) -> &'static [&'static str] {
        let Some(on) = self.get(id).map(|n| n.on) else {
            return &[];
        };
        let down = on & ON_MOUSEDOWN != 0;
        let up = on & ON_MOUSEUP != 0;
        let click = on & (ON_CLICK | ON_DBLCLICK) != 0;
        match (down, up, click) {
            (false, false, false) => &[],
            (true, false, false) => &["mousedown"],
            (false, true, false) => &["mouseup"],
            (true, true, false) => &["mousedown", "mouseup"],
            (false, false, true) => &["click"],
            (true, false, true) => &["mousedown", "click"],
            (false, true, true) => &["mouseup", "click"],
            (true, true, true) => &["mousedown", "mouseup", "click"],
        }
    }

    /// 拖拽面判据：同一节点同时挂 `mousedown` 与 `mousemove`。
    ///
    /// V 线没有 JS 可见的指针移动通道（`ON_MOUSEMOVE` 只登记不派发），自定义
    /// 滑杆（进度的拖动、滑轨）拿不到浏览器那套 mousemove。约定：按下时命中
    /// 这样的节点即进入宿主侧拖拽——按下只派 `mousedown`（不补 mouseup/click），
    /// 指针移动派 `mousemove`，抬起派 `mouseup`，坐标随事件下发、比例由宿主按
    /// 该节点矩形算好（JS 侧无 `getBoundingClientRect`）。
    pub fn drag_capable(&self, id: u32) -> bool {
        self.get(id)
            .is_some_and(|n| n.on & ON_MOUSEDOWN != 0 && n.on & ON_MOUSEMOVE != 0)
    }

    /// 按文本找任意节点（自身文本口径：定位「文字在哪一层」用，如读包装层 span
    /// 的文本；要找**点击目标**一律用 `clickable_by_text`，它认得 naive 的标签分层）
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

    /// M3.3：`q` op 只登记请求，由 compose 取走（不参与 DOM 树重建）。
    #[test]
    fn focus_request_parses_and_is_taken_once() {
        let ops = parse_ops("c\x1f1\x1fROOT\x1eq\x1f7");
        assert_eq!(
            ops,
            vec![Op::Create { id: 1, tag: "ROOT".into() }, Op::FocusRequest { id: 7 }]
        );
        let mut tree = Tree::product();
        tree.replay(&ops);
        assert_eq!(tree.take_focus_request(), Some(7));
        assert_eq!(tree.take_focus_request(), None, "一次消费后不得复用");
    }

    /// 热修 §3 真机取证：Vue 卸载 `v-if` 分支只报根 id，子树必须随之回收
    /// （连点 6 次菜单，行 `.menu-item` 存活数 11 → 46 的僵尸泄漏。菜单面板现在
    /// 是 naive `.n-dropdown`，收起时同样只报面板根——回收语义与类名无关）。
    #[test]
    fn remove_reclaims_whole_detached_subtree() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fdiv",
            "p\x1f2\x1fclass\x1fdropdown",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1fbutton",
            "p\x1f3\x1fclass\x1fmenu-item",
            "i\x1f4\x1f2\x1f-",
            "c\x1f4\x1fbutton",
            "p\x1f4\x1fclass\x1fmenu-item",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        assert_eq!(tree.alive(), 4);
        assert_eq!(tree.node_ids_with_class("menu-item").len(), 2);
        // 只报根：整棵子树（含两个 .menu-item）回收
        tree.replay(&parse_ops("r\x1f2"));
        assert_eq!(tree.alive(), 1, "remove 根必须连子树一起回收");
        assert!(tree.node_ids_with_class("menu-item").is_empty(), "不得留僵尸节点");
    }

    /// 反向锁：Vue keyed move = 同批 ops 先 remove 再 insert，被移动的**子树**
    /// 不得被回收（`packages/crabpad-sdk/vue-native/runtime/renderer-ops.js` 头部注释记录过的「隐身」坑）。
    #[test]
    fn move_within_batch_keeps_subtree_alive() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fdiv",
            "i\x1f3\x1f1\x1f-",
            "c\x1f3\x1fdiv",
            "i\x1f4\x1f2\x1f-",
            "c\x1f4\x1fspan",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        // 同批：把 2（带着子节点 4）从 1 摘下、插到 3 下面
        let ops = parse_ops("r\x1f2\x1ei\x1f2\x1f3\x1f-");
        tree.replay(&ops);
        assert_eq!(tree.alive(), 4, "move 语义下子树必须整体存活");
        assert_eq!(tree.get(3).unwrap().children, vec![2]);
        assert_eq!(tree.get(2).unwrap().children, vec![4], "被移动节点的子树不丢");
        assert!(tree.get(4).is_some());
    }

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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.first_clickable(), Some(2));
    }

    #[test]
    fn remove_detaches_from_parent() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fpanel\x1ei\x1f3\x1f2\x1f-\x1et\x1f3\x1fx\x1er\x1f3";
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.get(2).unwrap().children, Vec::<u32>::new());
        assert!(tree.get(3).is_none());
        assert_eq!(tree.alive(), 2);
    }

    #[test]
    fn insert_before_anchor() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1frow\x1ei\x1f3\x1f2\x1f-\x1ec\x1f3\x1fa\x1ei\x1f4\x1f2\x1f-\x1ec\x1f4\x1fb\x1ei\x1f5\x1f2\x1f4\x1f-\x1ec\x1f5\x1fc";
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.get(2).unwrap().children, vec![3, 5, 4], "anchor=4 → c 插到 b 前");
    }

    #[test]
    fn malformed_ops_are_dropped() {
        let raw = "c\x1fnotanumber\x1fROOT\x1e\x1f2\x1f1\x1f-\x1eunknown\x1f1";
        let ops = parse_ops(raw);
        assert_eq!(ops.len(), 0, "畸形 op 必须被丢弃不 panic");
        let mut tree = Tree::product();
        tree.replay(&ops);
        assert_eq!(tree.alive(), 0);
    }

    #[test]
    fn self_insert_is_ignored() {
        // JS 侧 id 撞号历史根因回归：Insert{child==parent} 必须被忽略，
        // 否则 layout DFS 成环无限递归（栈溢出不可捕获）
        let raw = "c\x1f1\x1fROOT\x1ei\x1f1\x1f1\x1f-";
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        let root = tree.get(1).unwrap();
        assert!(root.children.is_empty(), "自环插入不得生效");
        assert_eq!(tree.alive(), 1);
    }

    #[test]
    fn reapply_updates_text_in_place() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1es\x1f2\x1f0/0\x1es\x1f2\x1f1/2";
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.node_text(2), "1/2", "同 id 重复 setElementText 覆盖不重建");
    }

    #[test]
    fn absent_event_props_do_not_make_icons_steal_button_hits() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1ec\x1f2\x1fbutton\x1ei\x1f2\x1f1\x1f-",
            "\x1ep\x1f2\x1fonClick\x1f-\x1ec\x1f3\x1fi\x1ei\x1f3\x1f2\x1f-",
            "\x1ep\x1f3\x1fonClick\x1f0\x1ep\x1f3\x1fonMousedown\x1f0\x1ep\x1f3\x1fonMouseup\x1f0"
        )));
        assert!(tree.get(2).unwrap().clickable);
        assert!(!tree.get(3).unwrap().clickable, "unset BaseIcon handlers cannot consume parent clicks");
        assert!(tree.press_chain(3).is_empty());
        tree.replay(&parse_ops("p\x1f3\x1fonClick\x1f-\x1ep\x1f3\x1fonMousedown\x1f-"));
        assert_eq!(tree.press_chain(3), &["mousedown", "click"]);
        tree.replay(&parse_ops("p\x1f3\x1fonClick\x1f0"));
        assert_eq!(tree.press_chain(3), &["mousedown"], "remove only the requested event bit");
        tree.replay(&parse_ops("p\x1f3\x1fonMousedown\x1f0"));
        assert!(!tree.get(3).unwrap().clickable);
        tree.replay(&parse_ops("p\x1f3\x1fonClick\x1f-"));
        assert_eq!(tree.press_chain(3), &["click"], "re-registration must remain usable");
    }

    #[test]
    fn clickable_by_text_locates_button() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1es\x1f2\x1f确定\x1ep\x1f2\x1fonClick\x1f-\x1ei\x1f3\x1f1\x1f-\x1ec\x1f3\x1fbutton\x1es\x1f3\x1f取消\x1ep\x1f3\x1fonClick\x1f-\x1ei\x1f4\x1f1\x1f-\x1et\x1f4\x1f确定";
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.clickable_by_text("确定"), Some(2), "Text 节点不可点击不参与匹配");
        assert_eq!(tree.clickable_by_text("取消"), Some(3));
        assert_eq!(tree.clickable_by_text("警告"), None);
    }

    /// naive `NButton` 的形状：点击目标是根 `button.n-button`，文字在包装层
    /// `span.n-button__content`（还夹着边框/涟漪等空文本装饰层）。按自身文本找
    /// 永远定位不到 → 组件树里的弹窗按钮「点不动」，闸门 `ok=None`。
    #[test]
    fn clickable_by_text_finds_label_in_wrapper_layer() {
        let raw = concat!(
            "c\x1f1\x1fROOT",
            "\x1e", "i\x1f2\x1f1\x1f-",                        // 遮罩（@mousedown.self）
            "\x1e", "c\x1f2\x1fdiv\x1fp\x1f2\x1fonMousedown\x1f-",
            "\x1e", "i\x1f3\x1f2\x1f-\x1ec\x1f3\x1fh2\x1es\x1f3\x1f警告",
            "\x1e", "i\x1f4\x1f2\x1f-\x1ec\x1f4\x1fp\x1es\x1f4\x1f确定要删除所选文件吗？",
            "\x1e", "i\x1f5\x1f2\x1f-\x1ec\x1f5\x1fbutton\x1ep\x1f5\x1fclass\x1fn-button",
            "\x1ep\x1f5\x1fonClick\x1f-\x1ep\x1f5\x1fonMousedown\x1f-",
            "\x1e", "i\x1f6\x1f5\x1f-\x1ec\x1f6\x1fspan\x1ep\x1f6\x1fclass\x1fn-button__border",
            "\x1e", "i\x1f7\x1f5\x1f-\x1ec\x1f7\x1fspan\x1ep\x1f7\x1fclass\x1fn-button__content",
            "\x1es\x1f7\x1f确定",
        );
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        assert_eq!(
            tree.clickable_by_text("确定"),
            Some(5),
            "后代包装层里的标签要定位到点击目标（n-button 根）"
        );
        assert_eq!(tree.clickable_by_text("警告"), None, "两段文本的容器不得冒充按钮");
        assert_eq!(tree.clickable_by_text("确定要删除所选文件吗？"), None);
    }

    #[test]
    fn reachable_excludes_removed_subtree_stale_slots() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fpanel\x1ei\x1f3\x1f2\x1f-\x1et\x1f3\x1f警告\x1ei\x1f4\x1f2\x1f-\x1et\x1f4\x1f确定\x1er\x1f2";
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        let (count, texts) = tree.reachable();
        assert_eq!(count, 1, "仅 ROOT 可达");
        assert!(texts.is_empty(), "被摘子树残槽文本不得计入：{texts:?}");
        assert!(!tree.has_reachable_text("警告"));
        assert!(tree.get(3).is_none(), "批末回收：不可达子树槽位一并清掉");
        assert_eq!(tree.alive(), 1);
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
        let mut tree = Tree::product();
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
        let mut tree = Tree::product();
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

    /// 真机根因锁（热修 §3 的 naive 版，取代旧 `.dropdown` 表规则断言）：真实
    /// `MenuBar.vue` 的下拉现在由两段合力浮起来——
    /// ① vueuc `zindexable` 往 `.v-binder-follower-container` 上写**行内** `z-index`
    ///（表里那条是 `z-index:auto`，行内必须赢，否则面板不进了提升层、会被
    /// `.meeting-mode`（z30）压在下面 = 用户报的「会议模式下菜单点不到」）；
    /// ② naive 表规则给面板本体不透明底色与 `position:relative`，并靠
    /// `[v-placement="bottom-start"] > .n-popover-shared` 的 `margin-top` 与标题错开
    ///（锚点判据）。注意 `v-placement` 写在 `.v-binder-follower-content`（Follower 的
    /// followerRef）而不是 container 上——选择器是**子代**组合，挂错一层整条失效。
    /// 行盒高度走 `--n-option-height`（元素级变量继承到孙节点）——高度归 0 就是
    /// 「看得见却点不着」的三级菜单闪退面。
    /// `.menubar` 必须**非定位**：follower 的 absolute/translate 基准取最近定位祖先，
    /// `.menubar` 一旦变 relative，面板锚点整个挪走。
    #[test]
    fn naive_menu_panel_floats_on_inline_zindex_and_table_rules() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fnav",
            "p\x1f2\x1fclass\x1fmenubar",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1fdiv",
            "p\x1f3\x1fclass\x1fv-binder-follower-container",
            "y\x1f3\x1fz-index\x1f2000",
            "i\x1f4\x1f3\x1f-",
            "c\x1f4\x1fdiv",
            "p\x1f4\x1fclass\x1fv-binder-follower-content",
            "p\x1f4\x1fv-placement\x1fbottom-start",
            "i\x1f5\x1f4\x1f-",
            "c\x1f5\x1fdiv",
            "p\x1f5\x1fclass\x1fn-popover-shared n-dropdown n-dropdown-menu",
            "y\x1f5\x1f--n-color\x1f#ffffff",
            "y\x1f5\x1f--n-space\x1f8px",
            "y\x1f5\x1f--n-option-height\x1f34px",
            "i\x1f6\x1f5\x1f-",
            "c\x1f6\x1fdiv",
            "p\x1f6\x1fclass\x1fn-dropdown-option",
            "i\x1f7\x1f6\x1f-",
            "c\x1f7\x1fdiv",
            "p\x1f7\x1fclass\x1fn-dropdown-option-body",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        assert_eq!(
            tree.get(2).unwrap().style.position,
            None,
            "`.menubar` 保持非定位：下拉的 translate 基准在更外层"
        );
        let shell = tree.get(3).expect("follower container");
        assert_eq!(
            shell.style.z_index,
            Some(2000),
            "行内 z-index 必须压过表里的 `z-index:auto`，否则面板不进提升层"
        );
        assert_eq!(shell.style.position, Some(crate::vline::style::PositionKind::Absolute));
        let dd = tree.get(5).expect("menu panel");
        assert_eq!(dd.style.position, Some(crate::vline::style::PositionKind::Relative));
        assert_eq!(
            dd.style.background,
            crate::vline::style::parse_color("#ffffff"),
            "面板底色取元素级 `--n-color`：透明面板画不出底色"
        );
        assert_eq!(
            dd.style.margin.top, 8.0,
            "`[v-placement=\"bottom-start\"] > .n-popover-shared` 的 margin-top 必须解析到面板上"
        );
        let row = tree.get(7).expect("option body");
        assert_eq!(
            row.style.height,
            Some(crate::vline::style::Dim::Px(34.0)),
            "行高由祖先的 `--n-option-height` 继承而来：归 0 即「看得见点不着」"
        );
    }

    /// naive-ui 元素级变量级联（原生 UI 组件化）：组件根的 inline `--n-*`
    /// （useTheme 的 cssVars）→ 烘焙规则表 `native-naive.tbl` → 原生样式。
    ///
    /// 走 Tree 全链路（ops → 树 → resolve）而不是只测 cssrules：要防的是
    /// 「表能匹配、但解析期没把 inline 变量合成进环境」这类断链——那样每个
    /// naive 组件都会退化成 var() 缺失的裸盒（无底色/无圆角/字号错）。
    #[test]
    fn naive_card_consumes_inline_css_vars_through_tree() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fdiv",
            "p\x1f2\x1fclass\x1fn-card n-card--bordered",
            "y\x1f2\x1f--n-color\x1f#ff0000",
            "y\x1f2\x1f--n-text-color\x1f#00ff00",
            "y\x1f2\x1f--n-border-radius\x1f6px",
            "y\x1f2\x1f--n-font-size\x1f15px",
            "y\x1f2\x1f--n-padding-left\x1f16px",
            "y\x1f2\x1f--n-padding-bottom\x1f12px",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1fdiv",
            "p\x1f3\x1fclass\x1fn-card-content",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);

        let card = tree.get(2).expect("card");
        assert_eq!(card.style.background, crate::vline::style::parse_color("#ff0000"));
        assert_eq!(card.style.color, crate::vline::style::parse_color("#00ff00"));
        assert_eq!(card.style.border_radius, 6.0);
        assert_eq!(card.style.font_size, Some(15.0));
        assert_eq!(card.style.flex_direction, Some(crate::vline::style::FlexDir::Column));
        assert_eq!(card.style.width, Some(crate::vline::style::Dim::Percent(1.0)));

        // 子节点规则 `.n-card > .n-card-content` 靠**继承**的变量定值
        let content = tree.get(3).expect("content");
        assert_eq!(content.style.padding.left, 16.0);
        assert_eq!(content.style.padding.right, 16.0);
        assert_eq!(content.style.padding.bottom, 12.0);
        assert_eq!(content.style.padding.top, 12.0,
            "first element matches .n-card > .n-card-content:first-child using --n-padding-bottom");
        assert_eq!(content.style.font_size, Some(15.0), "字号沿祖先继承");
    }

    #[test]
    fn component_global_rules_reach_plain_descendants_without_enabling_unrelated_component_rules() {
        let mut tree = Tree::product();
        tree.styles.components = std::sync::Arc::new(crate::vline::cssrules::StyleSheet::parse(concat!(
            "1\t,body,,,,,\tline-height\t1.6\n",
            "2\t,body,,,,,|,input,,,,,\tfont-size\tinherit\n",
            "1000\t,,,plain,,,\tbackground\t#ff0000\n",
        )));
        tree.replay(&parse_ops(concat!(
            "c\x1f1\x1fROOT\x1e",
            "c\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1ep\x1f2\x1fclass\x1fplain\x1es\x1f2\x1fplain text\x1e",
            "c\x1f3\x1fdiv\x1ei\x1f3\x1f1\x1f-\x1es\x1f3\x1foverride\x1ey\x1f3\x1fline-height\x1f2",
        )));
        for dpi in [1.0, 1.5, 2.0] {
            tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Dark, 960.0, 560.0, dpi);
            assert!((tree.text_line_height(2) - 13.0 * 1.6 * dpi).abs() < 0.01,
                "global preflight must inherit outside n-* scope: dpi={dpi} actual={}", tree.text_line_height(2));
            assert_eq!(tree.get(2).unwrap().style.background, None, "component-specific rules stay scoped");
            assert!((tree.text_line_height(3) - 26.0 * dpi).abs() < 0.01, "author declaration overrides preflight");
        }
        let mut plain = Tree::new();
        plain.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1fdiv\x1ei\x1f2\x1f1\x1f-\x1es\x1f2\x1fplain"));
        plain.resolve_native_styles(crate::vline::sheet::ThemeKind::Dark, 960.0, 560.0);
        assert!((plain.text_line_height(2) - 18.2).abs() < 0.01, "unconfigured runtime must not acquire Naive defaults");
    }

    #[test]
    fn component_preflight_font_inherit_clears_lower_specificity_fields() {
        let styles = crate::vline::cssrules::StyleSet::new("", concat!(
            "1\t,body,,,,,\tfont-size\t14px\tfont-family\tmonospace\n",
            "2\t,body,,,,,|d,input,,,,,\tfont-size\tinherit\tfont-family\tinherit\n",
        ), "1\t,input,,,,,\tfont-size\t20px\tfont-family\tserif\n", "");
        let mut tree = Tree::with_resources(styles, crate::render::image::ImageContext::default());
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ec\x1f2\x1finput\x1ei\x1f2\x1f1\x1f-"));
        for dpi in [1.0, 1.5, 2.0] {
            tree.resolve_native_styles_scaled(crate::vline::sheet::ThemeKind::Light, 240.0, 180.0, dpi);
            assert_eq!(tree.get(2).unwrap().style.font_size, Some(14.0 * dpi), "winning inherit cannot retain20: dpi={dpi}");
            assert_eq!(tree.get(2).unwrap().style.font_family, Some(vec!["monospace".to_string()]));
        }
    }

    /// 元素级变量不泄漏到 naive 子树之外，且非 naive 节点不受影响。
    #[test]
    fn naive_layer_is_scoped_to_n_subtree() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fdiv",
            "p\x1f2\x1fclass\x1fplain",
            "y\x1f2\x1f--n-color\x1f#ff0000",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        let plain = tree.get(2).expect("plain");
        assert_eq!(plain.style.background, None, "无 n-* 类不得吃 naive 规则");
    }

    /// §15 回归：属性选择器匹配。`ui/src/styles.css` 有
    /// `.find-field input[type='text']{border:0;background:transparent;padding:0 2px}`，
    /// 而通用 `input{border:1px solid;background:var(--surface);padding:6px 8px}`
    /// 特异度更低。若匹配键不带 `type` 属性，前者永远不命中，输入框会在
    /// `.find-field` 圆角框里再套一个「双层边框盒子」（真机截图所见）。
    #[test]
    fn css_attribute_selector_matches_find_field_input() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fdiv",
            "p\x1f2\x1fclass\x1ffind-field",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1finput",
            "p\x1f3\x1ftype\x1ftext",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        let input = tree.get(3).expect("input");
        assert_eq!(
            input.style.border_edges,
            crate::vline::style::Insets::all(0.0),
            "`input[type='text']` 的 border:0 必须命中（属性选择器）"
        );
        assert_eq!(input.style.background, Some([0.0, 0.0, 0.0, 0.0]), "背景 transparent 不得回落到 --surface");
        assert_eq!(input.style.padding.left, 2.0, "padding:0 2px 应生效");
    }

    #[test]
    fn native_sheet_unknown_class_does_not_invent_background() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fdiv\x1fp\x1f2\x1fclass\x1fnot-a-native-rule"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        assert_eq!(tree.get(2).unwrap().style.background, None);
    }

    #[test]
    fn native_sheet_svg_attributes_and_text_inheritance() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops("c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fsvg\x1ep\x1f2\x1fwidth\x1f48\x1ep\x1f2\x1fheight\x1f48\x1ei\x1f3\x1f1\x1f-\x1ec\x1f3\x1ftr\x1ep\x1f3\x1fclass\x1ftotal\x1ei\x1f4\x1f3\x1f-\x1ec\x1f4\x1ftd\x1fs\x1f4\x1f合计"));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        assert_eq!(tree.get(2).unwrap().style.width, Some(crate::vline::style::Dim::Px(48.0)));
        assert_eq!(tree.get(2).unwrap().style.height, Some(crate::vline::style::Dim::Px(48.0)));
        assert!(tree.get(4).unwrap().style.bold, "total text inherits weight");
    }

    #[test]
    fn inline_removal_restores_class_style_and_preserves_declaration_order() {
        let mut tree = Tree::product();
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
        // on* 只登记事件位不入 props 表（热修 §13：`onError` 不是按下目标）
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fsvg\x1ep\x1f2\x1fviewBox\x1f0 0 24 24\x1ep\x1f2\x1fstroke-width\x1f2\x1ep\x1f2\x1finnerHTML\x1f<path d=\"M6 22\"/>\x1ep\x1f2\x1fonError\x1f-\x1ey\x1f2\x1fcolor\x1f#61afef";
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        let svg = tree.get(2).expect("svg 节点");
        assert_eq!(svg.prop("viewBox"), Some("0 0 24 24"));
        assert_eq!(svg.prop("stroke-width"), Some("2"));
        assert!(svg.prop("innerHTML").unwrap().contains("M6 22"));
        assert_eq!(svg.prop("onError"), None, "on* 不入 props 表");
        assert_eq!(svg.on, ON_OTHER, "on* 仍须登记事件位（未收录名落 ON_OTHER）");
        assert!(!svg.clickable, "只挂非鼠标按下事件的节点不得吞掉点击");
        assert_eq!(tree.press_event(2), None);
        assert_eq!(svg.style.color, crate::vline::style::parse_color("#61afef"));
    }

    /// 热修 §13 回归：`clickable` 只认「左键按下类」事件，派发只取一个类型。
    /// 真机故障面 = 编辑器容器只挂 `@contextmenu` 却成为点击目标（点哪都开浮层），
    /// 菜单标题挂 `@mousedown` + `@mouseenter`（旧实现两个 handler 全跑）。
    #[test]
    fn press_targets_and_event_selection() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv", "p\x1f2\x1fonContextmenu\x1f-",
            "i\x1f3\x1f1\x1f-", "c\x1f3\x1fbutton", "p\x1f3\x1fonMousedown\x1f-", "p\x1f3\x1fonMouseenter\x1f-",
            "i\x1f4\x1f1\x1f-", "c\x1f4\x1fbutton", "p\x1f4\x1fonDblclick\x1f-",
            "i\x1f5\x1f1\x1f-", "c\x1f5\x1fdiv", "p\x1f5\x1fonKeydown\x1f-", "p\x1f5\x1fonInput\x1f-",
            "i\x1f6\x1f1\x1f-", "c\x1f6\x1fbutton", "p\x1f6\x1fonMouseDown\x1f-", "p\x1f6\x1fonClick\x1f-",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        assert!(!tree.get(2).unwrap().clickable, "只挂 contextmenu → 不是按下目标");
        assert_eq!(tree.press_event(2), None);
        assert!(tree.get(3).unwrap().clickable, "mousedown 是按下目标");
        assert_eq!(tree.press_event(3), Some("mousedown"), "mousedown 优先于 click");
        assert!(tree.get(4).unwrap().clickable, "dblclick 是按下目标");
        assert_eq!(tree.press_event(4), Some("click"));
        assert!(!tree.get(5).unwrap().clickable, "keydown/input 不吞点击");
        // 大小写不敏感（Vue 编译产物是 onMousedown，探针/手写档可能写 onMouseDown）
        assert_eq!(tree.press_event(6), Some("mousedown"));
        // 派发链：一次按下 = 浏览器顺序的全部按压事件。节点 6（mousedown+click）
        // 是 naive 组件的形状——只发主事件的话 click 永远不到，控件点不动。
        assert_eq!(tree.press_chain(2), &[] as &[&str], "contextmenu 不进按下链");
        assert_eq!(tree.press_chain(3), &["mousedown"]);
        assert_eq!(tree.press_chain(4), &["click"], "dblclick 归入 click");
        assert_eq!(tree.press_chain(5), &[] as &[&str]);
        assert_eq!(tree.press_chain(6), &["mousedown", "click"]);
    }

    /// 拖拽面判据：mousedown + mousemove 同时挂才算（只有 mousemove 的 hover 面、
    /// 只有 mousedown 的普通按钮都不进拖拽路由）。拖拽节点的按压链只剩
    /// mousedown——mouseup/click 由宿主按指针生命周期续派，按下当场补发会让
    /// 「拖动即触发一次跳转 + 一次 click」双发。
    #[test]
    fn drag_capable_requires_down_and_move() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-", "c\x1f2\x1fdiv", "p\x1f2\x1fonMousedown\x1f-", "p\x1f2\x1fonMousemove\x1f-",
            "i\x1f3\x1f1\x1f-", "c\x1f3\x1fdiv", "p\x1f3\x1fonMousedown\x1f-",
            "i\x1f4\x1f1\x1f-", "c\x1f4\x1fdiv", "p\x1f4\x1fonMousemove\x1f-",
            "i\x1f5\x1f1\x1f-", "c\x1f5\x1fdiv",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        assert!(tree.drag_capable(2), "mousedown + mousemove = 拖拽面");
        assert_eq!(tree.press_chain(2), &["mousedown"], "拖拽面按下只发 mousedown");
        assert!(!tree.drag_capable(3), "只有 mousedown 的普通按钮不是拖拽面");
        assert!(!tree.drag_capable(4), "只有 mousemove 的 hover 面不是拖拽面");
        assert!(!tree.drag_capable(5), "无事件节点不是拖拽面");
        assert!(!tree.drag_capable(99), "越界 id 不 panic");
    }

    #[test]
    fn prop_none_value_marks_removal() {
        // `:disabled="false"` 挂上再移除：value None 记入表（prop() 返回 None 同
        // 「从未设置」，故先设再移除后读回 None；此处验证中间态可读）
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fbutton\x1ep\x1f2\x1fdisabled\x1ftrue";
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.get(2).unwrap().prop("disabled"), Some("true"));
        tree.replay(&parse_ops("p\x1f2\x1fdisabled\x1f-"));
        assert_eq!(tree.get(2).unwrap().prop("disabled"), None);
        assert!(tree.get(2).unwrap().props.contains_key("disabled"), "键留存（值为 None）");
    }

    #[test]
    fn hover_state_applies_to_target_and_ancestors() {
        // ROOT → div.find-icon-btn → text("OK")：悬停文本节点，`:hover` 须沿祖先链
        // 命中按钮类（`.btn` 家族已随 naive 迁移删除，改用仍在表里的 find-icon-btn：
        // 底色 transparent、悬停 `--hover`）。
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fdiv",
            "p\x1f2\x1fclass\x1ffind-icon-btn",
            "t\x1f3\x1fOK",
            "i\x1f3\x1f2\x1f-",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let vars = std::collections::HashMap::new();
        tree.resolve_native_styles_scaled_vars_state(
            crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars,
            PointerState::default(),
        );
        let base = tree.get(2).unwrap().style.background;
        assert_eq!(
            base,
            crate::vline::style::parse_color("transparent"),
            ".find-icon-btn 底色 = transparent"
        );

        tree.resolve_native_styles_scaled_vars_state(
            crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars,
            PointerState { hover: Some(3), focus: None, active: None },
        );
        assert_eq!(
            tree.get(2).unwrap().style.background,
            crate::vline::style::parse_color("#e8e8ed"),
            "悬停子节点 → 祖先 .find-icon-btn 命中 :hover"
        );
    }

    #[test]
    fn batch30_card_first_child_padding_uses_element_order() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&[
            "c\x1f1\x1fROOT", "c\x1f2\x1fdiv", "p\x1f2\x1fclass\x1fn-card",
            "y\x1f2\x1f--n-padding-left\x1f24px", "y\x1f2\x1f--n-padding-bottom\x1f20px",
            "y\x1f2\x1f--n-border-color\x1f#112233", "i\x1f2\x1f1\x1f-",
            "m\x1f3", "i\x1f3\x1f2\x1f-", "t\x1f4\x1fanchor", "i\x1f4\x1f2\x1f-",
            "c\x1f5\x1fdiv", "p\x1f5\x1fclass\x1fn-card-content", "i\x1f5\x1f2\x1f-",
            "m\x1f6", "i\x1f6\x1f2\x1f-",
        ].join("\x1e")));
        let resolve = |tree: &mut Tree| {
            tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Dark, 960.0, 640.0);
        };
        resolve(&mut tree);
        let content = &tree.get(5).unwrap().style;
        assert_eq!(content.padding.top, 20.0, "comments/text must not defeat real naive :first-child rule");
        assert_eq!(content.effective_border().top, 0.0);
        tree.replay(&parse_ops("p\x1f2\x1fclass\x1fn-card n-card--content-segmented"));
        resolve(&mut tree);
        assert_eq!(tree.get(5).unwrap().style.effective_border().top, 0.0,
            ":not(:first-child) must not add a top separator");
        tree.replay(&parse_ops("c\x1f7\x1fdiv\x1ey\x1f7\x1fdisplay\x1fnone\x1ei\x1f7\x1f2\x1f5"));
        resolve(&mut tree);
        assert_eq!(tree.get(5).unwrap().style.effective_border().top, 1.0,
            "display:none element still counts as an element sibling");
        tree.replay(&parse_ops("r\x1f7"));
        resolve(&mut tree);
        assert_eq!(tree.get(5).unwrap().style.effective_border().top, 0.0,
            "removing the preceding element must recompute structural matches");
    }

    #[test]
    fn batch30_last_child_updates_after_reorder_removal_and_hidden_sibling() {
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&[
            "c\x1f1\x1fROOT", "c\x1f2\x1fdiv", "p\x1f2\x1fclass\x1fn-form n-form--inline", "i\x1f2\x1f1\x1f-",
            "c\x1f3\x1fdiv", "p\x1f3\x1fclass\x1fn-form-item", "i\x1f3\x1f2\x1f-",
            "c\x1f4\x1fdiv", "p\x1f4\x1fclass\x1fn-form-item", "i\x1f4\x1f2\x1f-",
            "t\x1f5\x1fanchor", "i\x1f5\x1f2\x1f-", "m\x1f6", "i\x1f6\x1f2\x1f-",
        ].join("\x1e")));
        let resolve = |tree: &mut Tree| {
            tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Dark, 960.0, 640.0);
        };
        resolve(&mut tree);
        assert_eq!(tree.get(3).unwrap().style.margin.right, 18.0);
        assert_eq!(tree.get(4).unwrap().style.margin.right, 0.0, "last element ignores trailing anchors");
        tree.replay(&parse_ops("r\x1f3\x1ei\x1f3\x1f2\x1f-"));
        resolve(&mut tree);
        assert_eq!(tree.get(3).unwrap().style.margin.right, 0.0, "reordered element is now last");
        assert_eq!(tree.get(4).unwrap().style.margin.right, 18.0);
        tree.replay(&parse_ops("c\x1f7\x1fdiv\x1ey\x1f7\x1fdisplay\x1fnone\x1ei\x1f7\x1f2\x1f-"));
        resolve(&mut tree);
        assert_eq!(tree.get(3).unwrap().style.margin.right, 18.0, "hidden last element still counts");
        tree.replay(&parse_ops("r\x1f7\x1er\x1f4"));
        resolve(&mut tree);
        assert_eq!(tree.get(3).unwrap().style.margin.right, 0.0, "only element remains last");
    }

    #[test]
    fn svg_without_size_falls_back_to_viewbox_px() {
        // 浏览器回退（2026-10-31 菜单箭头批）：naive 的 ChevronRight 只有
        // viewBox，无属性且 CSS 未给尺寸 ⇒ 盒 = viewBox 像素尺寸（16×16），
        // 不再被 flex 拉满选项行高（子菜单「〉」压分组线的根因）
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fsvg",
            "p\x1f2\x1fviewBox\x1f0 0 16 16",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1fpath",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let vars = std::collections::HashMap::new();
        tree.resolve_native_styles_scaled_vars_state(
            crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars,
            PointerState::default(),
        );
        let s = &tree.get(2).unwrap().style;
        assert_eq!(s.width, Some(crate::vline::style::Dim::Px(16.0)), "viewBox 宽 16 落盒");
        assert_eq!(s.height, Some(crate::vline::style::Dim::Px(16.0)), "viewBox 高 16 落盒");
    }

    #[test]
    fn svg_attr_size_beats_viewbox_fallback() {
        // 属性仍在场时回退不插手（FileIcon 的 width/height 属性链不受影响）
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fsvg",
            "p\x1f2\x1fviewBox\x1f0 0 16 16",
            "p\x1f2\x1fwidth\x1f21",
            "p\x1f2\x1fheight\x1f21",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let vars = std::collections::HashMap::new();
        tree.resolve_native_styles_scaled_vars_state(
            crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars,
            PointerState::default(),
        );
        let s = &tree.get(2).unwrap().style;
        assert_eq!(s.width, Some(crate::vline::style::Dim::Px(21.0)));
        assert_eq!(s.height, Some(crate::vline::style::Dim::Px(21.0)));
    }

    #[test]
    fn svg_viewbox_dim_parses_and_rejects() {
        assert_eq!(svg_viewbox_dim(Some("0 0 16 16"), 2), Some(16.0));
        assert_eq!(svg_viewbox_dim(Some("0 0 24 24"), 3), Some(24.0));
        assert_eq!(svg_viewbox_dim(Some("0 0 0 0"), 2), None, "非正数不落盒");
        assert_eq!(svg_viewbox_dim(None, 2), None);
        assert_eq!(svg_viewbox_dim(Some("junk"), 2), None);
    }

    #[test]
    fn disabled_state_suppresses_hover_rule() {
        // `.find-icon-btn:hover:not(:disabled)`：disabled 节点即使被悬停也不得换底色
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fbutton",
            "p\x1f2\x1fclass\x1ffind-icon-btn",
            "p\x1f2\x1fdisabled\x1ftrue",
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let vars = std::collections::HashMap::new();
        tree.resolve_native_styles_scaled_vars_state(
            crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars,
            PointerState { hover: Some(2), focus: None, active: None },
        );
        assert_eq!(
            tree.get(2).unwrap().style.background,
            crate::vline::style::parse_color("transparent"),
            ":not(:disabled) 必须挡住悬停规则"
        );
    }

    #[test]
    fn find_by_text_and_tag() {
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fsvg\x1ei\x1f3\x1f1\x1f-\x1ec\x1f3\x1fbutton\x1es\x1f3\x1f释放内存\x1ep\x1f3\x1fonClick\x1f-";
        let mut tree = Tree::product();
        tree.replay(&parse_ops(raw));
        assert_eq!(tree.find_by_tag("svg"), Some(2));
        assert_eq!(tree.find_by_tag("canvas"), None);
        assert_eq!(tree.find_by_text("释放内存"), Some(3));
        assert_eq!(tree.find_by_text("不存在"), None);
        assert_eq!(tree.clickable_by_text("释放内存"), Some(3));
    }

    /// 第十一批 `<img>` 内禀尺寸口径：**声明优先，只动 `auto`（或缺省）的那一边**；
    /// 已知一边时另一边按内禀比例推（浏览器 `auto` 语义）；百分比这边要等布局，
    /// 另一边取内禀值兜底（宁可比例略偏，不能让 `auto` 高测成 0 而整图消失）；
    /// 未解码 / 零内禀 → 一字不动。
    #[test]
    fn apply_img_intrinsic_keeps_declarations_and_fills_ratio() {
        use crate::vline::style::Dim;
        let nat = Some((64u32, 32u32));
        let solve = |w: Option<Dim>, h: Option<Dim>| {
            let mut s = crate::vline::style::Style::default();
            s.width = w;
            s.height = h;
            Tree::apply_img_intrinsic(&mut s, nat);
            (s.width, s.height)
        };
        // 两端都缺 → 取内禀
        assert_eq!(
            solve(None, None),
            (Some(Dim::Px(64.0)), Some(Dim::Px(32.0))),
            "None 与 Auto 同义：都缺才整体取内禀"
        );
        assert_eq!(
            solve(Some(Dim::Auto), Some(Dim::Auto)),
            (Some(Dim::Px(64.0)), Some(Dim::Px(32.0)))
        );
        // 已知宽 → 高按 2:1 内禀比例推；反向同理
        assert_eq!(solve(Some(Dim::Px(100.0)), None), (Some(Dim::Px(100.0)), Some(Dim::Px(50.0))));
        assert_eq!(solve(None, Some(Dim::Px(16.0))), (Some(Dim::Px(32.0)), Some(Dim::Px(16.0))));
        // 百分比宽 → 高取内禀值兜底（宽本身不动）
        assert_eq!(
            solve(Some(Dim::Percent(50.0)), None),
            (Some(Dim::Percent(50.0)), Some(Dim::Px(32.0)))
        );
        // 两端都声明 → 不覆盖作者意图
        assert_eq!(
            solve(Some(Dim::Px(9.0)), Some(Dim::Px(7.0))),
            (Some(Dim::Px(9.0)), Some(Dim::Px(7.0)))
        );
        // 未解码 / 零内禀 → 保持原样（等下一轮解析）
        let mut s = crate::vline::style::Style::default();
        Tree::apply_img_intrinsic(&mut s, None);
        assert_eq!((s.width, s.height), (None, None));
        Tree::apply_img_intrinsic(&mut s, Some((0, 0)));
        assert_eq!((s.width, s.height), (None, None));
    }

    /// 第十一批主干：**登记在解析期，不在绘制期**。未解码的 img 两维都是 `auto`
    /// → 盒 0×0 → paint 对该节点早退；若请求由 paint 发出，则「没尺寸 → 不请求 →
    /// 不解码 → 没尺寸」自锁死。解码到货后的下一轮解析必须补出内禀尺寸，且同一
    /// src 不重复投递（每帧都跑解析，请求队列不得无界增长）。
    #[test]
    fn img_registers_at_parse_time_and_sizes_after_decode() {
        // 全局 store 的请求队列是进程级状态：与 image.rs 的全局通道测试串行
        let _serial = crate::render::image::IMG_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let key = "data:test/tree-img";
        let src_op = format!("p\x1f2\x1fsrc\x1f{key}");
        let raw = [
            "c\x1f1\x1fROOT",
            "y\x1f1\x1fwidth\x1f200px",
            "y\x1f1\x1fheight\x1f200px",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fimg",
            &src_op,
        ]
        .join("\x1e");
        let mut tree = Tree::product();
        tree.replay(&parse_ops(&raw));
        let light = crate::vline::sheet::ThemeKind::Light;
        let dims = |t: &Tree| {
            let n = t.get(2).unwrap();
            (n.style.width, n.style.height)
        };

        tree.resolve_native_styles(light, 200.0, 200.0);
        assert!(
            crate::render::take_requests().iter().any(|s| s == key),
            "解析期就必须把解码请求投出去（paint 那条路此时进不去）"
        );
        assert_eq!(dims(&tree), (None, None), "未到货不得凭空造尺寸");

        // 装载线程的回填口径（这里直接注入结果）：再来一轮解析 → 内禀尺寸入样式
        let rgba = std::sync::Arc::from(vec![0u8; 20 * 10 * 4]);
        crate::render::image::put_asset(
            key,
            Ok(crate::render::Asset::Raster { w: 20, h: 10, rgba }),
        );
        tree.resolve_native_styles(light, 200.0, 200.0);
        assert_eq!(
            dims(&tree),
            (Some(crate::vline::style::Dim::Px(20.0)), Some(crate::vline::style::Dim::Px(10.0))),
            "到货后按内禀尺寸定盒"
        );
        assert!(!crate::render::note_src(key), "同一 src 只登记一次");
    }
}
