//! K4 Monarch-Rust 逐行 tokenizer（对应 monarchLexer.ts）。
//!
//! 核心语义与 Monaco Monarch 严格一致：
//! - 逐行 tokenize，每行从当前位置尝试当前状态的规则（按出现顺序）
//! - 第一个匹配的规则获胜（regex 锚定于当前位置）
//! - 应用 action：emit token → 状态转移（push/pop/switchTo）→ 前进位置
//! - 无规则匹配 → 以 defaultToken 发射单字符并前进 1
//! - token 类型 = action.token + tokenPostfix（如 "keyword.sql"）

use crate::edit::monarch::lang::*;

/// 单个 token span（byte 偏移，左闭右开）
#[derive(Debug, Clone, PartialEq)]
pub struct TokenSpan {
    pub start: usize,
    pub end: usize,
    pub token_type: String,
}

/// Monarch tokenizer 实例（per-document 有状态——state stack 逐行推进）
pub struct MonarchLexer {
    compiled: CompiledLanguage,
    /// 状态栈（底 = "root"）
    stack: Vec<String>,
    /// ignoreCase 时 cases 分派的匹配文本也转小写
    ignore_case: bool,
}

impl MonarchLexer {
    pub fn new(compiled: CompiledLanguage) -> Self {
        let ignore_case = compiled.ignore_case;
        Self {
            compiled,
            stack: vec!["root".to_string()],
            ignore_case,
        }
    }

    /// 当前状态名（栈顶）
    fn current_state(&self) -> &str {
        self.stack.last().map(|s| s.as_str()).unwrap_or("root")
    }

    /// 逐行 tokenize；返回 token spans（byte 偏移，token type 含 postfix）
    pub fn tokenize_line(&mut self, line: &str) -> Vec<TokenSpan> {
        let mut spans = Vec::new();
        let mut pos = 0usize; // byte position in line
        let line_len = line.len();

        while pos < line_len {
            let state_name = self.current_state();
            let state = match self.compiled.states.get(state_name) {
                Some(s) => s,
                None => {
                    // 状态不存在（动态 $N 引用展开后的不存在态）——按 defaultToken 推进
                    self.emit_default(line, pos, &mut spans);
                    pos += line[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                    continue;
                }
            };

            let mut matched = false;
            // 锚定匹配：对 `line[pos..]` 后缀做锚定正则（已 `^(?:...)` 前置）。
            // 旧实现用 fancy-regex captures_from_pos(line, pos)——非命中规则把整条
            // 行尾扫一遍才失败，逐位置展开成 O(规则数 × 行长²)，20 万行深跳重放实测
            // 28s（bench-m5 捕获）。后缀切片 + 线性引擎把失败成本降到 O(1)。
            let suffix = &line[pos..];
            for rule in &state.rules {
                // 头部 `^`（matchOnlyAtLineStart）仅行首可匹配（monarchLexer.js:508）
                if pos != 0 && rule.match_only_at_line_start {
                    continue;
                }
                let Some(rel_end) = rule.matcher.match_end(suffix) else {
                    continue;
                };
                if rel_end == 0 {
                    continue; // 零宽匹配跳过（Monarch 同样忽略）
                }

                // 匹配成功——应用 action
                let match_text = &suffix[..rel_end];
                let match_end = pos + rel_end;

                // 处理 cases 分派
                let (token, action_next, action_switch, action_go_back) =
                    self.resolve_action(&rule.action, match_text);

                // 发射 token
                if !token.is_empty() || !self.compiled.default_token.is_empty() {
                    let token_type = if token.is_empty() {
                        self.compiled.default_token.clone()
                    } else {
                        token
                    };
                    let full_type = format!(
                        "{}{}",
                        token_type, self.compiled.token_postfix
                    );
                    spans.push(TokenSpan {
                        start: pos,
                        end: match_end,
                        token_type: full_type,
                    });
                }

                // goBack：回退 N 字符
                let advance_to = if let Some(gb) = action_go_back {
                    match_end.saturating_sub(gb)
                } else {
                    match_end
                };

                // 状态转移（`$N` 状态名替换走冷路径懒取捕获组）
                if let Some(sw) = action_switch {
                    // switchTo: 替换当前状态（pop + push）
                    let resolved = resolve_state_ref(&sw, &rule.matcher, suffix);
                    let state_name = strip_at(&resolved);
                    if !self.stack.is_empty() {
                        self.stack.pop();
                    }
                    self.stack.push(state_name.to_string());
                } else if let Some(next) = action_next {
                    if next == "@pop" {
                        if self.stack.len() > 1 {
                            self.stack.pop();
                        }
                    } else if next == "@push" {
                        // @push: 推当前状态（自引用）
                        let cur = self.current_state().to_string();
                        self.stack.push(cur);
                    } else {
                        let resolved = resolve_state_ref(&next, &rule.matcher, suffix);
                        let state_name = strip_at(&resolved);
                        self.stack.push(state_name.to_string());
                    }
                }

                pos = advance_to;
                matched = true;
                break;
            }

            if !matched {
                // 无规则匹配——以 defaultToken 发射单字符
                self.emit_default(line, pos, &mut spans);
                pos += line[pos..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            }
        }

        // 行尾：检查是否需要自动 pop 未关闭的状态（Monarch 在 EOL 时不自动 pop）
        // Monarch 跨行保持状态栈——下一行 tokenize 从当前栈顶继续

        spans
    }

    /// 发射 defaultToken 单字符
    fn emit_default(&self, _line: &str, pos: usize, spans: &mut Vec<TokenSpan>) {
        // 找下一个 char 边界
        let next_pos = pos + 1;
        if !self.compiled.default_token.is_empty() {
            let full_type = format!(
                "{}{}",
                self.compiled.default_token, self.compiled.token_postfix
            );
            spans.push(TokenSpan {
                start: pos,
                end: next_pos,
                token_type: full_type,
            });
        }
    }

    /// 解析 action（cases 分派在运行时做关键字查找）
    fn resolve_action(
        &self,
        action: &CompiledAction,
        match_text: &str,
    ) -> (String, Option<String>, Option<String>, Option<usize>) {
        match action {
            CompiledAction::Token(token) => {
                (token.clone(), None, None, None)
            }
            CompiledAction::Full(fa) => (
                fa.token.clone().unwrap_or_default(),
                fa.next.clone(),
                fa.switch_to.clone(),
                fa.go_back,
            ),
            CompiledAction::Cases { cases, default_token } => {
                // 关键字表已按 ignoreCase 归一（compile 期），此处同样归一匹配文本
                let lowered;
                let lookup: &str = if self.ignore_case {
                    lowered = match_text.to_lowercase();
                    &lowered
                } else {
                    match_text
                };
                for (kw, act) in cases {
                    if kw == lookup {
                        return self.resolve_action(act, match_text);
                    }
                }
                (default_token.clone(), None, None, None)
            }
        }
    }

    /// 获取当前状态栈（测试用）
    pub fn state_stack(&self) -> &[String] {
        &self.stack
    }

    /// 重置状态栈（新文档）
    pub fn reset(&mut self) {
        self.stack.clear();
        self.stack.push("root".to_string());
    }

    /// 恢复状态栈快照（M5 检查点重放：跳窗 tokenize 时从最近检查点接续，
    /// 避免从第 1 行全量重推）。空快照按 root 处理。
    pub fn restore_state(&mut self, stack: &[String]) {
        self.stack.clear();
        self.stack.extend(stack.iter().cloned());
        if self.stack.is_empty() {
            self.stack.push("root".to_string());
        }
    }
}

/// 在当前位置尝试 regex 匹配（fancy-regex captures_from_pos + 锚定检查）
/// 去掉状态引用前缀 @（"@string" → "string"）
fn strip_at(state_ref: &str) -> &str {
    state_ref.strip_prefix('@').unwrap_or(state_ref)
}

/// 解析状态引用中的 $N 捕获组替换（如 "@stringraw.$1" → "@stringraw.\"\"\""）。
/// 仅当状态名字符串含 `$`/`$S` 时才走此冷路径（懒取捕获组文本，热路径零分配）。
fn resolve_state_ref(
    state_ref: &str,
    matcher: &crate::edit::monarch::lang::RuleMatcher,
    suffix: &str,
) -> String {
    if !state_ref.contains('$') {
        return state_ref.to_string();
    }
    // group_count() 含 group 0（regex 语义）；$N 从 1 起 → 上界 = count-1
    let max_group = matcher.group_count().saturating_sub(1);
    let mut result = state_ref.to_string();
    for i in 1..=max_group {
        let dollar_n = format!("${i}");
        let dollar_sn = format!("$S{i}");
        // 仅当引用里确实出现才懒取（避免逐组匹配开销）
        if !result.contains(&dollar_sn) && !result.contains(&dollar_n) {
            continue;
        }
        let val = matcher.group_at(suffix, i);
        result = result.replace(&dollar_sn, &val);
        result = result.replace(&dollar_n, &val);
    }
    result
}
