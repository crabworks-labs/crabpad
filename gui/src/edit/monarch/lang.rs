//! K4 Monarch-Rust：语言定义 JSON 的解析类型（K4 第一步）。
//!
//! 对应 Monaco `monaco-editor/src/basic-languages/monarch/monarchCommon.ts`
//! 的 ILanguage/ITokenizer/Rule 等接口的 serde 反序列化镜像——JSON 结构
//! 与插件 .monarch.json 文件 1:1 对应（后端契约同源，语法高亮资产单源）。

use serde::Deserialize;
use std::collections::HashMap;

/// 完整 monarch 语言定义文件（插件 .monarch.json 顶层结构）
#[derive(Debug, Deserialize)]
pub struct MonarchFile {
    #[serde(default)]
    pub conf: serde_json::Value,
    pub language: MonarchLanguage,
}

/// 语言定义主体（对应 Monarch ILanguage）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonarchLanguage {
    #[serde(default)]
    pub default_token: String,
    #[serde(default)]
    pub token_postfix: String,
    #[serde(default)]
    pub ignore_case: bool,
    #[serde(default)]
    pub brackets: Option<serde_json::Value>,
    /// 动态顶层字段（keywords/operators/builtinFunctions 等关键词数组）
    /// + escapes/symbols 等 regex 引用 — 按原样保留
    #[serde(flatten)]
    pub extra: HashMap<String, serde_json::Value>,
    pub tokenizer: HashMap<String, Vec<RawRule>>,
}

/// 原始规则项：{"include":"@state"} | [regex, action] | [regex, "token"]
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum RawRule {
    Include { include: String },
    Rule(RawRulePair),
}

/// [regex, action] 对——action 可为 token 字符串或完整 Action 对象
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub struct RawRulePair(pub Vec<serde_json::Value>);

/// 编译后的 Action
#[derive(Debug, Clone)]
pub enum CompiledAction {
    /// 简单 token 赋值
    Token(String),
    /// 带状态转移的 Action
    Full(FullAction),
    /// cases 关键字分派
    Cases {
        cases: Vec<(String, CompiledAction)>,
        default_token: String,
    },
}

/// 完整 Action（next/goBack/switchTo）
#[derive(Debug, Clone)]
pub struct FullAction {
    pub token: Option<String>,
    pub next: Option<String>,
    pub switch_to: Option<String>,
    pub go_back: Option<usize>,
}

impl FullAction {
    pub fn is_noop(&self) -> bool {
        self.token.is_none()
            && self.next.is_none()
            && self.switch_to.is_none()
            && self.go_back.is_none()
    }
}

/// 规则匹配引擎：线性 `regex`（快，覆盖 94% 规则）或 `fancy-regex`（lookaround）。
/// Monarch 规则逐位置尝试、失败即扫尾的历史成本由线性引擎消除——M5 实测
/// 20 万行深跳重放 16s → 换线性引擎后数量级下降（详见 commit 说明与 §M5 注记）。
/// 两引擎均暴露捕获组（`$N` 状态名替换需要）。
#[derive(Debug, Clone)]
pub enum RuleMatcher {
    /// 线性引擎（无 lookaround 时首选）
    Lin(regex::Regex),
    /// 回溯引擎（仅含 lookaround/backref 的规则）
    Fancy(fancy_regex::Regex),
}

impl RuleMatcher {
    /// 热路径：锚定匹配只取匹配长度（字节）；无匹配返回 None。
    /// 输入为 `line[pos..]` 后缀，正则已 `^(?:...)` 前置锚定，故命中必从 0 起。
    pub fn match_end(&self, suffix: &str) -> Option<usize> {
        match self {
            RuleMatcher::Lin(re) => re.find(suffix).map(|m| m.end()),
            RuleMatcher::Fancy(re) => re
                .captures(suffix)
                .ok()
                .flatten()
                .and_then(|c| c.get(0).map(|m| m.end())),
        }
    }

    /// 冷路径：仅当 action 含 `$N` 状态名替换时取捕获组文本（组 i 的字符串形式）。
    /// 返回下标 1..=n 的组文本；越界/未参与匹配返回空串。
    pub fn group_at(&self, suffix: &str, i: usize) -> String {
        match self {
            RuleMatcher::Lin(re) => re
                .captures(suffix)
                .and_then(|c| c.get(i).map(|m| m.as_str().to_string()))
                .unwrap_or_default(),
            RuleMatcher::Fancy(re) => re
                .captures(suffix)
                .ok()
                .flatten()
                .and_then(|c| c.get(i).map(|m| m.as_str().to_string()))
                .unwrap_or_default(),
        }
    }

    /// 捕获组数量（供 `$N` 替换循环上界）
    pub fn group_count(&self) -> usize {
        match self {
            RuleMatcher::Lin(re) => re.captures_len(),
            RuleMatcher::Fancy(re) => re.captures_len(),
        }
    }
}

/// 单个编译后的规则
#[derive(Debug, Clone)]
pub struct CompiledRule {
    /// 匹配引擎（线性优先；lookaround 规则退回 fancy-regex）
    pub matcher: RuleMatcher,
    /// 原始模式（供调试/测试断言）
    pub pattern: String,
    /// 头部 `^` 语义：仅 pos==0（行首）可匹配（monarchCompile.js:367）
    pub match_only_at_line_start: bool,
    pub action: CompiledAction,
}

/// 单个 tokenizer 状态 = 规则列表（include 已展开）
#[derive(Debug, Clone)]
pub struct CompiledState {
    pub rules: Vec<CompiledRule>,
}

/// 编译后的完整语言
pub struct CompiledLanguage {
    pub default_token: String,
    pub token_postfix: String,
    pub ignore_case: bool,
    pub states: HashMap<String, CompiledState>,
}
