# 🦀 CrabPad（原名 tedit）— Rust 原生轻量文本编辑器（Notepad++ 简化版）设计文档

- 日期：2026-08-21
- 目标平台：Windows（v1）
- 核心要求：**纯 Rust、原生 UI（非浏览器套壳）、代码简洁、内存占用小、启动快、不卡顿、老电脑可用**

## 1. 技术选型

| 依赖 | 版本 | 用途 | 说明 |
|---|---|---|---|
| eframe | 最新 | GUI 框架（egui 立即模式） | glow 后端（OpenGL），老显卡兼容；原生 Win32 窗口 |
| serde_json | 最新 | JSON 校验 + 格式化 | 纯 Rust |
| memmap2 | 最新 | 大文件内存映射 | 零拷贝读文件 |
| memchr | 最新 | 快速换行扫描 | 行索引 / 搜索 |
| rfd | 最新 | 原生打开/保存对话框 | Win32 IFileDialog |

**不引入**：syntect（二进制膨胀）、任何异步运行时、Tauri/webview（套壳拒绝）、onig/C 编译依赖。

## 2. 模块划分（5 个源文件，目标 ≈1300 行）

```
src/
  main.rs     (~30行)   eframe 启动、窗口配置
  app.rs      (~360行)  App：标签页、菜单栏、状态栏、快捷键、打开/保存、中文字体注册
  buffer.rs   (~200行)  EditBuffer：String 内容 + 快照式撤销/重做 + 文件读写
  logview.rs  (~280行)  LogView：mmap + 粗粒度行索引 + 虚拟化渲染 + 查找
  lang.rs     (~280行)  格式识别、手写分词高亮、JSON 校验/格式化、log 行着色
```

编辑器本体复用 egui `TextEdit::multiline`（自带光标/选择/剪贴板/行号），自定义 `layouter` 挂接手写高亮。

## 3. 四种格式

| 格式 | 检测 | 编辑 | 高亮 | 附加能力 |
|---|---|---|---|---|
| 纯文本 | 其他 | 可编辑 | 无 | — |
| Markdown | .md .markdown | 可编辑 | 手写分词：标题/代码块/行内代码/粗斜体/链接/列表/引用 | — |
| JSON | .json | 可编辑 | 手写分词：字符串/数字/键/true/false/null/标点 | 实时校验（防抖 300ms，<4MB 才做）+ 一键格式化/压缩 |
| Log | .log | 小文件可编辑；大文件只读 | 行级着色：ERROR/WARN/INFO/DEBUG/TRACE + 时间戳 | 虚拟化渲染、查找 |

**统一大文件规则**：文件 > 16MB → 一律进入 LogView（只读虚拟化），与扩展名无关（覆盖超大 json/txt）。

## 4. 性能设计（老电脑友好）

- **编辑阈值**：≤16MB 可编辑；撤销快照仅 <2MB 文件启用，上限 30 条（防内存爆炸）。
- **LogView**：`memmap2` 零拷贝（mmap 不可用时自动回退为整文件读入内存，兼容拦截 CreateFileMappingW 的杀软/沙箱环境）；后台线程 `memchr` 统计行数；**粗粒度行索引**（每 256 行记偏移，1GB 文件索引 ≈2MB）；随机取第 i 行 = 二分 + 前扫 ≤256 行。
- **虚拟化渲染**：`ScrollArea::show_rows`，等宽字体 + 关换行 → 行等高，每帧只布局可见 ~50 行。
- **JSON 校验防抖**：停止输入 300ms 后才在后台 parse；>4MB 跳过实时校验，仅在打开/格式化时校验。
- **搜索**：后台线程 memchr 扫描，报总数 + 跳转，新搜索取消旧任务。
- **构建瘦身**：`opt-level="z"`、`lto="fat"`、`codegen-units=1`、`strip=true`、`panic="abort"`。
- **中文字体**：启动时注册 `msyh.ttc`（微软雅黑）等系统字体兜底，防止中文显示为方块；编辑器主字体用等宽 Consolas/Hack + 雅黑回退。
- **UTF-8**（lossy）处理，v1 不做编码探测（文档注明局限）。

## 5. UI 布局

```
菜单栏: File | Edit | Format | View
标签页栏: [sample.md ×] [app.json] [server.log]
编辑器区（TextEdit 高亮 / LogView 虚拟化）
状态栏: 行:列 | 格式 | 大小 | JSON校验 | 只读 | 索引中…
```

快捷键：Ctrl+O/S/N/W、Ctrl+Z/Y、Ctrl+F。菜单：File(新建/打开/保存/另存/关闭)、Edit(撤销/重做/查找)、Format(JSON 格式化/压缩)、View(深/浅主题)。错误显示于状态栏 + 弹窗。

## 6. 错误处理与测试

- 打开失败 / 保存失败 / JSON 语法错误 → 状态栏红字 + 弹窗。
- 单元测试：lang.rs（识别/高亮分词/JSON 格式化校验）、buffer.rs（撤销重做）、logview.rs（临时文件构造 → 行索引随机访问正确性）。
- `testdata/`：sample.md / sample.json / sample.log（+ 测试内生成的 >16MB 大文件验证虚拟化）。

## 7. 验收标准

`cargo build --release` 零警告 → exe 秒开原生窗口 → 中文正常显示 → 4 种格式打开/编辑/保存 → 1GB 级 log 秒开可滚动可搜索 → JSON 错误实时提示 → 撤销/重做生效 → `cargo test` 全绿。

## 8. 范围外（v1 不做）

文件树、编码探测、插件、多窗口、MD 实时预览、log tail 自动刷新、大文件编辑、语法折叠。
