# 构建与发布 — 人工验收

## 正式自动流程

```sh
npm --prefix ../crabkit run build   # 首次或 SDK 源码变更后：构建并校验独立 SDK 成品
npm run release
```

该命令读取根 `crabpad.config.cjs`，由 SDK `cli/build-all.cjs` 从干净 target 编译 Rust release 与单一 `app.cjs` + `author.tbl`/`components.tbl`、逐字节核对样式表并封印 `assets.manifest.json`，随后串行运行应用 Rust 测试、12 项 `verifyGates` 自动门禁与 Node 测试（发现根 `tests/`、`ui/tests/`），通过后才打目录包与 ZIP，默认再生成 Inno Setup 安装器并把 ZIP/安装器发布到 `target/release/`（附 `SHA256SUMS.txt`）。`--no-installer` 跳过安装器与发布；`--installer-probe` 额外静默安装并逐文件比对（写 HKCU，勿在沙箱跑）。自动流程不另跑产品截图、桌面窗口探针或 Browser Use 采集；旧 webref/layout 对照工具链已退役。Node 功能回归中的离屏像素断言不替代用户对产品画面和交互的人工检查；后者不记为自动 PASS。`npm run verify` 只重跑已构建产物上的 12 项门禁，`npm test` 只跑 Rust + Node 测试。

## 证据落点

- 运行期原始输出、`verdict.txt` 与 Node 文件收据位于所选 `<target>/verify/`；下一次正式 release 的 clean 阶段会清空该目录，先归档。
- 需要长期保存的批次使用 `target\release\crabpad-check.exe archive-evidence <批次> --root .`，归档到 `.tmp/test-evidence/<批次>/` 并生成 `checksums.txt`。
- `docs/` 记录流程与状态，不保存单轮截图/日志证据。

## 环境说明

构建并发由 SDK `build/build-policy.cjs::deriveConcurrency` 按机器的核数/内存推导（`crabpad.config.cjs` 的 `build.cargoJobs` / `rustTestThreads` / `nodeTestWorkers` 显式配置可覆盖）；系统可用内存须保持至少 4096 MiB（`build.minFreeMemoryMb`），否则流程以退出码 125 停止；总限时 10 分钟（`build.maxRunMinutes`），超时退出码 124。这是可用内存保护与总时限，并非整个进程树的 4 GiB 硬上限。SDK `project/app-config.cjs` 读取 `crabpad.config.cjs` 并经 `build/build-paths.cjs` 按仓库根与 `CARGO_TARGET_DIR` 解析应用 target（以及 SDK 成品位置）；测试临时目录为 `<target>/tmp/`。
