//! SP1 IME spike 状态机（实现方案 §3 SP1：组合态内联渲染 + 候选窗锚定）。
//! winit 0.30 的 Ime 事件流：set_ime_allowed(true) 后 Enabled →
//! Preedit(String, Option<(usize,usize)>)* → Commit(String) → … → Disabled；
//! 候选窗定位经 Window::set_ime_cursor_area（物理像素）。

/// IME 编辑状态：已上屏文本 + 组合态（preedit）+ 组合段内光标（字节区间）
#[derive(Default)]
pub struct ImeState {
    pub committed: String,
    pub preedit: String,
    pub preedit_cursor: Option<(usize, usize)>,
}

impl ImeState {
    /// 上屏（Commit 或直打字符）：追加到已确认文本并清组合态
    pub fn commit(&mut self, text: &str) {
        self.committed.push_str(text);
        self.preedit.clear();
        self.preedit_cursor = None;
    }

    pub fn set_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) {
        self.preedit = text.to_string();
        self.preedit_cursor = cursor;
    }

    pub fn clear_preedit(&mut self) {
        self.preedit.clear();
        self.preedit_cursor = None;
    }

    pub fn backspace(&mut self) {
        if !self.preedit.is_empty() {
            self.preedit.pop();
        } else {
            self.committed.pop();
        }
    }

    /// 展示前缀（已上屏部分），组合段单独渲染以便加下划线
    pub fn prefix_line(&self) -> String {
        format!("IME 测试：{}", self.committed)
    }

    /// 候选窗锚点用：组合段内光标前的字节长度（无光标则取整段）
    pub fn caret_byte_pos(&self) -> usize {
        match self.preedit_cursor {
            Some((s, _)) => s.min(self.preedit.len()),
            None => self.preedit.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_appends_and_clears_preedit() {
        let mut s = ImeState::default();
        s.set_preedit("nihao", Some((2, 2)));
        s.commit("你好");
        assert_eq!(s.committed, "你好");
        assert!(s.preedit.is_empty() && s.preedit_cursor.is_none());
    }

    #[test]
    fn backspace_prefers_preedit_then_committed() {
        let mut s = ImeState::default();
        s.commit("a");
        s.set_preedit("n", None);
        s.backspace();
        assert_eq!(s.committed, "a");
        s.backspace();
        assert_eq!(s.committed, "");
    }

    #[test]
    fn caret_pos_defaults_to_preedit_end() {
        let mut s = ImeState::default();
        s.set_preedit("你好", None);
        assert_eq!(s.caret_byte_pos(), 6);
        s.set_preedit("你好", Some((3, 5)));
        assert_eq!(s.caret_byte_pos(), 3);
    }
}
