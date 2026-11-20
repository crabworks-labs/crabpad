# 组件脚手架 — 实施状态

## 批次

| 日期 | 内容 |
|---|---|
| 2026-11-04 | 首个切片：仓库内组件预览 + 六个 App* 导出 + fail-closed 测试（A.44） |
| 2026-11-07 | 下一阶段设计提案（独立最小运行时 + Vue starter，获批准后实施）+ DOM 合同四缺陷修复 |
| 2026-11-08 | 脚手架完整实施（runtime crate 拆分、starter 链、物料捕获链、~90 闸门测试文件） |
| 2026-11-18/19 | 隔夜收口：INCOMPLETE 消费门控、归因形状、生成物料真实捕获链打通（assets/licenses/generated-components/ 80 文件）、followup 三族、bundle manifest 重写闸、哈希字节保护（.gitattributes） |

## 真实链终态

create-scaffold ✓ → starter 离线装包 ✓ → 生产 build PASS → package ⇒ CANDIDATE_ONLY
228 文件 / 36.6 MB；`cargo test --workspace` 771/0/1；五套物料回归 253/253；
ui 434/434 + vue-tsc 干净；smoke 7/7。

## 待办（如实登记）

- 官方浏览器采集（webref/layout 两门 fail-closed）。
- 打包候选的干净机器启动、独立依赖分发（starter 用共享离线缓存装包）。
- 活窗桌面保真（prepare-native-live 需 Computer Use）。
- 再分发许可终审（redistribution licenses、runtime deps、clean-machine 仍 pending）。
