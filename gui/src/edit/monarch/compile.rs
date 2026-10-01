//! K4 Monarch-Rust 规则编译（对应 monarchCompile.ts）。
//!
//! 职责：1) @引用替换（regex 中的 @name → 语言定义中的字符串值）；
//! 2) include 展开（{"include":"@state"} → 被引用状态规则的展开）；
//! 3) regex 编译（fancy-regex；ignoreCase 加 (?i) 前缀）；
//! 4) action 解析（token 字符串 / cases 分派 / next+goBack+switchTo 组合）。

use crate::edit::monarch::lang::*;
use std::collections::{HashMap, HashSet};

/// 编译错误
#[derive(Debug)]
pub enum CompileError {
    /// JSON 解析失败
    Parse(String),
    /// regex 编译失败
    Regex(String),
    /// include 引用不存在的 state
    MissingState(String),
}

/// 从 JSON 字符串编译完整语言定义
pub fn compile(json_str: &str) -> Result<CompiledLanguage, CompileError> {
    let file: MonarchFile = serde_json::from_str(json_str)
        .map_err(|e| CompileError::Parse(e.to_string()))?;
    compile_language(file.language)
}

fn compile_language(lang: MonarchLanguage) -> Result<CompiledLanguage, CompileError> {
    // ignoreCase 时关键词数组统一转小写（对应 monarchCompile.ts 的 normalize）
    let extra: HashMap<String, serde_json::Value> = if lang.ignore_case {
        lang.extra
            .iter()
            .map(|(k, v)| {
                let v2 = match v {
                    serde_json::Value::Array(arr) => {
                        serde_json::Value::Array(
                            arr.iter()
                                .map(|s| match s {
                                    serde_json::Value::String(s) => {
                                        serde_json::Value::String(s.to_lowercase())
                                    }
                                    other => other.clone(),
                                })
                                .collect(),
                        )
                    }
                    other => other.clone(),
                };
                (k.clone(), v2)
            })
            .collect()
    } else {
        lang.extra
    };

    // 展开 include：DFS 每个状态的规则列表
    let mut compiled_states = HashMap::new();
    let mut include_expanding: HashSet<String> = HashSet::new();

    for state_name in lang.tokenizer.keys() {
        let rules = expand_state(
            state_name,
            &lang.tokenizer,
            &extra,
            lang.ignore_case,
            &mut include_expanding,
        )?;
        compiled_states.insert(state_name.clone(), CompiledState { rules });
    }

    Ok(CompiledLanguage {
        default_token: lang.default_token,
        token_postfix: lang.token_postfix,
        ignore_case: lang.ignore_case,
        states: compiled_states,
    })
}

/// 展开单个状态的规则列表（resolve include 为内联规则）
fn expand_state(
    state_name: &str,
    tokenizer: &HashMap<String, Vec<RawRule>>,
    extra: &HashMap<String, serde_json::Value>,
    ignore_case: bool,
    expanding: &mut HashSet<String>,
) -> Result<Vec<CompiledRule>, CompileError> {
    if expanding.contains(state_name) {
        // 循环 include（Monarch 中报错，我们跳过此状态）
        return Ok(Vec::new());
    }
    expanding.insert(state_name.to_string());

    let raw_rules = tokenizer
        .get(state_name)
        .ok_or_else(|| CompileError::MissingState(state_name.to_string()))?;

    let mut out = Vec::new();
    for raw_rule in raw_rules {
        match raw_rule {
            RawRule::Include { include } => {
                // include: "@stateName" → 展开被引用状态的规则
                let ref_name = include.strip_prefix('@').unwrap_or(include);
                if ref_name == state_name {
                    continue; // 自引用跳过
                }
                let inner = expand_state(ref_name, tokenizer, extra, ignore_case, expanding)?;
                out.extend(inner);
            }
            RawRule::Rule(pair) => {
                if pair.0.len() < 2 {
                    continue;
                }
                let regex_str = match &pair.0[0] {
                    serde_json::Value::String(s) => s.clone(),
                    _ => continue,
                };
                let action_value = &pair.0[1];
                // Monarch 三元素简写 [regex, action, next]——第三元素是状态转移 next。
                // （此前只读 pair.0[1]，@nextState 被静默丢弃 → 块注释/字符串跨行
                // 状态推进全部失效。对象形态的 next/switchTo/goBack 不受影响。）
                let action = match parse_action(action_value, extra)? {
                    CompiledAction::Token(t) => match pair.0.get(2).and_then(|v| v.as_str()) {
                        Some(next) => CompiledAction::Full(FullAction {
                            token: Some(t),
                            next: Some(next.to_string()),
                            switch_to: None,
                            go_back: None,
                        }),
                        None => CompiledAction::Token(t),
                    },
                    CompiledAction::Full(mut fa) => {
                        if let Some(next) = pair.0.get(2).and_then(|v| v.as_str()) {
                            fa.next = Some(next.to_string());
                        }
                        CompiledAction::Full(fa)
                    }
                    other => other,
                };
                let pattern = resolve_refs(&regex_str, extra);
                let pattern = js_to_rust_regex(&pattern);
                // Monarch 锚定语义（monarchCompile.js:367-369）：规则正则头部 `^`
                // 表示「仅行首（pos==0）可匹配」，其余位置一律跳过；无论有无 `^`，
                // 正则都前置 `^(?:...)` 锚定到当前匹配位置。lexer 对 `line[pos..]`
                // 后缀执行该锚定正则（monarchLexer.js:508-517 的 restOfLine.match）。
                let (match_only_at_line_start, body) = match pattern.strip_prefix('^') {
                    Some(rest) => (true, rest.to_string()),
                    None => (false, pattern.clone()),
                };
                let anchored = format!("^(?:{body})");
                let full_pattern = if ignore_case {
                    format!("(?i){anchored}")
                } else {
                    anchored.clone()
                };
                // 双引擎：无 lookaround/backref 的规则用线性 `regex`（快 5×，覆盖
                // 94% 规则）；fancy-regex 只在必须 lookaround 时使用。M5 实测详见
                // commit 说明（20 万行深跳重放 16s → 线性引擎后趋于 Monaco 量级）。
                let matcher = compile_matcher(&full_pattern)
                    .map_err(|e| CompileError::Regex(format!("{state_name}: {full_pattern}: {e}")))?;
                out.push(CompiledRule {
                    matcher,
                    pattern,
                    match_only_at_line_start,
                    action,
                });
            }
        }
    }

    expanding.remove(state_name);
    Ok(out)
}

/// 选择匹配引擎：优先线性 `regex`；含 lookaround/backref 等线性引擎不支持
/// 的构造时退回 `fancy-regex`。两引擎对锚定 `^(?:...)` 模式的匹配语义一致
/// （线性的 find().end() 与回溯的 captures().get(0).end() 同值，命中必从 0 起）。
fn compile_matcher(full_pattern: &str) -> Result<RuleMatcher, String> {
    match regex::Regex::new(full_pattern) {
        Ok(re) => Ok(RuleMatcher::Lin(re)),
        Err(lin_err) => match fancy_regex::Regex::new(full_pattern) {
            Ok(re) => Ok(RuleMatcher::Fancy(re)),
            Err(fancy_err) => Err(format!(
                "linear: {lin_err}; fancy: {fancy_err}"
            )),
        },
    }
}

/// JS→Rust regex 兼容转换（Monarch JSON 中的 JS 特有写法）：
/// - `[^]` → `[\s\S]`（JS 的「任意字符含换行」惯用法）
/// - 字符类内 `[` → `\[`（JS 中字面量，Rust 中是嵌套类起始符）
/// - `(?<=...)` lookbehind → fancy-regex 原生支持（不需转换）
/// - `\d` `\w` `\s` 等 → 与 Rust regex 语义一致（不需转换）
fn js_to_rust_regex(pattern: &str) -> String {
    let mut result = String::with_capacity(pattern.len() + 16);
    let mut in_class = false;
    let mut escaped = false;
    let bytes = pattern.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            result.push(b as char);
            escaped = false;
            i += 1;
            continue;
        }
        match b {
            b'\\' => {
                result.push('\\');
                escaped = true;
                i += 1;
            }
            b'[' => {
                if in_class {
                    // 字符类内的 [ → 转义为字面量
                    result.push_str("\\[");
                } else {
                    // 检查是否是 [^] 惯用法
                    if i + 2 < bytes.len() && bytes[i + 1] == b'^' && bytes[i + 2] == b']' {
                        result.push_str("[\\s\\S]");
                        i += 3;
                        continue;
                    }
                    result.push('[');
                    in_class = true;
                }
                i += 1;
            }
            b']' => {
                result.push(']');
                if in_class {
                    in_class = false;
                }
                i += 1;
            }
            _ => {
                result.push(b as char);
                i += 1;
            }
        }
    }
    result
}

/// @引用替换：regex 中的 @name → 语言定义 extra 中的字符串值（递归一层）
pub fn resolve_refs(pattern: &str, extra: &HashMap<String, serde_json::Value>) -> String {
    let mut result = pattern.to_string();
    // 找所有 @name 引用（排除已转义的 \@）
    let mut i = 0;
    while i < result.len() {
        if result[i..].starts_with('@') {
            // 检查前导字符不是反斜杠
            let is_escaped = i > 0 && result.as_bytes()[i - 1] == b'\\';
            if !is_escaped {
                let rest = &result[i + 1..];
                // 匹配 [a-zA-Z_][a-zA-Z0-9_]*
                let name_end: usize = rest
                    .find(|c: char| !c.is_alphanumeric() && c != '_')
                    .unwrap_or(rest.len());
                if name_end > 0 {
                    let name = &rest[..name_end];
                    if let Some(val) = extra.get(name) {
                        if let Some(s) = val.as_str() {
                            // 用括号包裹替换
                            result.replace_range(i..i + 1 + name_end, &format!("({s})"));
                            i += s.len() + 2;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    result
}

/// 解析 Action JSON 值 → CompiledAction
fn parse_action(
    value: &serde_json::Value,
    extra: &HashMap<String, serde_json::Value>,
) -> Result<CompiledAction, CompileError> {
    match value {
        serde_json::Value::String(token) => Ok(CompiledAction::Token(token.clone())),
        serde_json::Value::Object(map) => {
            if let Some(cases) = map.get("cases") {
                if let Some(cases_map) = cases.as_object() {
                    let mut pairs = Vec::new();
                    let mut default_token = String::new();
                    for (k, v) in cases_map {
                        if k == "@default" {
                            if let Some(s) = v.as_str() {
                                default_token = s.to_string();
                            }
                        } else if let Some(list_name) = k.strip_prefix('@') {
                            let action = parse_action(v, extra)?;
                            if let Some(list) = extra.get(list_name) {
                                if let Some(arr) = list.as_array() {
                                    for kw in arr {
                                        if let Some(kw_str) = kw.as_str() {
                                            pairs.push((
                                                kw_str.to_string(),
                                                action.clone(),
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    return Ok(CompiledAction::Cases {
                        cases: pairs,
                        default_token,
                    });
                }
            }

            let token = map.get("token").and_then(|v| v.as_str()).map(String::from);
            let next = map.get("next").and_then(|v| v.as_str()).map(String::from);
            let switch_to = map
                .get("switchTo")
                .and_then(|v| v.as_str())
                .map(String::from);
            let go_back = map
                .get("goBack")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);

            Ok(CompiledAction::Full(FullAction {
                token,
                next,
                switch_to,
                go_back,
            }))
        }
        _ => Ok(CompiledAction::Token(String::new())),
    }
}
