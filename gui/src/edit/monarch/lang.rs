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

/// 单个编译后的规则
#[derive(Debug, Clone)]
pub struct CompiledRule {
    pub regex: fancy_regex::Regex,
    /// 原始模式（供调试/测试断言）
    pub pattern: String,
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
