# 构建与发布 — 实施状态

## 当前基线

- workspace 构建：`cargo test --offline --release --workspace --lib` 全绿（430 根包 + 317 runtime + 24 stylec 量级）。
- verify.cjs 18 项：13 项绿 + webref/layout 两门 fail-closed（缺官方采集）+ 截图/冒烟活窗档。
- 打包：36.6 MB 目录包量级（含字体/插件/ASR 资产）；CANDIDATE_ONLY 边界自曝。

## 待办

- 官方浏览器采集导入（webref/layout）。
- 干净机器启动验证、独立依赖分发、再分发许可终审。
- 证据归档目的地已迁 `.tmp/test-evidence/`；如需长期留证由人工决定搬出。

## 清理政策（2026-11-19 起）

- target/ 只保留最新 release 产物与 bundles；批次证据/临时 scratch/冻结采集一律清理。
- `node tools/clean-target.cjs`（默认保留 release+bundles；`--all` 全清）。
- 每轮 `tools/build-all.ps1` 从零构建已含 ⓪ 全清；散测后手动跑 clean-target。
