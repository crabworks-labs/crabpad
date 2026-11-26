# 插件体系 — 实施状态

## 已完成

| 批次 | 内容 |
|---|---|
| P-A（2026-09） | 清单校验/扫描/设置持久化/桥命令/前端注册表/管理面板/TOML 示例，端到端验收 |
| P-B | 右键 context 命令组 + MenuBar 槽位 + 快捷键冲突跳过 + 选区感知写回保 undo |
| P-C | 预览器 + 状态栏插件项 + 插件主题（持久化/子菜单/CSS 变量覆盖层） |
| A.36（2026-10-23） | 原生插件体系：发现/校验/执行/打包全链落地（用户要求执行形态落地） |
| 系统插件树 | `ui/public/plugins/` 16 个逐语言插件（plugin.json + main.js + lang/*.monarch.json + vendor），打包整目录拷到 `exe\plugins\` |

已修血训（保留为约束）：内核 registerLanguage 只登记不消费 → 同步注册工厂修复；
`file:` 自备 SVG 相对路径 404 → registry 绝对化 + svgUrl。

## 历史状态（2026-10-23）

- 当时系统扩展点（命令/预览器/主题/状态栏）已全量接入；后续如加 zip 安装需新批设计。2026-11-27 的新架构适配复核与当前边界见下。


## 新架构适配复核（2026-11-27）

对现有系统插件逐项核对：共 16 个清单，11 个静态语言/代码插件，5 个动态功能插件（JSON、Markdown、SQL、SVG、XML）。插件入口、Monarch 资源路径、格式化命令引用和命令唯一性审计均通过；动态插件的嗅探器、格式化/JSON 操作及预览器通过原生运行时回归。代码语言插件以外的动态功能入口没有发现未接线项。

本轮修复了原生 QuickJS 预览面：
- Markdown 在 DOMPurify 不支持无 DOM QuickJS 时不再调用缺失的 `sanitize`；原生 `v-html` 最终插入点改用标签/属性/URL 白名单过滤，丢弃脚本等危险子树。
- 预览图片改由 DOM 无关的 HTML 字符串扫描器识别；本地图片仍经既有 `readImage` 路径，SVG 插件的 data-SVG 图片沿原生图像路径显示。补齐预览锚点所需的 `children` 和基于宿主几何的逻辑 `offsetTop`，Escape 遮挡判断读取消息状态，不再依赖缺失的浏览器 DOM API。
- 未新增桥命令、外部依赖或网络权限。

**已知限制/未解决项**：原生宿主为离线图片 IO，Markdown 的 HTTP(S) 外链图片不会被下载；设置为自动加载时明确显示不支持提示，非自动加载时点击占位后显示同一提示。若未来要恢复联网加载，需另行设计权限、安全校验和宿主 IO，不应绕过当前边界。Rust 插件注册 crate 的 11 项测试中 1 项通过、10 项因 Windows 临时目录创建返回 `Os code 5 PermissionDenied` 失败；这轮无法据此确认 Rust 注册测试全绿，需在可写临时目录环境复跑。

**本轮证据**：`D:/cache/code_agent/.tmp/te/plugin-compatibility-20261127/`。其中原生插件兼容回归 3/3、UI 测试 438/438、`vue-tsc --noEmit` 退出码 0、release formatter 桥定向测试 1/1、五档 UI bundle 构建成功；Rust 测试失败与 debug QuickJS/MSVC D8050 构建失败的原始日志亦保留。Webref/Layout/整套框架闸门本轮未重跑；按用户要求，后续仅在相关实现改动时运行对应测试，不重复复杂框架全量验收。
