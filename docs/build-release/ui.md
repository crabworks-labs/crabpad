# 构建与发布 — 人工验收

## 正式自动流程

```sh
npm run release
```

该命令读取根 `crabpad.config.cjs`，由 SDK 从干净 target 构建 bundle 与 Rust release，运行全 workspace 测试和 14 项自动功能/结构验收，通过后才生成目录包与 ZIP。自动流程不另跑产品截图、桌面窗口探针或 Browser Use 采集。Node 功能回归中的离屏像素断言不替代用户对产品画面和交互的人工检查；后者不记为自动 PASS。

## 证据落点

- 运行期原始输出与 Node 文件收据位于所选 `<target>/verify/`，下一次正式构建会清空该目录。
- 需要长期保存的批次使用 `crabpad-tools.exe archive-evidence <批次>`，归档到 `.tmp/test-evidence/<批次>/` 并检查 checksums。
- `docs/` 记录流程与状态，不保存单轮截图/日志证据。

## 环境说明

构建并发设置为 Cargo jobs=2、Rust 测试线程=2、Node worker=2；系统可用内存须保持至少 4096 MiB，否则流程停止。该设置是可用内存保护，并非整个进程树的 4 GiB 硬上限。目标路径由 `packages/crabpad-sdk/crabpad/lib/build-paths.cjs::resolveBuildPaths` 统一解释；测试临时目录为 `<target>/tmp/`。
