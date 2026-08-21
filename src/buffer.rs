//! 编辑缓冲区：文本内容 + 快照式撤销/重做 + 文件读写。
//! 设计原则：老电脑友好——撤销快照仅对小文件启用，且限制条数。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 撤销栈最大条数（每条是一份完整快照）
const UNDO_LIMIT: usize = 20;
/// 启用撤销的最大文本字节数（超出则不记录，省内存）
const UNDO_MAX_SIZE: usize = 2 * 1024 * 1024;

pub struct EditBuffer {
    pub text: String,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    undo: Vec<String>,
    redo: Vec<String>,
    /// 上一次已提交（已入撤销栈）的文本，用于逐帧比对检测变化
    last_committed: String,
    undo_enabled: bool,
}

impl EditBuffer {
    /// 从内容构造（用于新建/打开文件）
    pub fn new(text: String, path: Option<PathBuf>) -> Self {
        let undo_enabled = text.len() < UNDO_MAX_SIZE;
        Self {
            text: text.clone(),
            path,
            dirty: false,
            undo: Vec::new(),
            redo: Vec::new(),
            last_committed: text,
            undo_enabled,
        }
    }

    /// 读文件（UTF-8，lossy 容错）
    pub fn load(path: &Path) -> io::Result<Self> {
        let bytes = fs::read(path)?;
        Ok(Self::new(String::from_utf8_lossy(&bytes).into_owned(), Some(path.to_path_buf())))
    }

    /// 保存到指定路径；保存后标记干净。成功返回是否真的写了磁盘
    pub fn save(&mut self, path: &Path) -> io::Result<bool> {
        fs::write(path, self.text.as_bytes())?;
        self.dirty = false;
        self.path = Some(path.to_path_buf());
        Ok(true)
    }

    pub fn file_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "未命名".to_string())
    }

    pub fn can_undo(&self) -> bool {
        self.undo_enabled && !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        self.undo_enabled && !self.redo.is_empty()
    }
    /// 是否启用撤销（仅小文件）
    pub fn undo_enabled(&self) -> bool {
        self.undo_enabled
    }
    /// 大文件（无撤销）场景下由 TextEdit 的 changed 事件标记脏
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// 每帧在 TextEdit 之后调用：文本变化则把旧快照入栈
    pub fn sync(&mut self) {
        if !self.undo_enabled || self.text == self.last_committed {
            return;
        }
        let snapshot = std::mem::replace(&mut self.last_committed, self.text.clone());
        self.push_undo(snapshot);
        self.redo.clear();
        self.dirty = true;
    }

    pub fn undo(&mut self) {
        if !self.undo_enabled {
            return;
        }
        if let Some(prev) = self.undo.pop() {
            let lc = std::mem::replace(&mut self.last_committed, prev.clone());
            self.redo.push(lc);
            self.text = prev;
            self.dirty = true;
        }
    }

    pub fn redo(&mut self) {
        if !self.undo_enabled {
            return;
        }
        if let Some(next) = self.redo.pop() {
            let lc = std::mem::replace(&mut self.last_committed, next.clone());
            self.undo.push(lc);
            self.text = next;
            self.dirty = true;
        }
    }

    /// 程序化整文替换（格式化/压缩等），同样走撤销栈
    pub fn replace_all(&mut self, new: String) {
        if self.text == new {
            return;
        }
        if self.undo_enabled {
            let snapshot = std::mem::replace(&mut self.last_committed, new.clone());
            self.push_undo(snapshot);
            self.redo.clear();
        }
        self.text = new;
        self.dirty = true;
    }

    fn push_undo(&mut self, snapshot: String) {
        self.undo.push(snapshot);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf() -> EditBuffer {
        EditBuffer::new("hello\nworld".into(), None)
    }

    #[test]
    fn sync_detects_change_and_undo_redo_cycle() {
        let mut b = buf();
        b.sync(); // 无变化
        assert!(!b.dirty);
        b.text.push_str("!");
        b.sync();
        assert!(b.dirty);
        assert!(b.can_undo());
        b.undo();
        assert_eq!(b.text, "hello\nworld");
        b.redo();
        assert_eq!(b.text, "hello\nworld!");
        assert!(!b.can_redo());
    }

    #[test]
    fn undo_multiple_steps_and_edit_clears_redo() {
        let mut b = buf();
        b.text.push('1');
        b.sync();
        b.text.push('2');
        b.sync();
        b.undo();
        assert_eq!(b.text, "hello\nworld1");
        b.undo();
        assert_eq!(b.text, "hello\nworld");
        b.text.push('x');
        b.sync();
        assert!(!b.can_redo(), "新编辑应清空 redo");
        b.undo();
        assert_eq!(b.text, "hello\nworld");
    }

    #[test]
    fn replace_all_goes_through_undo() {
        let mut b = buf();
        b.replace_all("replaced".into());
        assert_eq!(b.text, "replaced");
        b.undo();
        assert_eq!(b.text, "hello\nworld");
    }

    #[test]
    fn undo_disabled_for_large_text() {
        let big = "x".repeat(UNDO_MAX_SIZE);
        let mut b = EditBuffer::new(big, None);
        b.text.push('y');
        b.sync();
        assert!(!b.can_undo());
        b.undo();
        assert!(b.text.ends_with('y'), "大文件不应记录撤销");
    }

    #[test]
    fn load_save_roundtrip() {
        let dir = std::env::temp_dir().join(format!("crabpad-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("roundtrip.txt");
        let mut b = EditBuffer::new("你好\ncrabpad".into(), None);
        b.save(&p).unwrap();
        let loaded = EditBuffer::load(&p).unwrap();
        assert_eq!(loaded.text, "你好\ncrabpad");
        assert!(!loaded.dirty);
        fs::remove_dir_all(&dir).ok();
    }
}
