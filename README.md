# 🦀 CrabPad — 轻量文本编辑器（Rust 薄宿主 · WebView2 · Monaco）

Notepad++ 简化版：**Rust 窗口壳 + WebView2 渲染 + Monaco 编辑器内核**，Windows 优先、单文件 exe。
低内存、秒启动、老电脑可用。2026-08-28 起全面 Web 化（废弃纯 Rust 自绘 + Scintilla 方案），
P0–P3 已交付验收，P4 迭代中。

## 架构

```
Rust 薄宿主（~3.5K 行，手写 WebView2 COM FFI，零新 crate）
 ├─ main.rs        无边框圆角窗口 / 边缘缩放 / DPI / 单消息循环
 ├─ webview2/      手写 COM FFI（创建 / 回调 / 资源拦截 / 库装载）
 ├─ bridge.rs      postMessage JSON 白名单分发（与前端协议镜像）
 ├─ host.rs        文件 IO / 编码检测 / 备份 / 最近文件 / 工作区
 ├─ lang.rs        JSON·SQL·Markdown·XML 格式化与格式识别
 ├─ settings.rs    设置 / 会话 / 备份持久化，便携模式
 └─ build.rs       ui/dist 内嵌（升序字节表 + 二分查找）
WebView2 Evergreen（系统 Runtime，不随包分发）
Vue 3 + Vite + TypeScript + Pinia 前端（ui/）
Monaco 编辑器 + marked/DOMPurify 预览（均 vendored）
虚拟域 https://app.local/ 供给内嵌资源
```

## 功能总览

### 编辑
- **多标签页**：新建 / 关闭 / Ctrl+Tab 切换、脏标记圆点、标签类型图标（Lucide SVG）
- **编码自动检测与写回**：UTF-8 / GBK / UTF-16LE / UTF-16BE（BOM 优先 → chardetng 启发式）
- **格式识别**：JSON / SQL / Markdown / XML / YAML / INI / 脚本 / 主流编程语言语法高亮（Monaco）
- **大文件模式**：超阈值进入只读窗口，切片编辑（偏移写回）、流式全文查找、滚动驱动自动换窗
- **列模式**：Monaco 列选择（Alt+Shift+Insert）+ Alt+滚轮纵向列选择；自动换行开关
- **同文件分屏对照**（双视图）、彩虹括号

### 行操作与编辑增强（IDEA 键位）
- 注释：行注释 / 块注释（Ctrl+/、Ctrl+Shift+/）
- 大小写：大写 / 小写 / 标题（Ctrl+Shift+U/L/T）
- 行变换：排序（数字感知）/ 去重 / 删空行 / 行转置（Alt+Shift+S/D/R/E/T）
- 复制 / 删除 / 上下移动行（Ctrl+D / Ctrl+Y / Alt+Shift+↑↓）
- 右键上下文菜单（含 JSON 压缩 / escape / unescape）

### 格式化（经桥调 lang.rs，不重复前端实现）
- **JSON**：格式化 / 压缩 / escape / unescape（serde 快路径 + JSONC 容错）
- **SQL**：CASE WHEN 缩进、子查询跟随式、多字符运算符修正
- **Markdown**：格式化
- **XML**：格式化

### 查找与替换
- 单文件查找/替换（区分大小写、正则、命中全量高亮、失败反馈）
- **多条件查找面板**：包含/开头/结尾/整词 × 并且/或者/排除，汉字规则组合
- 查找历史、深浅主题
- **跨文件查找/替换**：工作区根目录 + 通配过滤 + 全词匹配 + 部分成功语义

### 预览
- **Markdown 预览**：分屏 + 滚动同步，本地图片 base64、远程图片懒加载，GFM 表格/任务列表/嵌套列表折叠
- **SVG 预览**：img + data URL，实时刷新，残缺 SVG 错误占位
- **截图粘贴落盘**：微信/QQ 截图 Ctrl+V → 自动存 `assets\截图-时间戳.png` 并插入 Markdown 链接

### 工作区
- 打开文件夹为工作区、侧栏目录树（懒加载展开）
- 最近的工作区子菜单（置顶去重截断 10，可单条删除，重启自动恢复上次工作区）

### 会话与安全
- 自动保存（可配间隔）+ 会话恢复
- 定时备份（.bak）+ 崩溃恢复横幅（逐个恢复/忽略清除）
- 文件丢失保存守卫（fileSaveMissing 确认重建）

### UI 与设置
- 单行标题栏菜单（文件/编辑/视图/运行/帮助）
- 状态栏（编码 / 格式 / 光标 / 大文件徽标 / 列模式徽标）
- 设置面板：字体 / 中文字体 / 界面字体 / 行间距四档 / 深浅主题 / 快捷键录制（冲突检测）/ 大文件阈值 / 远程图片直载
- 深浅主题三处同步（chrome / 编辑器 / 预览）、界面语言中英文
- 运行外部命令（宏替换）
- 原生启动画面（消除白屏）

### 分发与平台
- 单文件 release exe（体积约 6.7MB）
- Inno Setup 安装包（安装/卸载/快捷方式/文件关联图标）
- 便携模式（exe\Data\ 一键迁移）
- 可选双层代码签名（`CRABPAD_SIGNTOOL_CMD`）
- `--shot` 截图回归基建（CapturePreview）

## 快捷键（默认，可自定义）

| 快捷键 | 功能 |
| ------ | ---- |
| Ctrl+N / O / S / Shift+S | 新建 / 打开 / 保存 / 另存为 |
| Ctrl+W / Ctrl+Tab | 关闭标签 / 下一个标签 |
| Ctrl+F / Shift+F | 查找 / 跨文件查找 |
| Ctrl+Alt+L | 格式化文档 |
| Ctrl+Shift+V | 预览 |
| Ctrl+G | 跳转到行 |
| Ctrl+Z / Y | 撤销 / 重做 |
| Ctrl + / - | 放大 / 缩小字号 |
| Alt+Shift+Insert | 列模式 |
| Alt+滚轮 / Alt+Z | 列选择 / 自动换行 |
| Ctrl+(Shift+)/ | 行注释 / 块注释 |

全部可自定义动作见 `ui/src/keys.ts` 的 `DEFAULT_KEYS`。

## 构建

```sh
# 需要 rustup stable-x86_64-pc-windows-msvc + Node 22+
rustup default stable-x86_64-pc-windows-msvc
cd ui && npm run build          # 前端产物（dist 不入库，内嵌进 exe）
cd ..
cargo build --release --offline # 生产构建（依赖已缓存可 --offline）
target\release\crabpad.exe [file...]
```

开发期：`cd ui && npm run dev` + `cargo run -- --dev-ui`（Vite HMR）。

## 目录

```
src/            Rust 宿主（main/webview2/bridge/host/lang/settings/backup/cache/find/assets）
ui/             Vue3 + Vite + TS + Pinia 前端（dist 不入库）
assets/         窗口图标（crabpad.ico/rc + 类型图标 SVG 源）+ webview2（Loader.dll + SDK 头）
tools/          安装包 / 环境脚本
testdata/       测试样本
docs/           设计规格 / 计划 / 进度看板
build.rs        ui/dist 资源内嵌 + 图标资源编译
```

## 测试

```sh
cargo check --bin crabpad --offline   # 最快编译校验（零警告）
cargo test --bin crabpad --offline    # lang/bridge/com/handlers/loader/assets/settings 单测
target\release\crabpad.exe --shot out.png  # 截图回归
```

## 环境备忘（本机）

1. 必须 MSVC 工具链（GNU 产物在本环境被拒绝执行）
2. 360 杀毒会锁编译产物 target\，构建期间需暂停防护
3. WebView2 排障：设 `CRABPAD_DIAG=1`，日志落盘 `%LOCALAPPDATA%\CrabPad\diag.log`