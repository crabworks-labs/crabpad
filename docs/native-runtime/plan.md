# 原生运行时（V 线）— 实施状态

## 里程碑（台账 A.x 全文见 [parity-ledger.md](parity-ledger.md)）

| 段 | 内容 |
|---|---|
| A.29–A.31 | 主题/字号/字体接线三批（M2 收口） |
| A.32–A.33 | M1 布局引擎收口 + M3.2 select 展开 |
| A.34–A.35 | 闸门一条命令 + 截图档独占指针 + 目录归位/工具同源 |
| A.36 | 原生插件体系 |
| A.37 | webref 跨引擎保真对照落地（第 17 档） |
| A.38–A.40 | AppSelect 迁 naive NSelect + 菜单 naive 化收口 + 样式面审计 |
| A.40–A.43 | 菜单遮挡层语义 + stacking context 树 + 诊断 devtool + HUD |
| A.44+ | 组件脚手架切片（见 [../scaffold/plan.md](../scaffold/plan.md)） |

## 历史基线与本次结构调整

2026-11-18/19 的 workspace 库与 smoke 七例通过；verify 为 16/18，webref/layout 缺官方采集照 FAIL，不写成全量绿色。

本次实现位于 `backend/crates/crabpad-runtime/`，产品适配在 `backend/crates/crabpad-host/src/vline/`；清单/SHA 归轻量 assets，CSS 编译器归 stylec。一次 assets/runtime/stylec 脱仓全部 targets 为 844 passed、89 条 Cargo 终态；不引用它作为后续源码的永久基准。

本轮从零 workspace 全部 targets 实际为 1305 passed / 0 failed / 4 ignored（103 条 Cargo 终态）；当前物料已真实复采并经唯一提升口更新为 90 文件。完整轮次与未完成项以 [构建与发布状态](../build-release/plan.md) 为准，不将局部结果拼成最终全绿。

## 产品指针与共享逻辑视口补修（2026-11-23）

- `ops-core.js::setRects` 在几何与 resize 回调之前发布逻辑 `window.innerWidth/innerHeight`；行为 RED 的 `[undefined, undefined, 100]` 已变为真实 `[960,600,100]`，随后视口变化亦先于回调。真实产品 Vue 菜单在 DPI 1/1.5/2 完成翻边，不再因缺值留在视口外。
- host 的拖选重绘、右键释放、已有 Escape 处理器关闭路径与字符选区取文同批补修；真实 Vue/GPU 菜单五条回归全过，不新增 runtime/host 边界或桥命令。
- 补修后的增量 workspace 全部 targets 为 1316 passed / 0 failed / 4 ignored、103 条终态，UI 435/435、vue-tsc exit=0。完整 18 门仍 16/18（Node 1191/1191；47 帧/V 线 2/2/组件六场景通过）：当前 webref 官方采集实际 DPR/视口漂移，0 帧导入而前置 FAIL；layout 本轮 102/102 执行、51 比较通过/51 缺件。
- 本轮活窗 AX 仅一个窗口节点，官方报告截图不可用，0 次输入、正常退出码未知；不激活或用别的截屏技术绕过，不将其算通过。原 r6 About 红样和 DPR 未认证边界不改写；原始回执/字节保存见 [构建与发布状态](../build-release/plan.md)。旧脱仓 844 条轮次仍是自己的证明边界，不自动升级为本轮产品/SDK/发布认证。

## 2026-11-23 指针反馈后的增量验证

`ops-core.setRects` 补齐逻辑 `window.innerWidth/innerHeight`，并在几何/resize 回调之前发布；真实 Vue 菜单能依据实际视口翻转。产品层补修后续行拖选重绘、右键释放、中文字符选区及既有编辑动作，菜单五项真实 Vue/GPU 回归通过；未改 runtime 绘制/布局算法或物料捕获身份。

新 release 完整 workspace/all-targets **1316 passed / 0 failed / 4 ignored**（103 条终态），UI **435/435** 与独立 vue-tsc exit=0。完整补修总闸于 2026-11-23 15:08:35.801Z 结束，**16/18、exit=1、signal=null**，Node **1191/1191**、0 失败/取消/跳过；app-full 47 帧、V 线 2/2、组件 6/6 均过，输入前后零漂移。这是增量轮，不覆盖旧从零轮次。

本轮 webref 没有可导入官方采集，前置阶段 FAIL，不能沿用旧 About 像素比较。新采集实际 1056×616 / DPR 0.9090909361839294，支持的 960×560 视口重设不生效，未导入任何部分帧；layout 本轮 102/102 执行、51 比较通过/51 缺件。官方活窗仅返回一个窗口 AX 节点，截图不可用，未投递鼠标/键盘/剪贴板动作，不绕过获取像素，也不记作活窗通过。451 份原始输出已按字节保全，历史 DPR、About、完整活窗及分发未认证边界不变。明细见 [构建与发布状态](../build-release/plan.md)。

## 编辑器指针补修后的增量轮（2026-11-23）

`packages/crabpad-sdk/vue-native/runtime/ops-core.js` 的 `createShell` / `setRects` 补逻辑 `window.innerWidth/innerHeight`，在几何/resize/ResizeObserver 回调前可读；真实产品菜单的 DPI 1/1.5/2 定位及五项动作/关闭回归通过。host 同批修拖选立即重绘、右键释放、中文字符选区与剪贴板动作，不改运行时模块边界/桥表/依赖或历史捕获物料。新 release 完整 workspace/all-targets 为 **1316/0/4**（103 条终态）、UI **435/435**、vue-tsc exit=0；这不是重新从零构建。

完整补修总闸为 **16/18、exit=1、signal=null**（Node **1191/1191**、47 帧 fails=0、V 线 2/2、组件 6/6），输入与保护文件无漂移。本轮 webref 为新官方采集实际 DPR/视口不符后未导入的前置缺件 FAIL，不能沿用补修前 About 比较当本轮结果；layout 实际 102/102、51 比较通过/51 缺件，DPR 历史边界保留。官方活窗截图不可用，只有单个窗口 AX，未发送输入、不绕过、不证明产品健康或正常退出。451 份原始输出已按字节保全；详情和入口见 [构建与发布状态](../build-release/plan.md)。下列 r3/r5/r6 与原 live 轮次均为补修前历史，不混算本轮或绿色收口。

## 2026-11-24 官方六帧与人工查看入口

当前源码六帧已按原始 PNG 和前后实际元数据保全、通过生产导入器；新 webref 单项 **11/12、exit=1、signal=null**，About 卡片几何相同而亮文字带 **native=1574、browser=1340，原双侧阈值 1500**，因此仍 FAIL。它取代“当前尚无可导入六帧”的状态，不改写上面的 2026-11-23 完整 16/18 回执，也不将原生六场景通过等同跨引擎通过。31 份原件及 24 文件 / 640,182 字节原生输出保全，未转换像素或放宽阈值。

960×360 / DPR1 另复采 17 条原始布局记录；原 51 行索引未改，仍未补齐缺失 51 份。独立人工查看页读取原测试页 JSON，显示当前与测量记录 DPR、进度/错误和记录表；原页测量后卸载为空不能当作通过。未改 runtime 算法、封存采集输入或协议。完整证据与未认证边界仍以 [构建与发布状态](../build-release/plan.md) 为准。

## 2026-11-24 官方六帧复采与可见结果入口

当前源码六帧已由官方 Browser Use 实际采集、原始字节保存并通过生产导入器；新 webref 单项为 **11/12、exit=1、signal=null、输入零漂移**。About 两侧卡片均 `(250,78,460×361)`，native 亮文字 1574、browser 1340 < 原阈值 1500；这是真实像素 RED，不再是六帧缺件，也不证明具体渲染/采集环节的因果。31 份浏览器原件与 24 份原生输出（640,182 字节）已保全，不改原图、字体或阈值。

布局复采的 960×360/DPR1 原始 17 条仍是已有倍率，旧 51 行输入未改，缺失 51 配对与历史 DPR 一致性未认证边界保留。独立人工查看页只展示原 JSON、状态/错误和当前/记录 DPR；原页卸载画面后变空，不再用黑底判断完成。它不改 runtime/来源封印或填入缺失矩形；原始证据与最新轮次见 [构建与发布状态](../build-release/plan.md)。未重跑完整 18 门，产品活窗及分发验收仍受各自边界限制。

## 2026-11-24 同源六帧补验

六张官方原始960×560/DPR1截图及真实前后元数据已保全并经生产导入器接纳；新的单项比较实际12条/11通过/1失败、exit=1、signal=null、输入无漂移。About两侧卡片 `(250,78,460×361)` 几何一致，亮像素native1574/browser1340，仍不满足原双侧1500阈值；不改产品样式、图片或判据。新原生24文件/640,182字节已按字节保全。这不是新的完整18门，也不认证自动采集/DPR1.5/2/干净机器。

布局960宽/DPR1的17条原脚本文本与接收包一致，但重复已有组合，旧51行矩阵输入未覆盖、缺51份仍未解决。人工查看页在独立页面展示状态、当前及测量时DPR，不改源测试/JS/CSS/封印或补数据；黑底不再是人工结果提示。详情见 [构建与发布状态](../build-release/plan.md)。

## 2026-11-25 动画观测窗口与输入时钟

- `crabpad-native.rs` 在 `CRABPAD_MEASURE` 门控内增加原生输入记录（`measurement_input_record` / `measurement_input_kind` / `measurement_input_complete`）：与 `measurement_snapshot` 同一时钟和 buildId，带递增序号；窗口生命周期事件（`Focused`、`RedrawRequested`、`Ime::Enabled/Disabled`）不计为输入。运行时单测 8/8，重编 exit=0，运行时 SHA-256 `e385bfc2…`。
- 分类器 `inputWindowSummary` 以首/末实际快照为观察边界，原始事件全部保留，只有窗口内输入进入“期望 0”；`transitionTimingSummary` 另给出不改判定的 `inputWindow.byKind`。
- 当时的临时活窗采集器所写合并证据日志改为只收整行并用 UTF-8 解码器：winit 的 stderr 诊断不带缓冲、一行分多次写，旧实现会把 stdout 记录截进诊断行中间（实窗首次观测即出现，分类器如实判证据不完整）。保存的 `native.log` 现即分类器的输入；相关临时诊断采集器已于 2026-11-29 清理移除。
- 当时的专用输入来源诊断回归按新合同改写（旧格式日志只有诊断行，已被分类器改动弄红而未被跑过）：窗口内输入仍判红、非输入诊断仍不计数、无覆盖声明即证据不完整；引用被改模块的六份测试 123/123。该专用诊断回归随对应临时采集链于 2026-11-29 清理；此处结果仅为历史记录。
- 三次正常动画实窗观测均因桌面真实输入/失焦判 FAIL；六段时长与采样间隙在受扰轮次里落在预算内，不作为验收。慢动画负控与真实指针菜单取证待无人操作的桌面。
- 证据与分项结论见 [构建与发布状态](../build-release/plan.md) 的 2026-11-25 小节。

## 待办 / fail-closed 边界（2026-11-23历史轮次）

- **总闸已恢复真实终态，但不是绿色**：`final-verify-r3` 与 `final-verify-r5` 各为 18 门 / 16 通过 / 2 失败、exit=1、signal=null、完整 Node 1189/1189。r3 的 webref 旧封印不符、layout 缺件；r5 的 webref 为 About 单红、layout 因旧输出非空拒绝执行，各轮不混算。清除旧结论表的中断 RED → GREEN/127 条探针保留。布局每轮独占目录补修经行为红样、186/186 局部回归及两轮真实矩阵复跑验证；修复后的完整 `final-verify-r6` 于 2026-11-23 05:10:02.498Z 结束，实际 Node 1191/1191、0 失败/取消/跳过，总闸仍为 16/18、exit=1、signal=null，webref About 单红、layout 本轮 102/102 执行且缺 51 份 envelope。输入前后哈希一致，原始日志及本轮截图/矩阵已保全，不将完整失败终态写成绿色收口。
- **官方 webref 六帧 r6 未通过**：12 不变量 / 11 通过 / 1 失败，About native=1574、browser=1339（r5 为 1338），原双侧阈值 1500、卡片均 `(250,78,460×361)`。采集前后 DPR=1，普通数字字体测宽一致；独立整数像素原图诊断中，官方视口/整页/局部截图均把 0/255 条纹采成 82/172。它证明采集/渲染链改变细像素，但未定位具体环节或证明 About 全部差异，不改产品样式、原图或阈值。
- **layout 完整矩阵未取得**：旧轮 102/102 执行、34 比较通过/68 缺件；后来取得 480 宽/DPR1 的 17 份原始接收回执，独立 51 行输入实际执行 102/102、51 比较通过/51 缺件、exit=1、signal=null。早期诊断转录未导入，历史 480/DPR2 collector 与当前 `[480,360,1]` 的差异仍未认证，`captureTimeDprConsistencyVerified:false`。默认输出独占修复后的两轮真实复跑保持相同缺件结论、不同目录且旧 363 文件不变；官方未提供 DPR/zoom 能力，实际快捷键未改变倍率，不补造剩余配对。
- **干净机器启动**、独立依赖分发、许可终审及完整活窗仍未认证。候选 r3 的 12 张 JPEG 只证明 Unicode/textarea/readonly/控件回写/Slider 50→84/modal Escape，无真实 IME/drop/完整动画或退出回执。r4 无对应输入的变化分别保全、暂停验收，后来实际退出 exit=0、signal=null、五项文件哈希未变，状态为 `PROCESS_EXIT_NOT_LIVE_ACCEPTANCE`。Windows 锁屏激活时不尝试解锁或输入。桌面恢复后，产品默认启动/新建/两行直接 Unicode 有四张原图，但实际 exit=1、signal=null；已匹配的 AppHangB1/minidump 采样在 winit 消息等待，系统等待链未标死锁，根因与退出机制仍未确定。独立裸路径轮确认中文文件名与 84 字节 UTF-8 三行正文，一张原图和 exit=0 回执已保全，资产/输入哈希不变。菜单投递被拒、设置未显示、保存对话框未完成；退出无对应关闭动作，不能补算完整交互。另一次已有路径文档补验保存前后为 63/142 字节，画面及文件包含本会话未发送的文字；三张原始 JPEG、字节快照及 exit=0 回执已保全，输入归属与内容正确性未认证，暂停后续输入。启动 smoke、局部观察、写盘与退出只证明各自边界。
- `<img>` 当前有界实现已包含外部 SVG 子集、GIF/WebP 帧合成与调度、JPEG EXIF 方向、object-fit/object-position、load/error 与自然尺寸反馈。权威边界见 [兼容矩阵](../../ui/src/scaffold/COMPATIBILITY.md)、[CSS 支持表](../../ui/src/scaffold/CSS-SUPPORT.md) 和 `backend/crates/crabpad-runtime/src/render/image.rs`；不能再引用早期“外部 SVG 不上屏/无动图/仅 fill”结论，也不能将 runtime 合同自动算成产品 `PreviewPane` 或活窗完成。

## 血训速查（改引擎前必读，全文见台账）

绘制与命中同一份解析副本；测量与绘制同一套 Attrs；line-height 沿祖先取值（测量/paint 同口径）；
假 DOM 锚点必须带 nextElementSibling；naive 浮层收起是 v-show 不是卸载；
VVirtualList 行要等 ResizeObserver 收敛环；`scale` 必须在 props 顶层；
CSS 百分比 inset 进 calc() 整条失效；图像登记只在解析期；全局 image store 测试要串行化。

## 2026-11-25 P0–P4 本地验证终态

- native 输入记录新增单调序号、同源时间戳与 buildId，快照带 `inputEvents` 水位；idle/motion 分类共用双向序号和时钟检查，并验证事件时间落在首末快照的闭区间内。stdout/stderr 按完整行合并、UTF-8 解码；输入、窗口进入/离开及焦点变化均不忽略。动画标准仍为 300ms。
- 定向回归：六个相关 Node 套件 181/181、窗口套件 19/19、Rust snapshot 水位测试 1/1；完整 Node 串行套件 1239/1239。正常动画三次实窗尝试均因真实桌面输入/焦点事件判 FAIL；3000ms 慢动画负控与真实指针验收未完成，实窗安静时段耗尽后未重启桌面，不能记为运行时交互通过。
- Release workspace all-targets 测试 exit=0（4 项明确 ignored），Release workspace build exit=0；UI 435/435、`vue-tsc --noEmit` exit=0。完整 `node packages/crabpad-sdk/crabpad/check/verify.cjs` 为 18 门 / 16 PASS / 2 FAIL / exit=1。`shot-app-full` 47 帧 fails=0、V 线 2/2、原生 UI 6/6 PASS；这不抵消两项跨引擎输入失败。
- webref 因当前 source/input seal mismatch 未接受 Browser Use 输入，未形成有效本轮双侧像素比较；layout 执行 102/102，51 行通过、51 行因 `Missing envelope` 缺 Browser envelope。历史 DPR 一致性仍未认证；不补造截图、viewport、DPR 或几何数据。
- 总闸原始日志、结论、包对账和 checksums 已归档；分项结果及未认证边界见 [构建与发布计划](../build-release/plan.md) 的“2026-11-25 P0–P4 本地验证收口”。该轮为本机验证，不是全绿发布验收；完整活窗、浏览器采集和许可/分发认证仍未完成。
- 委派审阅回执 7/7 usable、0 failed/stopped/empty；审阅缺陷均与修复及行为测试对照，专门的 Ctrl+A `on_key` 事件路由探针未单独实现。读代码/回执审阅不构成实窗或浏览器验收；具体覆盖和未覆盖原因见同日构建发布计划的“委派审阅对账”。
