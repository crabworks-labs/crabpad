# 应用界面与外壳 — 实施状态

## 已完成

| 面 | 要点 |
|---|---|
| 窗口外壳 | 无边框圆角/边缘缩放/DPI/落位/边界色三态（渲染与像素闸同源 `frame_rgb_state`） |
| 桥命令面 | 75/75 全分派（`coverage-bridge` 对账，台账 §1） |
| 主题三值 | light/dark/green 全链（splash → 底色 → 前端首帧防闪变）；naive Provider 接线（A.39） |
| naive 菜单族 | 下拉/子菜单/阴影三层令牌/悬停高亮全状态族/cursor 小手全链（A.39–A.40） |
| 设置面板 | 全部分组 + NSelect 化（批次22，全仓禁原生 select） |
| About/memInfo | 双口径 + 释放/清缓存（web* 恒 0 原生口径） |
| 消息/通知 | 生命周期 + 图标颜色 + 像素/定时/命中回归 |

## 待办 / 边界

- **EditorHost / PreviewPane 两个桩**：需用户决策（组件面大工程，本轮明示不做）。
- 快捷键冲突检测已实现；无其他未决项。

## 回归口径

- `--shot-app-full` 46 帧全帧表（三主题/字号/几何/下拉/菜单族/SIF/会议域/大小写/真鼠标拖选/描边对账）。
- `--shot-ui` 五场景（mbox/banner/fileicon/about/naiveselect）+ scaffold。
- 活窗冒烟 `tools/smoke-window.ps1 -Suite all`（七例，BitBlt 桌面真值）。
