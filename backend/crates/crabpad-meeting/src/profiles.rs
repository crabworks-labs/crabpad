use crate::Participant;
use serde_json::Value;

/// 参会人档案字段清洗（老 `sanitize_profile_fields` 移植）：trim + 长度上限
/// （姓名 64、其余 128）；姓名必非空，否则 None
pub fn sanitize_profile_fields(
    name: &str,
    organization: &str,
    title: &str,
    contact: &str,
) -> Option<Participant> {
    let cap = |s: &str, n: usize| s.trim().chars().take(n).collect::<String>();
    let name = cap(name, 64);
    if name.is_empty() {
        return None;
    }
    Some(Participant {
        name,
        organization: cap(organization, 128),
        title: cap(title, 128),
        contact: cap(contact, 128),
    })
}

/// `editor.meetingProfiles` → 规范化档案数组（前端 `MeetingProfilePayload` 镜像）：
/// 非法条目静默丢弃、按名去重（首个为准）；不设截断上限，避免后续写回丢失档案。
pub fn profiles_json(editor: &Value) -> Value {
    let mut out: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let Some(list) = editor.get("meetingProfiles").and_then(Value::as_array) else {
        return Value::Array(out);
    };
    for item in list {
        // 会话参会人允许兼容旧字符串；档案库只接纳具名字段对象。
        if !item.is_object() {
            continue;
        }
        let Some(raw) = Participant::from_json(item) else {
            continue;
        };
        let Some(p) =
            sanitize_profile_fields(&raw.name, &raw.organization, &raw.title, &raw.contact)
        else {
            continue;
        };
        if !seen.insert(p.name.clone()) {
            continue;
        }
        out.push(p.to_json());
    }
    Value::Array(out)
}

/// 档案 upsert（按名唯一；最近更新在前，与旧 profiles_list 的 updated_unix DESC 同义）。
pub fn upsert_profile(profiles: &Value, p: &Participant) -> Value {
    let mut list = profiles.as_array().cloned().unwrap_or_default();
    list.retain(|item| item.get("name").and_then(Value::as_str) != Some(p.name.as_str()));
    list.insert(0, p.to_json());
    Value::Array(list)
}

/// 档案删除（按名精确匹配）：返回 (新数组, 是否命中)
pub fn remove_profile(profiles: &Value, name: &str) -> (Value, bool) {
    let mut list = profiles.as_array().cloned().unwrap_or_default();
    let before = list.len();
    list.retain(|item| item.get("name").and_then(Value::as_str) != Some(name));
    let deleted = list.len() != before;
    (Value::Array(list), deleted)
}
