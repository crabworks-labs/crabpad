# 渲染路线论证 PoC 归档说明（2026-10-19）

> **定位**：`embed-poc` / `gpui-poc` / `servo-spike` / `vline-spike` 是 2026-09-26～10-01
> 渲染底座选型期的**独立论证工程**，各自是独立 Cargo 包（不属于 `gui/` 与新架构构建链）。
> 选型已收敛（2026-10-01 M4 决策门：自研栈 `gui-poc` 双判据全过），四个 PoC 的**代码**已
> 完成历史使命。本文按「**只保留最终论证结果**」的要求落盘其结论，代码随归档删除。
>
> **删除边界**：只删这四个目录及其 `target/` 构建残留；**不删**任何 spec/report 文档
> （`docs/superpowers/specs/**` 全部保留，它们承载论证过程与数据），**不删** `gui/`、`ui/`、
> `src/`、`tools/`、`testdata/`、`examples/`、`assets/`。
> 需要复跑某个 PoC 时：`git show <archive-commit>:<path>` 或 `git checkout <archive-commit>~1 -- embed-poc/`。

---

## 1. 决策门结论（最终结果，保留）

出数依据 `2026-10-01-M4-decision-gate-report.md`，判据冻结于实现方案 v1.2：

| 判据 | 阈值 |
|---|---|
| 空闲 Private（自进程私有提交） | ≤150MB |
| 20 万行场景内存增量 | ≤50MB |

| 候选 | 空闲 Priv | 空闲 WS | 20 万行增量 | 判定 |
|---|---|---|---|---|
| WebView2 基线（现役） | 236~254 | 440 | +209（低内存模式 +163） | 全 ✗ |
| **Servo（libservo）** | 264.6~265.8 | 263.5~264.4 | **+248~288** | 空闲 ✗ / 增量 ✗ |
| **gpui-ce 0.2.2** | 145.9~152.9 | 84.2~91.7 | **+2094~2148** | 空闲 ✓ / 增量 ✗✗（爆表 42×） |
| **自研栈 `gui-poc`** | **100.6** | **152.5** | **+16.7（M5 复测 +31.1）** | **双 ✓** |

**结论**：选型 = 自研栈（wgpu + cosmic-text + Taffy + 自绘 VLine 外壳）。
对现役 WebView2 基线的改善：空闲 WS **−65%**（152.5 vs 440）、20 万行增量 **−92%**
（+16.7 vs +209，约 1/12）。

---

## 2. 各 PoC 的结论与「为什么删」

### 2.1 `gpui-poc`（126 行，3 个 git 追踪文件）

- **回答的问题**：Zed 的 gpui-ce 能否作为渲染底座。
- **结论**：**内存判据出局**——20 万行增量 +2094~2148MB（阈值 50MB 的 **42 倍**）；
  空闲 Priv 145.9~152.9 虽过 ≤150 线，但大文件场景直接爆表。另据调研复核
  （`2026-09-27-render-roadmap-research-validation.md` 记分卡 #2）Zed 官方已宣布
  「GPUI development is getting major brakes」，社区 fork gpui-ce 接棒，生态风险上调。
- **删除理由**：结论已进入决策门报告 §2 表格与 §2.1 核算，代码只是一次性测量台架。

### 2.2 `servo-spike`（953 行，5 个追踪文件，59351 个文件含 target）

- **回答的问题**：嵌入 Servo（libservo）能否既省内存又拿到引擎所有权/分发韧性/a11y。
- **结论**：**内存不是它的卖点**——空闲 Priv 264.6~265.8（阈值 150，✗）、
  20 万行增量 +248~288（阈值 50，✗）。引擎所有权、分发韧性、a11y 的价值成立，但在
  「低内存」这条验收级硬约束下不满足。另 `2026-09-27` 调研记分卡 #12 佐证：
  Servo 是**组件级非成品**（Ladybird 同类仍 pre-alpha）。
- **删除理由**：同上；且 59351 个文件里 59346 个是 `target/` 构建残留。

### 2.3 `embed-poc`（738 行，11 个追踪文件）

- **回答的问题**：把既有 WebView2 壳**内嵌**到自研壳里的可行性（子窗口嵌入、输入转发、
  枚举、缩放、截图）。
- **结论**：可行性成立但**不解决内存地板**——WebView2 多进程底盘 ~400MB 是地板
  （见 `2026-09-26-editor-kernel-roadmap-design.md` §2 内存账本：S0 空闲 440MB WS 中
  底盘占 90%，页面 JS 堆仅 18MB）。E4 候选 3「Fixed Version + WebView2」也仅 Windows
  成立（macOS WKWebView 锁 OS 版本、Linux WebKitGTK 问题多）。
- **删除理由**：结论已在 `2026-10-01-E5-product-integration-issues.md`（6 处引用处均有
  文字结论）与内核路线设计 §2 保留；`smoke_*.py` / `enumwin.ps1` / `shot.ps1` 是一次性
  取证脚本。

### 2.4 `vline-spike`（149 行，5 个追踪文件）

- **回答的问题**：自绘 VLine 外壳（标题栏/菜单栏/标签栏/状态栏 + 样式引擎）的渲染路线
  可行性。
- **结论**：**可行，且成为选定路线**——当前新架构 `gui/src/vline/`（`sheet.rs` CSS 引擎 +
  `host.rs` + `paint`）就是这条 spike 的产品化结果；`gui/tools/vue-nativec/coverage-sheet.py`
  仍在用它建立的「CSS 类 → 规则链」口径做样式覆盖率。
- **删除理由**：**代码已演进为 `gui/src/vline/` 正式实现**，spike 原版是它的雏形；
  保留会形成「两套 VLine 外壳」的认知负担。

---

## 3. 保留清单（论证结果的载体）

| 文件 | 承载什么 |
|---|---|
| `2026-09-26-editor-kernel-roadmap-design.md` | 路线设计定稿（约束、内存账本、候选比较） |
| `2026-09-27-render-roadmap-research-validation.md` | 全网证据复核 13 项记分卡（一手来源） |
| `2026-09-28-editor-render-implementation-plan.md` | 实现方案 v1.2（判据冻结、M1~M5 步骤） |
| `2026-10-01-M4-decision-gate-report.md` | **决策门实测数据与裁决输入** |
| `2026-10-01-E5-product-integration-issues.md` | 产品化集成问题清单（embed/vline 引用处） |
| `2026-10-14-gui-poc-parity-ledger.md` | 新架构 ↔ 老架构对齐台账（持续更新） |
| 本文 | 四个 PoC 的结论摘要与可复跑指引 |

---

## 4. 复跑指引（若将来需要重测）

四个 PoC 都是独立 Cargo 包，与 `gui/` 无依赖关系：

```powershell
git checkout <archive-commit>~1 -- embed-poc/   # 或 gpui-poc/ servo-spike/ vline-spike/
cd embed-poc && cargo run --release              # 各自 README/main.rs 顶部有用法注释
```

测量口径必须沿用 M2.0 测量学（PSAPI 自进程采样、启动稳定 5s 后 3 次取中位），
否则与 `2026-10-01-M4-decision-gate-report.md` 的表格不可比。
