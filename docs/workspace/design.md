# 文件与工作区 — 设计

## 工作区

目录枚举与跨文件服务在 `backend/crates/crabpad-workspace/src/`；`directory.rs`、`large.rs`、`workspace_find.rs` 不依赖宿主或渲染器。产品接线在 `backend/crates/crabpad-host/src/appshell/workspace.rs` 与 `bridge.rs`；设置/会话记录由独立 store 持有。

- 打开文件夹为工作区：`workspaceOpen`（对话框）/ `workspaceOpenPath`（菜单点击）；
  宿主验证目录存在 → 记录 → 回 `workspaceRoot`。
- 侧栏目录树懒加载展开（WorkspacePane，根变更即清缓存重载）。

## 最近的工作区（backend/crates/crabpad-store/src/lib.rs）

- `recent_workspaces: Vec<WorkspaceRecord { path, alias }>`；`MAX_RECENT_WORKSPACES = 10`。
- `push_recent_workspace`：去重（Windows 大小写不敏感）→ 头插 → 截断 10，**置顶时保留已有别名**。
- 启动恢复：取 `recent_workspaces[0]`，目录存在才回 `workspaceRoot`（不写回 settings，避免启动写盘）。
- 删除记录（`workspaceRemove`）：仅删记录不删磁盘；删除当前工作区记录不影响已打开侧栏。
- **双格式兼容**：旧字符串数组与新记录数组均可解析，旧配置无缝迁移。
- 已知取舍：旧版本 exe 读新格式得到空列表（同版本为准）。

## 工作区别名

- `set_workspace_alias(path, alias)`：trim 后空串 = 清除；上限 64 字符；路径大小写不敏感匹配。
- **别名不遮蔽原名**：显示别名时悬停 tooltip 始终是真实完整路径。
- 消费点：侧栏头部 + 「最近的工作区」子菜单；回包 `recentWorkspacesList { paths, aliases }`
  （aliases 仅含非空别名，旧前端向后兼容）；前端查找做大小写不敏感兜底。

## 会话与安全

- 自动保存（可配间隔）+ 会话恢复（`sessionSave`：标签/滚动/光标，崩溃后重启恢复）。
- 定时备份 `.bak`（backupSave/readBackup/clearBackups）+ 崩溃恢复横幅（逐个恢复/忽略清除）。
- 文件丢失保存守卫（fileSaveMissing 确认重建）。

## 便携与数据根

- 便携判定：`Data\portable.marker` 存在 → `<包>\Data`；否则安装版独立数据根。
- `portableSet`：迁移 settings.json/session.json/backup/`plugins\` + 维护 marker；
  会议存储根迁移成功后在新根重开索引。
- 缓存管理：UDF 自定义路径（cacheSetUdf：拒便携 + 绝对路径校验 + 可写探测）、
  占用统计（5 万文件上限）、下次启动清理（cacheClean）。
