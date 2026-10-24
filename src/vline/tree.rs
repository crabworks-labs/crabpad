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
    /// 程序性聚焦请求（`el.focus()`——真实 DOM 无对应 DOM 变更 op，
    /// 由宿主在下一帧消费为表单焦点/光标）
    FocusRequest { id: u32 },
}

pub const OP_SEP: char = '\u{1e}';
pub const FIELD_SEP: char = '\u{1f}';

/// 解析期指针状态（M3.1）：悬停/聚焦节点 id。
/// 只描述**运行期可变的交互状态**；静态选择器信息仍在节点自身 props 里。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerState {
    pub hover: Option<u32>,
    pub focus: Option<u32>,
}

/// 解析期展开后的状态集合：hover/focus 都按祖先链展开（CSS `:hover` 与
/// `:focus-within` 的语义），避免逐节点回溯。
#[derive(Debug, Default)]
struct StyleState {
    hover_chain: std::collections::HashSet<u32>,
    focus_chain: std::collections::HashSet<u32>,
    focus_self: Option<u32>,
}

impl StyleState {
    fn from_pointer(tree: &Tree, pointer: PointerState) -> Self {
        Self {
            hover_chain: pointer
                .hover
                .map(|id| tree.ancestors_inclusive(id))
                .unwrap_or_default(),
            focus_chain: pointer
                .focus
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
#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub nodes: Vec<Option<Node>>,
    /// 树根（挂 mount 容器的节点 id——容器本身也是树的一部分，id 通常 = 1）
    pub root: Option<u32>,
    /// `remove` 摘下的子树 id（含根本身），批末由 `sweep_detached` 按可达性回收。
    pending_sweep: Vec<u32>,
    /// 程序性聚焦请求（`el.focus()` → `q` op）。宿主下一帧取走并设为表单焦点；
    /// 不是 DOM 状态（真实浏览器里 focus 也不在 DOM 树上），故不进 Node。
    pending_focus: Option<u32>,
}

impl Tree {
    /// 主题名（CSS 规则表口径：light / dark / green）。
    /// 关联到 `Tree` 上是因为 `vline::tree` 是私有模块——宿主只能经
    /// `pub use tree::Tree` 这条公开路径拿到它。**这是唯一一份映射**，
    /// 宿主侧（含像素断言）一律调它，不得再各写一份 match。
    pub(crate) fn theme_name(t: crate::vline::sheet::ThemeKind) -> &'static str {
        use crate::vline::sheet::ThemeKind::*;
        match t {
            Light => "light",
            Dark => "dark",
            Green => "green",
        }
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
                        n.on |= on_bit(key);
                        n.clickable = (n.on & ON_PRESS) != 0;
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

    /// M3.1：带**指针状态**的解析。`hover`/`focus` 是节点 id；解析时把
    /// `:hover`（含祖先链——CSS 语义中悬停子节点也悬停其祖先）、`:focus`、
    /// `:focus-within`、`:disabled` 标记注入各节点匹配键，供规则表伪类判定。
    /// 状态变化必须触发一次重新解析（样式是编译期规则 + 运行期状态的合成）。
    pub fn resolve_native_styles_scaled_vars_state(
        &mut self,
        theme: crate::vline::sheet::ThemeKind,
        width: f32,
        height: f32,
        scale: f32,
        overrides: &std::collections::HashMap<String, String>,
        pointer: PointerState,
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
        let mut vars = crate::vline::cssrules::StyleSheet::embedded()
            .theme_vars_vp(Self::theme_name(theme), vp);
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
        let state = StyleState::from_pointer(self, pointer);
        self.resolve_node(root, theme, (width, height), &[], None, inherited, false, scale, &vars, true, &state)
    }

    /// 返回整棵子树由**规则表**应用的声明条数（A.3 诊断：加法层实际生效量）。
    #[allow(clippy::too_many_arguments)]
    fn resolve_node(&mut self, id: u32, theme: crate::vline::sheet::ThemeKind, viewport: (f32, f32), path: &[crate::vline::cssrules::Key], inherited_color: Option<[f32; 4]>, inherited_size: f32, inherited_bold: bool, scale: f32, vars: &std::collections::HashMap<String, String>, is_root: bool, state: &StyleState) -> usize {
        self.resolve_node_family(id, theme, viewport, path, inherited_color, inherited_size, None, inherited_bold, scale, vars, is_root, state)
    }

    /// A.31：带字体族继承的解析（`font-family` 与 `color`/`font-size` 同为**可继承**属性，
    /// 故族列表必须沿 DFS 往下传；否则只有显式声明 `font-family` 的节点生效，
    /// `body` 上的声明无法覆盖整棵 chrome 树）。
    #[allow(clippy::too_many_arguments)]
    fn resolve_node_family(&mut self, id: u32, theme: crate::vline::sheet::ThemeKind, viewport: (f32, f32), path: &[crate::vline::cssrules::Key], inherited_color: Option<[f32; 4]>, inherited_size: f32, inherited_family: Option<&[String]>, inherited_bold: bool, scale: f32, vars: &std::collections::HashMap<String, String>, is_root: bool, state: &StyleState) -> usize {
        let Some(node) = self.get(id) else { return 0 };
        let classes: Vec<&str> = node.prop("class").unwrap_or("").split_whitespace().collect();
        // 兼容既有口径：sheet.rs 的 `under(class)` 只看祖先 class 集合，故展平传递
        let refs: Vec<&str> = path.iter().flat_map(|k| k.classes.iter()).map(String::as_str).collect();
        let mut style = crate::vline::sheet::resolve(&node.tag, &classes, &refs, node.prop("disabled") == Some("true"), theme, viewport);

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
        cur_path.push(Self::css_key(
            &node.tag,
            node.prop("id").unwrap_or(""),
            &classes,
            node.prop("type").unwrap_or(""),
            is_root,
            theme,
        ));
        // M3.1：运行期状态标记。`:hover` 命中悬停节点**及其祖先链**（CSS 语义：
        // 悬停子元素时祖先同样处于 :hover）；`:focus-within` 同理取包含链。
        // 状态标记放进 attrs 而非新字段——匹配键已有该通道（`:root` 同款）。
        if let Some(key) = cur_path.last_mut() {
            if state.hover_chain.contains(&id) {
                key.attrs.push(":hover".to_string());
            }
            if state.focus_self == Some(id) {
                key.attrs.push(":focus".to_string());
            }
            if state.focus_chain.contains(&id) {
                key.attrs.push(":focus-within".to_string());
            }
            if node.prop("disabled") == Some("true") {
                key.attrs.push(":disabled".to_string());
            }
        }
        let mut applied = 0usize;
        if Self::css_layer_enabled() {
            let sheet = crate::vline::cssrules::StyleSheet::embedded();
            // 调用方传**逻辑**视口（见 resolve_native_styles_scaled 注释）
            let vp = crate::vline::cssrules::Viewport {
                w: viewport.0.max(1.0),
                h: viewport.1.max(1.0),
            };
            applied = if Self::css_authority_enabled() {
                // A.4：规则表是**权威层**——同名属性覆盖 sheet.rs 的手写值，
                // sheet.rs 退化为 CSS 未声明属性（及 CSS 层关闭时）的兜底层。
                // 视口上下文让 min()/max()/calc() 里的 vw/vh/% 可定值。
                sheet.apply_path_vp(vars, &cur_path, &mut style, vp)
            } else {
                sheet.apply_path_filtered(vars, &cur_path, &mut style)
            };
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
        for (key, value) in &node.inline_style { style.apply(key, value); }
        // 第十一批：`<img>` 是替换元素，尺寸链「属性/CSS → 内禀 → 塌成 0」。
        // 布局层叶子只在有文本时能自测尺寸（`auto` 两维 = 0），而 paint 对 0 尺寸
        // 盒早退——若把装载请求放在 paint 里，未解码的图永远发不出请求，也就永远
        // 等不到尺寸（自锁死）。所以**注册与补齐都放在解析期**：树里出现 src 即登记
        // 解码请求，内禀尺寸到货后在下一轮解析补进 `auto` 的那一边。
        if node.tag == "img" {
            if let Some(src) = node.prop("src") {
                crate::render::note_src(src);
                Self::apply_img_intrinsic(&mut style, crate::render::intrinsic_of(src));
            }
        }
        style.scale_all(scale);
        if style.color.is_none() { style.color = inherited_color; }
        if style.font_size.is_none() { style.font_size = Some(inherited_size); }
        // A.31：`font-family` 可继承——未声明则沿祖先链取
        if style.font_family.is_none() {
            if let Some(f) = inherited_family {
                style.font_family = Some(f.to_vec());
            }
        }
        if inherited_bold { style.bold = true; }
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
        let target = self.nodes[id as usize].as_mut().expect("reachable node");
        target.style = style;
        if let Some(text) = select_label {
            target.text = text;
        }
        for child in children {
            if self.get(child).is_some() {
                applied += self.resolve_node_family(
                    child, theme, viewport, &cur_path, color, size, family.as_deref(), bold, scale, vars, false, state,
                );
            }
        }
        applied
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
    tag: &str,
    id: &str,
    classes: &[&str],
    type_attr: &str,
    is_root: bool,
    theme: crate::vline::sheet::ThemeKind,
) -> crate::vline::cssrules::Key {
    let mut k = crate::vline::cssrules::Key {
        tag: if is_root { "body".to_string() } else { tag.to_string() },
        id: id.to_string(),
        classes: classes.iter().map(|c| c.to_string()).collect(),
        attrs: Vec::new(),
    };
    // 属性选择器（规则表里只有 `[type='…']`）：键值口径与编译器一致，
    // 单引号原文照搬（ui/src/styles.css 的书写形态）。
    if !type_attr.is_empty() {
        k.attrs.push(format!("type='{}'", type_attr));
    }
    if is_root {
        k.attrs.push(":root".to_string());
        if !matches!(theme, crate::vline::sheet::ThemeKind::Light) {
            k.attrs.push(format!("data-theme='{}'", Tree::theme_name(theme)));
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
    /// （`ui/native/components/renderer-ops.js` 头部注释记录过这个坑），批末按可达性判定才两头都对。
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

    /// 按文本找可点击节点（弹窗按钮定位：确定 / 取消 / …）
    pub fn clickable_by_text(&self, text: &str) -> Option<u32> {
        self.nodes.iter().position(|n| {
            n.as_ref()
                .map(|n| n.clickable && n.text == text)
                .unwrap_or(false)
        }).map(|i| i as u32)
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

    /// M3.3：`q` op 只登记请求，由 compose 取走（不参与 DOM 树重建）。
    #[test]
    fn focus_request_parses_and_is_taken_once() {
        let ops = parse_ops("c\x1f1\x1fROOT\x1eq\x1f7");
        assert_eq!(
            ops,
            vec![Op::Create { id: 1, tag: "ROOT".into() }, Op::FocusRequest { id: 7 }]
        );
        let mut tree = Tree::new();
        tree.replay(&ops);
        assert_eq!(tree.take_focus_request(), Some(7));
        assert_eq!(tree.take_focus_request(), None, "一次消费后不得复用");
    }

    /// 热修 §3 真机取证：Vue 卸载 `v-if` 分支只报根 id，子树必须随之回收
    /// （连点 6 次菜单 `.menu-item` 存活数 11 → 46 的僵尸泄漏）。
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
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        assert_eq!(tree.alive(), 4);
        assert_eq!(tree.node_ids_with_class("menu-item").len(), 2);
        // 只报根：整棵子树（含两个 .menu-item）回收
        tree.replay(&parse_ops("r\x1f2"));
        assert_eq!(tree.alive(), 1, "remove 根必须连子树一起回收");
        assert!(tree.node_ids_with_class("menu-item").is_empty(), "不得留僵尸节点");
    }

    /// 反向锁：Vue keyed move = 同批 ops 先 remove 再 insert，被移动的**子树**
    /// 不得被回收（`ui/native/components/renderer-ops.js` 头部注释记录过的「隐身」坑）。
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
        let mut tree = Tree::new();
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

    /// 热修 §3 真机根因锁：真实 `MenuBar.vue` 的 `.dropdown` 必须吃到规则表
    /// （`position:absolute; top:100%; left:0; z-index:60; background:var(--surface)`）——
    /// 缺任何一条，下拉要么不层叠压顶、要么透明画不出底色。
    #[test]
    fn css_table_styles_real_dropdown_rule() {
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fnav",
            "p\x1f2\x1fclass\x1fmenubar",
            "i\x1f3\x1f2\x1f-",
            "c\x1f3\x1fdiv",
            "p\x1f3\x1fclass\x1fmenu-root",
            "i\x1f4\x1f3\x1f-",
            "c\x1f4\x1fdiv",
            "p\x1f4\x1fclass\x1fdropdown",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        tree.resolve_native_styles(crate::vline::sheet::ThemeKind::Light, 800.0, 600.0);
        let dd = tree.get(4).expect("dropdown");
        assert_eq!(dd.style.z_index, Some(60), "`.dropdown` 的 z-index 必须进规则表链路");
        assert_eq!(dd.style.position, Some(crate::vline::style::PositionKind::Absolute));
        assert_eq!(dd.style.background, crate::vline::style::parse_color("#ffffff"));
        assert_eq!(tree.get(3).unwrap().style.position, Some(crate::vline::style::PositionKind::Relative), "`.menu-root` 定位锚");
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
        let mut tree = Tree::new();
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
        // on* 只登记事件位不入 props 表（热修 §13：`onError` 不是按下目标）
        let raw = "c\x1f1\x1fROOT\x1ei\x1f2\x1f1\x1f-\x1ec\x1f2\x1fsvg\x1ep\x1f2\x1fviewBox\x1f0 0 24 24\x1ep\x1f2\x1fstroke-width\x1f2\x1ep\x1f2\x1finnerHTML\x1f<path d=\"M6 22\"/>\x1ep\x1f2\x1fonError\x1f-\x1ey\x1f2\x1fcolor\x1f#61afef";
        let mut tree = Tree::new();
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
        let mut tree = Tree::new();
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
    fn hover_state_applies_to_target_and_ancestors() {
        // ROOT → div.btn → text("OK")：悬停文本节点，`:hover` 须沿祖先链命中 .btn
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fdiv",
            "p\x1f2\x1fclass\x1fbtn",
            "t\x1f3\x1fOK",
            "i\x1f3\x1f2\x1f-",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let vars = std::collections::HashMap::new();
        tree.resolve_native_styles_scaled_vars_state(
            crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars,
            PointerState::default(),
        );
        let base = tree.get(2).unwrap().style.background;
        assert_eq!(base, crate::vline::style::parse_color("#ffffff"), ".btn 底色 = --surface");

        tree.resolve_native_styles_scaled_vars_state(
            crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars,
            PointerState { hover: Some(3), focus: None },
        );
        assert_eq!(
            tree.get(2).unwrap().style.background,
            crate::vline::style::parse_color("#e8e8ed"),
            "悬停子节点 → 祖先 .btn 命中 :hover"
        );
    }

    #[test]
    fn disabled_state_suppresses_hover_rule() {
        // `.btn:hover:not(:disabled)`：disabled 节点即使被悬停也不得换底色
        let raw = [
            "c\x1f1\x1fROOT",
            "i\x1f2\x1f1\x1f-",
            "c\x1f2\x1fbutton",
            "p\x1f2\x1fclass\x1fbtn",
            "p\x1f2\x1fdisabled\x1ftrue",
        ]
        .join("\x1e");
        let mut tree = Tree::new();
        tree.replay(&parse_ops(&raw));
        let vars = std::collections::HashMap::new();
        tree.resolve_native_styles_scaled_vars_state(
            crate::vline::sheet::ThemeKind::Light, 800.0, 600.0, 1.0, &vars,
            PointerState { hover: Some(2), focus: None },
        );
        assert_eq!(
            tree.get(2).unwrap().style.background,
            crate::vline::style::parse_color("#ffffff"),
            ":not(:disabled) 必须挡住悬停规则"
        );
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
        let mut tree = Tree::new();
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
