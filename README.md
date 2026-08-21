# 🦀 CrabPad — Rust 原生轻量文本编辑器

Notepad++ 简化版：**纯 Rust + egui 原生 UI**（非浏览器套壳），Windows 优先。
低内存、秒启动、老电脑可用。支持纯文本 / Markdown / JSON / **SQL** / Log（大文件虚拟化预览）五种格式。

## 功能

- 多标签页，Ctrl+O/S/N/W/Z/Y 快捷键
- 手写分词语法高亮（JSON / Markdown / **SQL** / Log 行级着色），零语法引擎依赖
- JSON 实时校验（防抖 300ms，报行列）+ 一键格式化 / 压缩（**Ctrl+F 直接格式化**）
- **SQL 格式化**（Ctrl+F）：关键字大写、子句换行、括号缩进、字符串/注释原样保留
- 大文件（>16MB）只读预览：内存映射 + 粗粒度行索引 + 虚拟化渲染，GB 级秒开
- Log 后台搜索（**Ctrl+Shift+F** 打开查找栏），下一个/上一个跳转，右键复制本行
- 中文字体自动回退（微软雅黑等系统字体），深浅主题切换

## 构建

```sh
# 需要 rustup stable-x86_64-pc-windows-msvc（MSVC 工具链；本机 GNU 工具链产物无法执行）
rustup default stable-x86_64-pc-windows-msvc
cargo build --release
target\release\crabpad.exe [file...]
```

## 本机开发环境备忘（沙箱/网络）

1. **schannel 故障**：本沙箱受限令牌导致 Windows TLS (schannel) 不可用，cargo 直连 https 失败。
   已配置 `.cargo/config.toml` 走本地代理；代理脚本 `tools/registry-proxy.mjs`（Node 实现，
   纯 HTTP + 上游缓存）需先启动：`node tools/registry-proxy.mjs`。
2. **工具链**：必须用 MSVC 工具链（GNU 产物在本环境被拒绝执行）。
3. 依赖已缓存于 `~/.cargo/registry/cache`，代理关闭后 `cargo build --offline` 亦可。

## 目录

```
src/main.rs    入口
src/app.rs     主状态：标签页/菜单/状态栏/快捷键/字体
src/buffer.rs  编辑缓冲：撤销重做 + IO
src/lang.rs    格式识别/高亮分词/JSON 工具
src/logview.rs 大文件：mmap + 行索引 + 搜索
testdata/      示例样本（sample.md / sample.json / sample.log 30MB）
```

## 测试

```sh
cargo test
```
