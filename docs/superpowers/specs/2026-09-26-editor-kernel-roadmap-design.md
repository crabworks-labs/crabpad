# CrabPad 自研编辑器内核路线设计（2026-09-26）

> 状态：路线规划（本期不实施内核）。本文件回答「废弃 Monaco 全面自研 + 语言能力
> 插件化」怎么做、分几期、每期验收什么、风险在哪。
> 用户硬性约束（2026-09-26 补充）：**低内存占用；打开当前文档只加载一种插件；
> 任何情况不能卡死（插件/大文档不得阻塞主线程）；切换顺滑**。

## 0. 现状盘点（探查结论，2026-09-26）

- 应用对 Monaco 的依赖已高度收敛：`monaco.ts` 装载单例 + `monaco-env.d.ts` 类型契约
  （274 行，声明了本项目用到的全部 API 面）+ 4 个消费文件（`documents.ts` /
  `EditorHost.vue` / `FindPanel.vue` / `MergePane.vue`）。插件只触达 monarch 高亮 /
  嗅探 / 粗粒度编辑 ctx。
- vendored Monaco 体积 7.8MB（git 跟踪的 118 文件手工裁剪集）：editor 内核 2.3MB +
  editor.main.css 344KB + assets/ worker 2.7MB + basic-languages 全家 90 语言 chunk ~1MB +
  toggleHighContrast 1.3MB（死重但静态依赖不可删）。
- 语言高亮体系：**P6 系统插件的 `languages[].monarch` 管线**（plugin.json 清单 +
  `registerPluginLanguage` → 内核 `register` + `registerTokensProviderFactory` 惰性 +
  `onLanguageEncountered` 装 conf）。2026-09-26 起，原 monaco.ts 硬编码的 16 语言
  monarch 已全部迁入 6 个系统插件（`tools/extract-monarch.mjs` 提取，RegExp→source
  字符串化；`tools/tree-shake-analyze.mjs` 做依赖可达性分析）——**语言识别/高亮从此
  100% 由插件管线承载**，Monaco 退化为纯编辑内核。
- **深依赖三座大山**（自研要重写的）：Diff 引擎（MergePane 完全建立在
  `getLineChanges`/`onDidUpdateDiff` 上，含字符级对齐）；撤销栈契约
  （`pushEditOperations` 单步回退被格式化/合并/行操作普遍依赖）；中文 IME + 排版
  （零代码、纯行为依赖——折行/等宽网格/CJK 字形链）。
- **90 个 Monarch JSON 语言资产可平移**（Monarch 是纯正则状态机格式）——这是
  「自研但不丢生态」的关键解耦点。

## 0.5 内存账本（2026-09-26 实测，`ui/smoke-mem.mjs` 便携沙箱分阶段采样）

任务管理器口径 = 进程树 WorkingSet 合计（专用工作集 Private 在括号内）：

| 场景 | 默认（GPU 开） | 低内存模式（--disable-gpu） |
|---|---|---|
| S0 空闲（0 标签） | 440MB（P 236） | **391MB（P 162）** |
| S1 开 1 个 md | 483MB（P 282） | 418MB（P 183） |
| S2 开 11 个文件 | 517MB（P 316） | 442MB（P 196） |
| S3 +20 万行大文件 | 649MB（P 448） | 554MB（P 306） |
| S6 全关回空闲 | 533MB（P 321） | 469MB（P 222） |

构成拆解（S0，默认）：
- **WebView2 多进程底盘 ≈ 400MB WS / 220MB Private**（browser 134 + GPU 96 +
  renderer 105 + network/storage/utility 67）——**占空闲内存的 90%**，与页面 JS 无关；
- 页面 JS 堆仅 **18MB**（Monaco 实例 + Vue 全家在内）——「重写页面引擎」吃不到大盘；
- crabpad 宿主 38MB；
- WS 与 Private 的 ~200MB 差值 = Chromium DLL 共享映像页（多应用共享，边际成本低）。

**结论与杠杆排序**：
1. **低内存模式开关（已落地）**：`editor.lowMemory` → 宿主启动追加 `--disable-gpu`
   （GPU 合成进程 96→44MB），空闲 -50~77MB；代价 = 滚动/动画软件光栅。默认关
   （滚动手感优先），设置面板「存储」分组开启，重启生效。
2. **大文件虚拟化（E3，重写最大单点收益）**：20 万行文件 renderer +138MB（model
   只装 500 行窗，放大来自 Monaco 渲染层/行元数据与 V8 不还页）——自研 content
   provider 免整载后预期降到 <10MB。
3. **自研内核（E2-E4）对空闲内存的直接收益有限**：Monaco idle 的 JS 堆仅 18MB，
   全部摘除预计省 30-60MB WS；**底盘 300MB+ 是 WebView2 的地板**，只有
   `ICoreWebView2.TrySuspend`（最小化时挂起 renderer，需扩 HostApi.h COM——冻结面
   须用户确认）或换原生渲染才能突破。
4. 已有 mem-guard（60s 周期、超 editor.jsHeapMB 上限 EmptyWorkingSet 换出）维持现状。

## 0.6 引擎评估与跨机器策略（2026-09-26 讨论结论，已用户逐项确认）

**用户决策：C 档（换轻量 web 引擎：Sciter/Ultralight/Servo/CEF）否决，不再考虑。**
否决理由（留档防重提）：① Sciter/Ultralight 缺 Monaco 依赖的完整 DOM/Range/Web
Workers——等于强制自研内核，却背上私有脚本语法整体重写 UI；② Sciter 商业许可
昂贵（HN 报道大厂约 $200k 档）、Ultralight 同为收费授权；③ Servo 官方仍标注
experimental，仅承诺「受控环境」，JS 重的应用会崩（Monaco 正是天花板场景）；
④ CEF 内置 Chromium，体积与内存反向更差。**结论：要自研就走 D 档正路，C 档是
「付出 D 的成本拿残血 HTML」。**

剩余决策树：**A（现状+knobs，已交付）→ B（TrySuspend，待确认扩 HostApi.h）→
E1-E3（公共前置）→ E4 门口再决策 D 档**。

**E4 门口候选更新（2026-09-26 全网调研，用户发起「手写/搜索渲染引擎」）**：
- **Blitz（Dioxus Labs）为 D3 候选之一，节奏风险在案（2026-09-27 复核降级，
  撤「首选」）**：纯 Rust HTML/CSS 引擎（Stylo CSS + Taffy 布局 + Parley 文字 +
  Vello GPU 渲染的组装式实现），**无 JS 无多进程**，定位恰为「原生应用 UI/
  markdown 渲染」，跑**真 CSS**（现有 Vue 界面设计语言可近乎原样平移，设计税
  远低于 gpui）。**复核结论（用户实地观察触发）**：仓库零 GitHub release（版本
  随 Dioxus/crates.io），crates.io 发布间隔长被生态调研点名；提交持续到
  2026-06 但成熟度口径在 pre-alpha/beta 间摇摆，社区存在与 Servo 整合的路线
  讨论；官方 2026 production-ready 目标大概率跳票。**含义：不押 Blitz 时间表；
  E4 PoC 时若仍是「有提交没发版」状态，实际候选收敛为 gpui 或保 WebView2
  （Fixed Version）。**其余代价不变：会议工作台级界面无人验证、插件 JS ctx 需
  替代、内存优势待 PoC。
- 其余在研引擎均不适配：Ladybird/LibWeb 无嵌入 API（web 平台兼容 44.56%，
  alpha 目标 2026）；Flow/Vaev 极早期 from-scratch；litehtml 停留 CSS2。
- **E4 前置 PoC 约定**：用 Blitz 渲染最复杂静态页面（设置面板或会议首页），
  实测内存与保真度，与 gpui 方案、Fixed Version+WebView2 三选一供数据。
- 「从零手写引擎」否决：Ladybird 全职团队 2026 年才到 44.56% 兼容佐证工程量；
  组装式（Blitz 路线）是手写诉求的正解。

**渲染组件分层调研（2026-09-27，用户发起「70%+ 成熟度 GPU 方案」搜索）**：
- **重要人事信号**：Floem（Lapce 的框架）2025-11-26 归档；Dioxus 核心团队被
  Cognition（Devin）雇用（2026-09 报道）——Blitz 放缓的人事解释，开源 GUI 框架
  人事风险再次应验 → E4 决策押「组件成熟」不押「框架承诺」。
- **分层成熟度清单（≥70% 线）**：光栅基座 = Direct2D+DirectWrite（OS 级 100%，
  windows-sys feature 零新 crate，与本仓手写 COM 文化契合）/ wgpu（90%+，Zed
  2026-02 迁移实证）/ Skia（100%，~10MB 二进制代价）；文字 = DirectWrite /
  cosmic-text（~75-80%，COSMIC 桌面生产在用）；布局 = Taffy（~85%，Zed/Dioxus
  在用）；整框架过线仅 egui（85%+）与 Slint（85%），gpui ~70%（无内置文本输入
  控件），iced 70-75%。
- **「翻版」三条姿势**：P1 = Direct2D+DirectWrite+Taffy+自写控件（零新依赖，
  自研量最大）；P2（主候选）= wgpu+cosmic-text+Taffy+自写控件，**架构翻版对象
  = gpui 与 Floem 归档代码**（编辑器场景身经百战）；P3 = egui/Slint 整取
  （最快，设计语言被锁）。
- 专栏产出路线（用户提议，顺系统管线分层）：基座→文字→布局→控件/主题→IME，
  每篇带实测数据（内存账本/CDP 冒烟方法论复用），产出物直接进 CrabPad E4。

配套结论：
- **WebView2 物理阉割不可行**（微软签名系统组件，Fixed Version 也删不动核心）；
  **行为阉割仅 20~50MB** 且 WebView2 出厂已关大批浏览器功能。Edge 私有 feature
  名跨版本脆弱（正是「换电脑效果不一样」的来源）——**激进阉割否决**，只用跨
  版本稳定的标准 flags（--disable-gpu/--js-flags/后台网络类）。
- **跨机器一致性分两层**：层 1 版本漂移 → Fixed Version 随包固定运行时可解
  （零 COM 成本——冻结接口 `CreateCoreHostEnvironmentWithOptions` 首参即
  `browserExecutableFolder`；代价 = 安装包 +100~150MB 压缩级 + 安全更新责任
  自担；webview 只渲染本地内嵌内容，攻击面小）。层 2 硬件/系统差异（GPU/驱动/
  字体/DPI）任何架构都有，`--disable-gpu` 已消灭最大差异源，绝对值 ±20% 浮动
  接受。**Fixed Version 是否随包 = 待用户决策**（可做成便携版带/安装版
  Evergreen 的可选形态）。
- 设计保真结论重申：D3 依赖现代 GPU UI 框架可达 ~90% 现代感，但「像素级一致 +
  迭代速度不变」过不了（用户 2026-08-28 转 WebView2 的原始动因依然成立，且
  AI agent + Vue/CSS 的迭代闭环是本项目开发模式的命脉）——UI 层保持 Web。

## 1. 非功能硬性约束（用户定，验收级）

| 约束 | 落地语义 | 验收口径 |
|---|---|---|
| 低内存占用 | 单文档内存 ≤ 当前 Monaco 基线的 60%；10 万行文档模型内存有界（分块/虚拟化），不因行数线性膨胀 | 打开 100MB 日志 vs 现版本，tasklist RSS 对比报告 |
| 打开当前文档只加载一种插件 | 插件**按需激活**：manifest 静态贡献（语言 id/扩展名/图标映射）启动期零成本登记，**插件 main.js 与该语言 tokenizer 仅在首个该类型文档打开时装载**；关闭最后一个该类型文档后插件**可卸载**（dispose 贡献） | 开 .toml 文件，内存里只有 toml 插件装载（Network/定时器断言）；关闭后该插件释放 |
| 不能卡死 | ① tokenizer 与 diff 计算**全走 Worker**（主线程只做渲染）；② 插件 main.js 执行有超时守卫（5s 不响应 = 隔离失败，弹窗不崩主程序）；③ 大文档 tokenize 分片 + 可中断；④ 主线程任何同步操作 ≤16ms（一帧预算） | 注入「死循环插件」与 100MB 文档，UI 仍 60fps 可交互；崩溃插件被隔离、其他插件不受影响 |
| 切换顺滑 | 标签切换 ≤50ms 感知（目标编辑器内容立即出，高亮可晚 1 帧到）；语言切换（嗅探升级）无闪白 | 冒烟：连续切 20 标签，帧时延与肉眼无顿 |

## 2. 四期路线

### E0（已完成，2026-09-26）——高亮插件化 + Monaco 收敛
- 内置 16 语言 monarch 迁入系统插件（`lang/<id>.monarch.json`），monaco.ts 删
  LANG_CHUNKS/registerBasicLanguages；Monarch 装载走统一插件管线。
- **教训记录**：RegExp 在跨 realm 序列化里会被打成 `{}`（vm 沙箱 + JSON.stringify）
  ——提取工具用 `Object.prototype.toString` 判定；vendor 子集是手工裁剪的，
  再裁剪必须先建「懒加载 404 断言矩阵」（本轮已撞坏两次 vendor 后 git restore 回滚，
  vendor 从此视为冻结资产，只增不删）。
- 验收：16 语言 token 区分度冒烟全绿（`ui/smoke-preview.mjs` D 段）。

### E1——内核防腐层（EditorKernel 接口）
把 4 个消费文件改为只调 kernel 接口，Monaco 作为 kernel 的默认实现：

```
interface EditorKernel {
  createModel(text, langId, uri): KernelModel
  createEditor(host, options): KernelEditor
  // 装饰（查找高亮/十字阴影/合并差异行）、撤销栈（pushEditOperations）、
  // 选区/多光标、滚动/可见范围、Diff（getLineChanges 由 kernel.diff 提供）
}
```

- 要点：**Diff 抽成 kernel.diff(diffInput) → 行级 changes**（自研期换 Myers/patience，
  MergePane 只消费 changes）；撤销栈契约以 `pushEditOperations` 语义为准（单步回退）。
- 验收：全部既有冒烟绿 + kernel 层有 fake 实现跑通只读查看场景。
- 风险：大文件模式是围绕 Monaco 的 500 行换窗补偿逻辑——kernel 接口改为
  「虚拟化视口」契约（content provider），大文件逻辑整体重写（见 E3）。

### E2——自研内核 MVP（只读 + 基础编辑）
- 渲染：绝对定位行渲染（虚拟滚动，只渲染视口±2 屏）；输入：contenteditable 的
  text/ime 通道 + 自研选区模型；高亮：**自研 Monarch 引擎**（纯 JS 正则状态机，
  约 600 行，Worker 内跑，行级增量 tokenize 可中断）。
- **插件格式零改动**：plugin.json `monarch` 字段 + Monarch JSON 直接兼容（90 语言
  资产 + toml 示例 + 系统 9 插件全平移）。
- 插件按需激活/卸载（约束 2 落点）：manifest 静态登记 → 首个该类型文档打开时装载
  main.js+tokenizer → 最后一个关闭时 dispose。
- 验收：普通文件（≤5 万行）编辑/选择/查找/格式化全冒烟；中文输入（IME 组合态
  光标不飞）；内存 ≤ Monaco 基线 60%。
- 风险：IME 中文组合态（compositionstart/end + 光标定位）是本项最大不确定点——
  E2 先做只读+英文输入，IME 单独立 spike 验证后再进主流程。

### E3——深能力补全
- Diff 引擎（Myers 行级 + 字符级对齐，Worker 化）替代 MergePane 的隐藏 DiffEditor；
- 撤销栈（分组/合并相邻输入/游标跟随）；
- 多光标底层（列选模式的输入/删除在多光标一致性）；
- 大文件虚拟滚动重写（弃用 500 行换窗补偿，改真虚拟化 content provider——反而比
  移植 Monaco 契约简单）。
- 验收：MergePane/FindPanel/大文件全套冒烟绿。

### E4——Monaco 摘除
- kernel 默认实现切换到自研，Monaco 作为可选回退包（`CRABPAD_KERNEL=monaco`）。
- 体积收益：7.8MB vendor 全摘 → release 减约 6MB（toggleHighContrast/css/html worker
  等死重一并消失）。

## 3. 风险清单（按严重度）

| 风险 | 级 | 缓解 |
|---|---|---|
| 中文 IME（组合态光标、候选窗定位） | 高 | E2 前置 spike：先做最小 IME 原型验证再定主流程 |
| Diff 引擎正确性（合并语义/字符级对齐） | 高 | E1 就把 kernel.diff 契约钉死；E3 用 Monaco 输出做黄金对照（diff 差异只读对比工具） |
| 撤销栈契约（pushEditOperations 单步回退语义） | 高 | E1 契约文档化 + 单测矩阵（格式化/合并/行操作全用例） |
| 插件生态兼容（用户插件在自研内核上的行为差异） | 中 | Monarch JSON 100% 兼容 + ctx API 不动；E2 起全部插件冒烟沿用 |
| 大文件模式重写回归 | 中 | E3 前保留 Monaco 大文件路径；E3 后冒烟矩阵（500 万行/GB 级） |
| 打印/查找面板等周边联动 | 低 | kernel 接口已覆盖这些消费点 |

## 4. 回退与过渡

- 全程 Monaco 可用（E1 起双内核并存，kernel 选择走设置/env）。
- E4 前任何一期验收不过 → 停在该期，Monaco 继续作为唯一内核，产品不受影响。
- 每期结束跑既有全套冒烟（预览/查找/大文件/会议）+ 新增 kernel 冒烟。

## 5. 与「插件按需加载/单插件驻留」的衔接设计（约束 2 细化）

- **静态贡献启动期零成本**：plugin.json 只读 manifest（id/extensions/monarch 路径/
  formatCommand 等），不执行 main.js，不 fetch monarch——**当前已是如此**（P6 起的
  mergeStaticContributions 语义）。
- **激活点收敛到三类**：首个该语言文档打开（tokenizer 装载）、用户触发命令
  （formatCommand 等）、预览打开（previewers）。main.js 仅在以上三点之一首次命中时
  执行；system 插件的 main.js 装载仍保持**串行**（P6 的 AMD 竞争教训）。
- **卸载点**：最后一个该语言文档关闭时 dispose（monaco monarch 的
  registerTokensProviderFactory 无对应 unregister——E1 起在 kernel 层包 disposable；
  自研期 tokenize worker 直接 terminate）。**Monaco 期只能释放 JS 对象引用，Worker 级
  卸载留 E2**——如实标注，不假装 Monaco 下已可完全卸载。
