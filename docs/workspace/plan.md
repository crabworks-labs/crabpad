# 文件与工作区 — 实施状态

## 已完成（全部实施并验证）

| 面 | 桥命令 | 要点 |
|---|---|---|
| 工作区打开/列表 | workspaceOpen / workspaceOpenPath / workspaceList | probe-workspace PASS，第 9/10 帧工作区树断言 |
| 最近工作区 | recentWorkspaces / workspaceRemove | MRU10 + 大小写去重 + 双格式兼容 |
| 别名 | workspaceAliasSet | 64 上限 + tooltip 全路径 + 两处消费点同步 |
| 会话/备份 | sessionSave / backupSave / readBackup / clearBackups | 崩溃恢复横幅（真实 store 驱动） |
| 便携/缓存 | portableSet / cacheInfo / cacheSetUdf / cacheBrowse / cacheClean | UDF 探测 + 便携迁移 |

## 待办

- 无待办项；如新增工作区能力，遵循「宿主为唯一持久化权威、前端只渲染」的既有边界。
