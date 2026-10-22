# E5 产品整合策略（议题文档）

> 2026-10-01 立项。**前置**：M4 决策门已关闭（用户拍板采路径 ① —— 接受自研栈为渲染底座）。
> 本文档承接实现方案 §3/§4.2/v1.1-v1.18 注记中所有标注「E5」的议题，把散点收敛为可拍板的
> 决策清单。
>
> **性质**：议题登记 + 决策呈请。**不含实施**——逐项拍板后各自立项施工。

---

## 0. E5 的定位

M/K 两系列交完的是**编辑器内核 + 渲染管线**（可独立验证的纯 Rust 件）。E5 要回答的是：
**这些东西怎么装进 CrabPad 这个产品**——宿主循环如何编排、非编辑器区（chrome）归谁渲染、
Monaco 怎么摘、怎么分发、以及丢失的能力（a11y/多标签/剪贴板）如何取舍或补齐。

**铁律前提**（沿用实现方案）：
- 铁律 4：控件不蠕变（防滑向自研 UI 框架）——除非 V 线立项（见 2.3）。
- 硬性约定：桥协议 / COM 声明权威 / 单消息循环（E5 若动循环须显式批准）。

---

## 1. 宿主循环整合（三选项拍板）

现状：CrabPad 是 P0 遗产的 **Win32 单消息循环**（`src/main.rs` wndproc + GetMessageW）。
自研栈是 **winit 事件循环**。两者必须共存。设计规格 §4.2 三选项：

| 选项 | 内容 | 成本 | 风险 |
|---|---|---|---|
| **a** | CrabPad 主循环换 winit | 大——动 P0 遗产（wndproc/NCCALCSIZE/CHITTEST/拖放/单实例全依附） | 高（回归面大） |
| **b** | **编辑器子窗独立线程 + 自有 winit loop，与宿主 Win32 loop 共存（消息转发）** | 中 | 中（跨线程消息/焦点/IME 协调） |
| **c** | gui 以子进程/DLL 集成 | 小 | 高（进程间通信税重、IME/焦点断裂） |

**设计倾向 = b**（v1.5 起三循环编排：Servo loop × winit 编辑器 loop × Win32 shell）。

**Spike 实证（2026-10-01，embed-poc 已定案）**：
- **b'（同线程混合泵）排除**：winit 0.30.13 源码查证 `EventLoopExtPumpEvents::pump_app_events`
  仅 macOS 实现，Windows 无——「宿主 GetMessageW 内调 pump_events」官方不支持。
- **b-原（编辑器子窗独立线程 + 自有 winit loop）五点全过**（embed-poc，手写宿主
  GetMessageW + `with_parent_window` WS_CHILD 子窗 + wgpu 30 Vulkan）：
  ① 子窗嵌入落位精确（自治布局 0,60 884x501）；② wgpu surface 从子窗创建/首帧/
  Resized reconfigure 零错误；③ 几何同步链路（宿主 WM_SIZE → SetWindowPos → 子窗
  884x501→1174x629 精确跟随）；④ 退出协调（宿主 WM_DESTROY → 子窗 WM_CLOSE →
  CloseRequested → winit exit → join=true，多轮复现）；⑤ 双循环同进程共存互不扰。
- **跨线程创建教训**：`WS_CHILD` 创建期间系统向父窗口**同步 SendMessage**
  （WM_PARENTNOTIFY 等）——父线程不泵消息则 `create_window` 阻塞至泵恢复
  （spike 中宿主 sleep 轮询致 resumed 拖到 5s；宿主直接进 GetMessageW 后 0.0s）。
  CrabPad 宿主常驻消息循环，真实集成无此问题；**集成施工铁律：宿主线程必须持续泵消息**。
- **子窗自治布局定案**：初始布局由编辑器线程 resumed 内自按宿主客户区 SetWindowPos
  （时序无关），宿主 WM_SIZE 只管后续变化——比「宿主轮询驱动」鲁棒。
- **留真机人工清单**：呈现可见性（clear 色上屏）、焦点切换、键盘/IME 注入——
  本沙箱三重环境限制（gui-poc 本体窗口抓屏同样全黑 = Vulkan 呈现对沙箱屏幕 DC
  不可见；SendInput 注入不达窗口；PowerShell P/Invoke FindWindow 失灵而 Python
  ctypes 正常），非代码问题；M3 IME 本就真机验证，口径一致。
- **E5 呈请**：~~确认 b 或另选~~ **已定案 b-原（2026-10-01，两 spike 实证后拍板，
  用户拍板直达终态不设中间态交付点）**。

---

## 2. chrome 归宿（四个候选）

非编辑器区（菜单栏/状态栏/设置面板/侧栏/多标签/对话框）现在**全是 HTML**。自研栈只有
编辑器内核——chrome 怎么办是 E5 最大的独立决策。

### 2.1 中间态（最可能形态）：编辑器原生 + chrome 留 Servo/WebView2

- 收益：编辑器内存差（K5 大文件 +16.7MB vs +209）落袋，chrome 沿用现成 HTML（零重写）。
- 代价：仍背引擎底盘（Servo 265 / WebView2 236）——内存地板 = 引擎底盘 + 编辑器增量。
- 这**正是 M4 对撞表 v0 的「部分摘除中间态」栏**要测的形态（v1.1#6，尚未实测）。

### 2.2 全原生：chrome 也自研

- 收益：彻底去引擎，内存地板 = 自研栈 100.6MB。
- 代价：**UI 框架级工作量**（按钮/菜单/树/弹层/表单 + 焦点/键盘/a11y + CSS 视觉体系）
  ——单兵月级，且**与铁律 4 正面冲突**（这就是为什么铁律 4 存在）。

### 2.3 V 线（Vue-native）：Rust 内嵌 QuickJS 跑 Vue 渲染函数

- 形态：rquickjs（MIT，个位数 MB 无 DOM）+ `@vue/runtime-core` + `createRenderer`
  自定义渲染器 → 自研控件层（Taffy + wgpu）。SFC 开发机编译为纯 JS。
- 先例：NativeScript-Vue 3 / Taro3 / Remax；Weex（Apache 退役 = 警示）。
- 存活面：组件模型/props/emits/slots/composables/Pinia；死亡面：一切碰 DOM 的组件库、
  完整 CSS（只保 flex 子集）、浏览器 API（逐桥接）。
- **采纳 = 撤销铁律 4 + 立项控件工具包**（单兵月级，IME 风险叠加）。
- **技术悬崖已排除（2026-10-01，vline-spike 10/10 PASS）**：rquickjs 0.14 +
  Vue 3.5 production bundle（191.6KB esbuild CJS）在 QuickJS 完整工作——Proxy
  响应式 / computed / watch / 组件嵌套（setup+expose+emits）/ Promise 微任务调度
  （`execute_pending_job` 驱动）/ createRenderer patch 序列（首帧/增量/合并/卸载）
  全部正确。现役 UI 零 ElementUI 依赖（手写 22 组件 + vue/pinia 两依赖），
  「UI 端不重写」在组件逻辑层成立、样式需控件层适配（flex 子集 + CSS 变量映射 +
  每个输入控件接 IME）。**QuickJS（非 V8）兼容性风险正式关闭**。
- 现状：~~登记为候选非承诺~~ **用户拍板直达终态（2026-10-01）：chrome 走 V 线，
  不设中间态交付点**；全量施工（控件工具包 + 22 组件适配 + 桥通道 QuickJS 化）
  月级，期间 WebView2 主线照常维护，最后一次性切换。

### 2.4 Servo 保留为 chrome 引擎（推荐中间态）

v1.5 已收敛「chrome 归宿首选 = Servo」，理由：引擎所有权/分发韧性（消除 WebView2
Runtime 系统依赖，政企内网韧性 +1）/a11y 有路径（AccessKit）。代价：内存非卖点（空闲
265 > WebView2 236）、API churn（钉 crates.io 版本 + vendor）、安全更新自跟月度、单进程
崩溃（watchdog 预案）。

### 2.5 E5 呈请（chrome 归宿）

推荐 **分两阶段**：先 2.1 中间态（编辑器原生 + chrome 留引擎）落袋编辑器收益、零重写；
再评估 2.4（chrome 换 Servo）或 2.2/2.3（全原生 / V 线）作为后续。**关键输入缺一项**：
中间态联合实测内存（2.1 尚未出数）。【待拍板 + 补测】

---

## 3. Monaco 摘除节奏（含第二消费方清点）

摘除对象**不止主编辑器**（v1.1#7）：
- **主编辑器**：K 系列已覆盖（K1 doc / K2 txn / K3 find·diff / K4 monarch / K5 窗）。
- **会议纪要 NotesPane**：Monaco 第二实例（笔记面板）——归宿？
- **文件对比 DiffEditor**：K3 只产 diff **数据**，**视图渲染**不在 K3 范围——需单独排期，
  或保留 Monaco 仅供 diff 过渡。
- **预览/插件**：Markdown 预览（marked+DOMPurify）、插件 ctx 在 WebView 内跑 JS——
  这些是 chrome 侧，随 chrome 归宿定。

**E5 呈请**：Monaco 摘除是否分期（主编辑器先行，NotesPane/DiffEditor 过渡期保留 Monaco）？
【待拍板】

---

## 4. 分发矩阵（含随包字体）

- **随包字体**：D5 定「全平台随包 Noto Sans SC 子集（OFL）兜底」+ 等宽子集
  （JetBrains Mono / Cascadia Code，OFL）。字体不入库（OFL 文本入库），
  `tools/prepare-fonts.ps1`/`subset-font.ps1` 下载固化。
- **自研栈分发**：wgpu 后端按平台 feature（Windows vulkan-only + MemoryUsage，
  dx12 fallback 需回测 +66）；Servo 若入列须 vendor/钉版本。
- **三平台**：Windows 先行（IME PASS）；mac/Linux 待设备（IME 文献结论）。
- **体积**：单文件 exe 传统（build.rs 内嵌）；自研栈 + 引擎的最终体积待整合后测。

**E5 呈请**：分发矩阵终版随 chrome 归宿定（引擎去留决定体积/依赖面）。【待拍板·依赖前置】

---

## 5. 丢失能力取舍（自研栈归零项）

| 能力 | Monaco/WebView2 现状 | 自研栈 | 处置 |
|---|---|---|---|
| **无障碍（a11y）** | Monaco 自带屏幕阅读器/高对比 | **归零** | E5 须明示取舍或排期（政务场景尤其）；Servo 的 AccessKit 有路径 |
| **多标签/多文档** | 现役 HTML 标签栏 | 需自研或留 chrome | 随 chrome 归宿定 |
| **剪贴板** | 浏览器 API | 需 arboard（MIT/Apache） | M3 未做（v1.1#10 已登记）；排期 |
| **双击选词 / Delete 键** | Monaco 内置 | M3 未做（如实） | 补排期 |
| **查找 UI** | 现役 FindPanel | K3 有引擎，视图需自研 | 补排期 |

---

## 6. 主题系统补齐

M5 只做最小主题（dark 先行）。CrabPad 三底座（light/dark/green）在自研栈**无对应物**——
E5 前须补齐三底座 token class→颜色表（v1.1#4）。

---

## 7. 决策清单（汇总待拍板项）

| # | 议题 | 选项 | 状态 | 前置 |
|---|---|---|---|---|
| 1 | 宿主循环整合 | a 全换 winit / b 子窗独立 loop / c 子进程 | **✅ 已定案 b-原**（2026-10-01，embed-poc spike 实证；b' 经 winit 源码查证排除） | 无 |
| 2 | chrome 归宿 | 2.1 中间态 / 2.2 全原生 / 2.3 V 线 / 2.4 Servo | **✅ 已定案 2.3 V 线直达**（2026-10-01 用户拍板；vline-spike 10/10 排除 QuickJS 悬崖） | ~~议题 1 产出~~ 已闭环 |
| 3 | V 线 spike | 排期 / 不排 | **✅ 已完成**（vline-spike） | — |
| 4 | Monaco 摘除节奏 | 一次摘 / 分期（NotesPane/DiffEditor 过渡） | 待定（随全量施工排期定） | — |
| 5 | 分发矩阵 | — | 待定（V 线定案后 = 无引擎依赖，随包字体 + wgpu feature） | 已解锁 |
| 6 | 主题三底座 | — | 待定（M5 只 dark，施工期补 light/green） | 无 |
| 7 | 丢失能力（a11y/剪贴板/双击选词/查找 UI） | 补齐 / 明示放弃 | 待定（a11y 归零需明示取舍） | — |

---

## 8. 与止损/备胎的关系

- Z 备胎（CM6-WebView 换核线）触发条件未满足（IME Windows PASS 已达成、K2 corpus 收敛、
  无 3 个月硬期）——**Z 线不预做**。
- 12 周止损复盘点：M4 已提前过门（M1→M5 ~8 工作日），止损未触发。

---

## 9. 呈请摘要（给用户）

**2026-10-01 更新**：用户拍板**直达终态**（不设中间态交付点）——chrome 走 **V 线**
（原生 Rust 展示现有 Vue 组件，彻底放弃 WebView2 Runtime），执行分两步验证后全量施工：

1. ✅ **议题 1 定案 b-原**（embed-poc spike：嵌入/几何同步/退出协调全过，
   b' 经 winit 源码查证排除——pump_events 仅 macOS）
2. ✅ **V 线悬崖排除**（vline-spike 10/10：rquickjs + Vue 3 完整工作）
3. **全量施工（待启动）**：控件工具包（Taffy+wgpu 控件节点）→ 22 组件逐个适配
   （逻辑零重写/样式适配）→ 桥通道 QuickJS 化 → Monaco 摘除（主编辑器 + NotesPane
   + DiffEditor 视图）→ 主题三底座 → 剪贴板/双击选词/查找 UI 补齐 → a11y 取舍明示
   → 真机人工清单（呈现可见性/焦点/IME——沙箱三重环境限制无法自动验证）

替代路径存档（已被直达决策取代，留作回退参考）：中间态内存估算 Servo 265+~17≈282 /
WebView2 236+~17≈253；中间态联合实测须议题 1 整合 PoC 先行——embed-poc 即该 PoC，
若未来回退中间态可直接复用。
