# 组件脚手架 — 布局与交互（验收界面）

## 预览窗口

```sh
target/release/crabpad.exe --vline-ui scaffold   # 窗口标题 CrabPad component scaffold
```

交互切片：计数递增、Switch 切换、Select 展开/选择（等宿主布局 + ResizeObserver 收敛）、
同树遮罩阻挡/关闭、延时/取消示例、消息/通知 Provider。

## 截图场景

`--shot-ui` 六场景含 scaffold；scaffold 离屏 57/57 通过。

## 作者指南（活文档）

- `../crabkit/docs/scaffold/README.md`：构建顺序、Windows agent 沙箱跑法、预览与验证、
  兼容边界（HMR/选择/文件拖放/文件选择器/过渡动画/计时器/通知）。
- `../crabkit/docs/scaffold/COMPATIBILITY.md`：CSS/DOM/组件兼容矩阵与各批次增量验收记录。
- `../crabkit/docs/scaffold/CSS-SUPPORT.md`：CSS 能力支持面与已知缺口。
