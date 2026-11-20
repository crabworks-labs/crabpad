# 插件体系 — 布局与交互

## 设置面板 — 插件页签

- 列表：插件图标（缺省 puzzle glyph）+ name + version + description + 贡献摘要
  （「语言 ×1 · 命令 ×1」）+ 启用开关 + 错误/警告展示（清单非法标红）+ 卸载按钮。
- 启用/禁用/卸载：toast「重启后生效」；卸载经 MessageBox 确认（含贡献摘要）。
- 空态：「将插件文件夹放入 <data_root>\plugins\ 后重启」+ 目录路径展示（可复制）；
  不提供「打开插件目录」按钮（YAGNI）。

## 运行时消费面

- 状态栏：插件贡献的 statusBarItem（左侧区，点击回调）。
- 菜单：插件命令进 format/edit/view/context 菜单组；快捷键冲突时跳过。
- 预览：插件 previewer 渲染分支（v-html 单通道）。
- 主题：视图菜单插件主题子菜单；CSS 变量覆盖层叠加在当前主题底座之上。
- 文件图标：FileIcon 支持 `file:<name>.svg` 自备 SVG（绝对化 URL，img color 对 img 无效的处理）。

## 示例插件

`examples/plugins/crabpad-lang-toml/`：TOML 语言（.toml/.tml 识别、Monarch 高亮、
文件图标、格式化命令声明、键值表格预览、状态栏项）——活文档与验收载体。
