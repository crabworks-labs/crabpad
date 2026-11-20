# 文件与工作区 — 布局与交互

## 侧栏工作区（WorkspacePane）

- 头部：目录名（有别名显示别名，溢出省略）+ 右上角 ⚙ 小按钮（低对比常显、hover 高亮）；
  tooltip 始终为完整真实路径。
- 目录树：懒加载展开、节点行 `ws-node`、文件类型图标（FileIcon，插件可贡献）。
- 根变更 watch 清缓存重载，兼容菜单切换语义。

## 菜单入口（MenuBar 文件菜单）

- 「打开文件夹为工作区」。
- 「最近的工作区」hover 子菜单：条目 = 别名 ?? basename，title = 完整路径；
  每条 hover ✕ 单条删除（仅删记录，无确认弹窗，菜单保持展开）；空列表显示占位。
- 展开文件菜单时刷新 recentFiles 与 recentWorkspaces。

## 别名对话框（WorkspaceAliasDialog）

- 完整路径只读展示 + 别名输入（maxlength 64，placeholder 原文件夹名）+
  保存 / 恢复默认（仅有别名时显示）/ 取消；Enter 保存、Esc 取消；遮罩风格随设置面板。

## 恢复横幅（RecoveryBanner）

- 检测到崩溃备份/未结束会话时出现：逐个恢复 / 忽略清除；真实 store 驱动响应式。

## 设置面板 — 存储分组

大文件阈值、缓存位置（UDF 路径 + 占用 + 清理）、便携模式开关、自动保存间隔。
