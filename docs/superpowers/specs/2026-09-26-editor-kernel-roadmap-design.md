# CrabPad 自研编辑器/渲染路线设计（收敛版 v1.0，2026-09-27）

> **状态：设计已收敛（定稿）**。本文取代 2026-09-26/27 讨论期的补丁式累积
> （原 §0/§0.5/§0.6 各段已重整归位，决策记录见 §4，均已用户逐项确认）。
> 后续修订走版本注记，不再追加段落。
> 实施分支：`.worktrees/gui-renderer`（branch `gui/renderer-poc`）——§5 工作台。

## 1. 用户硬性约束（验收级，2026-09-26 补充 + 09-27 增补）

| 约束 | 落地语义 | 验收口径 |
|---|---|---|
| 低内存占用 | 单文档内存 ≤ Monaco 基线 60%；大文件内存有界 | smoke-mem 分阶段采样对比报告 |
| 打开文档只加载一种插件 | manifest 静态贡献零成本登记；main.js/tokenizer 首个该类型文档打开时装载；最后一个关闭可卸载 | 打开 .toml 断言仅 toml 插件驻留 |
| 任何情况不卡死 | tokenizer/diff 全 Worker；插件 5s 超时隔离；主线程同步操作 ≤16ms | 死循环插件 + 100MB 文档，UI 保持可交互 |
| 切换顺滑 | 标签切换 ≤50ms 感知 | 连切 20 标签帧时延 |
| **设计保真 + 迭代速度不可退让**（09-27 增补） | UI 层保持 Web（HTML/CSS）；任何自研路线不得牺牲「跟现代网页一模一样」与 AI-agent+Vue/CSS 的迭代闭环 | §3 结论 |

## 2. 内存账本（实测基线，`ui/smoke-mem.mjs`）

| 场景 | 默认（GPU 开） | 低内存模式（--disable-gpu） |
|---|---|---|
| S0 空闲（0 标签） | 440MB（P 236） | **391MB（P 162）** |
| S2 开 11 个文件 | 517MB（P 316） | 442MB（P 196） |
| S3 +20 万行大文件 | 649MB（P 448） | 554MB（P 306） |
| S6 全关回空闲 | 533MB（P 321） | 469MB（P 222） |

构成（S0）：**WebView2 多进程底盘 ~400MB WS**（browser 134 + GPU 96 + renderer 105 +
utility 67）＝空闲的 90%；页面 JS 堆仅 18MB；crabpad 宿主 38MB。
**结论：重写页面引擎吃不到大盘；底盘是 WebView2 地板。**

内存杠杆排序（已落地/待决策）：
1. ✅ 低内存模式（`editor.lowMemory` → 启动 `--disable-gpu`，-50~77MB，默认关）；
2. **E3 大文件虚拟化**：20 万行 +138MB 放大是自研最大单点动机；
3. **B 档 TrySuspend**：最小化挂起 renderer+GPU（-150~250MB）——待用户确认扩
   HostApi.h；
4. **Fixed Version 随包固定运行时**：跨机器确定性——待用户决策（见 §2.1）；
5. E2 自研 JS 内核对空闲收益有限（Monaco idle JS 堆仅 18MB）。

### 2.1 跨机器一致性（层析）

- **层 1 版本漂移**：Evergreen 各机自动更新 → 行为配置效果不确定。
  解 = **Fixed Version 随包固定运行时**：零 COM 成本（冻结接口
  `CreateCoreHostEnvironmentWithOptions` 首参即 `browserExecutableFolder`），
  代价 = 安装包 +100~150MB 压缩级 + 安全更新责任自负（webview 只渲染本地内嵌
  内容，攻击面小）。可做成便携版带/安装版 Evergreen 的可选形态。**待用户决策。**
- **层 2 硬件/系统差异**（GPU/驱动/字体/DPI）：任何架构都有；`--disable-gpu`
  已消灭最大差异源；绝对值 ±20% 浮动接受。

## 3. 设计保真结论：UI 层保持 Web（定稿）

2026-08-28 转 WebView2 的动因（自绘无法与现代页面一模一样 + 迭代速度）**复核依然
成立**：D3 借现代 GPU 框架可达 ~90% 现代感，但①剩余 10%（阴影/过渡/模糊/响应式）
按控件无限期缴税，②Rust 编译循环 + AI-agent 对 Rust UI 语料薄弱 → 迭代闭环倒退
一个量级（本项目开发模式命脉）。**任何自研路线都不动 UI 层的 Web 归属**；自研
对象是「编辑器内核/渲染管线」，不是「应用 UI 框架」。

## 4. 引擎评估决策记录（2026-09-26/27，均已用户确认）

| 档位 | 结论 |
|---|---|
| C. 换轻量 web 引擎（Sciter/Ultralight/Servo/CEF） | **否决，不再考虑**。理由：跑不了 Monaco（DOM/Range/Workers 不全）＝强制自研却背私有 DSL 重写；Sciter 商业许可 ~$200k 档；Servo 仍 experimental（JS 重场景崩）；CEF 反向更重。「付出 D 的成本拿残血 HTML」 |
| 行为阉割（Edge 私有 feature flags） | **否决**（跨版本脆弱＝「换电脑效果不一样」的来源）。物理阉割不可行（微软签名系统组件）。仅保留跨版本稳定的标准 flags（--disable-gpu/--js-flags/后台网络类） |
| Blitz（Dioxus Labs） | **候选之一，节奏风险在案**（09-27 复核撤「首选」）：零 GitHub release、crates.io 发布间隔被生态调研点名、pre-alpha/beta 口径摇摆、核心团队被 Cognition 雇用（2026-09）→ production-ready 目标大概率跳票。**不押其时间表** |
| Floem（Lapce） | **2025-11-26 归档**——但 Lapce 本体仍生产在用，**归档代码是「翻版」现成教材**（编辑器场景架构） |
| D. 全面原生 | E1-E3 必经前置；E4 门口用 PoC 数据三选一（§4.1） |

### 4.1 E4 门口三候选（PoC 供数据）

1. **gpui**（Zed，Apache-2.0）：Zed 内证明能打；~70%（无内置文本输入控件），
   设计税高（非 CSS）；
2. **Blitz**：真 CSS 平移设计语言（设计税最低），但节奏风险在案——PoC 时若仍
   「有提交没发版」即出局；
3. **Fixed Version + WebView2**：求稳保底盘（放弃摘除，只拿 E2/E3 收益）。

**PoC 约定**：用候选渲染我们最复杂静态页面（设置面板或会议首页），实测内存与
保真度。从零手写引擎已否决（Ladybird 全职团队 2026 年 web 兼容 44.56% 佐证）；
**组装式（P2，§5）是「手写」诉求的正解**。

## 5. GUI 渲染自研工作台（实施分支，2026-09-27 启动）

- **分支**：`gui/renderer-poc` @ `.worktrees/gui-renderer`（用户 worktree 并行
  开发惯例）；主仓不动。
- **技术栈（P2 组装路线）**：`wgpu`（光栅，Zed 2026-02 迁移实证）+
  `cosmic-text`（文字 shaping/回退/bidi，COSMIC 桌面生产在用）+ `Taffy`（flex
  布局，Zed/Dioxus 在用）；备选基座 Direct2D+DirectWrite（windows-sys feature
  零新 crate，P1 姿势）。
- **里程碑（每阶段 = 专栏一章，产出物进 CrabPad E4）**：
  - M1：winit 窗口 + wgpu surface + cosmic-text 中文/西文混排光栅（`--shot`
    出图校验，零交互依赖）；
  - M2：Taffy 布局驱动分栏 + 矩形控件雏形 + resize 重排；
  - M3：输入/选区雏形 + **IME spike**（组合态光标——全程最大风险点，独立验证
    不并入主线）；
  - M4：架构对照笔记（gpui / Floem 归档代码 / Blitz 的 model-view 分层），产出
    E4 决策数据（内存/保真/工时三轴）。
- **验证纪律**：每里程碑带数字（进程内存/帧时延/PNG 产物），复用 smoke-mem 与
  `--shot` 方法论；「带数据的手写渲染实录」同时即用户拟写的技术专栏素材。

## 6. 路线（E0-E4）

| 期 | 内容 | 状态 |
|---|---|---|
| E0 | 高亮 100% 插件化（16 语言 monarch 迁系统插件）、Monaco 纯内核化、vendor 冻结 | ✅ 2026-09-26 |
| E1 | 内核防腐层（EditorKernel 接口，4 消费文件改走统一入口；diff 抽 kernel.diff 契约） | 待启动 |
| E2 | 自研 JS 内核 MVP（虚拟滚动 + Monarch 兼容 Worker 引擎；IME 先行 spike） | — |
| E3 | Diff/撤销/多光标/大文件虚拟化重写 | — |
| E4 | 渲染底座三选一（§4.1）；Monaco 摘除（收益 ~6MB vendor + renderer 瘦身） | 门口 |

## 7. 风险与回退

| 风险 | 级 | 缓解 |
|---|---|---|
| 中文 IME（组合态/候选窗） | 高 | M3 前置独立 spike，不并入主线 |
| Diff 引擎正确性 | 高 | E1 钉死 kernel.diff 契约；Monaco 输出做黄金对照 |
| 撤销栈契约（pushEditOperations 单步回退） | 高 | 契约文档化 + 用例矩阵 |
| 开源框架人事风险（Floem 归档/Dioxus 被雇） | 高 | 只押组件不押框架；E4 三候选 PoC 定夺 |
| 插件生态兼容 | 中 | Monarch JSON 100% 兼容 + ctx API 不动 |
| 大文件重写回归 | 中 | E3 前保留 Monaco 大文件路径 + 冒烟矩阵 |

回退：全程 Monaco 可用（E1 起双内核并存）；任何一期验收不过即停在该期，产品
不受影响。

## 8. 插件按需加载/单插件驻留（约束 2 细化）

- 静态贡献启动期零成本（现状已是：P6 mergeStaticContributions 只读 manifest）；
- 激活点收敛三类：首个该语言文档（tokenizer）、命令触发（formatCommand）、预览
  打开（previewers）；main.js 首次命中才执行，system 插件装载保持串行（AMD 竞争
  教训）；
- 卸载：最后一个该语言文档关闭时 dispose——Monaco 期只释放 JS 引用（factory 无
  unregister），Worker 级卸载留 E2；**如实标注，不假装 Monaco 下已可完全卸载**。

## 版本注记

- v1.0（2026-09-27）：收敛定稿。合并 2026-09-26/27 讨论补丁（原 §0 现状盘点/
  §0.5 内存账本/§0.6 引擎评估三轮）+ 新增 §5 工作台；决策记录全文迁移至 §2/§4，
  补丁式原文废弃。Monaco 依赖面/深依赖三座大山/Monarch 资产平移等盘点结论
  （原 §0）已由实践验证（E0 完成）并入 §4/§6，不再单列。
