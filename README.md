# 🦀 CrabPad — Rust 原生轻量文本编辑器（Scintilla 内核 · 苹果风格 UI）

Notepad++ 简化版：**纯 Rust + Scintilla 编辑器内核 + Win32 原生界面**（非浏览器套壳），Windows 优先。
低内存、秒启动、老电脑可用。支持纯文本 / Markdown / JSON / SQL / Log 五种格式。

## 亮点

- **Scintilla 引擎**（Notepad++ 同款）：原生行号栏、横向滚动、折叠基础设施、撤销/重做、选中高亮、括号匹配；超过 16MB 的文件以只读模式打开，超过 8MB 只载入前 8MB 预览
- **苹果风格 UI**：浅色 `#F5F5F7` 灰底、白卡片药丸标签、圆角、蓝色 `#007AFF` 点缀、hairline 分隔线、Win11 圆角窗口；支持窄窗口降级、动态 DPI 和深色模式
- 手写分词高亮（JSON / Markdown / SQL / Log），零语法引擎依赖，容器词法挂接 Scintilla
- JSON / SQL 一键格式化，JSON 压缩
- 查找 + 替换栏（支持 区分大小写 / 正则、替换 / 全部替换、命中全量高亮），失败状态反馈
- **多标签页内嵌到标题栏**（浏览器式）：标签过多自动溢出到 ⋯ 菜单、未保存红点标记、标签内关闭按钮、Ctrl+T 新建 / Ctrl+Tab 切换
- Ctrl+G 跳转到行、未保存自动备份（崩溃恢复）、窗口尺寸 / 字体 / 深色等设置持久化、运行时生成的窗口图标
- 自绘标题栏品牌区字号自适应（高 DPI 不再截断成省略号）

## 快捷键

| 快捷键 | 功能 |
| ------ | ---- |
| Ctrl+N / O / S / W | 新建标签 / 打开 / 保存 / 关闭当前标签 |
| Ctrl+T | 新建标签 |
| Ctrl+Tab / Ctrl+Shift+Tab | 下一个 / 上一个标签 |
| Ctrl+Shift+S | 另存为 |
| Ctrl+Z / Y | 撤销 / 重做 |
| Ctrl+F | 查找（输入框回车=下一个，Esc=关闭；替换框回车=替换当前） |
| Ctrl+G | 跳转到行 |
| Ctrl + / - | 放大 / 缩小字号 |
| Ctrl+Q | 退出 |
| Alt+F / E / O / V | 打开 文件 / 编辑 / 格式 / 查看 菜单 |

## 构建

```sh
# 需要 rustup stable-x86_64-pc-windows-msvc（MSVC 工具链）
rustup default stable-x86_64-pc-windows-msvc
cargo build --release
target\release\crabpad.exe [file...]
```

## 目录

```
src/main.rs    Win32 窗口、统一 UI 布局、标签/查找/状态栏、菜单和主题绘制
src/editor.rs  Scintilla 封装（容器词法高亮 / 读写 / 搜索）
src/lang.rs    格式识别 / 分词高亮 / JSON·SQL 工具（无 GUI 依赖）
assets/crabpad-logo.svg  CrabPad 图标的权威 SVG 源
assets/icons/            16–512px 不透明 PNG 图标层
assets/crabpad.ico       嵌入 Windows EXE 的多尺寸图标
assets/crabpad.rc        Windows SDK 图标资源定义
build.rs                 Windows SDK 图标资源编译
vendor/                  Scintilla 5.5 核心源码（MIT）+ 自建 cc 构建
```

## 测试

```sh
cargo test --bin crabpad
```

## 环境备忘（本机）

1. 沙箱 schannel 故障 → cargo 走本地代理（`node tools/registry-proxy.mjs`），依赖已缓存可 `--offline`
2. 必须 MSVC 工具链（GNU 产物在本环境被拒绝执行）
3. 360 杀毒会锁编译产物，构建期间需暂停防护
