# 编辑器与预览 — 布局与交互

## 标签页（TabBar）

- 新建 / 关闭 / Ctrl+Tab 切换；脏标记圆点；标签类型图标（Lucide SVG，插件可贡献 fileIcons）。
- 关闭脏标签有确认；大文件/切片标签有专属徽标（状态栏同步）。

## 编辑区（EditorHost）

- 编辑器实例由 `ui/native/components/editor-shim.js` 提供（`window.crabpadEditor`）。
- 同文件分屏：主/副容器 + 6px 拖柄，比例钳制 0.2–0.8。
- 对比模式：进入后隐藏主/副容器挂 DiffEditor；右侧正常编辑当前文件，光标从 modified 侧采集。
- 三栏合并：MergePane 组件挂载，工具条（差异导航 ↑↓ / 全部用左 / 全部用右 / 应用 / 退出）。

## 查找与替换（FindPanel）

- 单文件查找：区分大小写、正则、命中全量高亮、失败反馈；Ctrl+F / Shift+F。
- 多条件面板：包含/开头/结尾/整词 × 并且/或者/排除（汉字规则组合）；每条件行下拉用 native NSelect。
- 查找历史持久化；面板几何/会话偏移由宿主记录。

## 状态栏（StatusBar）

编码（可点击弹 BOM 菜单：移除/添加，GBK 与大文件/切片双禁用）/ 格式 / 光标位置 /
大文件徽标 / 列模式徽标；编码菜单另含按编码重读（fileReinterpret）。

## 上下文菜单（ContextMenu）

编辑器右键：剪切/复制/粘贴、格式化组（JSON 压缩/escape/unescape、SQL/MD/XML）、
行操作组；插件可贡献 `context` 菜单命令。

## 预览分屏

Ctrl+Shift+V 切换；预览按钮（眼睛图标）；滚动同步开关。**PreviewPane 当前为桩，未接线。**

## 大文件只读窗口

设计交互：只读窗口 + 流式查找 + 「编辑此区域」切片编辑。**前端窗口 UI 未接线**（见 plan）。
