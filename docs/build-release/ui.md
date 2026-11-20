# 构建与发布 — 验收界面

## 出图验收

- 三套 `--shot*` 截图（帧表 `src/appshell.rs` shot_step）：app-full 46 帧 / ui 六场景 / vline。
- 活窗冒烟 `tools/smoke-window.ps1 -Suite all` 七例（BitBlt 桌面真值；含 scaffold 活窗例）。
- webref/layout 两门：同源多帧双侧不变量 + 几何 parity（缺官方采集照记 FAIL）。

## 证据落点

- 运行期证据只在 `target/verify/`（下一轮编译前会被清空）。
- 需要留底的批次：`crabpad-tools.exe archive-evidence <批次>` → `.tmp/test-evidence/<批次>/`。
- docs/ 不再保存批次证据（2026-11-19 起）；历史证据已清理，git 历史可查。

## 环境坑速查

- PowerShell 取退出码：`Start-Process -Wait -PassThru` 读 `$p.ExitCode`（PS 5.1 `-NoNewWindow` 陷阱）。
- 含中文 `.ps1` 必须 UTF-8 带 BOM；控制台重定向落盘是 GBK。
- agent 沙箱：新构建 exe 写 `src/`/`docs/` 可能被进程级过滤拒绝（os error 5）——
  归档直跑报拒绝即正确行为，用临时根 `--root` 绕行，别改成静默。
- `crabpad-tools styles` 在沙箱里复算进 scratch 目录 + cmp 校验，不能拿 -SkipStyles 当过关。
