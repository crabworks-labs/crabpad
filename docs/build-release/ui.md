# 构建与发布 — 验收界面

## 出图验收

- 三套 `--shot*` 截图：app-full 帧表与行为在 `backend/crates/crabpad-host/src/appshell/shotreg.rs` 及子模块；ui 六场景与 vline 保留各自终态。帧数从本轮输出取，不写死历史数。
- 活窗冒烟 `tools/smoke-window.ps1 -Suite all` 七例（BitBlt 桌面真值；含 scaffold 活窗例）。
- webref/layout 两门：同源多帧双侧不变量 + 几何 parity（缺官方采集照记 FAIL）。

## 证据落点

- 运行期证据只在 `target/verify/`（下一轮编译前会被清空）。
- 需要留底的批次：`crabpad-tools.exe archive-evidence <批次>` → `.tmp/test-evidence/<批次>/`。
- docs/ 不再保存批次证据（2026-11-19 起）；历史证据已清理，git 历史可查。

## 环境坑速查

- PowerShell 取退出码：`tools/build-paths.ps1::Invoke-WaitedBuildProcess` 使用 ProcessStartInfo、UseShellExecute=false 并等待真实退出；不要读 PS 5.1 的空 ExitCode 或陈旧 LASTEXITCODE。
- 含中文 `.ps1` 必须 UTF-8 带 BOM；控制台重定向落盘是 GBK。
- agent 沙箱：新构建 exe 写 `src/`/`docs/` 可能被进程级过滤拒绝（os error 5）——
  归档直跑报拒绝即正确行为，用临时根 `--root` 绕行，别改成静默。
- `crabpad-tools styles` 在沙箱里复算进 scratch 目录 + cmp 校验，不能拿 -SkipStyles 当过关。
