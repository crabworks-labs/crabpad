//! V 线控件工具包：QuickJS 宿主 + 控件树 + 事件回流的总线。
//!
//! 调用流（main.rs）：
//! ```ignore
//! let mut app = VlineApp::new("bundle.cjs".as_ref());
//! let layout = VLayout::build(app.tree(), w, h);
//! let painted = paint(app.tree(), &layout, &mut font);
//! // 事件回流：点击 → tap（内部含 sync）→ 新 layout → 新 painted
//! let changed = app.tap(hit_id);
//! let layout2 = VLayout::build(app.tree(), w, h);
//! ```

use std::path::Path;

pub mod cssrules;
pub mod host;
pub mod layout;
pub mod paint;
pub mod sheet;
pub mod style;
pub mod svg;
pub mod tree;

pub use cssrules::{Key, StyleSheet};

pub use host::VlineHost;
pub use layout::{AbsRect, VLayout};
pub use paint::{Painted, TextDraw};
pub use style::Style;
pub use tree::{parse_ops, Tree};

/// 全会话：QuickJS 宿主 + 控件树 + 同步编排。
pub struct VlineApp {
    tree: Tree,
    host: VlineHost,
}

impl VlineApp {
    /// 加载 bundle → 挂载 → 泵首帧微任务 → 回放首帧 ops 建树。
    pub fn new(bundle: &Path) -> Self {
        Self::new_scene(bundle, None, None)
    }

    /// 指定组件装载（VLINE.mount(name, propsJson)；None = entry 缺省组件）。
    /// 组件适配工装逐场景独立调用——不与前一场景共享任何 QuickJS 状态。
    pub fn new_scene(bundle: &Path, component: Option<&str>, props_json: Option<&str>) -> Self {
        let host = VlineHost::new_with(bundle, component, props_json);
        let ops_str = host.take();
        let mut tree = Tree::new();
        let ops = parse_ops(&ops_str);
        let n = tree.replay(&ops);
        log_ops("mount", &ops_str, n);
        Self { tree, host }
    }

    /// overlay 装载（App 骨架批次）：菜单下拉/对话框层——独立 QuickJS runtime，
    /// 入口 VLINE.mountOverlay(component, propsJson)。
    pub fn new_overlay(bundle: &Path, component: &str, props_json: &str) -> Self {
        let host = VlineHost::new_overlay_entry(bundle, "mountOverlay", component, props_json);
        let ops_str = host.take();
        let mut tree = Tree::new();
        let ops = parse_ops(&ops_str);
        let n = tree.replay(&ops);
        log_ops("mount-overlay", &ops_str, n);
        Self { tree, host }
    }

    /// 取增量 ops（host.take）+ replay，返回应用的 op 数。
    /// 每次事件（tap）后必须调一次 sync 才能反映状态变更。
    pub fn sync(&mut self) -> usize {
        let ops_str = self.host.take();
        if ops_str.is_empty() {
            return 0;
        }
        let ops = parse_ops(&ops_str);
        let n = self.tree.replay(&ops);
        log_ops("sync", &ops_str, n);
        n
    }

    /// 事件回流：调用 JS handler（短期同步）+ 泵微任务 + sync。
    /// 返回本次 ops 变更数（>0 = 组件状态变了）。
    pub fn tap(&mut self, id: u32, ev: &str, x: f32, y: f32) -> usize {
        self.host.tap(id, ev, x, y);
        self.sync()
    }

    /// 左键按下回流（热修 §13）：按该节点实际挂着的事件名派发**一个** handler
    /// （mousedown 优先于 click）。非按下目标 → None（调用方据此继续向下路由）。
    pub fn tap_press(&mut self, id: u32, x: f32, y: f32) -> Option<usize> {
        let ev = self.tree.press_event(id)?;
        Some(self.tap(id, ev, x, y))
    }

    /// 指针进入/离开链的批量派发（§17）：hover 链迁移时一次派发多个
    /// `mouseenter`/`mouseleave`，只在末尾 sync 一次（逐个 tap 会每节点重放一遍 ops）。
    pub fn tap_batch(&mut self, events: &[(u32, &'static str)], x: f32, y: f32) -> usize {
        for (id, ev) in events {
            self.host.tap(*id, ev, x, y);
        }
        self.sync()
    }

    /// 程序性聚焦请求（`el.focus()` → `q` op）：先排干 ops 再取，保证
    /// 「挂载即聚焦」与「store 回填后聚焦」在同一帧可见。
    pub fn take_focus_request(&mut self) -> Option<u32> {
        self.sync();
        self.tree.take_focus_request()
    }

    /// 泛化无参动作（openConfirm 等）+ sync；返回本次 ops 变更数
    pub fn call_void(&mut self, name: &str) -> usize {
        self.host.call_void(name);
        self.sync()
    }

    /// A.17：内核桥句柄（宿主登记 `EditorSurface` 的 rope → 单一文本权威）
    pub fn kernel(&self) -> std::rc::Rc<std::cell::RefCell<crate::edit::KernelBridge>> {
        self.host.kernel()
    }

    /// 插件资源读取面：注入 `__crabpadPluginAsset(url)`（front-end `<script>`/fetch 桩消费）。
    /// 在 chrome 装载后、桥泵首次投递 pluginListResult 之前调用。
    pub(crate) fn install_asset_reader(&mut self, plugins: std::rc::Rc<crate::plugins::PluginRegistry>) {
        self.host.install_asset_reader(plugins);
    }

    /// 泛化带参动作（setProps(json) 等）+ sync；返回本次 ops 变更数
    pub fn call_str(&mut self, name: &str, arg: &str) -> usize {
        self.host.call_str(name, arg);
        self.sync()
    }

    /// 带返回值动作（drainActs 等 JS → 宿主数据通道；不产 ops，调用方不必 sync）
    pub fn call_str_ret(&self, name: &str) -> String {
        self.host.call_str_ret(name, "")
    }

    /// 带返回值动作 + 单参（probeUi/probeSettings 等带参探针面）。
    /// **必须 &mut self 并 sync**：探针的用途是驱动 store 变更后立刻看图，
    /// 不 sync 则变更停在 JS 的 ops 队列里，Rust 侧树不变（实证：openSettings
    /// 返回 ok、JS ops 有 19298 条含 modal，但出图仍是旧画面）。
    /// 可选带返回值调用（入口未暴露该方法 → None）：见 host::try_call_str_ret
    pub fn try_call_str_ret(&mut self, name: &str) -> Option<String> {
        let s = self.host.try_call_str_ret(name);
        let _ = self.sync();
        s
    }

    pub fn call_str_ret_arg(&mut self, name: &str, arg: &str) -> String {
        let s = self.host.call_str_ret(name, arg);
        let _ = self.sync();
        s
    }

    /// 渲染期状态诊断（冒烟断言对账）
    pub fn diag(&self) -> String {
        self.host.diag()
    }

    /// 只读树引用（供 layout/paint 消费）
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// 卸载（暂停时不必须，但 MVP 提供 clean exit）
    pub fn unmount(&self) {
        self.host.unmount();
    }

    // —— 桥通道（R1）：宿主 ↔ JS 双向消息 ——

    /// 排空出站队列（JS 经 chrome.webview.postMessage 推入的桥消息，JSON 串）
    pub fn take_outbound(&mut self) -> Vec<String> {
        self.host.take_outbound()
    }

    /// 派发宿主回包到 JS 监听器（真实 client.ts 的 onHostMessage 链）；
    /// 派发后 sync 把 store 响应式变更反映到控件树
    pub fn push_host(&mut self, json: &str) -> usize {
        let n = self.host.push_host(json);
        let _ = self.sync();
        n
    }

    /// 出站队列长度（诊断）
    pub fn outbound_len(&self) -> usize {
        self.host.outbound_len()
    }

    /// R1-F 诊断：dump 关键 class/tag 节点的 layout rect（三带几何真值）。
    /// 目检只能看出「叠在一起」，rect 才能定位谁的宽/高塌了。
    pub fn layout_dump(&self, layout: &VLayout) -> String {
        let mut parts: Vec<String> = Vec::new();
        for cls in [
            "app-shell",
            "titlebar",
            "title",
            "menubar",
            "menu-title",
            "app-body",
            "editor-area",
            "main-area",
            "statusbar",
            // R6/A.5：标签栏带（CSS 声明 min-height:34px 逻辑 → 68 物理 @scale2）
            "tabbar-row",
            "tabbar",
            "tab",
            // A.4：浮层几何（设置弹窗/查找面板的 CSS 权威层验收）
            "modal-overlay",
            "modal",
            "modal-body",
            "modal-footer",
            "field-row",
            "find-panel",
            // 首屏过渡遮罩（CRABPAD_DIAG_BOOT 目检：reveal 首帧是否覆盖整窗）
            "boot-veil",
            "boot-lockup",
            "boot-mark",
        ] {
            if let Some(id) = self.tree.find_by_class(cls) {
                if let Some(r) = layout.rects.get(&id) {
                    parts.push(format!("{cls}={:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h));
                }
            }
        }
        // 单节点文本的 rect（标题换行定位用：rect 宽 < 文本宽 → cosmo 折行）
        for id in self.tree.node_ids_with_class("title") {
            if let Some(r) = layout.rects.get(&id) {
                let txt = self.tree.node_text(id);
                parts.push(format!(
                    "title#{id}='{txt}' rect={:.0}x{:.0}",
                    r.w, r.h
                ));
            }
        }
        parts.join(" | ")
    }

    /// 宿主引用（测试用：端到端桥往返要在 JS 侧直接 eval 装监听器/发命令，
    /// 而 VlineApp 的公开面只覆盖 tx/rx 两侧的单一语义）
    #[cfg(test)]
    pub fn host_mut_for_test(&mut self) -> &mut VlineHost {
        &mut self.host
    }
}

fn log_ops(kind: &str, raw: &str, n: usize) {
    if n > 0 && cfg!(feature = "trace") {
        // 仅 trace 级诊断，常规不输出（less noise in main）
        let preview = if raw.len() > 200 {
            format!("{}…", &raw[..200])
        } else {
            raw.to_string()
        };
        eprintln!("[vline] {kind} ({n} ops): {preview}");
    }
}

// 默认无 trace feature，需 `cargo build --features trace` 显式启用。
// 不污染 release 输出。