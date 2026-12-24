# 构建与发布 — 实施状态

> 历史轮次记录（2026-11-19 起）：文中 `verifyStyleTables`、两张签入的 `.tbl` 表、`native-styles.json` 保留清单等属于当时双轨，已随双仓收口废除；现行作者样式表为 `author.tbl`，由 `crates/crabpad-app/build.rs` 调 SDK stylec 在编译期生成到 `OUT_DIR`（见 `docs/build-release/design.md`）。本文件其余条目仍按当时事实保留，不代表现行入口。

## 第三方许可与当前分发状态

详见 [CrabPad 分发许可核验](distribution-licenses.md)。CrabPad 自有应用的 Apache-2.0 分发批准已记录；第三方分发清单仍不是放行结论。

## 2026-11-29 构建 / 测试工具收敛（本批）

- `npm run release` 由 SDK `cli/build-all.cjs` 调度 Rust 与 Node 测试；Node 发现根由 `crabpad.config.cjs` 的 `nodeTests.roots` 声明（`tests`、`ui/tests`），SDK 自身回归归 SDK 仓 `../crabkit/tests/`。Node worker、Cargo jobs 与 Rust 测试线程由 SDK `build/build-policy.cjs::deriveConcurrency` 依机器推导，`crabpad.config.cjs` 可显式覆盖。构建保护线为系统至少有 4096 MiB 可用内存，发布总限时 10 分钟。
- `ui/tests/` 每个产品业务域一个文件。产品与架构 Node 测试位于 `tests/`（应用发布编排守卫、业务领域依赖守卫、随包资产清单等）；通用组件、事件、渲染与动画回归归入 `../crabkit/tests/runtime/`；SDK 构建流水线回归位于 `../crabkit/tests/build/`；SDK 脚手架/打包/验收用例位于 `../crabkit/tests/{scaffold,package,acceptance,compiler,testing}/`。正式自动闸门共 12 项（`verifyGates`）。产品截图、活窗和 Browser Use 采集留给人工验收（旧 webref/layout 工具链已退役）。现有 Node 功能回归中的部分原生离屏渲染用例会输出 PNG。
- **正式运行未收口**：`D:\cache\code_agent\.tmp\te\formal-build-20261129` 从 2026-11-29 03:40:57 创建，最后活动 04:07:46，约 26 分 49 秒。Rust workspace tests exit 0（422.7 秒）、Rust release build、bundle manifest seal、两张 CSS 表 byte compare 完成。`verify/verdict.txt` 为 12/14：`coverage-sheet` 的 styles JSON 写入 scratch 与检查器预期 selected target 根不一致；Node 测试不完整，103/126 文件到达结束之前盘剩约 153 MiB，停止进程以免写满 D 盘。没有 Node 完整 TAP/逐文件绿色收据，没有 package/ZIP；截图没有跑。不能把这次叫全量成功，也不声称 40 分钟验收通过。
- 第一轮之后已完成上一轮具体偏差的修复与定向验证：工具入口关键合同 5/5、`browser-target-selection` 26/26、工具洁净度与 generated-checkpoint 42/42，以及集中 Node 回归 105/105、browser-target-focused 6/6、material-git-roundtrip 4/4（当前钉定源字节与捕获清单一致）。重点改动还包括修复移档 helper 导入层级、fixture 对 `CARGO_TARGET_DIR` 的 mock、`check-layout`/package helper 的 `<target>/tmp` 选择、scaffold font helper 显式 repo root、从 `verify.cjs` 拆出共享 fail-closed webref native-shot gate。全量原始日志与不完整回执保存在 `.tmp/test-evidence/formal-build-20261129-interrupted/`，后修复定向日志与 SHA-256 清单在其 `followup-targeted/`。
- **正式构建 r2（2026-11-29）失败**：`D:\cache\code_agent\.tmp\te\formal-build-20261129-r2\full-build.log`，耗时 302.3 秒。前端五档与 `crabpad-check` release 构建成功，两张样式表表头的来源标记因工具迁移被改写，CSS 校验失败，未进入 Rust workspace tests 或组包。
- **正式构建 r3（2026-11-29）失败**：`D:\cache\code_agent\.tmp\te\formal-build-20261129-r3\full-build.log`，exit=1，墙钟 2247 秒（37 分 27 秒）。五档前端 bundle 用时 5.2 秒，两张 CSS 表比对、Rust workspace tests、release、bundle seal 当轮通过；正式自动验证 13/14，Node 1348/1377、失败 29，运行约 25 分 41 秒，最低系统可用内存 7470 MiB。逐文件回执另有 95 条 `NO_CASE_SUMMARY`，不可冒充通过；未组包。
- **r3 后修复**：恢复两张样式表及捕获所钉 Rust 驱动的兼容字节，不改封存或哈希清单；其中生成注释和旧版 Rust CLI 帮助中的旧路径是兼容字节，不是仍可调用的入口。重做 bundle seal 顺序测试夹具，修正 webref 迁移后相对导入，移除依赖已删除转发壳的测试期望。三个真实 Node 子进程复现并修复回执提前结算；仍保留 PID、原生 TAP、同轮所有文件及退出码核对。通知的原始 exe 单独复跑 36 场景 exit=0，尚不能确认并发时的原生异常已修复。
- **r3 后定向验证**：实际 Node 双 worker、原生 TAP 和逐文件回执交给同一验收判据核对，exit=0、9/9 文件、58/58 用例，包含 Git 字节往返、异地构建、starter、seal 与验收负控。证据：`D:\cache\code_agent\.tmp\te\r3-followup\targeted-receipt-gate.json`。使用既有 release 二进制跑相关定向用例，未重新编译完整 Rust workspace、未执行镜像/全量 starter 套件，未组包。
- **样式生成补验**：隔离目录中从当前源码重编 `crabpad-check`，运行正式编排共用的 `verifyStyleTables`。原生和 Naive 表均重新生成，分别与工作树提交输入逐字节一致，未用 r3 旧二进制，也未改写工作树样式表。证据：`D:\cache\code_agent\.tmp\te\r3-followup\current-style-tables.log`；不计为正式全量通过。
- **当前 release 的非 Node 闸门补验**：在同一隔离目录中用当前源码重建五档 bundle、Rust release 并重新封印，随后按正式闸门配置逐项执行非 Node 的 13 个检查，13/13，exit=0。旧桥源归档未提供，历史 75 条分母仍未校验；不把当前派发 80 条当作旧分母对账。本次无完整 Rust 测试、Node 全量或组包，证据见 `D:\cache\code_agent\.tmp\te\r3-followup\current-non-node-gates.log`。
- **当前 Rust 工作区补验**：在已有隔离构建目录调用正式编排共用的 `runWorkspaceTests`，实际执行 Cargo release `--workspace --all-targets`，446.0 秒，103 份测试终态，共 1389 通过、0 失败、4 忽略。忽略项为吞吐量探针、两条依赖 Node 生成夹具的文件交互测试和 HMR；其中 HMR 随后直接使用这次 Cargo 交接的唯一测试可执行文件，真实 starter 用例 1/1、约 31 秒。证据见 `D:\cache\code_agent\.tmp\te\r3-followup\current-rust-workspace.log` 与 `D:\cache\code_agent\.tmp\te\r3-followup\current-workspace-hmr-consumer.tap`。本次仍未运行正式全量或组包。
- **starter 补验**：CSS 诊断、冷启动、真实 HMR 和其余候选包合同先通过 31/32；独立包因许可证审计器找不到同级 `lib/license-supplement.cjs` 失败。修正 starter 复制路径后原用例独立复跑 exit=0，产出 `CANDIDATE_ONLY` 目录，验证清单及包内运行时 `--check`。原始失败和复验分别见 `D:\cache\code_agent\.tmp\te\r3-followup\targeted-starter-workflows.tap`、`D:\cache\code_agent\.tmp\te\r3-followup\targeted-starter-package-green.tap`；没有产出 CrabPad 正式产品包。
- **HMR 流程提速**：正式流程从本轮 `cargo test --workspace --all-targets` 的结构化回执读取唯一 `starter-hmr` 可执行文件，只向后续验证阶段传递，缺件、重复或越出所选构建目录均失败。Node 仍生成三份快照并执行真实的状态保留断言；单独运行 Node 没有本轮交接时仍走隔离 Cargo 编译。构建、封印顺序及输出隔离回归 26/26；定向真实 Cargo 回执交接后，starter HMR 用例 1/1，约 26.5 秒，之前单独编译的样本约 260 秒。两次为定向样本，尚非正式墙钟收益。证据在 `D:\cache\code_agent\.tmp\te\r3-followup\hmr-cargo-real.log`、`D:\cache\code_agent\.tmp\te\r3-followup\hmr-reused-starter.tap`。
- **通知回归免截图**：移除五组正向用例原先写出的 402 张 PNG 和仅为存图的绘制；仍在内存中渲染并检查主题、文字、动画和滚动等功能，保留完整场景身份、四项故障对照及路径拒绝。旧程序多行用例生成 3 张图作为负控；新程序跑完整通知回归 exit=0、1/1（约 300 秒，含独立 Rust 构建），五组正向用例均无 PNG。证据见 `D:\cache\code_agent\.tmp\te\r3-followup\notification-no-png-red.log` 与 `D:\cache\code_agent\.tmp\te\r3-followup\notification-no-png-green.tap`。这不是全量并发复验；其他离屏功能测试不在本项改动范围。
- **原生功能并发补验**：使用当前源码编出的 release 二进制，以两个 Node worker 执行图像事件、通知、starter 控件和 starter 端到端回归；墙钟 194.3 秒，最低系统可用内存 7214 MiB。验收判据核对同一活动 PID、原生 TAP、逐文件回执和退出码，4/4 文件、7/7 用例、0 跳过/TODO。通知崩溃在该定向并发样本中未复现，starter 端到端形成候选包，不是正式产品包。证据见 `D:\cache\code_agent\.tmp\te\r3-followup\targeted-native-concurrency.tap` 与同名 `.jsonl`。
- **30 分钟优化方向**：先测 Node 阶段内的重复 Rust 编译和重型物料验证。r3 独立源码包测试文件约 647.6 秒，物料审查测试文件约 552.7 秒；两文件耗时有重叠，不能直接相加。优先验证隔离构建能否复用已编译依赖，以及物料校验的重复 I/O 能否合并，不跳过负控或削弱隔离验证。
- **测试合并（净减 7 条）**：`starter-e2e.test.cjs` 只生成一份候选包，保留原两组的作用域渲染、坏源码拒绝且不覆盖上次成功记录、发布清单、许可证内容及包内 `--check`；`starter-package.test.cjs` 仍保留损坏、缺件及路径等负例。`generated-material-review.test.cjs` 的三对锁文件检查共用变更后的输入，但仍分别调用捕获和规范化两个入口；物料边界复用同一份 4,096 文件基础输入，仍实际接受 4,096、拒绝 4,097 且不写溢出结果。重复的截图门和唯一 Node runner 结构断言归入 `verify-gates.test.cjs`。独立 Rust 源码包的隔离编译以及正式运行入口均未变。
- **合并后定向验证**：脚手架与闸门四文件 39→36，均全绿；两次均用相同的运行时和样式编译器、两个 worker，墙钟 260.0→221.7 秒。物料审查与 r3 同文件对照 65→61，61/61 通过，墙钟 509.3 秒。同一脚手架范围曾与物料组同时运行，触及定向限时并停止，未计为通过。日志位于 `D:/cache/code_agent/.tmp/te/test-merge-800a3bd1c99f4c1980253d046d2a21e4/` 的 `starter-before.tap`、`starter-confirm.tap` 和 `material-after.tap`；合计 97 条通过、无跳过，不外推为正式构建耗时或全量总数。
- **正式运行边界**：下一次正式轮须单独授权，使用全新 D 盘隔离 target，单轮上限 40 分钟、最低系统可用内存预留 4096 MiB；不把局部测试算成正式构建通过。

## 本次 backend 重组（2026-11-22，验收未收口）

所有 Rust 编译入口在 backend；根 virtual workspace 与 Cargo.lock/.cargo/默认 target 唯一。七个业务 crates、通用 runtime/stylec/assets、host/tools 各归职责，产品入口薄化；K0 CLI 的真实输出与失败退出已核对不变。**截至 2026-11-22**，当时未暂存、未提交、未推送；正式产品打包仍受完整闸门全绿条件限制。后续轮次见本计划后续日期记录。

### 已完成与实际轮次

- 原有主壳 107 条测试主体保留；独立业务图与入口/夹具责任有真实 Cargo 图及负控。另将 `e19fb49:src/bridge.rs` 原始 Git blob 导出到仓库外，用当前工具独立补验：旧 75 条均有当前宿主臂，新派发 80 条，台账提及 75/75，两工具 exit=0、signal=null。它仅为机械对账，不证明 UI 真可达或行为等价，不改写完整总闸里旧源缺失时的降级日志。
- 清理前保存旧输入与证据，显式清空 selected target 后完成 bundles → styles/Naive 表 → workspace release → seal。该轮 build-id 为 `4b70ded+2026-11-22T08-15-09-084Z`；不是用增量素材冒充从零构建。
- `cargo test --offline --locked --release --workspace --all-targets -- --test-threads=1`：103 条 Cargo 终态，1305 passed / 0 failed / 4 ignored。
- assets/runtime/stylec 脱仓全部 targets：844 passed、89 条 Cargo 终态，外部字体明确提供，父四个二进制身份不变。
- root/backend 完整串行 Node 一轮 1187/1187、无失败/跳过/取消；此轮早于新增 webref 绝对阈值边界测试。该测试所在文件另跑 80/80，不能将两轮相加冒充新的完整分母。
- UI `npm test` 434/434；独立 `vue-tsc --noEmit` exit 0。
- K0 frozen stdout 逐字节相同；八组真实进程正常/错误/退出/CWD 合同及六条库内 CLI 测试通过。
- 构建/打包路径与 PS 5.1/7 参数/真实退出探针 36/36；root-relative 清理/隔离/输入 seal/测量反例 62/62。
- release workspace lib/bins clippy exit 0，保留现有警告，不宣称 warnings-free；恢复的会议设置测试实际执行 1/1。

### 编辑器指针补修（2026-11-23，增量验证）

- 后续行拖选已经改变选区却未请求重绘，修复 `drag_selection_tick` 的变化判定，不再只在边缘自动滚动时返回 true。右键释放补入已有 Vue contextmenu 通道，使用已呈现命中树和逻辑坐标，保留当前选区；未新增桥命令。
- `selection_text` 按字符偏移取文本，修复中文/emoji 的 UTF-8 字节切片错误。复制、剪切、粘贴、全选接回 Rust；复制不置脏、剪切写剪贴板失败不删文、只读/大文件在 IO 前拒绝，回归使用注入 IO，不写用户剪贴板。
- 真实 Vue 右键菜单的五条回归已红绿验证：全选到达共享文档，Escape/外部左键/滚轮/失焦收起且保留选区，外部左键继续原生拖选。共享 `setRects` 在几何/resize 回调前发布逻辑 `innerWidth/innerHeight`；缺失值导致菜单不翻边的 RED 保留，实际菜单在 DPI 1/1.5/2 均在视口内。
- 五档 bundle 重打并 seal，build-id 为 `4b70ded+2026-11-23T13-10-47-185Z`。随后 workspace release 构建 exit=0；完整 `--workspace --all-targets -- --test-threads=1` 为 1316 passed / 0 failed / 4 ignored、103 条 Cargo 终态，UI Node 435/435、独立 vue-tsc exit=0，源码与四项 ASR 保护输入前后无漂移。该轮为补修后的增量验证，不改写前面的从零 1305 条轮次。
- 补修后完整 `editor-pointer-fixes-r1/gates-r1` 于 2026-11-23 15:08:35.801Z 结束：18 门 / 16 通过 / 2 失败，exit=1、signal=null、启动/收尾错误均 null。全量串行 Node 1191/1191、无失败/取消/跳过；app-full 47 帧 fails=0、V 线 2/2、组件六场景 ALL PASS。旧源独立归档实际入参有效，仍仅证明机械对账；输入、产物与 ASR 四项前后零漂移。
- 本轮 webref 为缺完整官方采集的前置 FAIL，不能沿用旧 r6 的 11/12 比较：准备六帧后，官方页面从 960×560/DPR1 变为 1056×616/DPR0.9090909361839294，支持的视口重置未恢复，0 帧获准导入。不伪造 DPR 或改写旧封印，原 About 1574/1339 与 1500 阈值红样仍保留。layout 本轮真实执行 102/102、51 比较通过/51 缺 `Missing envelope`，历史 DPR 一致性仍未认证。
- 新 exe 与隔离四行中文临时文件的活窗复验只取得一个窗口 AX 节点；官方工具报告 `Screenshot unavailable for 45000`，没有可操作文本元素，0 次鼠标/键盘/剪贴板操作。未激活、移动或改用别的技术绕过像素边界，仅停止本轮自己的测试任务；原 RUNNING 回执不改写，两个自有 PID 已不在，实际正常退出码未取得。隐藏/未渲染、应用健康与根因均不推断，活窗不算通过。
- 原始红绿、完整 Rust/UI 与 18 门回执在 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/`。本轮已逐字节保存 451 文件 / 18,106,577 字节：app-full 47、组件/V 线 24、layout 363、未导入的六帧准备材料 17；哈希零差异。物料声明输入未包含这些补修文件，捕获 helper/normalizer/collector 未改，不改历史 A/B。正式包、最终 archive-evidence 与条件提交仍未满足。

### 当前来源物料与作者链

- 新采集判据 38/38、捕获与兼容回归 91/91；真实 A/B 为 744 加载事件、740 唯一模块及七组独立磁盘证明，双方规则表 166657 字节相同。
- 已经 PREPARE → 唯一 `captureGeneratedMaterials` 提升当前物料：90 文件、读取 issues=0、无 INCOMPLETE 标记，旧 80 文件原件按字节留底。状态为 `REPRODUCED_DECLARED_INPUTS_VERIFIED`，范围仅 `DECLARED_COMPONENT_PIPELINE`；不认证 OS/非模块闭包、历史生成或法律合规。
- Git add/write-tree/checkout-index 字节往返 4/4：保护后 0 文件变化；移除保护的负控确实出现字节变化并被拒绝。
- 真实作者五步 prepare → `npm install --offline` → `npm ci --offline` → production build → candidate package 均 exit 0，父四个 exe 前后不变。候选为 272 文件 / 38,510,252 字节，仍为 `CANDIDATE_ONLY`、`licensesComplete:false`、`runtimeVerified:false`；本地离线缓存安装不等于独立依赖分发认证。

### 2026-11-23 编辑器指针补修后的验证

- 拖选重绘、右键释放、中文字符偏移、原生复制/剪切/粘贴/全选及真实 Vue 菜单关闭行为均有本批 RED → GREEN；`setRects` 在几何/resize 回调前发布逻辑视口尺寸，实际 DPI 1/1.5/2 菜单定位通过。没有新桥命令、模块/平台重组或依赖；当前声明物料未钉住这些改动，未改捕获 helper/normalizer 或历史原件。
- 五档 bundle 已重打并 seal：`4b70ded+2026-11-23T13-10-47-185Z`；随后 workspace release build exit=0，workspace/all-targets **1316 passed / 0 failed / 4 ignored**（103 条终态）、UI **435/435**、独立 vue-tsc exit=0。它是补修增量轮，不改写之前的从零 1305 条轮次。
- 补修完整总闸 `editor-pointer-fixes-r1/gates-r1` 于 **2026-11-23 15:08:35.801Z** 结束：**18 门 / 16 通过 / 2 失败、exit=1、signal=null**；实际串行 Node **1191/1191**、0 失败/取消/跳过，app-full **47 帧 fails=0**、V 线 **2/2**、组件 **6/6 ALL PASS**。18 条日志与结论表保全，输入/新 exe/bundle/manifest/旧桥原件及四项 ASR 前后零漂移。旧桥原始 Git 导出经哈希核对并由本轮工具实际消费，不改写旧轮降级记录。
- 本轮 webref 为 **缺完整官方采集的前置 FAIL**：新 run `7fd07c83-681b-4169-b79d-832e105f335f` 的实际页面后来为 1056×616、DPR `0.9090909361839294`，受控列表仍称 960×560；官方 viewport reset 后仍不一致，未导入任何帧，不补造 DPR/原图，也没有新的 About 双侧结果。此前 About 1574/1339 与 1500 阈值的失败只保留为补修前历史。
- layout 本轮 **102/102 执行、51 比较通过/51 `Missing envelope`**，使用原始 51 行输入，历史 DPR 未认证边界不变。新目录 `run-J6yRQK` 与本轮 47 张 app-full、24 份组件/V 线和未导入的 17 份浏览器准备材料，共 **451 文件 / 18,106,577 字节** 已逐文件拷贝复核零差异；不把准备材料写成采集通过。
- 活窗补验只定位本轮新 exe 与隔离临时文件，官方工具返回单个窗口 AX 节点后明确报告 `Screenshot unavailable for 45000`。0 鼠标/键盘/剪贴板动作，不激活、挪窗或换技术绕过；自建 task 停止后两 PID 已不存在。原 `RUNNING_NOT_LIVE_ACCEPTED` 回执未取得 child-close，保留原件，退出码/signal 均未知；不能写成正常退出或完整活窗通过。当前模型另直接查看本轮离屏拖选与编辑菜单图，但不替代活窗。
- RED/GREEN、构建/测试、完整失败终态、官方能力边界和原始输出均在 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/`。正式组包、完整活窗/跨引擎/分发认证及要求打包三件套的最终归档仍未满足；不作条件提交。

### 截图、活窗与真实红项（补修前历史轮次）

- `final-verify-r2` 没有终态回执：恢复时无进程，只有前 12 条新日志；原 RUNNING 记录和上一轮结论表分别留存，退出码、signal、时间与原因均未知。总闸开跑清除旧结论表的小修有中断 RED → GREEN 探针，判据自测 127/127；不能将它当作旧轮退出原因的修复。
- 恢复后的完整 `final-verify-r3` 已于 2026-11-22 16:21:26Z 真实结束：18 门 / 16 通过 / 2 失败，exit=1、signal=null、18 条原始日志与结论表齐全。完整串行 Node 为 1189/1189、0 跳过；产品截图 47 帧 fails=0、V 线 2/2、组件六场景 ALL PASS，四项 ASR 保护输入前后一致。两红分别为 webref 当前源码封印与旧 r5 输入不一致、layout 缺 68 份 envelope；不是最终绿色收口。
- 该历史轮次源码封印的官方 Browser Use 六帧 r6 独立导入为 exit=1、signal=null：12 不变量 / 11 通过 / 1 失败。About 卡片两边均 `(250,78,460×361)`，文字带 native=1574 / browser=1339（旧 r5 为 1338），原双侧阈值仍为 1500。采集前后 DPR=1；普通数字 `117.7 MB` 的浏览器字体测宽 58.328613px 与 native 相同。独立整数像素诊断的原始官方视口/整页/局部 PNG 均将 0/255 条纹采成 82/172，说明采集/渲染链会改变细像素；尚未定位具体环节或证明 About 全部差异的因果，不改产品样式、原图或阈值。
- 完整 `final-verify-r5` 于 2026-11-23 03:17:17Z 结束：18 门 / 16 通过 / 2 失败，exit=1、signal=null，完整 Node 1189/1189、0 失败/取消/跳过，产品截图 47 帧 fails=0、V 线 2/2、组件六场景 ALL PASS。18 条日志及结论表的 19 文件封印零差异，四项 ASR 和输入哈希前后一致。webref 为上述 About 单红；layout 因复用非空输出目录拒绝执行，本轮不能沿用旧轮的配对数。此轮先于下述重复运行修复，不冒充修复后的最终全量验证。
- layout 原轮实际执行 102/102，34 比较通过、68 缺 envelope。随后取得并按原始接收回执核验 480 宽/DPR1 的 17 条，与旧 34 条原件合入独立 51 行输入，早先诊断转录未导入。`layout-51-final-r1` 实际执行 102/102：51 比较通过、51 因 `Missing envelope` 失败，exit=1、signal=null、输入/二进制/bundle/规则表哈希无漂移。历史 480 宽/DPR2 的 17 条仍有 collector 与当前视口 `[480,360,1]` 不一致，`captureTimeDprConsistencyVerified:false`；官方未提供 DPR/zoom 能力，实际快捷键未改变倍率，不补造剩余 51 配对。
- 默认布局输出复用旧目录的问题已作最小修复：每轮 `mkdtempSync` 独占留底，显式 `--out` 非空仍拒绝。行为红样为第二次执行 0/102；布局/来源封印/路径/总闸四文件回归 186/186。两轮真实默认复跑各执行 102/102、51 比较通过/51 缺件、exit=1、signal=null，目录不同且第一轮 363 文件字节不变。该探针只证明重复运行与证据保护修复有效，不将缺件矩阵写成通过。
- 修复后的完整 `final-verify-r6` 于 2026-11-23 05:10:02.498Z 结束：18 门 / 16 通过 / 2 失败，exit=1、signal=null、启动/收尾错误均 null。全量串行 Node 实际 1191/1191、0 失败/取消/跳过，包含新增两条重复运行行为测试；产品 app-full 47 帧 fails=0、V 线 2/2、组件六场景 ALL PASS。webref 仍为 About 1574/1339 单红；layout 本轮实际执行 102/102、51 比较通过/51 缺 `Missing envelope`，不再因旧输出非空而拒绝。四项 ASR 及五项输入哈希前后零漂移，18 条原始日志和结论表共 19 文件封印零差异；这是完整失败终态，不是绿色发布验收。
- 历史桌面冒烟曾七例 PASS（可见窗口/标题、WM_CLOSE 后 exit 0），只证明启停，不代替完整桌面保真。活窗自动入口已于 2026-11-29 清理，不计入当前自动闸门；需要时由用户人工确认。
- 真候选包 r3 活窗的 12 张原始 JPEG 已按字节保全：Unicode 输入/echo、textarea 两行/echo、readonly 不可改、checkbox/switch/radio、Select Three 回写并收起、Slider 实拖 50→84、modal 打开/Escape 关闭。它不是完整交互或真实 IME composition；恢复时 r3 进程和 driver 已不在，未取得退出回执，不臆断正常退出。r4 的 Message 1 键盘打开画面和后续多项无对应输入的变化分别保全，不能归属输入时暂停补验。r4 于 2026-11-23 03:35:13Z 收到真实退出回执：exit=0、signal=null、error=null，五项文件哈希未变；状态为 `PROCESS_EXIT_NOT_LIVE_ACCEPTANCE`，不补算消息关闭/通知/文件或动画。r2 的实际进程回执和四份磁盘原件亦已保全，交接中 12 条局部观察标为二手记录；原会话截图未恢复，不能将转录算作交互验收。
- 桌面锁屏期间停止输入，恢复后用独立 `CRABPAD_DATA_ROOT` 补做产品活窗。默认无参数轮实际显示空文档面、新建标签及两行中英文输入，四张原始 JPEG 已保全；2026-11-23 06:57:26.457Z 实际 exit=1、signal=null、error=null，stdout/stderr 为空且资产哈希未变，原因未知，不能记正常退出。菜单事件多次被官方工具拒绝为 `action_sent=false / surface_replaced`；实际设置键位未显示设置，保存键位只观测到“另存为”候选窗口，未完成保存。独立裸文件轮用 84 字节 UTF-8 临时文件、中文文件名和无旗标路径参数，原始画面确认三行正文及 UTF-8 状态；2026-11-23 07:38:27.561Z exit=0、signal=null、error=null，五项输入/资产哈希未变，原图已保全。该退出无对应本助手关闭动作，不能补算菜单或关闭交互。两轮均为开发态资产核验，不是正式包、干净机器或完整 UI 验收。
- 默认轮的 Windows `AppHangB1` 记录已按 PID 36616、driver 12412、UI TID 348 和 HWND 19074630 精确匹配，六份 WER/minidump/exe/PDB 原件及本地分析共 32 文件 / 46,942,295 字节已封印。有效 unwind 的 UI 栈采样在 `NtUserMsgWaitForMultipleObjectsEx` → winit 消息等待；系统等待链标记 `DEADLOCK=false`，未给出阻塞线程。WER 事件、进程 close 与 dump 时间分别为 06:57:24.193640Z、06:57:26.457Z、06:57:30Z；这只说明采样状态，不证明误报、死锁根因或退出机制。首轮无效 unwind 和解析失败原件单独保留，不作为有效栈引用；无外部上传、符号服务器或产品代码改动。
- 另一已有路径文档补验用 63 字节原始 UTF-8 临时文件，官方直接输入后的画面与发送字符串不符，随后保存键后的文件为 142 字节，含未由本会话发送的中文。三张原始 JPEG / 130,278 字节、保存前后原始字节及回执已保全；2026-11-23 09:13:24.091Z 实际 exit=0、signal=null、error=null，四项产品资产未变。未保存标题标记移除和写盘已观察，但输入来源及内容正确性未认证，不算完整编辑→保存验收，不据此改消息循环或推断参与者。该窗口的后续输入已暂停。

### 2026-11-23 编辑器指针补修（增量轮，未发布收口）

- 后续行拖选缺重绘、右键释放缺现有 Vue `contextmenu` 投递、中文选区 char/byte 混用，以及复制/剪切/粘贴/全选的原生动作已补修。真实 Vue 菜单的定位、全选、外部点击、Escape、滚轮和失焦有行为红样与五项绿色回归；只复用既有菜单/桥面，未新增依赖或模块边界。
- 实查捕获声明，`ops-core`、本批 host 输入/文档与 UI 几何回归不属于被钉住的物料输入；helper/normalizer/trace/checker/collector 未改，旧 A/B/record/proof 保持原件，不为这些补修重写物料历史。
- 原七份 bundle/清单在重打前按字节留底；五档重打并 seal，build-id 为 `4b70ded+2026-11-23T13-10-47-185Z`。随后 release workspace build exit=0，完整 workspace/all-targets **1316 passed / 0 failed / 4 ignored**（103 条 Cargo 终态）、UI **435/435**、`vue-tsc --noEmit` exit=0。它是增量修复验证，不替代前述从零轮次。
- `editor-pointer-fixes-r1/gates-r1` 完整 18 门于 2026-11-23 **15:08:35.801Z** 结束：**16 通过/2 失败、exit=1、signal=null**，启动/收尾错误均 null，输入与四项 ASR 零漂移。完整串行 Node **1191/1191**、0 失败/取消/跳过；app-full **47 帧 fails=0**、V 线 **2/2**、组件 **6/6 ALL PASS**。18 条原始日志与结论表已留底。
- 本轮 webref 在前置阶段因缺 `--browser-results` FAIL，**没有新的双侧像素比较**。新官方采集从 960×560 / DPR1 变为 1056×616 / DPR 0.9090909361839294，支持的视口重设未恢复；未导入部分帧、未改 DPR/旧封印/原图/阈值。原 r6 About 1574/1339 单红继续作为历史未解决项，而非本轮测量。
- layout 本轮独占目录 `run-J6yRQK`，实际 **102/102 执行、51 比较通过/51 缺 envelope**，历史 `captureTimeDprConsistencyVerified:false` 保留。原始输出按字节保全：app-full 47、组件/V 线 24、layout 363、未导入的浏览器准备 17，共 **451 文件 / 18,106,577 字节**，逐文件哈希零差异；没有 webref 原生双侧输出可冒充。
- 活窗只观察到本轮新 exe/PID 45000 的单个窗口 AX 节点；官方工具明确截图不可用，自绘编辑区无可操作 AX 节点，本轮鼠标/键盘/剪贴板动作均为 0。未激活/移动/缩放窗口，未用另一技术绕过；只停止本轮隔离测试任务，后验两个 PID 已不存在，原 RUNNING 记录保留，实际正常退出码未知。它不证明产品健康或完整输入，正式包与条件提交仍不允许。
- 补修所有原始 RED/GREEN、完整测试日志、build/bundle 身份、官方边界诊断及输出哈希均在 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/`。复制留底的行为负控拒绝 RUNNING 或输入漂移回执，且在创建输出之前失败；保全不改变总闸失败终态。

## 2026-11-24 官方采集与人工查看进展（未收口）

- 新 run `7fd07c83-681b-4169-b79d-832e105f335f` 的六帧已通过官方 Browser Use 实际采集：960×560、DPR1，原始 PNG 与截图前后元数据/接收回执逐字节保全。六张图、12 份元数据、12 份回执与原 manifest 共 31 文件；未变换图像、未改 DPR/原封印。随后由生产 `readBrowserResults` 实际接纳完整六帧，索引 SHA-256 为 `925113bf2da2759afaf98789e0a7ed0a29c7b34a3575c513d91cc38afcdf9bf5`。来源为声明导入的官方采集，哈希不等于来源认证、自动采集或干净机器认证。
- 新六帧单项 webref 于 **2026-11-24 03:22:10.879Z** 实际结束：**12 条 / 11 通过 / 1 失败，exit=1、signal=null、error=null、输入零漂移**。原生组件截图六场景自身通过；About 两侧卡片 `(250,78,460×361)`、几何 Δ0，文字带 native **1574** / browser **1340**，双侧原阈值 **1500** 未改。因此当前 webref 已不是缺采集的前置 FAIL，而是实际像素判据失败；不改写 2026-11-23 完整 18 门当时的缺采集日志，也不将单项结果拼成新的全量 18 门通过。
- 新 webref 原生输出另保存 **24 文件 / 640,182 字节**、图像变换 0、哈希差异 0。原图、采集前后原件、导入回执、单项 stdout/stderr/result 与原生输出均在 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/manual-capture-r1/`，原 451 文件失败证据不覆盖。
- 新取得的布局 960×360/DPR1 为 **17 条原始记录**，JSON 原文与解析结果、接收回执哈希独立核对相同；它是已有 DPI1 批次的复采，**没有补齐缺失的 51 份配对**，历史 51 行索引未覆盖或改写。480 批次的原采集器仍报告测量时视口与期望不一致，即使当前公开指标显示 480×360/DPR1；未接纳失败记录，不填造 DPI1.5/2 数据。
- 用户人工入口原先只有黑底：原测试页逐例挂载/测量/卸载，JSON 留在不可见节点，不能从黑底判断成功或失败。另加不属于封印输入的临时只读查看页 `/layout-viewer.html?width=960`（可切 480），通过原 iframe 展示状态、原文、记录表和下载按钮；原 HTML/JS/CSS 字节未改。实际 DOM 已显示 17 条、错误 0；**当前子页 DPR 与测量记录 DPR 分开显示**，不能把当前倍率替代历史测量。浏览器标签/视口仍有不一致观察，不推断参与者或工具根因；取证使用期间不清理服务目录。
- 完整活窗、剩余布局配对、About 像素差异因果与分发/许可认证仍未满足；不组正式包、不作条件提交或推送。

## 2026-11-24 官方采集与人工查看入口（当前进展）

- 后续六帧官方 Browser Use 原图已经取得，实际 960×560 / DPR1，截图前后来源与运行时元数据均留底；31 份原图/元数据/回执/manifest 按字节保全，未转换图片。经生产 `readBrowserResults` 导入器接纳，当前索引 SHA-256 为 `925113bf2da2759afaf98789e0a7ed0a29c7b34a3575c513d91cc38afcdf9bf5`。此前 2026-11-23 完整总闸的“缺采集”前置失败保留为历史，不改写原日志。
- 新的单项 webref 对照于 **2026-11-24 03:22:10.879Z** 完成：**12 条不变量 / 11 通过 / 1 失败、exit=1、signal=null**，输入与产物零漂移。About 卡片两边均 `(250,78,460×361)`，文字带 **native=1574 / browser=1340 < 1500**；原阈值不改。浏览器这项当前已不是缺六帧，而是真实像素判据未过。原始 stdout 的失败行仍写 `1340≥1500`，其关系符号与数值不符；本文按实际数值报告 `<1500`，不改写原日志或借此放宽判据。
- 新原生输出 **24 文件 / 640,182 字节** 已按字节保全，哈希零差异、图像转换 0。证据入口为 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/manual-capture-r1/`，其中 `webref-originals-r1` 保留官方原件，`webref-parity-r1` 保留新的单项失败和 native-output。未重新运行完整 18 门，不将单项结果拼成新的全量终态。
- 布局另保存了真实 960×360 / DPR1 的 17 条原始 JSON 与接收回执，27658 字节、SHA-256 `ba8ec16f8be4b81704c58f4114a1fe76e87eecdec5ea51d64cc505f34875a072`；这是已有 DPI1 批次的复采，不补足原矩阵缺失的 51 份。原 51 行索引未改。480 页面仍出现测量时视口与当前公开视口不一致的错误，不导入、不填造 DPR 或矩形。
- 原布局页逐例卸载并把结果放在隐藏 JSON 节点，黑底不能区分成功/失败。独立人工查看页 `http://127.0.0.1:8768/layout-viewer.html?width=960` 只读原页：可见状态、当前子页视口/DPR、测量记录 DPR、记录表和原始 JSON 下载；已实际观察 17 行、全局错误 0。查看页不修改封存的原 HTML/JS/CSS，不代表双引擎矩阵通过；当前倍率与测量倍率须分别核对，不能混用。
- 手工取证服务仍在使用，暂不清理 target。完整布局、活窗、分发/许可、正式包与条件提交仍未满足。

## 2026-11-24 官方采集与人工结果查看

- 当前 run `7fd07c83-681b-4169-b79d-832e105f335f` 的 mbox/banner/about/fileicon×2/select 六帧已由官方 Browser Use 实际采集，前后 URL/960×560/DPR1/errors/字体与原始 HTML 身份核对。原始不透明 PNG、12 份元数据、12 份回执及 manifest 共 31 文件保全，无像素转换；生产导入器实际接纳 6 帧，索引 SHA-256 为 `925113bf2da2759afaf98789e0a7ed0a29c7b34a3575c513d91cc38afcdf9bf5`。哈希与声明来源不等于自动采集或 OS/法律认证。
- 新 webref 单项于 **2026-11-24 03:22:10.879Z** 结束：**12 判据 / 11 通过 / 1 失败、exit=1、signal=null、error=null、输入零漂移**。原生组件 6/6 ALL PASS；About 两侧卡片均 `(250,78,460×361)`、几何 parity Δ0，亮文字带 **native=1574、browser=1340 < 原阈值 1500**。当前红项已从缺完整采集变为真实像素判据失败，不沿用旧 1339、不改图/字体/阈值，也不宣称已重跑完整 18 门。
- 新原生对照输出已逐文件保全 **24 文件 / 640,182 字节**，零哈希差异、零图像转换。原件、导入与比较回执在 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/manual-capture-r1/` 的 `webref-originals-r1/`、`webref-parity-r1/`。
- 布局另复采并原样接收 **960×360/DPR1 的 17 条**：原始 script 文本与结果值一致，接收包 27,658 字节，SHA-256 `ba8ec16f8be4b81704c58f4114a1fe76e87eecdec5ea51d64cc505f34875a072`。这不是缺失倍率的补齐：原 51 行输入未改，完整矩阵仍有 51 份缺失，DPR1.5 两宽组及 960/DPR2 待实际采集，历史 480/DPR2 一致性仍未认证。
- 原布局页逐例测量后卸载画面，仅发布不可见 JSON，因此黑底不说明成功或失败。独立人工入口 `http://127.0.0.1:8768/layout-viewer.html?width=960`（或 `width=480`）显示进度、错误、当前与记录 DPR、原始记录/下载，不改原测试页/封印/矩形。已实际读到 960 组 17 条且全局错误 0；页面与测量时倍率会变化，不能把当前 DPR 当作记录 DPR。480 组的先前采集仍被视口不一致拒绝，未把错误变成数据。取证服务使用期间不清理 target。
- 正式包、完整活窗、干净机器/分发/许可认证、最终归档与条件提交仍未满足。2026-11-23 的完整 16/18 回执与早期失败原件保持历史事实。

## 2026-11-24 人工取证配合与新的 webref 结果

- 六帧已由官方 Browser Use 在实际 960×560/DPR1 下采集，逐帧保存截图前后元数据；原始 6 张不透明 PNG、12 份元数据、12 份接收回执及原 manifest 共 31 文件逐字节保全，未经图像变换。生产导入器已接受当前六帧，索引 SHA-256 为 `925113bf2da2759afaf98789e0a7ed0a29c7b34a3575c513d91cc38afcdf9bf5`；sourceHash 仍为 `6aad098205ce60e07daa047f4f1c955d144010d797a98c24e87c962228edda9a`。这不是来源签名、自动采集器或干净机器认证。
- 新 webref 单项于 **2026-11-24 03:22:10.879Z** 结束：**12 条/11 通过/1 失败、exit=1、signal=null、error=null、输入零漂移**。原生六场景截图实际 exit=0、ALL PASS；About 两侧卡片均 `(250,78,460×361)`，native 亮文字 **1574**、browser **1340 < 1500**，原判据未改。本次不再是缺六帧的前置失败，也不沿用历史 1339。日志有固定 `≥` 符号，失败采样 1340 并不满足 1500；以真实数字和 FAIL 为准，不据此臆断字体或采集根因。
- 新原生输出 **24 文件 / 640,182 字节** 已按原始字节保存并核对哈希零差异。原图、前后元数据、导入器回执、单项 stdout/stderr/终态及 native-preservation 均在 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/manual-capture-r1/`；旧完整 18 门失败轮次和保护输入不改写，未将新单项写成完整总闸已绿。
- 本日布局重新取得的原始 **960×360/DPR1、17 条、errors=[]** 已按本地接收回执和 raw JSON/value 等同核验；它重复已有倍率，不减少缺失的 51 配对。旧 51 行输入未修改、未把新诊断转录填入矩阵；480 测量时与当前公共视口/DPR仍有不一致，未获有效新配对，不修改全局 DPR、矩形或历史 identity。
- 原测试页按案例挂载/测量/卸载，结果只放在不可见 JSON；黑底无法区分完成和失败。独立人工入口 `http://127.0.0.1:8768/layout-viewer.html?width=960`（或 width=480）读取未修改原页，显示状态、错误、记录表、当前/测量 DPR及下载原始 JSON。官方 DOM 已读到 17 条/DPR1/错误 0；显示入口不是原生配对判据，当前倍率变化也不能替代测量时倍率。两个原页面服务仍供人工使用，暂不清理 target。
- 正式包、完整活窗、DPR1.5/2 未认证面、独立分发/许可及最终 archive-evidence/条件提交仍未满足；不把六帧导入、单项保全或可见查看页升级为发布验收。

## 2026-11-24 官方六帧与人工布局入口

- 原完整补修总闸仍是前述 **16/18、exit=1** 的历史轮次。此后没有修改 Rust/UI 产品源、桥命令、依赖、原阈值或捕获历史；不把下述单项复验拼算成新的完整 18 门。
- 当前来源的六帧经官方 Browser Use 真采集，原始 opaque 960×560 PNG 与前后实际元数据（DPR1、errors=[]、fonts loaded）、接收回执和 manifest 共 **31 文件**按字节保全。生产导入器已接纳 `target/webref-capture-editor-repair-r1/browser-results.json`：index SHA `925113bf2da2759afaf98789e0a7ed0a29c7b34a3575c513d91cc38afcdf9bf5`，manifest SHA `a7b2139123cc5c1149c7f8042eeb03de207395b6d81fc59ff88d61d8fcf8018f`。未修改原图/DPR/来源封印；哈希和声明导入不升级为自动采集/OS 来源认证。
- 新单项 webref 于 **2026-11-24 03:22:10.879Z** 实际结束：**12 不变量/11 通过/1 失败、exit=1、signal=null、error=null、输入漂移=[]**。原生六场景 exit=0/ALL PASS；About 两侧卡片均 `(250,78,460×361)`、几何 Δ0，但 native 亮像素 **1574≥1500**、browser **1340<1500**。浏览器本项现在是实际像素判据失败，**不再是缺六帧的前置 FAIL**；原 1500 阈值、产品样式及原图均未放宽。工具原日志的失败行仍打印 `1340≥1500`，这里按实际数值明确是未达到阈值，不据其关系符号声称通过。
- 新原生输出 `native-LRszo4` 的 **24 文件/640,182 字节**已经无变换拷贝、逐文件复核零差异；原六帧及上述单项回执在 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/manual-capture-r1/webref-originals-r1/` 和 `webref-parity-r1/`，不覆盖旧 r6 或完整总闸原件。
- 人工入口原来只给出了会逐案挂载/测量/卸载、最后发布隐藏 JSON 的原测试页，黑底不能区分完成/报错。新增独立只读查看页 `http://127.0.0.1:8768/layout-viewer.html?width=960`（可选 480），读取同源 iframe 中未修改的原页面，显示进度、**当前子页视口/DPR与测量记录 DPR分别列出**、错误全文、17 条记录和原始 JSON 下载。实际官方 DOM已显示 960×360、17 条/DPR1、errors=[]；整页截图出现重复片段，不将其当完整页面几何证据或布局验收。
- 新增原始 960×360/DPR1 的 17 条已经由本地接收回执及 raw/value 字节核对保全，但它重复已有 DPI1 批次，**未补齐剩余 51 配对**，未合成期望矩形。480 原页先前仍报 actual960×360/DPR2 vs expected480×360；新查看页首次480观察亦有当前528×360/DPR2，而后受控网址变为原960页。原因/参与者不推断，布局与历史 DPI 一致性仍未认证，不冒充102全过。
- 只重启本助手的静态取证服务以增加独立查看路由，未改原 index.html/JS/CSS；原布局 JS SHA仍为 `9552568f3daa83fdf40aafa429a76464364c92d43c7fc37a8ddbd4757790db67`。用户手工取证使用期间不清理 target，不停止取证服务；正式包、完整活窗/分发认证和条件提交仍未满足。

## 2026-11-24 官方六帧导入与人工布局查看

- 六张官方 Browser Use 原始 PNG 与十二份前后元数据/十二份接收回执/原清单，共31文件按字节保全；生产导入器已接纳六帧。原图均960×560且不透明，采集前后实际DPR1、字体就绪、无运行错误；没有图片变换、DPR补写或旧身份改写。索引哈希为 `925113bf2da2759afaf98789e0a7ed0a29c7b34a3575c513d91cc38afcdf9bf5`，清单哈希为 `a7b2139123cc5c1149c7f8042eeb03de207395b6d81fc59ff88d61d8fcf8018f`。
- 新 webref 单项于 **2026-11-24 03:22:10.879Z** 实际结束：**12条/11通过/1失败、exit=1、signal=null**，输入/清单/索引/exe无漂移。原生组件截图为6/6 ALL PASS；About 两侧卡片均 `(250,78,460×361)`，亮像素 **native=1574≥1500 / browser=1340<1500**。当前红项已由“缺六帧”变为真实像素判据失败，不改阈值或产品样式，也不把单项补验拼成新的18门全量轮次。原日志中失败样本后的固定 `≥1500` 文本不成立，数字1340及FAIL才是实际结论；原日志不改写。
- 当前六帧原件与导入回执在 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/manual-capture-r1/`。单项 `webref-parity-r1/native-output` 又保全24文件/640,182字节、哈希零差异、图片变换0；实际对照回执与日志在同目录的 `result.json`/`stdout.txt`/`stderr.txt`。此项仍为声明来源导入，不认证自动采集、DPR1.5/2或干净机器。
- 原布局页会逐例卸载，结果留在不可见JSON，不能凭黑底判断成功。新增**独立只读人工查看页** `http://127.0.0.1:8768/layout-viewer.html?width=960`（可选480），显示进度、错误、当前子页视口/DPR、测量记录DPR和原文下载；不改原测试页/JS/CSS/封印、不填矩形或DPR、不参与18门结论。实际960页已显示17条记录与0错误；当前DPR与记录DPR曾不一致，因此分别展示，不将当前数值冒充采集时数值。
- 另取得960宽/DPR1的17条**原始**记录：接收包27,658字节，哈希 `ba8ec16f8be4b81704c58f4114a1fe76e87eecdec5ea51d64cc505f34875a072`，原脚本文本解析后与包内结果一致。它重复已有组合，未合并覆盖旧51行输入，也未补齐缺失51份。480原页的实际加载时视口/DPR仍与期望不符；查看480后又观测到标签页回到原960页，原因与参与者均未推断。布局矩阵最近完整轮次仍102/102执行、51比较通过/51缺件，历史DPR一致性未认证。
- 只读服务已重启提供新查看入口；人工取证期间不清理所服务的target目录。四项ASR保护输入、物料原件、完整活窗/正式包/分发/许可与条件提交限制不变；尚不具备发布收口条件。

## 2026-11-24 六帧原图与人工布局入口补验

- 后续官方Browser Use真实取得六张原始960×560/DPR1截图，逐帧保存实际URL、字体、错误、HTML/inline身份和截图前后元数据。六原图、12元数据、12回执及清单共31文件按字节保全，生产导入器实际接纳6/6；未改原图、DPR或历史封印。输入索引SHA为 `925113bf2da2759afaf98789e0a7ed0a29c7b34a3575c513d91cc38afcdf9bf5`，清单SHA为 `a7b2139123cc5c1149c7f8042eeb03de207395b6d81fc59ff88d61d8fcf8018f`。
- 新webref单项于2026-11-24 **03:22:10.879Z**结束：**12条/11通过/1失败、exit=1、signal=null、error=null、输入零漂移**。原生六场景自身ALL PASS，但双引擎About文字判据仍红：两侧卡片均 `(250,78,460×361)`、几何parityΔ0，亮像素 **native1574/browser1340，原双侧要求≥1500**。当前红项不再是缺官方采集，不沿用旧1339计数，也不改样式、图片或阈值。原日志FAIL行把1340后的关系符固定打印为≥，实际1340<1500；原件保留，不据此写成通过。
- 此轮是声明来源的官方原图导入及单项对照，不是新的完整18门/从零构建，也不认证自动采集、DPR1.5/2、完整活窗或分发。新原生输出24文件/640,182字节已逐文件拷贝复核、0图像转换、0差异；原图和回执在 `editor-pointer-fixes-r1/manual-capture-r1/webref-originals-r1/`，对照原始日志与原生拷贝在同批 `webref-parity-r1/`。
- 布局960宽/DPR1另取得17条原脚本文本及原始接收包，独立核对原文解析值与收到的结果一致、回执哈希一致。但它重复已有组合，未覆盖原51行索引，**缺失51份仍未补齐**：960/DPR1.5、480/DPR1.5、960/DPR2各17份。历史480/DPR2的一致性未认证边界仍保留。480重试中，当前API视口480×360/DPR1与原采集器记录960×360/DPR2不符，未导入；不补造数值。
- 原布局页逐例卸载，结果只留在隐藏JSON中，黑底不是完成提示。为人工观察新增独立只读状态页 `http://127.0.0.1:8768/layout-viewer.html?width=960`（可选480），展示当前/测量DPR、进度、错误、真实记录及原文下载，**未改原index.html/JS/CSS/封印**。实际960查看页显示17条记录/0错误；当前与测量DPR差异仍如实展示，不把它当成缺失的2倍采集。原始输入、接收回执与辅助服务在 `.tmp/test-evidence/2026-11-20-backend-reorganization/editor-pointer-fixes-r1/manual-capture-r1/`。
- 人工取证仍在使用8768/8781服务，暂不清理target。四项ASR保护、原物料捕获身份、完整活窗/干净机器/独立依赖/许可边界不变；正式包、最终归档及条件提交仍未满足。

## 2026-11-25 复盘后的分项结果（过程记录；终态见末节）

- **口径**：本节按已批准的复盘方案分项登记——有效旧通过、本轮新通过、真实失败、条件阻塞、认证未完成各列各的，不把局部结果拼成完整 18 门，也不宣布全项目收口。上一会话中断在动画观测窗口批的准备步骤，本节含其后的工作；截至本阶段记录形成时，改动留在工作树、未提交；最终提交状态见末节。P0 已把 123 文件 / 80,943,095 字节旧日志、红样、封印与临时源码保全到 `.tmp/test-evidence/2026-11-25-pending-tests-replan-uvrmqg/`，并还原 `crabpad-runtime` 的 `vline/host.rs` 临时回调数插桩（当前文件与 git HEAD 字节一致）。
- **有效旧通过（磁盘回执可复核，本轮未重跑）**：Ctrl+A 两层漏接修复——快捷键映射与 `AppShell::dispatch` 接线，`appshell::input::keyboard::tests` 两条回归通过（`unfinished-shortcut-sggI42/green-r2.json`，exit=0）；真实 `Ctrl+A` → 输入 → `Ctrl+S` 后磁盘文件 47 字节、SHA-256 与预期一致（`unfinished-product-save-fixed-t9KnU8/exact-save-proof.json`）。这两项只证明各自边界。
- **仅部分可复核的上一会话结论**：作者窗口的消息关闭、通知动作/关闭、文件读取释放、动画入/离场。磁盘上只有五份带标签的计数快照、真实 IME 提交的诊断行（`native.log` 的 `Ime(Commit("中文"))`）、76 字节样本文件与 exit=0 终态（`unfinished-native-live-r1/`）；画面结论来自会话内目视，无落盘原图，本轮不复核、不计入已验证通过。
- **动画观测窗口（P1）的代码与分类器已闭合**：`crabpad-native.rs` 在既有 `CRABPAD_MEASURE` 门控内为原生输入输出与快照同一时钟、同一 buildId、带序号的 `native-measure: input*` 记录（`measurement_input_record` / `measurement_input_kind`），运行时单测 8/8、重编 exit=0（运行时 SHA-256 `e385bfc2…`）；`旧 scaffold-metrics 模块的 inputWindowSummary` 以首/末实际快照为窗口把输入分为前/内/后，原始事件全部保留，只有窗口内输入进入“期望 0”，缺覆盖声明、终态、时间或代际不一致一律判证据不完整；`tools/native-live-session.cjs::collectMotionSamples` 记录观察边界。6 段、300ms 声明、260–420ms 预算、至少 4 帧、采样间隙与 20ms/8 秒采样条件均未改。
- **实窗暴露并修掉的观测链缺陷**：首次实窗观测判“输入序号缺失”。运行时 stdout 上 67 条输入记录序号连续、条条完整；问题在采集器把 stdout 与不带缓冲、一行分多次写的 stderr 诊断按分块拼成一份日志，两条记录被截进诊断行中间。修法是合并日志只收整行（两路各留半行、流结束补齐）并改用 UTF-8 解码器，保存的 `native.log` 即分类器输入；同批两条交错探针、一条多字节探针与一条解码反事实对照。红样 `splice-red-r2`（2 失败 / 33 通过）→ `splice-green` 75/75。随后为 FAIL 行补上不改判定的分窗口输入类型明细 `inputWindow.byKind`（winit 每次失焦都会先发 `ModifiersChanged(空)` 再发 `Focused(false)`，不能读成按键），`attribution-green-r3` 76/76。
- **同族补漏（上一会话漏跑的测试）**：上一会话改了分类器合同却只跑过三份相关测试，未发现 `tools/tests/native-input-provenance.test.cjs` 已被弄红 24 条（它按旧格式只喂诊断行、缺覆盖声明）。本轮按观测窗口合同改写该文件：16 种窗口内输入仍各自判红并核对类型明细，7 种非输入诊断仍不计数，另补“只有诊断行即证据不完整”的反事实。六份引用了被改模块的测试 123/123（红样 `affected-tests` 24 失败 → `affected-tests-green`）。
- **夹具**：`target/replanned-motion-normal-r1`（buildId `4860c4c8-…`）与 `target/replanned-motion-slow-r1`（`430f22ad-…`）由官方 `create-scaffold.cjs` 建立后补完作者链，各自离线安装 46 包（npm 10.9.8，无脚本、无网络），运行时即上面那份 `e385bfc2…`。
- **正常动画三次实窗观测全部 FAIL，判定不改**：r1 窗口内 66 条输入 + 修复前的证据截断 + 失焦后三段 66–114ms 采样间隙；r2 六段 298.8–342.0ms、间隙 ≤30.2ms，唯一红项是 1852ms 窗口失焦的伴随输入；r3 启动瞬间（首份快照之前）一次点击、随后 40 次指针移动落在窗口内并移出、失焦，六段 299.9–335.1ms、间隙 ≤35.3ms。三次都是桌面正在使用造成的真实输入；**时长与间隙达标只是受扰轮次里的观察，不是验收**。派生索引在证据批次 `originals/replanned-closeout-r1/real-window-attempts.json`。
- **条件阻塞（需无人操作的桌面）**：3000ms 慢动画实窗负控、菜单/设置/会议的真实指针验收均未跑——三次弹窗均被打断，协调请求超时未答，不再重复弹窗。仓库自带 `tools/probe-menu-live.ps1` 的做法（真实指针分步移入、点击后原地停留、BitBlt 桌面真值）能满足“指针持续停留”条件；隔离数据根加诊断日志的取证脚本已备在 `target/verify/replanned-menu-live-r1/`（`menu-live.cjs` / `menu-pointer-capture.ps1`，仅过语法检查）。上一会话已证实菜单按钮被正确命中、mousedown 5 个与 click 1 个回调执行、随后指针回移触发 mouseleave；菜单实现是否完全正确仍不下结论。
- **浏览器采集（P2）条件阻塞**：本轮执行环境没有合规采集能力（浏览器截图不落盘、不能设视口与倍率），像素链校准、About 重采与缺失的 51 份布局配对均未进行。About 仍是真实像素红（native 1574 / browser 1340 < 1500），不改阈值、不改样式。
- **许可（P4）机械核对**：三个 ASR 包的 `asr-package.json` 按路径登记许可文件且文件在场，`checksums.json` 只钉模型与词表、不钉许可文本；四份被编辑的许可文本与 HEAD 不同，但不撞任何机械哈希闸（`license-mechanical-check.json`）。这只是在场与钉定核对，不是法律终审；`CANDIDATE_ONLY`、`licensesComplete:false`、`runtimeVerified:false` 不变。真实 LLM、双人会议、干净机器与独立分发仍无本轮证据。
- **阶段证据**：`.tmp/test-evidence/2026-11-25-replanned-motion-window-r1/`，119 文件 / 14,707,939 字节，逐文件复核 SHA-256；这是此前分项批次的留底，本轮完整 18 门归档见末节。

## 2026-11-25 P0–P4 本地验证收口

- **P0 证据保全**：完整总闸开跑前，将旧 `target/verify` 保存到 `.tmp/test-evidence/2026-11-25-before-full-verify-r1/payload/`，71,404 文件 / 133,865,867 字节，0 哈希不匹配；旧 bundles 另存于 `.tmp/test-evidence/2026-11-25-before-bundle-rebuild-r1/bundles/`。本轮五档 bundles 已重建并 seal，buildId=`4ebf32c+2026-11-25T16-41-00-048Z`；scratch 重算样式表 797 条，与跟踪版 SHA-256 一致（`c1b6afc8154eb789acd958c542f7c0e89273b25b0c6060932d6c80bfcc1f23a9`）。
- **P1 输入/动画观察链**：原生输入事件现带单调序号、同源时钟与 buildId，snapshot 暴露输入水位；idle 与 motion 共用双向序号/时钟一致性检查，并校验事件时刻确实位于闭区间观察窗口内，窗口边界相等仍计入。stdout/stderr 按整行合并并用 UTF-8 解码，防止分块交错切坏记录。六个相关 Node 套件 181/181、定向窗口套件 19/19、Rust snapshot 水位测试 1/1；300ms 动画标准未变。三次真实正常动画轮均被桌面输入/焦点事件正确判为 FAIL；3000ms 慢动画负控、真实指针菜单验收未完成，不能写成动画行为已验收。
- **P2 Browser Use / layout**：webref 仍 fail-closed：输入 `target/webref-capture-final-r6/browser-results.json` 的 source/input seal 与当前源码不匹配，未作为有效采集，也未执行有效跨引擎像素比较。layout 确实执行 102/102 组，其中 51 行比较通过、51 行因 `Missing envelope` 缺少 Browser 记录；历史 `captureTimeDprConsistencyVerified:false` 保留。没有补造截图、viewport、DPR 或矩形。
- **P3 构建与本地测试**：`cargo build --offline --locked --release --workspace` exit=0；`cargo test --offline --locked --release --workspace --all-targets -- --test-threads=1` exit=0，4 项明确 ignored。UI `npm test` 435/435、`vue-tsc --noEmit` exit=0。完整 `node --test --test-concurrency=1 "tools/tests/*.test.cjs" "tools/tests/*.test.cjs"` 为 1239/1239、0 失败/取消/跳过，耗时 4411.3 秒。`git diff --check` exit=0，仅有既存 LF/CRLF 转换提示。
- **P3 18 门终态**：`node tools/verify.cjs` 于本轮真实结束，18 门 / 16 PASS / 2 FAIL / exit=1，`target/verify/logs/` 正好 18 份。12 个装载/覆盖/ASR/口径门全 PASS；截图 `shot-app-full` 47 帧 fails=0、`shot-vline` 2/2、`shot-ui` 6/6 ALL PASS。两红仅为：webref 的 current source/input seal mismatch；layout 102/102 执行、51/102 比较行在场、51 个 Browser envelope 缺失。不得把它记作整体绿色或发布认证。
- **P4 机械核对**：本轮四份受保护 ASR license 文件与候选包副本 SHA-256 一致；license 文件保持原样且排除本次提交。机械在场/哈希核对不构成许可解释或法律审查，`CANDIDATE_ONLY`、`licensesComplete:false`、`runtimeVerified:false` 不变。
- **候选包对账（非发布认证）**：`target/dist-app/` 候选目录包 317.2 MB，zip 215,487,237 字节。归档 `package.txt` 中 Release 与包内 exe SHA-256 均为 `f43793238c5afce8ce51b7fe8023f81bfc64aad134325117752ce0e6f56fe640`（19,077,632 字节，逐字节相同）；zip SHA-256=`7a31ec836538439c84b9b965ec04641cf7c7aeef9dc6cf7548519934a9b0a7ac`，manifest SHA-256=`aa8bed650341d38e44f41a311ceb965160ba2cb6ea62b87dc4bd8105135b7b3d`。候选包不代表正式包、干净机器、独立分发或法律认证。
- **最终归档**：完整归档位于 `.tmp/evroot/.tmp/test-evidence/2026-11-25-final-closeout-r2/`，共 82,002 个文件：82,000 份 verify 留底（含 18 份原始门日志）、`package.txt`、`checksums.txt`。原始 verify 有 54 个测试目录 junction，首轮 `archive-evidence` 因其把 junction 当文件复制而 fail-closed；未覆盖原证据或引用失败的 r1。r2 在隔离副本中不跟随 junction，所有 81,999 个普通文件经 robocopy 列表核对为零差异，并将 54 个链接路径/目标记录在 `reparse-points.json`（SHA-256=`9848077eabd595cc070983c98ec9f566acf4a7bac0def89a31933c6a10437e6d`），再由原 `archive-evidence` 工具归档。`checksums.txt` 的 82,001 条记录已逐条重算，覆盖 201,727,981 字节，0 mismatch；该文件不自列，SHA-256=`d18afcc7eadf4e5d73f9a3f98a6e70cb38f05af09f2d6afb3f4aeaa951632181`。
- **仍未认证**：无人操作桌面下的慢动画负控与真实指针验收、有效官方 Browser Use seal、完整 layout Browser envelope/DPR 一致性、干净机器启动、真实 LLM/双人会议、独立依赖分发、ASR 许可终审均未完成。未重启真实桌面、未推送；四份 ASR license 改动留在工作树，不进入本任务提交。
- **委派审阅对账**：后台回执汇总为 7 settled / 7 usable / 0 failed / 0 stopped / 0 empty；逐一把可读审阅回执与本轮已提交源码、181/181 定向回归、1239/1239 全量 Node、Release workspace 与 18 门终态交叉核对。审阅指出的输入窗口缺行/迟到、stdout/stderr 分块交错、IME 文本误匹配、CursorEntered/CursorLeft 与焦点 wire 标签、欠采样误判、watermark/事件时钟不一致、测试诊断前缀等均已有针对性实现与行为测试；seal 不匹配和缺失 Browser envelopes 则在总闸保持 FAIL。只读审阅不承担测试执行或真实桌面/官方浏览器操作：本轮自动测试由主线执行；真实桌面慢动画/指针链路因安静时段耗尽未覆盖，官方跨引擎证据因 source seal/Browser envelope 不合格未覆盖，原因及状态见上列 P1/P2。另有审阅建议为 Ctrl+A 增加独立 `on_key` 键盘事件路由行为探针，本批未单独增加；现有快捷键单测与 workspace 全量测试通过，但这项专门的路由探针不在本轮证据范围内。审阅者未审阅四份 ASR license 内容，依用户要求保持原样并排除提交；法务终审仍未覆盖。无 failed/empty 子任务留下未执行的专属工作包。


## 历史基线（不是本次结果）

2026-11-18/19：workspace lib 771/0/1、verify 16/18（webref/layout 缺官方采集照 FAIL）、UI 434/434、smoke 7/7。脚手架候选约 36.6 MB，不含产品完整 ASR 包；旧产品含 ASR 的体积不能与候选混算。

## 清理与证据

默认 clean-target 保留 release/bundles/webref/layoutref/native-styles.json 与 Cargo 标记；--all 同时清构建资产。CARGO_TARGET_DIR 相对值按 checkout 根解释；清理先拒绝源/证据根、磁盘/仓库根与链接树。

本轮原始记录在 `.tmp/test-evidence/2026-11-20-backend-reorganization/`：preclean-final-r1、material-r3、author-chain-final-r1、verify-before-final-r2、final-verify-r2-interrupted-snapshot-r1 保留旧轮及中断原件；final-verify-r3/final-verify-r5/final-verify-r6 各保全完整 18 门日志与真实失败终态。final-verify-r4 仅为启动前证据复制遇 junction 的失败，不算总闸轮次且不跟随链接。另有 verify-interruption-probe-r1、layout-rerun-probe-r1 的 RED/GREEN，layout-51-final-r1 和 layout-default-rerun-real-r1 的实际矩阵终态/旧字节对账，layout-browser-final-r2 的原始观察/接收回执/51 行输入及单独标注的早期诊断转录。layout-output-preservation-r1 保全此前三轮矩阵共 1089 文件 / 1,037,886 字节；final-verify-r6/output-payload 保全本轮 app-full 47 张 PNG、组件/V 线 24 文件、布局矩阵 363 文件与 webref 原生 24 文件，共 458 文件 / 8,390,233 字节，逐文件哈希零差异。webref-r6-preservation-r1 保全六张官方原图、封印、输入索引与同源页面共 24 文件 / 10,493,228 字节，原图无转换；webref-import-r6 保留原始工具回执。webref-about-diagnostic-r1 和 browser-pixel-sampling-r1 保留原像素诊断，native-live-r3/observations-r1 保留 12 张 JPEG，native-live-r4/partial-observations-r1 保留未归因现场及 r4 真实退出记录。read-only-final-audit-r1/r2/r3/r4 分别为身份/已存失败证据/43 条文档链接的 21/24/34/42 项只读核验，均零失败；r3 追加默认/裸路径活窗原件、r2 二手观察的未认证边界与历史桥独立对账身份，r4 追加已封印的无响应分析、保存轮原图及字节快照，并核对本轮源码/输入和 1191 条 Node 终态未漂移。r4 首次脚本字符串替换遇 `$'` 特殊序列导致语法错误，失败源码和真实输出已保留；改用回调替换后重跑 exit=0、signal=null。以上均不是发布、完整交互或许可验收。legacy-bridge-actual-r1 保留临时行解析器漏算两行的首轮失败，r2 用同一历史 Git blob 和当前工具重新核对旧 75 条宿主臂/台账 75/75；完整总闸降级原件不改写。native-live-r2/handoff-observations-r1 保全四份磁盘原件及明确未恢复原图的交接记录；product-live-default-r1/observations-r1 保留四张原始 JPEG、隔离会话快照和 exit=1 回执，product-live-bare-r1/observations-r1 保留一张原始 JPEG、84 字节原始输入、隔离会话快照和 exit=0 回执。product-default-hang-r1 保留精确匹配默认轮的六份 WER/minidump/exe/PDB 原件，analysis-checksums.json 封印原件与本地分析共 32 文件 / 46,942,295 字节；dump-stackwalk-r2.json 为有效 unwind，首轮无效诊断仍留存但不引用。product-live-save-r1/observations-r1 保留三张原始 JPEG、63/142 字节快照及 exit=0 回执，明确标记输入归属未认证；不将其写成编辑保存通过。正式产品包尚未生成，要求日志与打包三件套的 `archive-evidence` 最终闭环尚未完成；不造假包只为通过归档。

## 未完成与未认证边界

完整总闸的真实失败终态已恢复，最终绿色收口仍未完成：webref About 单红、layout 缺失配对及 DPR 差异、作者文件/消息关闭/通知/IME/drop/动画和前台遮挡、产品默认轮非零退出原因及菜单/设置/会议交互、正式包内独立复核与最终证据清单仍待验收。默认/裸路径启动的局部上屏观察与各自退出回执已取得，但不能代替完整产品验收。输入来源不能归属的窗口暂停补验，其余离线核对继续；不臆断原因或参与者。干净机器、独立依赖分发、再分发许可终审及现场效果按各自证据验收。缺官方能力照 FAIL，不从 shell 启动浏览器，不弱化门控组包；条件未满足不提交未经验证的收口结论。

2026-11-25 复盘后仍未完成的必需项：动画时序的未受扰实窗验证与 3000ms 慢动画负控（代码与分类器已闭合，三次实窗均被桌面输入打断）、菜单/设置/会议与异常退出的真实指针验收、About 像素红与 51 份布局配对（缺合规浏览器采集）、作者窗口画面结论的落盘原图、干净机器/独立分发/许可终审。详见上面 2026-11-25 小节。

## 2026-11-27 增量收口与后续问题

- **脚手架实窗消息探针修复**：原活窗脚本仅在点击后 200ms 采样一次，可能落在 300ms 原生入场过渡中，把动画中间帧误报为消息显示失败。现在保留首帧，并最多每 100ms 重采 8 次（总观察窗口约 1 秒）；瞬态帧标记为 OBSERVE，不计失败，最终可见帧继续执行原像素、主题图标色和自动关闭断言；窗口内始终无额外输入。`tools/tests/scaffold-live.test.cjs` 定向行为测试 **17/17 PASS**，含入场过渡负例、限定重试次数/缺消息 fail-closed、错误图标色及关闭未完成反例。随后已重跑完整真实桌面探针，原始日志与帧见 `D:/cache/code_agent/.tmp/te/framework-closeout-20261127/scaffold-message-fixed-live.log` 及 `target/verify/framework-live-scaffold-message-20261127/`（以终态记录为准）。
- **记录后续性能问题（未在本批修产品）**：`target/verify/framework-idle-watermark-20261127/results/01-foreground.json` 显示当前源码前台作者夹具稳定空闲 **35.941s**，单核 **1.652%**，超过 **0.5%** 预算；区间内原生输入 **0**、渲染帧 **0**、截止时间唤醒 **0**，一般事件循环 wakeups 增 **10,165**。同夹具完整遮挡 `02-occluded.json` 为 **37.454s / 0.167% / 8 wakeups / 0 输入 / 0 帧**，预算通过。问题单待后续定位前台周期性唤醒/忙等来源，再修代码和复测；不得把遮挡通过当作前台通过。本批没有改产品运行时代码。
- 本增量只运行 `tools/tests/scaffold-live.test.cjs`（17/17）；未重跑 Rust/UI/全仓 Node/18 门/Webref/Layout。既有 ASR license 与键盘文件改动保持不变。

### 前台空闲唤醒补查（2026-11-27）

沿用作者夹具的前台 **1.652%** 失败和完整遮挡 **0.167%** 对照。在同一桌面上，前台最小 winit 窗口使用 `ControlFlow::Wait` 和 `DeviceEvents::Never`，35.0 秒消耗 CPU 484 ms（单核 **1.38%**），一般唤醒 9,712 次，应用窗口事件和设备事件均为 0。窗口过程观测到 `WM_GETOBJECT` 6,808 次，其中 2,072 次由非本线程发出。下次在独立桌面追踪查询发送方，并复测原作者夹具的 **0.5%** 预算。性能验收保留待处理。

样本和原始计数见 `D:/cache/code_agent/.tmp/te/self-service-20261127/idle-message-window-only.log`。原作者夹具证据见 `D:/cache/code_agent/.tmp/te/framework-closeout-20261127/preserved/framework-idle-watermark-20261127/results/`。

既有候选包与本轮 Release 主程序的 27 条 PE DLL 导入记录一致，含 `VCRUNTIME140.dll` 与 UCRT API 集。候选包内三个 ASR 运行库在场。干净 Windows 上的运行库、图形驱动及独立启动继续待验。对账原始输出见 `D:/cache/code_agent/.tmp/te/self-service-20261127/candidate-dependencies.log`。

### Release 预览与剩余验收（2026-11-27）

- 分批框架证据已复核。Webref 在 DPR 1 的六帧上通过 12 项判据，Layout 通过 102 组配对，脚手架消息实窗通过 61 项判据。已通过的轮次沿用原始回执，后续只在改动影响对应行为时定向复验。[框架证据索引](D:/cache/code_agent/.tmp/te/framework-closeout-20261127/test-index.md)
- Release `a4a1a47` 的 Markdown 和 SVG 实窗分屏均通过图像核对，两个测试进程退出码均为 0。默认 bundle 清单的 6 项资产 SHA-256 与大小逐项匹配。[插件复核](../plugins/plan.md)
- 跨窗口拖放仍待实机操作。验收需要从资源管理器将测试文件拖入脚手架作者窗口，核对 `Released` 从 1 增到 2，并确认 `dropped` 与 `release-ack`。当前 Computer Use 拒绝将另一进程的窗口作为拖动落点。
- 候选包仍处于 `CANDIDATE_ONLY`。正式包的干净 Windows 启动、独立依赖分发及 ASR 许可终审待对应环境和审核。真实 LLM 和现场双人会议待实测。

### AutoClaw「zcode项目任务」两项复验（2026-11-27）

- Layout 已使用官方 Edge 在 480/960 两种宽度、DPR 1/1.5/2 下重新采集全部 102 条记录。当前 Release 双侧比较 **102/102、4,176 项几何检查、0 失败、exit 0**；不再缺 51 条高 DPI 记录。
- Webref 重启后正式复验：官方 Edge 按当前源码清单重新采集六张 960×560、DPR 1 原始 PNG，现有 Release 重新生成原生六场景（6/6 ALL PASS），双侧 **12/12、0 失败、exit 0**。默认文件图标在原生和 Edge 上均为 0 个蓝像素，TypeScript 图标均为 70 个；About 文字带为原生 1574、Edge 2022（原阈值均 ≥1500）。[正式日志](D:/cache/code_agent/.tmp/te/autoclaw-zcode-handoff-20261127/clean-pass/resume-f4baa60b47/webref-formal.log) · [原图、运行身份与校验清单](D:/cache/code_agent/.tmp/te/autoclaw-zcode-handoff-20261127/clean-pass/resume-f4baa60b47/result.md)。
- 前序证据保留：[首轮正式 8/12 与诊断回放 11/12](D:/cache/code_agent/.tmp/te/autoclaw-zcode-handoff-20261127/handoff.md)、[默认文件图标 19 个蓝像素归因于工具指针](D:/cache/code_agent/.tmp/te/autoclaw-zcode-handoff-20261127/clean-pass/resume-e7596aef88/fileicon-pointer-attribution.json)、[采集工具重启前 0/6 的中断回执](D:/cache/code_agent/.tmp/te/autoclaw-zcode-handoff-20261127/clean-pass/resume-e7596aef88/resume-result.md)。新结果来自独立实采，不是改写旧索引或放宽阈值。
- 原会话指定的 Webref、Layout 两项均已通过。此次只重跑 Webref，未重跑 Layout、全项目 18 门或发布认证。

### 完整 18 项复验与稳定性排查（2026-11-27）

- R1 在第 13 项串行 Node 套件期间中断；R2 亦完成前 12 项，随后因整机可用内存连续两次低于 8 GiB 被内存保护停止。两轮均无整轮终态，不覆盖旧的完整 16/18，也不拼算为 18/18。[R2 原始部分回执与内存采样](D:/cache/code_agent/.tmp/te/verify18-20261127-r2/interrupted/result.md)。
- R2 中脱仓 Cargo 子测试实际通过 847 项（89 份汇总）。其编译时段内，整棵测试进程树采样到 7.25 GiB 私有内存峰值；这与稍后触发停测时的 143.1 MiB 是不同时间点。Node 文件串行不等于 Cargo 编译串行，下一轮应在有足够整机余量时限制内层构建作业数。
- 历史默认启动的两条 Windows 1001 日志属于同一个挂起报告，退出发起者仍不明。前台空闲样本的六个相邻区间均超过 0.5% 单核预算，去掉最高一段仍为 1.502%。[时间线与逐段诊断](D:/cache/code_agent/.tmp/te/verify18-20261127-r1/diagnostics/findings.md)。原作者夹具已用同一运行时和同一代资产[离屏自检通过（139 个布局节点）](D:/cache/code_agent/.tmp/te/stability-followup-20261127-r1/fixture-check.json)；离屏结果不替代无参数实窗或前台 CPU 验收。
- **默认启动挂起的窗口已定位**：原始 WER 指向 CrabPad 主窗，不是同进程的“另存为”窗口。后者在 WER 事件前 32 分 49 秒已被官方工具报 `window_gone`。进程在成功接受输入后运行了约 55 分钟才非零退出；不能据此把空对话框所有者或某个操作认定为根因。[原始工具回执与 HWND 对账](D:/cache/code_agent/.tmp/te/stability-focus-20261127-r1/startup-window-timeline.json)。
- **空闲 CPU 仍未达标**：用原判据重放，作者夹具前台 1.652%、遮挡 0.167%。同代作者 JS 的局部离屏实验中，两次属性扫描加定时器查询的中位耗时为 2.503 微秒/次；另一个两节点夹具在周期采样结束后 62.016 秒内仍有 17,262 次唤醒、无新增帧或截止时间唤醒。后者缺输入计数，原正式 FAIL 不变。这些结果不能替代同一前台进程上轻量采样与标准采样的对照，也不支持放宽 0.5% 预算。[诊断、原件与实窗复测步骤](D:/cache/code_agent/.tmp/te/stability-focus-20261127-r1/findings.md)。

### 2026-11-27 晚：实窗复验、全量中断与独立物料对照

- **默认启动与前台 CPU 分开验收**：隔离数据目录的无参数 Release 前台可见并响应，运行 37 分 25 秒后 exit 0；没有观测到“另存为 → 取消”的动作回执，不能据此判历史挂起已修复。同一作者夹具三次标准前台 CPU 为 0.819%、0.900%、0%（单核预算 0.5%，两红一绿）；第二次的 312.5 ms 进程 CPU 记在同一个非 UI 线程，未认证其组件归属。[实窗证据](D:/cache/code_agent/.tmp/te/stability-live-20261127-r1/result.md)。
- **全量没有新终态**：R3 第 13 项完成（1,240 测试、1,159 通过、81 失败），随后发现绝对 `CARGO_TARGET_DIR` 泄入复制项目，6 份生成资产被覆写，已停止并从封存副本逐字节恢复。移除该覆盖后两组定向验证 85/85、25 项输入无漂移。R4 从头完成前 12 项，在第 13 项期间系统重启，未留下整轮结果。最后一个有效内存样本有 13.55 GiB 可用，不能把意外重启归因于内存耗尽。[R3 停止与恢复](D:/cache/code_agent/.tmp/te/verify18-20261127-r3/integrity-stop/result.md) · [R4 中断原件与采样](D:/cache/code_agent/.tmp/te/verify18-20261127-r4/recovery-after-reboot/result.md)。
- **4 项物料失败已做独立对照**：当前 `Cargo.toml` 为 315 字节，旧凭证仍固定为 103 字节。按项目原采集流程新生成候选，相同测试旧凭证 4/4 失败、新凭证 4/4 通过，3 项负控保留。90 个文件中 22 份证据不同，许可正文未变；候选未覆盖工作树，不能混算成全量通过。后续如采用候选，先备份、在工作树原位复验这 4 项；大套件优先逐测试文件留底，整轮结论仍须单独核实。[根因与对照日志](D:/cache/code_agent/.tmp/te/stability-live-20261127-r1/material-candidate/standalone-postboot-r1/result.md)。

- **22:32 工作树原位复验：上述 4 项物料失败已收口。** 已写回 22 份经双生成验证的凭证，90/90 文件与候选逐字节一致，许可正文及产品代码未改。原测试在仓库根目录 **4/4 通过**，包含 3 项有效负控；公共读取器 `issues=0`。未提交、未发布，也未据此将中断的 18 项记为通过。[工作树复验记录](D:/cache/code_agent/.tmp/te/stability-live-20261127-r1/material-candidate/worktree-application-r1/result.md)。

### 第 13 项逐文件留底设计（2026-11-27 晚）

目标是整机中断后能回答「哪些文件在这次运行中返回了结果」，不是复用旧结果或更换验收口径。保留同一 Node 测试进程、`--test-concurrency=1`、两目录的完整 glob、原始 TAP 与真实退出码。外加一个只观察原生 Node 事件的报告器：每文件记相对路径、用例计数、文件进程结束情况；崩在模块装载时仍有记录，没拿到文件终态时只写观察，不能认作通过。每轮独立、写后刷盘；不读上轮回执来跳过用例。子项计数不替代第 13 项退出码，更不生成 18 项总表。

先在项目专用临时目录用真 Node 验三种边界：全绿、普通断言/装载失败、中断时已完成文件仍在且没有整轮终态。然后才接入正式编排；不并跑 GPU/桌面测量，全量另做内存准入、进程树监控与内层编译限流。无需改产品或增依赖。

- **23:01 定向验证（不是全量）**：临时报告器在真实中断时保留已完成文件、不生成整轮结论；断言/模块装载/晚退出故障均保持红色，零用例不算通过。独立的 3 文件 16/16 和 14 文件 324/324 已按文件落盘，后一批最低可用内存 13.087 GiB；尚未改正式编排。默认产品从无参数启动到弹出“另存为”已实测；取消之后编辑保存尚无回执，进程由超时保护结束。作者夹具一次前台样本从 1920×1520 变为 0×0，被原判据拒收，不得算 CPU 达标。本次未重跑 18 门。[原始回执与中断负控](D:/cache/code_agent/.tmp/te/closeout-live-20261127-r2/result.md)。

### 第 13 项正式接线与实窗复验（2026-11-27 夜）

- Node 逐文件回执已接入 `tools/verify.cjs`，不是移除并发锁或缩减用例。新鲜度、TAP、完整分母、截断进度、真实子进程异常与串行顺序均有行为探针；两文件定向 **144/144**、exit 0。这不是全量结论。
- 无参数实窗已证实**取消另存为后可继续编辑同一文档**；再次保存没有磁盘回执，保护超时结束，未证实历史挂起根因。前台 CPU 未获得安静时段，没有新的预算结论。
- **版本更正**：Webref 源封印包含 `verify.cjs`。旧六帧 12/12 是上版事实，本版导入已按原判据拒绝。官方 Edge 原始 PNG 权限未获准，已停止本次采集，不挪用旧结果。[本轮证据与负控](D:/cache/code_agent/.tmp/te/gate13-integration-20261127/result.md)
- **复制项目 target 覆写已修复**：原测试曾把 5 个 bundle 和 build-id 写到父级绝对目标；现在仅给夹具的构建/导入绑定其自己的 `target`，不改生产路径语义。两次隔离哨兵负控复现覆写，修后两文件 85/85、调用方哨兵零变化、真实 bundle 输入 7/7 SHA-256 不变。[绝对目标复验](D:/cache/code_agent/.tmp/te/gate13-integration-20261127/fixture-isolation/REPORT.md)。

### 第二轮完整 18 项终态（2026-11-28 00:37）

同次 `node tools/verify.cjs` 在 49 分 48 秒内完成：**17 PASS / 1 FAIL / exit 1**。第 13 项**89/89 个文件、1257/1257 用例**，无跳过/取消；三档截图通过，Layout **102/102，4176 项检查**。唯一未通过的是新版 Webref 缺授权原图及 `browser-results.json`，未进入像素比较，不把历史 12/12 拼入。本次 1477 个监控点，最低可用内存 9.83 GiB、树私有内存采样峰值 594.45 MiB，无停测或输入漂移。全量后对 8 份独立轻量用例做 1→2→2→1 对照，两路耗时下降 32.8%（7.04s→4.73s），峰值增加约 38.5 MiB；不外推到整套。[完整回执、耗时与内存](D:/cache/code_agent/.tmp/te/verify18-20261127-r5/result.md)。
- 全量后另测，同一封印作者夹具的两段正式前台空闲单核 CPU 分别为 **0.04513% / 0.04499%**，各自 7/7 次前台，零输入、新帧和期限唤醒，达到 0.5% 预算；不追认历史偶发根因已修复。无参数产品取消后继续编辑再次证实，最终另存为仍未验证写盘。[独立实窗记录](D:/cache/code_agent/.tmp/te/stability-postverify-20261128-r1/result.md)。
