//! R1-E 内核桥：JS 的 `window.monaco.editor.createModel` ↔ Rust 编辑内核（rope）。
//!
//! 背景（R1-B 实测）：真实 `ui/src/stores/documents.ts`（1003 行）零改动在 QuickJS
//! 装载，但它的 `ITextModel` 由 `monaco-shim.js` 代理。本模块提供该代理背后的
//! **真实文本宿主**——一份 `id → RopeDoc` 注册表，供 JS 经同步函数通道读写。
//!
//! 为什么同步：`documents.ts` 在**同步路径**里读 `model.getValue()`（保存时取全文、
//! 查找时取文本）。若桥是异步（排队 + 微任务回填），store 会读到**陈旧文本**——
//! 表现为「保存写回旧内容」这类极难定位的故障。故本桥是纯同步的：JS 调用 → 立即
//! 返回结果，无队列、无 Promise。
//!
//! 与 `EditorSurface` 的关系：Surface 是**已装载标签**的渲染/事务宿主（含 lexer、
//! 选区、滚动、undo）。本桥是**store 视角的文本句柄表**——两者都持有 rope 会分叉。
//! 当前阶段（R1-E）桥独立持有 rope，作为 store 侧的事实源；R1-F 起接入 Surface
//! 时改为「桥句柄 → Surface 的 rope 借用」（单一 rope，避免双份文本）。
//!
//! 纯 lib（禁 wgpu/winit），headless 单测。

use std::collections::HashMap;

use super::doc::{EditorKernelDoc, RopeDoc};

/// 内核桥状态：句柄表 + 自增 id。
#[derive(Default)]
pub struct KernelBridge {
    docs: HashMap<u32, RopeDoc>,
    next_id: u32,
    /// 语言 id（JS 侧 setModelLanguage / createModel 的 langId）
    langs: HashMap<u32, String>,
    /// 未实现调用记录（诊断：shim 的 __missing 对账用）
    disposed_count: usize,
}

impl KernelBridge {
    pub fn new() -> Self {
        Self {
            docs: HashMap::new(),
            next_id: 1,
            langs: HashMap::new(),
            disposed_count: 0,
        }
    }

    /// 建模型（`monaco.editor.createModel(text, langId, uri)`）→ 返回句柄
    pub fn create(&mut self, text: &str, lang_id: &str) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.docs.insert(id, RopeDoc::new(text));
        self.langs.insert(id, lang_id.to_string());
        id
    }

    /// 全文（`model.getValue()`）
    pub fn get_value(&self, id: u32) -> String {
        self.docs.get(&id).map(|d| d.text()).unwrap_or_default()
    }

    /// 整段替换（`model.setValue(text)`）
    pub fn set_value(&mut self, id: u32, text: &str) -> bool {
        match self.docs.get_mut(&id) {
            Some(d) => {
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
        let Some(d) = self.docs.get_mut(&id) else {
            return false;
        };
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

    /// 行数（Monaco 语义：空文本 1 行；"a\nb"=2；"a\n"=2）——与 RopeDoc 一致
    pub fn line_count(&self, id: u32) -> usize {
        self.docs.get(&id).map(|d| d.line_count()).unwrap_or(1)
    }

    /// 某行内容（1 起，不含行尾）
    pub fn line_content(&self, id: u32, line: usize) -> String {
        self.docs.get(&id).map(|d| d.line_str(line)).unwrap_or_default()
    }

    /// char 偏移 → (line, col)（1 起）
    pub fn position_at(&self, id: u32, offset: usize) -> (usize, usize) {
        match self.docs.get(&id) {
            Some(d) => {
                let p = d.pos_of(offset);
                (p.line, p.col)
            }
            None => (1, 1),
        }
    }

    /// (line, col) → char 偏移
    pub fn offset_at(&self, id: u32, line: usize, col: usize) -> usize {
        match self.docs.get(&id) {
            Some(d) => d.offset_of(super::doc::Pos { line, col }),
            None => 0,
        }
    }

    pub fn dispose(&mut self, id: u32) {
        if self.docs.remove(&id).is_some() {
            self.disposed_count += 1;
        }
        self.langs.remove(&id);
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
    fn line_semantics_match_monaco() {
        let mut kb = KernelBridge::new();
        // 空文本 = 1 行
        let e = kb.create("", "plaintext");
        assert_eq!(kb.line_count(e), 1);
        // 末尾换行：分隔符数即行数（Monaco 口径）
        let t = kb.create("a\n", "plaintext");
        assert_eq!(kb.line_count(t), 2);
        assert_eq!(kb.line_content(t, 2), "");
    }

    #[test]
    fn offset_and_position_roundtrip_with_cjk() {
        let mut kb = KernelBridge::new();
        // CJK 每字符 1 个 char（非字节）——坐标口径与 Monaco 一致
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
}
