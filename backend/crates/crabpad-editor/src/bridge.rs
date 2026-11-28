//! R1-E 内核桥：JS 的 `window.crabpadEditor.editor.createModel` ↔ Rust 编辑内核（rope）。
//!
//! 背景（R1-B 实测）：真实 `ui/src/stores/documents.ts`（1003 行）零改动在 QuickJS
//! 装载，但它的 `ITextModel` 由 `ui/native/components/editor-shim.js` 代理。本模块提供该代理背后的
//! **真实文本宿主**——一份 `id → RopeDoc` 注册表，供 JS 经同步函数通道读写。
//!
//! 为什么同步：`documents.ts` 在**同步路径**里读 `model.getValue()`（保存时取全文、
//! 查找时取文本）。若桥是异步（排队 + 微任务回填），store 会读到**陈旧文本**——
//! 表现为「保存写回旧内容」这类极难定位的故障。故本桥是纯同步的：JS 调用 → 立即
//! 返回结果，无队列、无 Promise。
//!
//! 与 `EditorSurface` 的关系（A.17 = 原计划的 R1-F）：**单一 rope**。
//! Surface 是已装载标签的渲染/事务宿主；本桥是 store 视角的文本句柄表。R1-E 时两者
//! 各持一份 rope（会分叉：宿主侧敲键只改 Surface，前端 `setValue` 只改桥 → 保存落盘
//! 时必有一侧是陈旧文本）。A.17 起改为：**宿主把 Surface 的 rope 登记进桥**（按 URI），
//! 前端 `createModel(text, lang, uri)` 命中登记时**绑定同一份 rope**（不再复制文本），
//! 未命中（未保存标签 / Node 预检）才新建独立 rope。
//!
//! 纯 lib（禁 wgpu/winit），headless 单测。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use super::doc::EditorKernelDoc;
use super::txn::RopeTxn;

/// 共享文档句柄：`EditorSurface` 与内核桥**指向同一份 rope**（单一文本权威）。
pub type SharedDoc = Rc<RefCell<RopeTxn>>;

/// URI 规范化：`file:///D:/a/b.md`、`D:\a\b.md`、`d:/a/b.md` → `d:/a/b.md`。
/// 纯函数（单测覆盖）：斜杠统一、剥 `file://`、去盘符大小写差异与首尾空白。
pub fn norm_uri(s: &str) -> String {
    let mut t = s.trim().replace('\\', "/");
    if let Some(rest) = t.strip_prefix("file://") {
        t = rest.to_string();
    }
    // `file:///D:/x` 剥完前缀还剩 `/D:/x` —— 去掉盘符前的斜杠
    if t.len() >= 3 {
        let b = t.as_bytes();
        if b[0] == b'/' && b[2] == b':' {
            t = t[1..].to_string();
        }
    }
    t.to_lowercase()
}

/// 内核桥状态：句柄表 + 自增 id + 宿主登记表。
#[derive(Default)]
pub struct KernelBridge {
    docs: HashMap<u32, SharedDoc>,
    next_id: u32,
    /// 语言 id（JS 侧 setModelLanguage / createModel 的 langId）
    langs: HashMap<u32, String>,
    /// 宿主登记：规范化 URI → Surface 的共享 rope（A.17 单一 rope 的接线处）
    by_uri: HashMap<String, SharedDoc>,
    /// 模型句柄创建时的规范化 URI；标签切换凭此定位 Rust surface。
    uris: HashMap<u32, String>,
    /// 未实现调用记录（诊断：shim 的 __missing 对账用）
    disposed_count: usize,
}

impl KernelBridge {
    pub fn new() -> Self {
        Self {
            docs: HashMap::new(),
            next_id: 1,
            langs: HashMap::new(),
            by_uri: HashMap::new(),
            uris: HashMap::new(),
            disposed_count: 0,
        }
    }

    /// 宿主登记一份共享 rope（标签打开时调用；URI 用文件路径即可，内部规范化）
    pub fn register(&mut self, uri: &str, doc: SharedDoc) {
        self.by_uri.insert(norm_uri(uri), doc);
    }

    /// 撤登记（标签关闭时调用）
    pub fn unregister(&mut self, uri: &str) {
        self.by_uri.remove(&norm_uri(uri));
    }

    /// 已登记数（诊断）
    pub fn registered_count(&self) -> usize {
        self.by_uri.len()
    }

    /// 建模型（`editorApi.editor.createModel(text, langId, uri)`）→ 返回句柄。
    /// 命中宿主登记（同 URI）→ **绑定同一份 rope**（单一权威，忽略入参 text：
    /// 宿主已把文件内容装进 Surface）；未命中 → 新建独立 rope。
    pub fn create_for(&mut self, text: &str, lang_id: &str, uri: &str) -> u32 {
        let key = norm_uri(uri);
        let bound = self.by_uri.get(&key).cloned();
        let id = match bound {
            Some(doc) => self.attach(doc, lang_id),
            None => self.create(text, lang_id),
        };
        self.uris.insert(id, key);
        id
    }

    /// 返回模型实际持有的共享 rope；不存在或已释放的句柄为 None。
    pub fn shared_doc(&self, id: u32) -> Option<SharedDoc> {
        self.docs.get(&id).cloned()
    }

    /// 返回模型创建时绑定的规范化 URI。
    pub fn uri(&self, id: u32) -> Option<&str> {
        self.uris.get(&id).map(String::as_str)
    }

    /// 直接把一份 rope 挂到新句柄上（不复制文本）
    pub fn attach(&mut self, doc: SharedDoc, lang_id: &str) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.docs.insert(id, doc);
        self.langs.insert(id, lang_id.to_string());
        id
    }

    /// 建模型（无 URI 版：新建独立 rope）
    pub fn create(&mut self, text: &str, lang_id: &str) -> u32 {
        let doc: SharedDoc = Rc::new(RefCell::new(RopeTxn::new(text)));
        self.attach(doc, lang_id)
    }

    /// 全文（`model.getValue()`）
    pub fn get_value(&self, id: u32) -> String {
        self.docs
            .get(&id)
            .map(|d| d.borrow().text())
            .unwrap_or_default()
    }

    /// 整段替换（`model.setValue(text)`）。注：走 `EditorKernelDoc::insert/remove`
    /// 直改 rope，**不产生 undo 单元**——与 `setValue` 重置 undo 栈的语义同向
    /// （宿主侧 undo 由 `EditorSurface` 的 txn 承担，前端 setValue 属 reload 级操作）。
    pub fn set_value(&mut self, id: u32, text: &str) -> bool {
        match self.docs.get(&id) {
            Some(d) => {
                let mut d = d.borrow_mut();
                let len = d.len_chars();
                if len > 0 {
                    d.remove(0..len);
                }
                if !text.is_empty() {
                    d.insert(0, text);
                }
                true
            }
            None => false,
        }
    }

    /// 区间替换（`pushEditOperations` 的落点）——offset 为 char 偏移语义由 JS 换算
    pub fn replace_range(&mut self, id: u32, start: usize, end: usize, text: &str) -> bool {
        let Some(d) = self.docs.get(&id) else {
            return false;
        };
        let mut d = d.borrow_mut();
        let len = d.len_chars();
        let s = start.min(len);
        let e = end.min(len).max(s);
        if e > s {
            d.remove(s..e);
        }
        if !text.is_empty() {
            d.insert(s, text);
        }
        true
    }

    pub fn get_language(&self, id: u32) -> String {
        self.langs.get(&id).cloned().unwrap_or_else(|| "plaintext".into())
    }

    pub fn set_language(&mut self, id: u32, lang: &str) {
        self.langs.insert(id, lang.to_string());
    }

    /// 行数（编辑器语义：空文本 1 行；"a\nb"=2；"a\n"=2）——与 RopeDoc 一致
    pub fn line_count(&self, id: u32) -> usize {
        self.docs
            .get(&id)
            .map(|d| d.borrow().line_count())
            .unwrap_or(1)
    }

    /// 某行内容（1 起，不含行尾）
    pub fn line_content(&self, id: u32, line: usize) -> String {
        self.docs
            .get(&id)
            .map(|d| d.borrow().line_str(line))
            .unwrap_or_default()
    }

    /// char 偏移 → (line, col)（1 起）
    pub fn position_at(&self, id: u32, offset: usize) -> (usize, usize) {
        match self.docs.get(&id) {
            Some(d) => {
                let p = d.borrow().pos_of(offset);
                (p.line, p.col)
            }
            None => (1, 1),
        }
    }

    /// (line, col) → char 偏移
    pub fn offset_at(&self, id: u32, line: usize, col: usize) -> usize {
        match self.docs.get(&id) {
            Some(d) => d.borrow().offset_of(super::doc::Pos { line, col }),
            None => 0,
        }
    }

    /// 释放句柄。**不动 `by_uri` 登记**：那份 rope 归宿主（标签仍打开时前端
    /// dispose 模型不应把宿主的文本抽走）。
    pub fn dispose(&mut self, id: u32) {
        if self.docs.remove(&id).is_some() {
            self.disposed_count += 1;
        }
        self.langs.remove(&id);
        self.uris.remove(&id);
    }

    /// 活跃句柄数（诊断）
    pub fn live_count(&self) -> usize {
        self.docs.len()
    }

    pub fn disposed_count(&self) -> usize {
        self.disposed_count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_get_set_roundtrip() {
        let mut kb = KernelBridge::new();
        let id = kb.create("第一行\n第二行", "plaintext");
        assert_eq!(kb.get_value(id), "第一行\n第二行");
        assert_eq!(kb.line_count(id), 2);
        assert_eq!(kb.line_content(id, 2), "第二行");
        assert!(kb.set_value(id, "改了"));
        assert_eq!(kb.get_value(id), "改了");
        assert_eq!(kb.line_count(id), 1);
    }

    #[test]
    fn language_defaults_and_override() {
        let mut kb = KernelBridge::new();
        let id = kb.create("x", "rust");
        assert_eq!(kb.get_language(id), "rust");
        kb.set_language(id, "sql");
        assert_eq!(kb.get_language(id), "sql");
        // 未知句柄回缺省（不 panic——JS 侧 dispose 后误用不应打死宿主）
        assert_eq!(kb.get_language(9999), "plaintext");
    }

    #[test]
    fn line_semantics_match_reference() {
        let mut kb = KernelBridge::new();
        // 空文本 = 1 行
        let e = kb.create("", "plaintext");
        assert_eq!(kb.line_count(e), 1);
        // 末尾换行：分隔符数即行数（编辑器口径）
        let t = kb.create("a\n", "plaintext");
        assert_eq!(kb.line_count(t), 2);
        assert_eq!(kb.line_content(t, 2), "");
    }

    #[test]
    fn offset_and_position_roundtrip_with_cjk() {
        let mut kb = KernelBridge::new();
        // CJK 每字符 1 个 char（非字节）——坐标口径与编辑器一致
        let id = kb.create("中文abc\n下一行", "plaintext");
        let off = kb.offset_at(id, 1, 3); // 第 1 行第 3 列 = 'a'
        assert_eq!(off, 2);
        let (l, c) = kb.position_at(id, 2);
        assert_eq!((l, c), (1, 3));
        // 第二行行首
        let o2 = kb.offset_at(id, 2, 1);
        assert_eq!(o2, 6);
        assert_eq!(kb.position_at(id, o2), (2, 1));
    }

    #[test]
    fn replace_range_edits_in_place() {
        let mut kb = KernelBridge::new();
        let id = kb.create("hello world", "plaintext");
        // 替换 [6,11) = "world" → "rust"
        assert!(kb.replace_range(id, 6, 11, "rust"));
        assert_eq!(kb.get_value(id), "hello rust");
        // 越界钳位（不 panic）
        assert!(kb.replace_range(id, 100, 200, "!"));
        assert_eq!(kb.get_value(id), "hello rust!");
    }

    #[test]
    fn unknown_handle_never_panics() {
        let mut kb = KernelBridge::new();
        assert_eq!(kb.get_value(42), "");
        assert_eq!(kb.line_count(42), 1);
        assert_eq!(kb.line_content(42, 1), "");
        assert_eq!(kb.position_at(42, 5), (1, 1));
        assert_eq!(kb.offset_at(42, 5, 5), 0);
        assert!(!kb.set_value(42, "x"));
        assert!(!kb.replace_range(42, 0, 1, "x"));
    }

    #[test]
    fn dispose_tracks_live_and_disposed() {
        let mut kb = KernelBridge::new();
        let a = kb.create("a", "plaintext");
        let b = kb.create("b", "plaintext");
        assert_eq!(kb.live_count(), 2);
        kb.dispose(a);
        assert_eq!(kb.live_count(), 1);
        assert_eq!(kb.disposed_count(), 1);
        // 重复 dispose 幂等
        kb.dispose(a);
        assert_eq!(kb.disposed_count(), 1);
        assert_eq!(kb.get_value(a), "");
        assert_eq!(kb.get_value(b), "b");
    }

    // ---------- A.17 单一 rope（宿主 Surface ↔ 内核桥共用一份） ----------

    #[test]
    fn norm_uri_unifies_path_spellings() {
        // 反斜杠 / 正斜杠 / file:// 前缀 / 盘符大小写 / 首尾空白 → 同一键
        assert_eq!(norm_uri(r"D:\a\b.md"), "d:/a/b.md");
        assert_eq!(norm_uri("D:/a/b.md"), "d:/a/b.md");
        assert_eq!(norm_uri("file:///D:/a/b.md"), "d:/a/b.md");
        assert_eq!(norm_uri("  d:/A/B.MD  "), "d:/a/b.md");
        // 中文路径不被动（只统一分隔符与大小写）
        assert_eq!(norm_uri(r"C:\会议\记录.md"), norm_uri("c:/会议/记录.md"));
    }

    #[test]
    fn create_for_binds_registered_rope_instead_of_copying() {
        let mut kb = KernelBridge::new();
        let host: SharedDoc = Rc::new(RefCell::new(RopeTxn::new("宿主权威文本")));
        kb.register(r"D:\w\a.md", host.clone());

        // 前端 createModel(text, lang, uri)：入参 text 是**前端**的副本（此处故意写旧值）
        let id = kb.create_for("前端旧副本", "markdown", "file:///D:/w/a.md");
        // 绑定的是宿主那份 → 读到宿主文本，而不是入参
        assert_eq!(kb.get_value(id), "宿主权威文本");

        // 前端写 → 宿主可见（同一份 rope，无同步延迟）
        assert!(kb.set_value(id, "前端改了"));
        assert_eq!(host.borrow().text(), "前端改了");

        // 宿主写 → 前端可见
        host.borrow_mut().insert(0, "宿主加前缀");
        assert_eq!(kb.get_value(id), "宿主加前缀前端改了");
    }

    #[test]
    fn create_for_falls_back_to_fresh_rope_when_unregistered() {
        let mut kb = KernelBridge::new();
        // 未保存标签 / Node 预检：无登记 → 独立 rope（不 panic、不串到别的文档）
        let id = kb.create_for("内存文本", "plaintext", "inmemory://model-1");
        assert_eq!(kb.get_value(id), "内存文本");
        assert!(kb.set_value(id, "改了"));
        assert_eq!(kb.get_value(id), "改了");
        assert_eq!(kb.registered_count(), 0);
    }

    #[test]
    fn unregister_detaches_but_keeps_live_handle() {
        let mut kb = KernelBridge::new();
        let host: SharedDoc = Rc::new(RefCell::new(RopeTxn::new("x")));
        kb.register("d:/w/a.md", host);
        let id = kb.create_for("", "plaintext", "d:/w/a.md");
        assert_eq!(kb.registered_count(), 1);
        kb.unregister("d:/w/a.md");
        assert_eq!(kb.registered_count(), 0);
        // 已建句柄仍指原 rope（标签关闭后前端 dispose 前仍可读，不 UAF/不 panic）
        assert_eq!(kb.get_value(id), "x");
        // 再建 → 走独立 rope
        let id2 = kb.create_for("新", "plaintext", "d:/w/a.md");
        assert_eq!(kb.get_value(id2), "新");
    }

    #[test]
    fn dispose_does_not_drop_host_registration() {
        let mut kb = KernelBridge::new();
        let host: SharedDoc = Rc::new(RefCell::new(RopeTxn::new("keep")));
        kb.register("d:/w/a.md", host.clone());
        let id = kb.create_for("", "plaintext", "d:/w/a.md");
        kb.dispose(id);
        // 登记仍在：重新建模型仍绑同一份（标签未关时的模型重建场景）
        assert_eq!(kb.registered_count(), 1);
        let id2 = kb.create_for("", "plaintext", "d:/w/a.md");
        assert_eq!(kb.get_value(id2), "keep");
    }

    #[test]
    fn registered_rope_keeps_txn_undo_visible_to_frontend() {
        // 宿主侧 undo（RopeTxn 事务）与前端读取共用一份 rope —— 前端 setValue 直改
        // 不进 undo 栈（setValue 语义），但宿主 txn 的 undo 对前端可见。
        let mut kb = KernelBridge::new();
        let host: SharedDoc = Rc::new(RefCell::new(RopeTxn::new("abc")));
        kb.register("d:/w/a.md", host.clone());
        let id = kb.create_for("", "plaintext", "d:/w/a.md");
        // 宿主插入（进 txn）→ 前端读到
        host.borrow_mut().insert_text_at(crate::doc::Pos { line: 1, col: 1 }, "X");
        assert_eq!(kb.get_value(id), "Xabc");
        // 宿主 undo → 前端读到回退
        host.borrow_mut().undo();
        assert_eq!(kb.get_value(id), "abc");
    }
}
