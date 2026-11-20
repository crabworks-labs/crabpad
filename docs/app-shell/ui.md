# 应用界面与外壳 — 布局与交互

## 单行标题栏菜单

文件 / 编辑 / 视图 / 运行 / 帮助一行排布（CrabPad 品牌右侧）；naive 化下拉菜单
（暗色面板、子菜单小箭头右对齐不压线、悬浮阴影三层令牌）。

## 菜单要点

- 文件：新建/打开/保存/另存为、最近文件、打开文件夹为工作区、最近的工作区。
- 编辑：撤销/重做、查找/跨文件查找、格式化、行操作组、列模式。
- 视图：主题子菜单（浅色/护眼/深色三选一 checkable）、分屏对照、与其他文件比较、预览、
  插件主题子菜单。
- 运行：运行外部命令。
- 帮助：关于（AboutDialog）。

## 状态栏

编码（点击弹 BOM 菜单）/ 格式 / 光标 / 大文件徽标 / 列模式徽标 + 会议模式内嵌项
（最小化防丢：进行中关闭面板缩为状态栏计时项）。

## 设置面板（SettingsDialog）

- 分组：编辑器（字体/中文字体/界面字体/行间距四档/主题 pill 三选一）、快捷键录制、
  大文件阈值、远程图片直载、存储（缓存/便携）、会议纪要、插件页签。
- 下拉统一走 native NSelect（全仓禁原生 `<select>`）；「编辑即预览」防抖落盘。

## About 对话框

版本信息 + 内存占用表（进程 × 工作集/私有提交，2s 刷新）+ [释放内存] [清理缓存…]。

## 消息与通知

MessageBox（几何回归锁）；AppMessageProvider / AppNotificationProvider（naive 原实现：
六 placement × 明暗 × 三 DPI、hover 取消原截止、局部 Provider 卸载只清自己）。

## 快捷键（默认，可自定义）

Ctrl+N/O/S/Shift+S、Ctrl+W/Ctrl+Tab、Ctrl+F/Shift+F、Ctrl+Alt+L、Ctrl+Shift+V、Ctrl+G、
Ctrl+Z/Y、Ctrl+±、Alt+Shift+Insert（列模式）、Alt+滚轮、Ctrl+(Shift+)/。
全部动作见 `ui/src/keys.ts` DEFAULT_KEYS。
