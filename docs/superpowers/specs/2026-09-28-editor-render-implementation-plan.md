# CrabPad 自研渲染工作台 + 自研编辑内核 实现方案（v1.0，2026-09-28）

> **定位**：实施层施工图。上承《渲染路线设计 v1.1》（`2026-09-26-editor-kernel-roadmap-design.md`，
> 回答 what/why）与《证据复核调研报告》（`2026-09-27-render-roadmap-research-validation.md`，
> 回答「设计对不对」），本文档回答 **how**：技术路线拍板 + 轮子四分法盘点 + 里程碑分解。
> 实施分支 `gui/renderer-poc` @ `.worktrees/gui-renderer`。
> 2026-09-27/28 用户授权隔夜自主完成；§0 决策为本次拍板（标注可推翻项），醒后异议走版本注记回改。

---

## 0. 本次拍板决策一览（醒后可推翻，异议按条回改）

| # | 决策点 | 拍板 | 一句话依据 |
|---|---|---|---|
| D1 | 设计文档表述修正 | Floem「归档」→「低活跃」；gpui 补「官方缓滞、gpui-ce 接棒」；Blitz 补「Cognition 收编」；TrySuspend=ICoreWebView2_**3** | 调研报告 §1.2/§1.5，纯事实修正 |
| D2 | Blitz 候选地位 | **维持候选、不提前除名**（PoC 时刻按判据「有提交没发版即出局」自动执行） | 判据执行零成本，人事信号已在案 |
| D3 | **内核路线（最大分叉）** | **撤销 E2/E3 的 JS 内核路线；内核一次落 Rust（K 系列）；CM6 降为条件触发的备胎（Z 线）** | §1.1 论证：跨平台端局已定，JS 内核是一次性脚手架，最难件（undo/多光标/diff）不写两遍 |
| D4 | E4 三候选 → 平台矩阵 | Windows：自研栈 / gpui-ce / WebView2(Fixed)；macOS/Linux：自研栈 / gpui-ce（系统 WebView 系出局） | WebKitGTK 重灾区、WKWebView 锁版本，WebView 保守路线只在 Windows 成立 |
| D5 | 字体策略 | **全平台随包 Noto Sans SC 子集（SIL OFL 1.1）作确定性兜底**，系统字体（雅黑/苹方）优先链在前 | Linux 无必装 CJK；Windows 的 DengXian/SimHei 是 Feature-on-Demand 不可依赖 |
| D6 | TrySuspend（B 档） | 接口号修正为 _3；维持「待决策」不预做；产品整合期与「最小化即修剪」合并评估 | 官方语义=只省 renderer、可见自动恢复，与常驻计时场景有冲突面 |

---

## 1. 技术路线总纲

**一句话：一套 Rust 自研栈（winit + wgpu + cosmic-text + Taffy）同时承载渲染工作台与编辑内核
（rope 事务模型）；WebView2 + Monaco 降级为 Windows 现役产品的兼容宿主，摘除节奏由 M4 数据
决定；CM6 为条件触发备胎；三平台行为一致性是自研栈的决胜点。**

```
┌─ 现役产品（Windows，不受影响）───────────────────────────┐
│ Rust 宿主壳 + WebView2(Evergreen) + Vue3 UI + Monaco 编辑器 │ ← 收益继续收（低内存模式/最小化修剪）
└──────────────┬────────────────────────────────────────┘
               │ E1 防腐层（挂起→仅备胎 Z 触发时做）
┌─ 本分支施工线（gui/renderer-poc）────────────────────────┐
│ M2 渲染管线 v2 ──→ M3 输入/编辑雏形 ──→ M4 决策门数据包    │
│   ↕ 并行                    ↕ 整合                        │
│ SP  IME spike（Win→mac→Linux 分级）                       │
│ K0 黄金差分 harness ─→ K1 模型 ─→ K2 事务/撤销/多光标      │
│      ─→ K3 查找/diff ─→ K4 Monarch-Rust ─→ K5 大文件窗调度 │
└──────────────┬────────────────────────────────────────┘
               │ M4 数据（内存/保真/工时三轴）
┌─ E4 决策门（平台矩阵）────────────────────────────────────┐
│ Windows: 自研栈 vs gpui-ce vs WebView2(Fixed)             │
│ macOS/Linux: 自研栈 vs gpui-ce                            │
│ 过门 → E5 产品整合策略（宿主循环/chrome 归宿/分发矩阵）      │
└──────────────────────────────────────────────────────────┘
```

### 1.1 D3 论证：为什么撤销 JS 内核、一次落 Rust

1. **端局已变**：跨平台硬约束下，编辑器的终局宿主是原生栈（WebView 系在 macOS/Linux 无
   一致性可谈，调研 §4.1）。原 E2/E3 是「在 WebView 里先用 JS 内核替换 Monaco」的过渡
   脚手架——终局是原生的话，undo/多光标/diff 这三座大山要在 JS 写一遍、再在 Rust 写一遍，
   单兵人力写两遍必拖垮。
2. **JS 内核的收益本就薄**：设计 §2 杠杆排序已认「E2 自研 JS 内核对空闲收益有限」
   （Monaco idle JS 堆仅 18MB）；Monaco 内存痛点在大文件渲染层（+138MB/20 万行），而
   大文件 500 行窗调度在现役 TS 侧已经做了，K5 直接 Rust 化这套已验证逻辑即可。
3. **Monaco 的替换动机不消失**：调研拿到硬数（50MB 文件 JS 堆 385MB、advanced 换行
   4-6GB 不还；硬闸 20MB/30 万行）——但解法改为「原生内核 + 大文件窗调度」，不是 JS 内核。
4. **风险对冲 = 备胎 Z 而非双线并行**：若原生 IME/编辑语义撞墙（触发条件见 §5.1），
   再启动 Z 线（WebView 内 Monaco→CM6 换核，复用原 E1 防腐层设计）保产品交付。
   备胎不预做，只把触发条件和入口设计写死在这里。
5. **E1 的遗产不浪费**：原 E1「EditorKernel 接口清单作业」（装饰/撤销/选区/滚动/Diff 的
   语义盘点）转为 K1 Rust kernel trait 的设计输入；TS 侧改造挂起至 Z 触发。

### 1.2 路线纪律（五条铁律）

1. **Monaco 全程可用**：K 系列每一步以 Monaco 输出为黄金对照（K0 harness），验收不过
   停在当期，现役产品零影响。
2. **数字先行**：每个里程碑带数字 gate（内存/帧时延/PNG 产物），无数字不验收。
3. **IME 不并线**：spike 独立验证，Windows 结论优先，mac/Linux 分级明示。
4. **控件不蠕变**：M2.4 不做清单（按钮/菜单/弹层/阴影动效）继续有效，防滑向自研 UI 框架。
5. **汇报边界**：M/K 系列只背「低内存 + 渲染质量」两条验收；单插件驻留/不卡死/切换
   ≤50ms 属产品整合期，结论不越界。

---

## 2. 轮子盘点（四分法核心结论）

### 2.1 可用——拿来即用（11 件）

| 轮子 | 版本 | 用途 | 许可 | 备注/风险 |
|---|---|---|---|---|
| winit | 0.30.x（钉 0.30.13） | 窗口/输入/IME 事件 | MIT/Apache | 0.31 正重设计 IME API，**钉 0.30 不追新** |
| wgpu | 30.0.1 | GPU 光栅 | MIT/Apache | 无 1.0，major 升级随 Zed 节奏评估；三平台后端齐 |
| cosmic-text | 0.19.x | shaping/换行/字体回退/Buffer | MIT/Apache | 发版慢但 main 活跃（harfrust 已纯 Rust 化）；竖排无（编辑器横向场景不涉及）；长行性能 issue #345 在 M2.1 gate 盯 |
| swash | 0.2.6 | glyph 光栅化（经 SwashCache） | MIT/Apache | CacheKey 按（字体实例+字号）天然分桶 DPI 倍率 |
| Taffy | 0.14（以 Cargo.lock 为准） | flex 布局 | MIT/Apache | Zed/Dioxus/Blitz 生产 |
| etagere | 0.3.0 | glyph atlas 分配 | MIT/Apache | 2026-03 复活，Zed gpui_wgpu 同款；guillotiere 0.7 同作者备选，二选一 |
| ropey | 1.6.x | rope 文本模型 | MIT/Apache | 1218 万下载；**2.0 长期 beta → 钉 1.6**，不追 2.0 |
| imara-diff | 0.2.0 | 行+字符两相 diff | MIT/Apache | Helix 钉死依赖，3276 万下载 |
| similar | 3.2.0 | diff 黄金对照 oracle | MIT/Apache | K3 对拍用，不进产品路径 |
| fontdb | 0.23 | 字体枚举/加载 | MIT/Apache | cosmic-text 依赖，直接复用；`load_fonts_dir` 吃随包字体 |
| sysinfo | 0.3x | 内存采样（M2.0 harness） | MIT/Apache | Private WS 口径 |

（基建小件 pollster/bytemuck 不单列；**CDP 冒烟基建**是现役自产轮子，K0 黄金 corpus 生成器直接复用。）

### 2.2 翻版——有合法源码/设计文档，照着移植（6 件）

| 源 | 许可 | 翻版什么 | 落点 | 红线 |
|---|---|---|---|---|
| vscode `monarchCommon/monarchCompile/monarchLexer`（3 文件 TS） | **MIT** | Monarch 求值器 TS→Rust 移植，插件 monarch JSON 直接吃 | K4 | 保留版权声明；语义 100% 等价，以 token 流差分为准 |
| CodeMirror 6 `history/selection/merge` 源码 | **MIT** | 撤销分组/多 range 选区/Myers diff+降级 的**语义**移植到 Rust（非 JS 依赖） | K2/K3 | 移植语义并写差异说明；Z 备胎触发时才直接 npm 依赖 |
| xi-editor《Rope Science》00-12 + CRDT 事务文档 | Apache-2.0 | 事务（transaction）+ undo group 形式化 → K2 契约文档 | K2 | 设计翻版，非代码 |
| Zed gpui_wgpu 的 atlas+实例化 quad 管线 | 仓库 GPL/gpui crate Apache | **只翻版思路自写实现**（swash 光栅 → etagere 分配 → 实例化渲染） | M2.1 | **不拷 GPL 文件**，架构对照合法、代码复制违 |
| Floem 归档代码 | Apache-2.0 | 编辑器场景架构教材（model-view 分层） | M4 对照笔记 | 设计既有判断，继续有效 |
| cosmic-edit（COSMIC 编辑器） | Apache-2.0 | cosmic-text::Editor 的用法示范（光标/选区/IME 接法） | M3 | 同 crate 生态，姿势参考 |

### 2.3 自研——无现成轮子，必须自己写（9 件）

| 件 | 为什么没有轮子 | 落点 |
|---|---|---|
| 撤销栈（CrabPad 契约：pushEditOperations 单步回退对齐 + undo group） | CM6 语义可参考，但「与 Monaco 行为逐条对齐」的契约只有我们自己钉 | K2 |
| 多光标/列选择 | cosmic-text::Editor 无、winit 无；CM6 有但需 Rust 落地 + Alt+滚轮/Ctrl+Shift+Alt 拖拽等 CrabPad 特有交互 | K2 |
| 大文件窗调度 + 乱序自愈 | 500 行窗/挂起读/请求合并/落窗校验重跳是本项目原创已验证逻辑，无开源等价 | K5 |
| 查找条件模型统一 | 多条件汉字规则组合是 CrabPad 特有语义（find.rs 与前端 engine.ts 双实现的 Rust 收敛） | K3 |
| 脏区/分层合成策略 | 简单场景（背景层+文本层+行级 dirty）自写比引框架便宜 | M2.1 |
| IME preedit 状态机 | winit 只给事件；组合态显示/候选窗锚定/焦点切换清理的编排自写 | SP+M3 |
| 行号栏/滚动条/选区高亮/光标闪烁 | M2.4 最小控件，小件自写 | M2.4 |
| 黄金差分 harness（K0） | 跨内核（Monaco/原生）操作脚本回放+规范化对拍的测试基建，自研 | K0 |
| 宿主整合桥（winit loop × 现役 Win32 loop） | 产品化期整合件，三选项在 §4.2 | E5 |

### 2.4 创新型点子——专利候选（5 件，附交底建议）

| # | 点子 | 状态 | 新颖点（交底书核心） | 建议 |
|---|---|---|---|---|
| P1 | **块级锚点双向滚动同步**（锚点缓存 O(log n) 插值 + 方向锁 + 回声抑制 + 渲染期冻结 + 图片复用防高度跳变） | **已实现**（2db350a，冒烟 27 断言） | 现有比例法在长文档乒乓拉扯；块级锚点+双保险方向锁是可复现的技术效果差异 | **交底优先级 1**（素材最全：代码+数据+对比实验） |
| P2 | **大文件流式窗调度的乱序自愈**（在途互斥 + 请求合并 coalesce + 落窗校验重跳 + 截断放弃 + 挂起读倒序释放复现法） | **已实现**（smoke-find-large 28 断言） | 异步分片回包乱序时「旧窗口覆写新窗口」的确定性收敛方法 | 交底优先级 2；与 P1 可组「文档流式渲染管线」专利族 |
| P3 | **异构编辑内核黄金差分回归系统**（一套操作脚本 JSON 驱动 Monaco/CM6/原生内核，输出规范化对拍：文本+选区+undo 深度+token 流） | 将建（K0） | 测试系统类发明；三内核差分是本项目独有方法论 | K0 落地即交底；与 P4 可合案 |
| P4 | **Monarch 单源跨运行时差分高亮**（一份插件 JSON 喂 TS 与 Rust 两个求值器，token 流差分防漂移） | 将建（K4） | 「资产单源+双求值器+差分回归」的语法高亮资产复用方法 | 同上 |
| P5 | **混合渲染应用内存自管**（最小化事件→工作集修剪 + WebView TrySuspend 叠加 + 还原软换回 + 低内存 GPU 关断档位） | **已实现**（bf59493 等） | 组合发明；单件授权率中等但交底成本低 | 顺手交底，不占优先级 |

**⚠️ 发表顺序警告（重要）**：中国专利新颖性宽限仅限法定窄情形（指定展会/学术会议等），
**技术专栏公开发表即构成自我披露、毁掉在后申请的新颖性**。已实现的 P1/P2/P5 必须
**先提交专利交底书、拿到申请号，再写专栏对应章节**；P3/P4 待 K0/K4 落地后同样先交底。
专栏连载计划需与交底排序绑定（建议：专栏写「过程与数字」，专利写「方法权利要求」，
交底前专栏不出现 P1/P2/P5 的方法细节）。
*注：专利申请是商务决策，本文只给技术素材与优先级，不构成法律意见；建议交底书起草时找代理人复核权利要求。*

---

## 3. 里程碑分解（施工顺序与 gate）

### M2 渲染管线 v2 + 测量学（估时 1.5~2 周）

| 任务 | 内容 | Gate |
|---|---|---|
| M2.0 测量学 harness | `gui --mem` 子命令：sysinfo 采 Private WS；启动稳定 5s 后 3 次取中位；WebView2 对照按 6 进程总和 | 同场景复跑差异 <±5% |
| M2.1 管线 v2 | etagere atlas + 字形实例化 quad（拆 M1 整帧 CPU blend/全帧 padded 拷贝）+ 背景层/文本层分层 + 行级 dirty 重铺 | 4K 帧合成 <8ms；960×560 <1ms；CPU 耗时不随文本量线性 |
| M2.3 DPI+字体 | `Metrics::scale(factor)` 物理像素全链路（M1 写死 scale 1.0 的遗留修复）；ScaleFactorChanged 动态重排；`--shot` 100/125/150% 三档；随包字体加载（fontdb + 子集化脚本 `tools/subset-font.ps1`） | 150% 截图锐度无劣化；禁用系统字体的干净环境回退到随包字体正确 |
| M2.2 内存对撞表 | gui-poc vs CrabPad 同场景（S0 空闲/开文档）；出数当天填三候选对照表 v0 | 表落档；含「wgpu 底盘 vs 原生后端」诚实注记（Zed 因 wgpu 更吃内存保留 Metal/DX——我们的打赢对象是 WebView2 的 400MB 底盘，不是 Metal） |
| M2.4 控件最小集 | 光标（闪烁）/选区高亮/行号栏/滚动条；**不做清单继续生效** | 四控件在 demo 窗可交互 |

### SP IME spike（与 M2 并行，1~2 天/平台出结论）

| 任务 | 平台 | 内容 | 产出 |
|---|---|---|---|
| SP1 | Windows（★ 2-4 天可达标） | Ime 事件 + `set_ime_cursor_area` + preedit 内联渲染；候选窗四角/多屏/125% 定位；无边框窗专项 | 结论文档 + 截图；不达标即触发备胎评估 |
| SP2 | macOS（★★ 1-2 周） | 0.30 线四 open bug 复现评估（#3814 标点/#4524 hanja/#4537 dead-key/#4626 teardown）；必要时 vendor winit 补丁（#4651 回移） | mac 支持等级结论 |
| SP3 | Linux（★★★ 数周+长尾） | Wayland text-input-v3（fcitx5）+ X11 XIM；GNOME 降级记录 | 支持等级三选一：T0 双模 / T1 仅 Wayland / T2 暂不支持（明示） |

### M3 输入/编辑雏形 + IME 整合（估时 2 周）

- cosmic-text::Editor 评估（可用轮子，用法翻版 cosmic-edit）：光标/选区/增删能扛 M3 demo 即用，不硬塞双视图等超纲需求；
- 键盘输入管线：preedit 外 KeyboardInput 与 preedit 内 Ime 事件归一为命令流；undo v0（快照栈）；
- 剪贴板：arboard（可用轮子）复制/粘贴；
- **Gate**：中文 IME 全流程（组合→候选→上屏→undo 一步回退）无卡死；预切片 100MB 文本滚动帧内稳定。

### K 系列 内核（纯 Rust lib，无 wgpu 依赖可 headless 测试；估时 ~6 周）

| 任务 | 内容 | Gate |
|---|---|---|
| K0 黄金差分 harness | 操作脚本 JSON（open/edit/breakline/undo/多光标…）→ 驱动内核 → 规范化输出（文本+选区+undo 深度+token 流）；golden corpus 由 CDP 驱动现役 CrabPad(Monaco) 生成（复用冒烟基建） | 3 核心场景 corpus 落地 + 比对器 |
| K1 模型 | EditorKernelDoc trait（E1 遗产做设计输入）+ ropey 1.6 封装 | trait 冻结文档 |
| K2 事务/撤销/多光标 | 单步回退契约（对齐 Monaco pushEditOperations）+ undo group（CM6 语义移植）+ xi 事务模型翻版；多光标/列选择 | K0 corpus 全绿 |
| K3 查找/diff | find.rs 条件模型 Rust 收敛（全内存+流式双路）；imara-diff 行级+字符细化，similar 做 oracle；diff 输出与 Monaco getLineChanges 差分 | 100 组随机文档对规范化差异率 = 0 |
| K4 Monarch-Rust | vscode MIT 三文件 TS→Rust 移植；吃现有插件 monarch JSON；token 流差分 vs Monaco CDP 采样 | 16 内置语言规范化差异 = 0；monarch 特性支持矩阵明示 |
| K5 大文件窗调度 | 现役 500 行窗/切片编辑/滚动换窗/乱序自愈三件套 Rust 化（P2 专利逻辑移植） | 20 万行滚动/跳转行为与现役一致；内存增量 <50MB |

### M4 决策门数据包（估时 1 周 + gpui-ce PoC 半天–1 天）

内存对撞表终版 + `--shot` 保真矩阵 + 工时实际 vs 估计 + IME 三平台结论 → 填满三候选平台矩阵 →
回答唯一问句：「**渲染底座 + 内存地板是否成立、值得产品化投入（E5）**」。
**过门判据（出数前钉死，2026-09-28 用户拍板）**：gui-poc 空闲 Private WS ≤150MB 且
20 万行场景内存增量 ≤50MB → 自研栈过门；超阈值 → 降级为「编辑器子窗 + chrome 留
WebView2」形态重估后再决。
**gpui-ce 对照列数据源（同日拍板，走实测不走文献）**：gpui-ce 渲染同款静态页面 +
M2.0 同口径内存采样，半天–1 天 PoC，三候选矩阵第三列以实测填。
E5 议题（另立文档，不在本分支）：宿主循环整合三选项（§4.2）、chrome 归宿、分发矩阵（含随包字体）、
Monaco 摘除节奏。

---

## 4. 架构蓝图

### 4.1 模块边界（gui/ 单 crate 起步，K 系列中期拆 workspace）

```
gui/src/
  main.rs          窗口/事件循环/wgpu surface（现状）
  render/          atlas.rs（M2.1）/ quads.rs（实例化）/ damage.rs（脏区）
  compose.rs       Taffy 布局 + 绘制编排（现 compose 演进）
  edit/            内核纯 lib（禁依赖 wgpu/winit，headless 单测）：
    doc.rs           ropey 封装 + 行索引
    txn.rs           事务/undo group（K2）
    cursor.rs        多光标/列选择（K2）
    find.rs diff.rs  查找/diff（K3）
    monarch/         Monarch-Rust 求值器（K4）
    window_sched.rs  大文件窗调度+乱序自愈（K5）
  ime.rs           Ime 事件归一/preedit 状态机
  shot.rs          --shot/BMP（现状）   mem.rs  M2.0 采样器
testdata/golden/    K0 corpus；tools/gen-golden-cdp.mjs 生成器（复用 CDP 冒烟基建）
```

拆 crate 规则：编译时间或边界腐化才拆（render/edit/text 三件），不为拆而拆。

### 4.2 宿主整合三选项（E5 拍板，本分支不实施）

a) CrabPad 主循环换 winit——动 P0 遗产消息循环，成本大；
b) **编辑器子窗独立线程 + 自有 winit loop，与宿主 Win32 loop 共存（消息转发）——倾向项**；
c) gui 以子进程/DLL 形态 PoC 集成——成本最小但进程间通信税重。

---

## 5. 风险登记与回退

| 风险 | 级 | 对策 |
|---|---|---|
| 原生 IME（组合态/候选窗） | 高 | SP 前置独立验证；Windows 先行；mac 补丁；Linux 分级明示；**备胎 Z 兜底** |
| 撤销/多光标语义坑 | 高 | K0 黄金差分（Monaco 为准）+ CM6 语义移植；corpus 不绿不合入 |
| cosmic-text 长行性能（#345） | 中 | M2.1 gate 盯；恶化则行内再分片或换 parley（评估结论已在调研 §1.1） |
| wgpu 底盘内存高于原生后端 | 中 | M2.2 如实出数；打赢对象是 WebView2 的 ~400MB，不是 Metal |
| 单人力多线失焦 | 高 | 主线唯一（原生）；Z 备胎不预做；M2/SP 并行封顶两条线 |
| 专栏披露毁专利新颖性 | 中 | §2.4 发表顺序警告，交底先于发表 |
| Blitz/gpui 生态再变 | 低 | 候选只在 E4 门评估，本分支不依赖任何一方 |

### 5.1 备胎 Z（CM6-WebView 换核线）触发条件（任一满足即启动，否则不预做）

1. SP1 Windows IME 两周内达不到「日常可用」（组合态/候选窗致命缺陷无解）；
2. K2 撤销/多光标 corpus 两周无收敛趋势；
3. 产品侧提出「3 个月内就要丢 Monaco 的 Windows 收益」硬期。

Z 线内容：TS 侧 EditorKernel 防腐层（原 E1 设计）+ 自持 Monarch 引擎（cm6monarch 先例，
引擎三文件翻版）+ CM6 底座（118KB gzip，MIT）→ Monaco 摘除。原生线继续，两线在
EditorKernel 接口会师。

---

## 6. 验证矩阵（每里程碑数字 gate 汇总）

| 里程碑 | 数字 Gate | 产物 |
|---|---|---|
| M2.0 | 复现差异 <±5% | harness + 口径文档 |
| M2.1 | 4K <8ms；960×560 <1ms | 帧时延数据 |
| M2.2 | 对撞表落档 | 三候选对照表 v0 |
| M2.3 | 150% 无发虚；干净环境回退正确 | 三档 `--shot` PNG |
| SP1-3 | 三平台支持等级结论 | spike 报告 |
| M3 | IME 全流程无卡死；100MB 滚动稳定 | demo + 截图 |
| K0-K5 | corpus 全绿；diff 差异率 0；token 差异 0；大文件内存 <50MB 增量 | 内核 lib + 测试 |
| M4 | 三轴数据填满矩阵；过门判据钉死（空闲 Private WS ≤150MB 且 20 万行增量 ≤50MB） | 决策门报告 |

---

## 7. 醒后行动清单（按序）

1. **审 §0 决策表**——尤其 D3（撤销 JS 内核、CM6 转备胎），异议批注即回改；
2. **专利交底排期**——P1/P2/P5 已实现，先交底后写专栏对应章节（§2.4 警告）；
3. 批准后第一施工动作：**M2.0 测量学 harness（半天）+ SP1 Windows IME spike（并行 1-2 天）**；
4. M2.1 动工前把 `gui/` 从单文件拆出 `render/` 模块骨架（半天）。

---

## 版本注记

- v1.1（2026-09-28）：查缺补漏批（用户指示「分析实现方案、查缺补漏」）。正文不动，
  冲突处以本注记为准；标【待拍板】的条目需用户确认后回改正文。
  1. **补 M5「内核 × 渲染对接」里程碑（最大缺口）**：K 系列产出（token 流/选区/
     事务）此前无一步接入渲染管线，M4 的保真/内存数据若基于 M1 静态样张则决策
     依据不足。新增 M5（排 K5 之后、M4 之前，估时 ~1.5 周）：token class→Attrs
     着色、选区/装饰层、虚拟滚动渲染 × K5 大文件窗（M5 范围含 K5 产物对接，
     故须在 K5 之后）；M4 的 `--shot` 保真矩阵必须基于带高亮/选区/
     大文件的真实编辑面，不得只用静态样张。
  2. **E4 预承诺阈值【已拍板·采纳建议，正文已回改（v1.2）】**：对撞表出数前钉死判据，防动机性解释。建议：
     gui-poc 空闲 Private WS ≤150MB 且 20 万行场景内存增量 ≤50MB → 自研栈过门；
     超阈值 → 降级为「编辑器子窗 + chrome 留 WebView2」形态重估后再决。
  3. **D5 补代码字体**：现只覆盖正文兜底（Noto Sans SC 为比例字体）。编辑器列宽/
     光标定位/列选择依赖等宽度量——补随包等宽字体子集（JetBrains Mono / Cascadia
     Code 任选一，均 OFL）+ CJK 全宽 = 2 列的度量策略；`tools/subset-font.ps1` 增
     等宽子集任务，M2.3 一并 gate。
  4. **主题/颜色映射排期**：CrabPad 三底座（light/dark/green）在自研栈无对应物。
     M5 内做最小主题系统（token class→颜色表），dark 先行，三底座 E5 前补齐。
  5. **M4 补 gpui-ce 对照数据源**：三候选矩阵的 gpui-ce 列此前无数据来源。M4 增
     子任务：gpui-ce 渲染同款静态页面 + M2.0 同口径内存采样（半天–1 天 PoC）。
     【已拍板·采 PoC 方案，正文已回改（v1.2）】或明示该列降级为文献/社区数据并标注不可比。
  6. **M2.2 加「部分摘除中间态」栏**：E5 最可能形态 = 编辑器原生 + chrome 仍
     WebView2，收益是部分值且此前无人测。对撞表增一栏（先「实测 gui-poc + 实测
     chrome − 编辑器份额」估算，后补整合实测）。
  7. **Monaco 第二消费方清点**：摘除对象不止主编辑器——会议纪要 NotesPane 是
     Monaco 第二实例、文件对比用 Monaco DiffEditor 视图。E5 议题增：NotesPane
     归宿、并排 diff 视图渲染（K3 只产 diff 数据，视图渲染不在 K3 范围，需单独
     排期，或保留 Monaco 仅供 diff 过渡）。
  8. **K5 改验证优先**：500 行窗调度是 TS/IPC 时代的架构产物；原生进程内
     rope + 行虚拟化可能直扛 20 万行。K5 改为：先测 rope 1.6 + 虚拟化的内存/
     帧时延 gate（增量 ≤50MB），过则窗调度移植降级为备选（P2 专利逻辑保留），
     不过再移植。
  9. **施工关键路径修正**：K 系列不依赖渲染——K0/K1 与 M2.0/SP1 三头并行；最长
     杆是 K2 撤销语义，尽先。§7 行动清单第 3 条修订为「M2.0 + SP1 + K0 三头
     并行」（风险表「并行封顶两条线」对 K0 放宽：harness 属低心智基建，
     与渲染/IME 不同域，按注记首段「冲突以本注记为准」处理）。
  10. 小补：arboard 入 §2.1 轮子表（剪贴板，M3 使用，MIT/Apache）；E5 议题增
     「多标签/多文档」与「无障碍取舍」（Monaco 自带屏幕阅读器/高对比支持，
     自研栈该能力归零，E5 须明示取舍或排期，政务场景尤其）；加整体止损预算
     （建议以 M4 为 12 周复盘点，超期未过门即触发 §5.1 备胎评估）。

- v1.2（2026-09-28）：两处【待拍板】用户拍板落锤，均按推荐方案采纳——
  ① E4 过门判据钉死（gui-poc 空闲 Private WS ≤150MB 且 20 万行场景内存增量
  ≤50MB → 自研栈过门，超阈值降级「编辑器子窗 + chrome 留 WebView2」重估）；
  ② gpui-ce 对照列走实测 PoC（半天–1 天，同款静态页 + M2.0 同口径采样），
  不降级为文献数据。正文 §3 M4 节与 §6 验证矩阵 M4 行已回改；v1.1 其余条目
  维持「正文不动、以注记为准」。

- v1.3（2026-09-28）：E5 议题登记第四选项「**V 线（Vue-native，借鉴 React Native
  模式）**」——用户本意「既要跑 Vue 编译产物又要轻量化」。形态：Rust 宿主内嵌
  QuickJS（rquickjs 绑定，MIT，个位数 MB、无 DOM）跑 `@vue/runtime-core`，经
  `createRenderer` 自定义渲染器把组件树操作翻译成自研控件层（Taffy 布局 +
  wgpu 绘制）；SFC 在开发机编译为纯 JS 渲染函数，产物不依赖浏览器。
  先例：NativeScript-Vue（Vue 3 自定义渲染器）、Taro 3 / Remax（小程序运行时
  DOM-shim 路线，宿主供控件）、Weex（Apache 已退役 = 警示）。**存活面**：
  组件模型/props/emits/slots/composables/Pinia 大体可迁；**死亡面**：一切碰
  DOM 的第三方组件库（Element Plus 系全灭）、完整 CSS（只保 flex 子集 + 内联
  样式，RN 同款约束，Taffy 与 Yoga 同族）、浏览器 API（fetch/剪贴板/动画/
  devtools 需逐桥接）。**与路线铁律 4（控件不蠕变、防滑向自研 UI 框架）正面
  冲突**——采纳 V 线 = 撤销铁律 4 并立项「控件工具包」（按钮/菜单/树/弹层/
  表单 + 焦点/键盘/a11y + IME×JS 桥，单兵月级工程，且 IME 风险在原生侧
  未收敛前叠加一倍）。处置：登记为 E5「chrome 归宿」候选（非承诺），是否
  立项以 M2.2 中间态实测与 M4 数据为据；可选半天 spike（QuickJS +
  createRenderer 渲染计数器组件到 M1 的 wgpu 窗口，验证通道手感）排在
  SP1/M2.0 之后不占关键路径——【待拍板：spike 是否排期】。M/K 系列不受
  本条影响（内核为 UI 无关纯 Rust lib）。

- v1.4（2026-09-28）：用户裁决融合层方向——**Rust 宿主与 TS/HTML/Vue 前端双钉死，
  融合层必须是 Rust 原生 HTML 运行时；现役 WebView2 路线（D）除名**。载体裁决：
  **Servo 嵌入（libservo）为唯一现实载体**——Rust 浏览器引擎（Stylo CSS 与
  WebRender 绘制均与 Firefox 同源，SpiderMonkey JS 是唯一 C++ 大件，经 mozjs
  crate 集成），LF Europe 复活后月度发版，Verso 浏览器与 Tauri 嵌入实验证明
  可嵌入；关键利好 = 兼容面只覆盖自家一个 Vue app（不是整个 web），引擎缺口
  以改自家代码消化。排除项各一句：从零自研引擎（Servo 本身是十余年工程，
  复刻是方向错误不是难度问题）；Blitz+JS（Blitz 调研期已降级，其子集 DOM
  跑不了真 Vue）；Sciter/Ultralight（闭源且非 Rust）；Tauri/系统 WebView
  （mac/Linux 已出局，且非自渲染）；CEF（Chromium 底盘回归）；纯 Rust JS 引擎
  （boa/kiesel 成熟度跑不了真 Vue）。v1.3 的 V 线降级为备选（不满足「HTML
  钉死」——无真 DOM/CSS）。
  **Servo spike 五关（估 3-5 天，排在 M2.0 之后——内存裁决须先有测量标尺）**：
  ① libservo 嵌入空窗（钉版本）；② 加载真实 `ui/dist/index.html`（Vue 应用
  全量跑起来）；③ 桥协议打通一条 echo（为 60+ 命令映射先行验证通道）；
  ④ M2.0 同口径内存采样（沿用 v1.2 钉死的空闲 ≤150MB 判据）；⑤ 中文 IME
  实测（红线关，组合态/候选窗）。五关全过 → Servo 正式入 E4 平台矩阵
  （Windows/mac/Linux 三平台列）；卡在哪关，哪关就是攻坚点。
  **与 M/K 系列关系（两阶段迁移路径由此成型）**：编辑器内核照旧——Monaco 的
  内存病理（50MB 文件 JS 堆 385MB / advanced 换行 4-6GB）在 Servo 内同样存在，
  换引擎不治编辑器；迁移 = 先换引擎（WebView2→Servo，Vue+Monaco 原样跑，
  低风险先收引擎内存差），后换编辑器（Monaco→K 内核原生，再收编辑器内存差）。

- v1.5（2026-09-28）：对 v1.4 方向裁决的全量复核——**结论：方向成立，现场核验
  强化载体信心，同时收缴 7 处新缺口补丁**。
  **事实核验**（servo.org 官方现场）：① 活力证实——月度进展博客至 2026-08
  （赞助开发满周年 2026-09-15），平台列 Windows/macOS/Linux/Android/
  OpenHarmony；② **2026-04 起 Servo 上 crates.io**——嵌入集成从 mach 全树
  构建降为 cargo 依赖，构建链风险大降（mozjs 首编耗时仍在）；③ 嵌入轨迹
  证实但官方原话是「work is still ongoing to make Servo consumable as a
  webview library」——**WebView API 在建中未冻结**，先行样例 =
  tauri-runtime-verso（Tauri 自定义运行时，与我们「Rust 宿主+桥+Web UI」
  同构，可当参考实现）与 servo-gtk；④ DevTools 存在但走 Firefox 协议
  **≠ CDP**——现役整套 CDP 冒烟基建（ui/smoke-*.mjs）在 Servo 阶段须换
  驱动或加原生探针；⑤ IME 无任何月度信号 → 状态未知，红线关⑤保留为
  spike 首要实测项。
  **缺口补丁**：
  1. spike 关②细化——点名 **Monaco 装载为最可能失败点**（workers/DOM API
     覆盖面，Monaco 是苛刻应用）；并增验**内嵌资源加载通道**（build.rs 内嵌
     资源表经自定义协议或等价机制——现役 wrr_invoke 的 Servo 对应物）。
  2. spike 关③预案——若 Servo 无双工 JS 消息通道，回退 127.0.0.1 环回桥
     （随机端口 + token）；**触硬性约定 4/7 边界，届时须用户明示批准**。
  3. 一致性修订——E4 矩阵候选列改为 自研栈 / Servo / gpui-ce（WebView2(Fixed)
     列随 D 除名移除，现役 WebView2 仅作内存基线行保留）；v1.1 注记 6 的
     「部分摘除中间态」定义更新为「编辑器原生 + chrome Servo」；v1.3 V 线
     spike 冻结（V 线降备选后不再待拍板）；**铁律 4 压力解除**（chrome 仍是
     HTML，M2.4 控件不做清单不受影响）；E5「chrome 归宿」在 spike 过门前提下
     提前收敛为 Servo；Servo spike 插队为 M2.0 之后第一动作，SP1/K0 不变。
  4. 风险登记增补（Servo 专项）——嵌入 API churn（钉 crates.io 版本 + 必要时
     vendor，Verso 同款姿势）；进程模型单薄（JS/渲染崩溃即应用崩溃，
     watchdog 预案入档）；**安全更新责任转移**（WebView2 Evergreen 自动更新
     → 自跟 Servo 月度发版；Markdown 预览远程图片是真攻击面）。
  5. 两大利好入档——**WebView2 Runtime 系统依赖消除**（政企内网机可能无/禁
     WebView2，分发韧性 +1）；a11y 前景（Servo 走 AccessKit 路线，Windows
     UIA 有路径，回应 v1.1 注记 10 无障碍议题，spike 顺带验证）。
  6. E5 宿主整合问题扩展——从「winit × Win32」两循环扩为「Servo loop ×
     winit 编辑器 loop × Win32 shell」三循环编排；§4.2 选项 b（编辑器子窗
     独立 loop）仍是倾向项。
  7. webhost/ COM FFI 转维护态（spike 过门后冻结扩建；现役产品继续服役至
     切换，沉没成本注记）。

- v1.6（2026-09-28）：**执行排期表（§7 行动清单升级，合并 v1.0 正文与 v1.1~v1.5
  全部注记后的权威施工顺序）**。四条轨道：A=渲染/Servo、B=内核、C=IME、
  U=用户侧（非编码）。M4 为第 12 周止损复盘点（v1.1 注记 10）。

  **W1（第 1 周）——三头并行 + Servo spike 插队**
  | 轨道 | 任务 | Gate |
  |---|---|---|
  | A | D1 上午：M2.0 测量学 harness（0.5 天） | 复跑差异 <±5% |
  | A | D1 下午起：**Servo spike 五关**（3-5 天，crates.io 钉版本）：① 嵌入空窗 ② 真实 dist 装载（**含 Monaco 编辑冒烟 + 内嵌资源通道**）③ 桥 echo（不通则环回桥预案——触硬性约定 4/7，**须用户批准**）④ M2.0 同口径内存（≤150MB 判据）⑤ 中文 IME 实测（红线） | 五关全过 → Servo 入 E4 矩阵；卡关 → 攻坚点明示并**上报用户** |
  | C | SP1 Windows IME spike（2-4 天，与 Servo 并行） | 组合态/候选窗结论文档；不达标触发备胎评估 |
  | B | K0 黄金差分 harness 开工（CDP 冒烟基建复用） | corpus 生成器跑通 |
  | U | 专利交底排期启动：P1/P2/P5 先交底后写专栏对应章节 | 交底书递出 |

  **W2-W3——渲染管线 v2 + 内核奠基**
  | 轨道 | 任务 | Gate |
  |---|---|---|
  | A | M2.1 管线 v2（etagere atlas + 实例化 quad + 分层 + 行级脏区） | 4K 帧合成 <8ms；960×560 <1ms |
  | A | M2.3 DPI+字体（物理像素全链路 + 随包 Noto 子集 + **等宽字体子集**（v1.1#3）+ CJK 全宽=2 列度量） | 150% 无发虚；干净环境回退正确 |
  | A | M2.4 控件最小集（光标/选区/行号栏/滚动条，不做清单生效） | 四控件可交互 |
  | B | K0 收尾（3 核心场景 corpus + 比对器）→ K1（EditorKernelDoc trait 冻结） | corpus 落地；trait 文档冻结 |
  | A | W3 末：M2.2 内存对撞表 v0（列=自研栈/Servo/gpui-ce，现役 WebView2 仅作基线行；含「编辑器原生+chrome Servo」中间态栏） | 表落档 |

  **W4-W5——M3 编辑雏形 + K2 攻坚启动**
  | 轨道 | 任务 | Gate |
  |---|---|---|
  | A | M3 输入/编辑雏形（cosmic-text::Editor 评估、键盘管线归一、arboard 剪贴板、undo v0、IME 整合吃 SP1 结论） | 中文 IME 全流程无卡死；100MB 预切片滚动稳定 |
  | B | **K2 事务/撤销/多光标（最长杆，尽先）** | K0 corpus 全绿；**两周无收敛 → 备胎 Z 评估点（上报用户）** |

  **W6-W9——K 系列纵深**
  | 轨道 | 任务 | Gate |
  |---|---|---|
  | B | K2 收尾 → K3 查找/diff（find.rs 收敛 + imara-diff，similar 对拍） | 100 组随机文档差异率=0 |
  | B | K4 Monarch-Rust（TS→Rust 移植，吃插件 monarch JSON） | 16 语言 token 差异=0 |
  | C | SP2 macOS / SP3 Linux IME spike（视设备可用性插空；无 Mac 则 SP2 降级为文献结论并明示） | 三平台支持等级结论，M4 前收口 |

  **W10——K5 验证优先**
  | 轨道 | 任务 | Gate |
  |---|---|---|
  | B | 先测 rope 1.6 + 行虚拟化内存/帧时延（增量 ≤50MB）；过 → 窗调度移植降备选（P2 专利逻辑保留）；不过 → 移植三件套 | 20 万行行为一致 + 内存达标 |

  **W11-W12——对接与决策门**
  | 轨道 | 任务 | Gate |
  |---|---|---|
  | A+B | **M5 内核×渲染对接**（~1.5 周）：token→Attrs 着色、选区/装饰层、虚拟滚动×大文件窗、最小主题系统（dark 先行） | 真实编辑面可渲染大文件 |
  | A | **M4 决策门**（1 周）：对撞表终版 + `--shot` 保真矩阵（基于真实编辑面，非静态样张）+ 工时实际 vs 估计 + IME 三平台结论 + gpui-ce PoC（0.5-1 天） | 填满矩阵；按 v1.2 判据（空闲 ≤150MB 且 20 万行 ≤50MB）裁决过门/降级，**上报用户大决策** |

  **必须上报用户的四个决策点**：① W1 末 Servo spike 结果（尤其 IME 红线）；
  ② W1-2 SP1 结论（备胎 Z 是否触发）；③ K2 开工两周点（corpus 收敛趋势）；
  ④ W12 M4 过门裁决。另：Servo 桥若需环回桥预案，随时单独请示（硬性约定 4/7）。
  **止损**：W12 未过门即触发 §5.1 备胎评估（v1.1 注记 10）。

- v1.7（2026-09-28）：**终审（执行前最后审核）——结论 GO**。通过项：① 依赖排序
  无环无倒置（M2.0→Servo④、K0→K1→K2、K5→M5→M4、SP1→M3 全部正确）；② 排量
  自洽（串行估时和 ≈13 周，AI 并行折算 12 周成立，可延期源仅 K2 与 Servo 攻坚，
  均有上报点覆盖）；③ 所有决策点出数前判据已钉死，无「出数后定标准」漏洞；
  ④ 回退链完备（Z 三触发/12 周止损/环回桥预案/K5 双路径）。收缴 6 处补丁：
  1. **§6 验证矩阵缺 M5 行**——补：M5 gate = 真实编辑面（高亮/选区/大文件）
     可渲染，20 万行经 M5 管线内存增量 ≤50MB，产物 = 对接 demo + 截图。
  2. **Servo spike 关④判据口径澄清【待拍板，默认按此执行】**——v1.2 的
     ≤150MB 是「自研栈过门判据」；Servo 是引擎替换（承载整个 Vue 应用，
     两阶段路径 phase 1 还含 Monaco ~18MB JS 堆），语义不同。Servo 关④记
     绝对值入表，M4 以「对现役 WebView2 基线 440MB 的改善幅度 + 绝对值」
     综合裁决；150MB 保留为目标参考值，不作 Servo 列硬性出局线。
  3. **Z 备胎与 D 除名关系澄清**——D 除名指终局方向；Z 触发时 WebView2 以
     「失败兜底兼容宿主」身份临时回归 Windows 产品线，与除名不矛盾。
  4. **正文过期条款索引**（冲突以注记为准，此索引助读）：D4 平台矩阵（v1.5
     换列）；§1 总纲图 WebView2 措辞（v1.4 除名）；§1.2 铁律 4（v1.5 解压）；
     §7 行动清单（v1.6 排期表取代）；风险表「并行封顶两条线」（v1.1#9 放宽
     至三头）；§2.1 未含 arboard（v1.1#10 注记补）。§3 M4 与 §6 M4 行已经
     v1.2 回改正文，有效。
  5. **W1 负载注**——四线齐发中 SP1 与 Servo 关⑤同为 IME 实测但代码路径不同
     （winit 原生 vs Servo 内嵌），测试场景（组合态/候选窗用例）可复用，
     人力观察可合并进行。
  6. **a11y 顺带观察补入 spike**——Servo 关⑤执行时顺带记录 AccessKit 可用性
     信号（v1.5 利好⑤的验证点，不单设关卡）。

- v1.8（2026-09-30）：**Servo spike 关⑤（红线：中文 IME）代码面修复完成并
  程序化过；真机连续输入手测待用户复核**。用户报「servo spike 页面文本框上屏后
  光标自动丢失、须再次点击」——日志 + servo-script 0.6.0 源码双向确证根因：
  **Windows 上 winit 的 `Ime::Disabled` 来自 `WM_IME_ENDCOMPOSITION`，
  每次正常上屏后必发**；spike 此前将其映射为 `ImeEvent::Dismissed`，而
  servo-script `handle_ime_event` 对 Dismissed 执行
  `focus(FocusableArea::Viewport)`——DOM 焦点被移回视口 = 元素失焦，此后
  Composition 因 `focused_area.element()==None` 全数丢弃。修复 = `map_ime_event`
  单一映射点：Preedit 首帧→Start / 后续→Update / Commit→End(data) /
  **Disabled 仅组合在途时补 End("") 收口，非组合态一律忽略（不产 Dismissed）**。
  证据：① `--ime-selftest` 合成序列回归（Enabled/Preedit×2/Commit/Disabled/
  Preedit/Commit/Disabled 走同一映射路径）PASS——value=你好是、active=spike-ime、
  domBlur=0、宿主 shown=1/hidden=0，**第二条组合「shi→是」不重点击即上屏**
  （复现用户症状的等价用例）；② PostMessage 点击回归——点输入框→focus+控件
  shown、点外部→BLUR+控件 hidden（真实失焦路径完好，与上屏后不再误触失焦
  对照成立）；③ 顺带修复候选窗锚点：servo `InputMethodControl::position()` 实为
  CSS px（servo 源码自带 FIXME），winit `set_ime_cursor_area` 要物理 px——
  增 `× scale_factor` 换算（200% DPI 下不换算锚点偏半屏）。
  **血训（winit/Servo IME 三则）**：① `Ime::Disabled` ≠ 失活，是 Windows
  平台每次组合结束的常规信号，映射 Dismissed 即破坏焦点；② servo IME 控件
  协议 show=元素聚焦 / hide=元素失焦，嵌入器必须实现（此前未实现 = 上屏后
  IME 失活需重新点击的另一半根因，afb64e5）；③ 合成 TSF 注入不可靠时，
  **走事件映射同一代码路径的合成序列自测**（--ime-selftest）可当红线关的
  程序化回归器，真机手测只用于最终确认。另实证 compositionstart/update/end
  三事件在 Servo 内正常派发（shim 记录在案）——Monaco 组合态兼容性路径成立。
  **关⑤ 状态：代码面 PASS（待用户 `servo-run.cmd --url http://app.local/index.html
  --wait 60` 连续中文输入手测确认）**；至此五关 ①②③④⑤ 全部达代码面通过，
  Servo 入 E4 平台矩阵待手测与 W1 末上报。

- v1.9（2026-09-30）：**M2.1 管线 v2 收官——gate 全绿、视觉对账收口、终审 4 缺陷修复**。
  交付：etagere 字形图集（2048² RGBA8，CacheKey 缓存，整页重置 + generation）+
  背景/文字双层实例化 quad 管线（48B 实例，文本层预乘 src-over，滚动 = 16B uniform
  零实例回传）+ 行级 dirty（槽位容量单调倍增，逐键只回传变化行）+ 文本/着色两级
  签名（主题切换零 shaping）。**Gate 实测**（release，本机）：960×560 稳态帧 0.059ms
  （<1ms PASS）/ 4K 稳态 0.073ms（<8ms PASS）；4K 全量重排（字体/DPI 一次性路径）
  CPU 4.16ms + GPU 等待 1.08ms = 5.24ms（<8ms PASS）；滚动回传 0B、逐键单槽
  3072B、linear-check 1.2x≈1（CPU 不随文本量线性）；主题重铺 63 行零重排 0.52ms。
  **视觉对账**：与 M1 基线（e923c8c 样张）逐像素 0.3269% 差异全部 ±1 LSB
  （CPU 整数混合 vs GPU 预乘浮点混合的量化路径差），零错位/零缺字/零内容差。
  **内存**：WS 309.6MB / Priv 255.4MB，与 M1 基线（316/254）持平——16MB 图集 +
  实例缓冲被 wgpu 底盘吸收。单测 25 全绿（新增回归 3）。
  **终审收缴 4 缺陷**（均带回归测试或对账实证）：① 透明色早退污染 shaping 缓存
  （alpha=0 首帧把空产物登记为「已排」，改回不透明后文字永久消失——颜色本就不在
  text_sig 内）→ 只对空文本早退；② 图集重置重试上限 1 轮，第二轮再 reset 仍接受
  → 失效 uv 指向复用区域（花屏）→ 循环至 generation 稳定、4 轮上限、超限画空帧
  兜底（场景缩小自愈）；③ 清空全部行后 draw 计数误用缓冲分配下限 1 → 旧字形残留
  上屏 → 分配容量与绘制数分离；④ --shot 样张走行号轮转（31 行）与 M1 基线
  「完全同文」约定背离，且 doc 行数在 resumed 按未定型 inner_size 固化为 1 行
  （截图只有 1 行样张）→ shot 恢复固定 3 行样张 + Redraw 按真实尺寸修正行数。
  **教训**：像素对账前必须先核对样张内容等价性——0.7851% 的「渲染差异」实为
  样张内容差异，同文对账后真实渲染差仅 ±1 量化。M2.1 关闭；下一 M2.3 DPI+字体
  矩阵 / M2.4 控件最小集 / M2.2 内存对撞表。

- v1.10（2026-10-01）：**M2.3 DPI+字体矩阵收官——物理像素全链路 + 随包兜底字体通道**。
  交付：`Dpi` 度量结构（逻辑常量 × scale = 物理像素），贯通 Taffy 布局（侧栏/PAD/行距）、
  字形 Metrics（字号/行高随 scale 整倍放大）、IME 组合下划线与候选窗锚点；交互路径吃
  `ScaleFactorChanged`（热更新 + 场景全量重排——text_sig 含物理字号自触发，invalidate
  兜底）；`--dpi <f>` 参数覆盖场景 scale 供矩阵出图（--shot 基线对账恒显式 `--dpi 1.0`）。
  **DPI 矩阵实证**（本机 200% 系统）：100/125/150% 三档出图——150% 字号 36px 直接光栅化
  笔画锐利**无发虚**（M1 遗留疑问「150% 发虚与否」实证关闭：发虚 = 位图非整倍数缩放，
  物理像素 Metrics 天然免疫）；笔画像素增幅 1.43x/2.13x 与字号面积比吻合。
  **Bench 三档**（新增 4K@150% = 真实 4K 用户形态）：960 稳态 0.056ms/4K@100% 0.067ms/
  4K@150% 0.053ms 全 PASS；全量重排（含 GPU）1.48/5.85/4.19ms 均 <8ms；逐键线性 4k/960
  =1.00x，4k@150%/4k@100%=2.66x（字号 1.5x 的单行 shaping 增量，绝对值 0.17ms）。
  内存 WS 307.5MB/Priv 254.9MB 持平。**对账零漂移**：--dpi 1.0 与 M2.1 收官截图逐字节
  一致，与 M1 基线像素口径 0.3269% ±1 LSB 不变（排查中 0.6989% 系自写脚本按字节计数
  的口径差，非回归——同对文件双口径数字差一倍，**对账口径必须唯一并固化脚本**）。
  **字体回退通道**（v1.2#6 拍板落地）：`load_bundled_fonts` 扫 exe 同目录 `fonts\`（安装
  布局）+ `assets\fonts\`（开发回退），追加 fontdb 尾部——仅兜底不抢系统优先链（加载
  Noto 前后截图逐字节一致实证）；`--fonts` 诊断（faces/families/CJK 候选清单落档：本机
  雅黑/宋黑楷 + Noto Sans SC 已装，249 faces/125 families）；`tools/prepare-fonts.ps1`
  （jsdelivr 主源+GitHub 备源+CRABPAD_FONT_MIRROR，sha256 固化，幂等跳过；字体文件
  .gitignore 不入库、OFL.txt 入库）。**PS 血训三则**：① 文件名含 `[]` 时 Test-Path/
  Get-FileHash 必须 `-LiteralPath`（[] 是通配符，普通匹配恒 false 走错分支）；② .ps1
  含中文必须 UTF-8 **带 BOM**（PowerShell 5.1 无 BOM 按 GBK 误读，中文字符串字节破坏
  语法）；③ Invoke-WebRequest 需 `-UseBasicParsing` + 显式 TLS1.2。**winit 0.30 血训**：
  `ScaleFactorChanged` 字段是 `inner_size_writer`（非 new_inner_size），物理尺寸随后由
  Resized 事件收口，勿在事件臂里手写 resize。fontdb（cosmic-text 0.19 内嵌 fork）：
  families 是 `Vec<(String, Language)>` 元组、load_font_data 返回 `()`。
  干净机器（无系统 CJK）的随包兜底实效留安装包形态验证（本机已有 Noto 无法模拟缺字）。
  单测 25 全绿。M2.3 关闭；下一 M2.4 控件最小集 / M2.2 内存对撞表。

- v1.11（2026-10-01）：**M2.4 控件最小集收官——光标/选区/行号栏/滚动条**（明确不做
  按钮/菜单/弹层/阴影动效，防蠕变红线在案）。交付：`gui/src/view.rs` 视图模型纯函数层
  （headless 可测）——光标坐标模型（CaretPos 行+字节 ↔ 物理像素，caret_x/byte_at_x 与
  渲染同源 shaping 保证 hit-test 一致）、选区矩形（跨行/反向/空行宽 0）、滚动条几何
  （比例 thumb + 拖动数学往返）、行号栏宽自适应位数、UTF-8 边界键盘导航（←→↑↓Home/
  End，Up/Down 字节钳制——理想列记忆留后续）；单测 10 个（往返/中点判定/钳位/跨行/
  拖动数学）。main.rs 接线：鼠标按下分区命中（thumb 拖动/轨道 80% 翻页/正文光标落位/
  gutter 忽略）、拖选（CursorMoved + dragging_selection）、滚轮（LineDelta 3 行/格）、
  键盘光标键（Shift 扩选，anchor 恒同步维护——无选区语义 anchor==caret）、滚跟
  （clamp_scroll_to_caret）、光标闪烁（100ms 线程 request_redraw + 500ms 相位取模，
  稳态帧 0.06ms 空转成本可忽略）。绘制全走既有双层管线：行号 = 正文同批 specs（右对齐
  定宽 x 恒定 → 稳态签名命中零重排；当前行换色走 paint_sig 只重着色 2 行）；光标条/
  选区/滚动条 = 背景层矩形（**不透明预混色**——bg 管线无 blend，选区蓝 30% 预混底色）；
  滚动 = uniform 平移（实例零重建）。窗口 doc 固定 200 行（滚动有实义）。
  **对账纪律**：`--shot`（不带 --controls）控件层全关 → 与 M2.1/M2.3 基线逐字节一致
  实证；`--controls` 为视觉自证通道（200 行样张，行号/光标/滚动条出图确认）。
  **收缴 2 缺陷**：① 重构时正文起点误从 `gutter_w + pad` 起算（丢 split.main.x），
  文本叠上侧栏——行号栏语义应在主区左缘（gutter_x = main.x），对账差异定位（每行恒
  220px 差异 = 侧栏宽度指纹）；② 行号准备成本（String 分配 + measure）每帧无谓执行把
  4K@150% 稳态从 0.053ms 抬到 0.232ms——收进 controls.on 分支恢复 0.054ms（bench
  口径不得被控件层污染）。**血训**：① --shot 缺省 DPI = 窗口 scale_factor，非 1.0——
  同一代码 --dpi 1.0 与不带参的截图侧栏 220 vs 440px（对账必须显式钉参数）；②
  PowerShell 之外新坑无；winit 0.30 ModifiersChanged 的字段是 `state()` 方法（私有
  字段）。Bench 三档 gate 全 PASS（稳态 0.076/0.124/0.054ms；全量重排含 GPU
  5.4/5.9/5.2ms <8ms）；内存 WS 327.8MB/Priv 275.2MB（doc 31→200 行的实例/specs
  增量 ~20MB 在案，bench 口径不变）。单测 35 全绿（+10）。**交互（点击/拖选/键盘/
  滚轮）的真机手测留用户**（winit 窗口无法 CDP 驱动，与 SP1 手测同模式）。M2.4 关闭；
  下一 M2.2 内存对撞表 v0 → M4 决策数据。

- v1.12（2026-10-01）：**M2.2 内存对撞表 v0 落档——M2 系列收官**。前置工程：**可见行
  窗口化**（specs 只装视口内行 ±1，行 y 直接视口坐标、uniform 恒 0；20 万行文档的
  实例缓冲/槽位数与可见行数同阶而非文档行数——E4 判据「20 万行增量 ≤50MB」的架构
  前提）+ `--lines` 参数（大文档采样）；IME 行窗口路径固定视口底（此前 doc 200 行时
  内容流位置在 y≈6830 屏外——手测会发现「输入无显示」的 M2.4 遗留一并修复）；窗口化
  后对账仍逐字节一致、单测 35 绿、bench 三档 gate 全 PASS。
  **对撞表 v0**（Priv WS 口径 = M2.0 测量学，gui-poc 为本批 release 实测，WebView2 =
  §2 账本 2026-09-26 smoke-mem 实测，Servo = W1 关④ dev 构建实测）：

  | 候选 | 空闲 Priv | 20 万行增量 | 部分摘除中间态 |
  |---|---|---|---|
  | WebView2 基线 | 236~254（WS 440；低内存模式 162/391） | **+209**（低内存 +163） | —（全量现状） |
  | Servo（libservo） | **264.6~265.8（WS 263.5~264.4，v1.16 复测）** | **+248~288（v1.16）** | chrome 归宿首选（v1.5） |
  | 自研栈 gui-poc | 278.7→**100.5**（WS 345→152.5，v1.15 削减后） | **+16.7（最优，v1.15）** | 编辑器原生 + chrome Servo ≈ 265+Δ |
  | gpui-ce | 145.9~152.9（WS 84.2~91.7，v1.16） | **+2094~2148（爆表，v1.16）** | —（retained 树全量物化，不可用） |

  **E4 过门判据核算**（v1.2 钉死：空闲 Priv ≤150MB 且 20 万行增量 ≤50MB）：
  自研栈 = 增量 22.7 ✓ / 空闲 278.7 **超 +128.7 ✗**。超标的钱花在哪（M1 起已知、
  本批如实出数）：wgpu+驱动接口底盘（后端 hal/管道缓存/交换链）+ cosmic-text/fontdb
  全系统字体扫描（fontdb 249 faces）——与渲染场景大小无关的**固定底盘**，S0 与
  200 行样张同值。**诚实注记（§3 M2.2 预警兑现）**：wgpu 底盘 > 原生后端（Zed 因
  同样原因在桌面吃更多内存保留 Metal/DX）——我们的打赢对象是 WebView2 的 ~400MB
  底盘（当前 278.7 vs 440 = **-37%**），不是 Metal。
  **M4 门口的三条裁决路径**（判据半过的处置）：① 接受 278.7（-37% vs WebView2，
  且大文档增量优势 10 倍）；② 底盘削减实验（wgpu 后端裁剪单后端编译/gl off；
  预估 -30~60MB，M4 前可插半天 spike）；③ 按判据字面降级「编辑器子窗 + chrome 留
  WebView2」重估——**不预选，M4 数据齐（gpui-ce PoC + Servo 大文档）后裁**。
  美观轴（v0 主观评级）：gui-poc = 工程样张级（文本/行号/滚动条，--controls 出图），
  距产品级 chrome（CSS 视觉体系）有明确差距——这正是 §3 设计保真结论「自研对象是
  编辑器内核/渲染管线，不是 UI 框架」的实证面。工时轴：M1→M2.4 实际 ~4 个工作日
  （窗口+管线 v2+DPI/字体+控件雏形，单人节奏），对照 12 周排期表 W2-3 档符合预期。
  M2 系列全部关闭（M2.0 测量学/M2.1 管线 v2/M2.2 对撞表/M2.3 DPI 字体/M2.4 控件）；
  下一批 **M3：输入/选区雏形 + IME 整合验证**（K2 已对齐撤销语义可复用）。

- v1.13（2026-10-01）：**M3 输入/选区雏形 + IME 整合——K2 内核接进 gui-poc（代码面）**。
  交付：`edit/nav.rs`（Pos 口径光标导航：Left/Right 跨行首尾跳转/Up/Down 保守列钳制/
  Home/End + col↔byte 坐标桥——渲染层字节口径与内核 char 列口径的唯一桥）+ RopeTxn
  三个新事务方法（**冻结面不动**）：insert_text_at（多行插入，分组语义与 Op::Type
  同源）/delete_backward（行首删 \n 合并行——K0 golden 未覆盖的扩展，语义 = Monaco
  BS，prev_len 须在删除前取）/delete_range（选区删除，两端自动排序）。main.rs 全接线：
  doc: Vec<String> → RopeTxn（20 万行初始 ~12MB ropey 毫秒级）；键盘 = 直打插入/Enter
  换行/Backspace/Ctrl+Z·Y 撤销重做（undo 后 caret 落文本尾）/方向键/Home/End（Shift
  扩选）；鼠标 hit → Pos（字形中点字节 → col 桥）；IME 组合态内联正文（Preedit 存
  g.preedit 拼接渲染 ▸◂ 界标 + 背景层下划线 + 候选窗锚 caret+组合内偏移，Commit 走
  插入事务；Disabled 清组合态保持 IME 常开——SP1 教训全继承）；选区编辑（替换输入/
  删选区）。IME 演示行退役为对账遗产（--shot/--bench 的 controls off 路径恒渲染空态
  「IME 测试：」行，窗口路径组合态内联正文）。
  **验证**：单测 42 全绿（+7：跨行导航/CJK 坐标桥往返/多行插入分组/行首合并退格/选区
  替换/M3 全序列 undo-redo——undo 撤 BS 后再 undo 撤插入单元，redo 只恢复后者，
  undo_stack=1 的语义细节实测钉死）；--shot 对账逐字节一致（ktx 初始=SAMPLE 同文）；
  bench 三档 gate 全 PASS（稳态 0.052/0.053/0.053ms）；--controls 出图（行号/光标/
  200 行编辑态）。**测试收缴 3 处自身错误**：合并退格的 prev_len 时序（删除后行长已
  变）、col_of_byte 非边界钳位期望、redo 只恢复末单元的 undo_stack 语义。
  **未做（如实）**：Delete 键（仅 Backspace）/剪贴板（arboard 评估项 v1.1#10）/双击
  选词；**真机手测留用户**（中文输入/撤销重做/拖选/滚轮——winit 窗口无法脚本驱动，
  与 SP1/M2.4 同模式）。M3 代码面关闭；M4 决策门前余：gpui-ce PoC + wgpu 底盘削减
  spike + Servo 大文档补数（v1.12 三裁决路径输入）。

- v1.14（2026-10-01）：**Servo spike 关⑤真机 PASS——五关全清，Servo 正式入 E4 平台矩阵**。
  用户按测试步骤实测（servo-run.cmd --url http://app.local/index.html --wait 60 → 点击
  文本框 → 拼音连续输入两句不重点击）：连续中文输入正常、无需重新点击。v1.8 的
  「关⑤ 状态：代码面 PASS 待手测」收口；至此五关 ①嵌入空窗 ②真实 Vue+Monaco 装载
  ③桥 echo ④内存（WS 196.5MB vs WebView2 440MB = -55%）⑤中文 IME（红线关）全部
  **真机/代码面双确认**。W1 末上报的四个决策点之一关闭；E4 平台矩阵三候选数据余：
  自研栈（对撞表 v1.12 已出）/ Servo（S0 已出，大文档待补）/ gpui-ce（待 PoC）。

- v1.15（2026-10-01）：**M4 数据① wgpu 底盘削减 spike 完成——MemoryHints 一行改出决定性结果，
  E4 两项判据首次全过**。三实验（release --mem 同日同机）：基线（default hints+全后端）
  Priv 272.7MB → ①DX12-only：338.6（**+66，否决**——默认构建 Windows 实际走 Vulkan 优先，
  DX12 路径含 dxc 管线反而更贵，"裁剪=省内存"的直觉反向实证）；②Vulkan-only：264.8
  （-7.9，方向对但有限）；③**Vulkan-only + `MemoryHints::MemoryUsage`（wgpu 分配策略从
  Performance 的 staging 大环形缓冲换省内存模式）：Priv 100.5 / WS 152.5——-172MB**。
  复现稳定（两次采样同值）；bench 三档 gate 全 PASS 无性能回归（稳态 0.078/0.065/0.083ms）；
  --shot 对账逐字节一致；**20 万行文档 Priv 117.3（增量 +16.7，比窗口化时的 22.7 又优）**。
  **E4 过门判据核算（v1.2 钉死口径）**：空闲 100.6 ≤150 ✓（余量 50）/ 20 万行增量
  16.7 ≤50 ✓（余量 33）——**v1.12 的"判据半过"翻案为全过且大幅余量**。对撞表 v1：
  自研栈 WS 152.5 vs WebView2 440 = **-65%**、vs Servo 196.5 = -22%——自研栈成最轻选项。
  **血训**：wgpu `MemoryHints::default()`（Performance）的 staging 环形缓冲预留是
  "wgpu 底盘重"的主要构成——**v1.12 判据半过的归因（"固定底盘无法削"）错了，剪的是
  分配策略不是后端代码**；后端裁剪（直觉方向）收益 <10MB 且 DX12 反向 +66。配置定格：
  Windows 用 vulkan-only feature + MemoryUsage（产品跨平台按平台 feature 组合，
  dx12 作无 Vulkan 机器的 fallback 需回测其 +66 代价或查 dxc 配置）。
  M4 数据剩：gpui-ce PoC + Servo 大文档补数。

- v1.16（2026-10-01）：**M4 数据② gpui-ce 对照 PoC 完成——gpui-ce 0.2.2 首次编译
  实证，20 万行裸渲染内存爆表（Priv 2.25GB），「不做窗口化」被数据钉死**。PoC 建
  `.worktrees/gui-renderer/gpui-poc`（独立 crate，gpui-ce 0.2.2 + gpui_ce_platform
  0.1.0）：960×560 窗口 + 220px 侧栏 + 同 gui-poc SAMPLE 样张 + PSAPI 同口径
  （稳定 5s 后 3 样取中位）。**数据**（release，同日同机）：
  ① 200 行基线：WS 91.7 / **Priv 152.9**（复跑 84.2/145.9——与自研栈 Vulkan+MemoryUsage
  的 WS 152.5 / Priv 100.5 同量级，略高）；② **20 万行：WS 1981 / Priv 2247**（复跑
  2034/2301，三样仍单调上涨＝未收敛，全量建树无窗口化）。**增量 ≈ +2.1GB**（自研栈
  同场景增量仅 +16.7MB，**差 ~126 倍**）。保真度：窗口截图实证侧栏分层 + 中文/ASCII
  混排 shaping 正确（gpui 内建 DirectWrite 文本栈），美观在静态控件层与自研栈同为
  「工程样张级」。
  **结论**：gpui-ce 空窗口内存地板与自研栈相当（甚至相当漂亮），但**其 retained
  element tree 对大文档是全量物化**——20 万行 div 树直接把 Priv 顶到 2GB+，与 E4
  「20 万行增量 ≤50MB」判据差两个数量级。**gpui 路线的内存优势只在「空窗」成立，
  大文档必须自建窗口化（＝放弃 gpui 的 retained 模型收益，回到自研栈同题）**。
  这不是 gpui 的缺陷（它面向 UI 面板，非大文档编辑器），而是「直接用 gpui 做编辑器」
  的边界实证——**E4 平台矩阵 gpui 行数据入库**。
  **编译血训**：① cargo 在本机全部走 WinINet/注册表代理（ProxyServer 127.0.0.1:7897
  已启用），而 libcurl 该代理不可达 → 一切 registry fetch 报 "curl failed via 127.0.0.1"；
  **解法 = `no_proxy="*" NO_PROXY="*"` 环境变量**（cargo 尊重 no_proxy，绕过 WinINet），
  与代理开关无关，纯 env 即可；② gpui-ce 0.2.2 实际 API：平台入口是
  `gpui_ce_platform::application()`（**非** `Application::new()`）；`Render::render`
  签名 3 参（`&mut self, &mut Window, &mut Context<Self>`）；crate 名 `gpui_ce_platform`
  （下划线，非 `gpui-ce-platform`）；文本用 `SharedString`。
  gpui-poc 走独立 `.cargo/config.toml`（tuna 镜像；全局 rsproxy 在本机不可达）。
  M4 数据剩：Servo 大文档补数（三候选最后一项）。

- v1.17（2026-10-01）：**M4 数据③ Servo 大文档补数完成——对撞表三候选数据全齐，
  Servo 20 万行增量 +248~288MB（劣于自研栈 15~17 倍），「换引擎不治编辑器」实证落地**。
  spike 增 `--big-lines N`（`servo-spike/src/main.rs`）：装载真实 Vue+Monaco 后向
  Monaco 注入 N 行 model 并显示（空闲不编辑），同 M2.0 口径 PSAPI 5s 后 3 样取中位。
  **数据**（dev 构建，同日同机，均二次复跑复核）：
  ① S0 空闲（Vue+Monaco 全初始化）：Priv **264.6~265.8** / WS 263.5~264.4（W1 关④
  曾测 174.3/196.5，本次应用初始化更完整，取本批为准）；② +2 万行：Priv 363.2 /
  WS 369.0（+~98）；③ **+20 万行：Priv 512.7~553.3 / WS 502.9~556.3（+248~288）**。
  探针确认 `monaco:true, editors:1, models:1, bridgeEcho 往返正常, errors:[]` —— 应用
  在 20 万行 model 下功能完好。
  **结论**：① **Monaco 大文档内存病理在 Servo 内同样存在**（+250MB 级），与 v1.4
  「换引擎不治编辑器」论断一致——Servo 只省引擎底盘，编辑器内存差须靠原生内核 +
  大文件窗调度（K5）另行收；② 对撞表口径下 Servo 20 万行增量（~250MB）**劣于自研栈
  （16.7MB）约 15 倍**、优于 WebView2（+209，但两者量级同档，且 Servo 空闲底盘
  265 > WebView2 236 首档）；③ Servo 的 E4 价值在**引擎所有权/分发韧性/a11y**，
  非内存——「编辑器原生 + chrome 留 Servo」中间态的 chrome 侧成本 ≈ 265MB。
  **harness 血训**：servo 0.6 的 `evaluate_javascript` **不可重入**——在注入回调内
  再发起 evaluate（探针/截图）报 `RefCell already borrowed` panic（servo.rs:1140）；
  修复 = 注入回调只投递 `WakerEvent::ProbeInner` 回事件循环，事件循环下一轮再跑探针
  （与 IME 自检同模式）。截图路径因同一原因在注入链内不可用（留待需要时拆二次事件）。
  **M4 数据全齐**：三候选（自研栈 / Servo / gpui-ce）内存 + 保真 + 工时三轴落档，
  E4 决策门输入就绪。

- v1.18（2026-10-01）：**M5 内核×渲染对接收官 + M4 决策门报告落档**。
  **M5（提交 2cd8138，14 文件 +1679/−114）**：K 系列内核首次接进渲染管线，gui-poc 可渲染
  真实编辑表面（monarch 高亮/选区/查找命中/光标/行号/滚动条）。交付 `render/theme.rs`
  （M5-A 主题——token class→颜色最长前缀解析，dark 先行）、`surface.rs`（M5-C 对接层——
  `plan_frame` 自有所有权 `FramePlan` headless 可测、`apply_plan` 唯一碰 wgpu 点、K5 窗调度、
  lexer 检查点缓存每 256 行、K3 查找装饰）、`render/scene.rs`（M5-B 行内 span 着色 +
  `byte0` 字节偏移 + `partition_point` 二分，两级签名保持着色零重排）、`main.rs`（M5-D
  `--shot-m5`/`--bench-m5`）。117 单测全绿零警告，M2.1 gate 无回归。
  **M5 暴露并修复的 K4 真 bug（3 处）**：① 三元素简写规则 `[regex, action, next]` 第三
  元素（@nextState）此前被静默丢弃 → 块注释/字符串跨行状态推进全失效（`compile.rs` 只读
  `pair.0[1]`）；② 锚定语义与 Monaco 不符——下载 `monarchCompile.js`/`monarchLexer.js`
  原文核对，规则正则应前置 `^(?:...)` 锚定当前位置、头部 `^` 记 `matchOnlyAtLineStart`
  仅行首匹配、匹配对 `line[pos..]` 后缀执行（旧 `captures_from_pos` 非命中扫整行尾 →
  O(规则×行长²)，20 万行深跳 28s）；③ **双引擎**：无 lookaround 规则走线性 `regex`
  （覆盖 94%，独立 bench 5.1×），lookaround 退回 fancy-regex。**新增直接依赖 `regex 1`
  （硬性约定 #1，2026-10-01 用户已确认保留）**，证据 = 换引擎前后 `--shot-m5` 逐字节一致。
  **bench-m5 实测（20 万行）**：冷跳 991ms（建 391 检查点）→ **二跳 7.15ms（139× 有界化，
  检查点链设计验证生效）**；内存 +31.1MB WS ≤50MB 闸 PASS；tokenizer 吞吐 release 913ms/100k 行。
  **M4 决策门报告落档**（`docs/superpowers/specs/2026-10-01-M4-decision-gate-report.md`）：
  对撞表终版 + 判据核算 + 三路裁决方案 + 保真矩阵（真实编辑面 × DPI 三档）+ 工时（M1→M5
  ~8 工作日）+ IME 三平台。**自研栈双判据全过**（空闲 Priv 100.6 ≤150 ✓ / 20 万行增量
  +16.7 ≤50 ✓），对 WebView2 改善空闲 −65%、大文档 −92%。**呈请用户裁决过门（推荐接受
  自研栈为渲染底座，进 E5）**。**遗留（K4 完整性，非 M5 范围）**：cases 的 `"$1==$S2"`
  捕获组比较未实现（rust raw 字符串闭合依赖）。

- v1.19（2026-10-01）：**M4 决策门关闭（用户拍板采路径 ①）+ E5 议题文档立项**。
  **M4 裁决**：用户「接收」——接受自研栈为渲染底座，进入 E5。判据依据：自研栈双判据
  全过（空闲 Priv 100.6≤150 ✓ / 20 万行增量 +16.7≤50 ✓），对 WebView2 改善空闲 −65% /
  大文档 −92%；Servo 内存非卖点（空闲 265 > WebView2）、gpui-ce 20 万行爆表 +2.1GB。
  报告 §3 三路采 ①（② 底盘再削余量已不大，③ 判据已过无降级依据）。**M4 报告 §7 已标注
  裁决；四个上报决策点全部关闭**。**E5 议题文档立项**
  （`docs/superpowers/specs/2026-10-01-E5-product-integration-issues.md`）：收敛实现方案
  §3/§4.2/v1.1-v1.18 注记中全部 E5 散点为 7 项决策清单——① 宿主循环整合（a 全换 winit /
  b 子窗独立 loop 倾向 / c 子进程）② chrome 归宿（中间态/全原生/V 线/Servo 四候选）
  ③ V 线 spike 排期 ④ Monaco 摘除节奏（含 NotesPane 第二实例 + DiffEditor 视图）⑤ 分发
  矩阵 ⑥ 主题三底座补齐 ⑦ 丢失能力取舍（a11y/剪贴板/双击选词/查找 UI）。**关键路径 =
  议题 1 + 议题 2**，其余多依赖议题 2；**缺一项关键输入** = chrome 中间态联合内存实测
  （编辑器原生 + chrome 留引擎，v1.1#6 的中间态栏），建议作为 E5 第一动作补出。
  **呈请用户拍板顺序**：议题 1 → 补测中间态 → 议题 2 → 议题 3-7 顺势定。
  **Z 备胎不预做**（触发条件未满足）；12 周止损未触发（M4 提前过门，M1→M5 ~8 工作日）。

- v1.20（2026-10-01）：**E5 直达终态拍板 + 双 spike 定案（议题 1 b-原 + V 线悬崖排除）**。
  用户澄清终态诉求 =「原生 Rust 展示现有 Vue 组件」（chrome 不留任何引擎）且**不设中间态
  交付点**，拍板直达。现役 UI 零 ElementUI 依赖（package.json 仅 vue+pinia，22 组件全手写）
  ——「UI 端不重写」在组件逻辑层成立、样式需控件层适配。**双 spike 当日完成**：
  ① vline-spike **10/10 PASS**（rquickjs 0.14 + Vue 3.5 production bundle 191.6KB esbuild
  CJS）——Proxy 响应式/computed/watch/组件嵌套 setup+expose+emits/Promise 微任务调度
  （execute_pending_job 泵）/createRenderer patch 序列全对，**QuickJS 非 V8 兼容性风险
  正式关闭**；坑：ctx.with 闭包内 execute_pending_job RefCell 重入（JS 调用与微任务泵交替
  放 with 外）、createRenderer({patchProp,...nodeOps}) patchProp 必传并列。② embed-poc
  **b-原五点全过**（手写宿主 GetMessageW × 编辑器独立线程 winit loop + with_parent_window
  WS_CHILD 子窗 + wgpu 30 Vulkan）——嵌入落位/几何同步（WM_SIZE→SetWindowPos→884x501→
  1174x629 精确）/退出协调（join=true 多轮）/双循环共存；**b'（同线程混合泵）经 winit
  源码查证排除**（pump_app_events 仅 macOS 实现）。跨线程创建教训：WS_CHILD 创建期系统向父
  同步 SendMessage（WM_PARENTNOTIFY），父线程不泵消息则 create_window 阻塞（spike 曾拖 5s，
  常驻泵后 0.0s）——集成铁律：宿主线程必须持续泵消息。**留真机人工清单**：呈现可见性/焦点
  切换/键盘 IME（沙箱三重环境限制实锤：gui-poc 本体窗口抓屏同黑/SendInput 不达/PS P/Invoke
  失灵，非代码问题）。**E5 议题 1 ✅ b-原、议题 2 ✅ 2.3 V 线直达、议题 3 ✅ 完成**；
  下一步 = 全量施工（控件工具包→22 组件适配→桥通道 QuickJS 化→Monaco 摘除→主题三底座→
  剪贴板/双击选词/查找 UI 补齐→a11y 取舍明示）。新增依赖：rquickjs（MIT，spike 已用，
  施工将正式引入）。提交 b7b479e。

- v1.21（2026-10-11）：**E5 App 骨架批次落地——新架构 CrabPad app（--app）+ 自包含发行包**。
  组件适配三批（MessageBox/RecoveryBanner/FileIcon/AboutDialog，4/22）与真实页面视觉批次
  之后的第一步「装成 app」：gui-poc `--app` 进新架构主窗口（winit + wgpu + QuickJS×Vue
  chrome + EditorSurface 多标签会话 + Rust 宿主服务，**零 WebView2**）。架构对应约定 10
  「前端只展示，业务在宿主」的 V 线形态：chrome = 展示/交互编排（act 队列回流，菜单开合
  纯 UI 态归 JS）；业务全在 Rust（DocTab 会话/文件 IO/编码/剪贴板），经 setProps 推送。
  **三层合成**（chrome → 编辑器 plan 平移 → overlay）经 compose_layers 纯函数收口（回归
  单测覆盖槽位映射）；overlay 层 = 独立 VlineApp（菜单下拉/MessageBox 确认/AboutDialog，
  沿用 --shot-ui 场景隔离）——单 renderer 双 app 树会产生第二个不可达根，不可行（实测）。
  宿主服务：comdlg32 文件对话框（零新 crate，windows-sys feature）/ encoding_rs 编码探测
  （BOM→UTF-8 校验→GBK 回退，主产品同依赖——新增 crate 依据：编辑器 app 打开真实政务
  GBK 文件为硬需求）/ Win32 CF_UNICODETEXT 剪贴板。真实组件复用：MessageBox（未保存关闭
  确认/错误弹窗）、AboutDialog（帮助→关于）、FileIcon（标签图标）——源码零改动。
  MenuBar/TabBar/StatusBar 为 vline 原生新写（零改动适配依赖 documents/ui 全量 store 形状，
  属「桥通道 QuickJS 化」阶段，勿混）。**两 bug 收缴**：① compose 层 stage 未推进——编辑器
  层并入后槽位基-offset 漏更新，overlay 文本全部错位映射到编辑器槽位（现场 = 菜单弹层七行
  只见一行；headless 复现 → 提炼 compose_layers + 回归单测，编译期防再犯）；② 菜单锚点
  双重缩放（宿主传物理像素、JS px() 再乘 scale → 弹层漂到 2 倍位置）。验证：单测 169 绿
  （+6：compose_layers 映射/编码往返/appio 矩阵）；`--shot-app` 三帧离屏出图像素断言
  （base 菜单/标签/状态三带 + menu 弹层 + dialog 遮罩卡片）全 PASS；窗口冒烟
  smoke-app-window.ps1（标题/WM_CLOSE 生命周期）PASS；打包 package-app.ps1 →
  target/dist-app/crabpad-vline/（crabpad.exe + app-bundle.cjs + lang×16 + fonts + run.bat
  + README，29.9MB + zip）——**包内 exe 双验证**（--shot-app 三帧 + 窗口冒烟）PASS，
  bundle/lang/fonts 走 exe 同目录发现链路实证。血训：PS1 中文必须 UTF-8 BOM（重复踩）；
  {格式化打印小数被 {:.0} 抹平导致调试盲区（uv dump 全 0 假象）；git Bash heredoc 写源码
  被 Mimosa hook 拒绝——源码改动必须走 Write/Edit。留真机人工清单：呈现可见性/焦点切换/
  键盘 IME 真机注入（沙箱三重环境限制口径不变）；文件打开对话框真机手测。
