# 原生运行时（V 线）— 布局与交互（验收界面）

## 截图回归三档（宿主内存采样，UI 保真口径）

| 档 | 内容 |
|---|---|
| `--shot-app-full` | 46 帧全帧表：三主题/字号/settings+find 几何/下拉选中/六菜单/二三级子菜单/SIF/容器滚动/会议域五帧/大小写/真鼠标拖选/描边像素对账 |
| `--shot-ui` | 五场景：mbox/banner/fileicon/about/naiveselect（+ scaffold 场景）；`failed=[] ALL PASS` 终态 |
| `--shot-vline` | V 线 PoC 演示窗 verdict |

三档退出码不对称：闸门按「exit=0 **且** stdout verdict 为真」双闸收口。

## 活窗冒烟（BitBlt 桌面真值）

`tools/smoke-window.ps1 -Suite all` 七例；PrintWindow 只能答「窗口在不在画」（连拍差异 90.4%），
不做 UI 保真口径。

## 诊断面

- 层叠 HUD：F12 / `CRABPAD_DIAG_STACKING=1`；`crabpad-tools stacking-report`。
- 插件资源读取：`CRABPAD_DIAG_PLUGINS=1`（url + 字节数）。
- 测量：`CRABPAD_MEASURE=1`；空闲截止归因 `CRABPAD_DIAG_IDLE=1`。

## webref 对照场景

mbox/banner/about/fileicon/select 五场景、12 条不变量双侧断言（danger 色块像素、
卡片盒 parity、banner 逐轴 Δ0、glyph 像素、select bbox）。
