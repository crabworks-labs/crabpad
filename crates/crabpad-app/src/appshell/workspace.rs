//! 工作区根的宿主状态接线；目录查询与文件业务由 crabpad-workspace 提供。
use super::*;

impl AppShell {
    pub(super) fn set_workspace_root(&mut self, picked: Option<&Path>) -> String {
        match picked {
            Some(p) => {
                let s = p.to_string_lossy().into_owned();
                self.workspace_root = Some(s.clone());
                self.store.push_recent_workspace(&s);
                self.store.persist();
                serde_json::json!({ "t": "workspaceRoot", "path": s }).to_string()
            }
            None => {
                self.workspace_root = None;
                serde_json::json!({ "t": "workspaceRoot", "path": serde_json::Value::Null }).to_string()
            }
        }
    }
}
