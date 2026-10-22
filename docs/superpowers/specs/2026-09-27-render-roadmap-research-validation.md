# 渲染/内核路线设计证据复核调研报告（2026-09-27）

> **定位**：对《自研编辑器/渲染路线设计（收敛版 v1.1）》（`2026-09-26-editor-kernel-roadmap-design.md`）
> 的承重结论做全网证据复核——五路并行调研（GUI 框架 / 文字渲染栈 / 三平台 IME /
> 编辑器内核先例 / WebView2 底盘与跨平台系统 WebView），一手来源优先（GitHub API /
> crates.io API / 微软官方文档 / 官方仓库原文），抓取日期 2026-09-27。
> **本报告为独立文档，不改设计定稿**（定稿约定：修订走版本注记）；核验发现的修正项
> 与新决策点在 §3 列出，待用户确认后以 v1.2 注记落回。
> **新增输入**：用户 2026-09-27 明确「系统要跨平台兼容，不只是 Win」——本报告按
> Windows/macOS/Linux 三平台矩阵复核，跨平台冲击面单列 §4。

---

## 0. 总记分卡

| # | 设计承重点 | 判定 | 一句话 |
|---|---|---|---|
| 1 | §5 技术栈 wgpu+cosmic-text+Taffy | ✅ 证实 | wgpu 30 真实存在（30.0.1，2026-08）；cosmic-text 0.19 活跃（main 2026-09-20）；三件套三平台后端齐 |
| 2 | §4.1 候选 1 gpui | ⚠️ 有出入·风险上调 | Zed 官方「GPUI development is getting major brakes」；社区 fork gpui-ce（Sobo，2026-01）接棒；无内置文本输入仍属实 |
| 3 | §4.1 候选 2 Blitz | ✅ 证实且加剧 | pre-alpha 属实（README 原话）；crates.io 仅 0.1.0-alpha 系列；**Dioxus 团队 2026-09 被 Cognition 收编**——出局判据「有提交没发版」持续触发 |
| 4 | §4 Floem「2025-11 归档」 | ❌ 修正 | **未归档**（archived:false，push 2026-09-19）；实情是低活跃（HN：2025-10 起一度无提交）；「翻版教材」价值不变 |
| 5 | §5 备选基座 D2D+DirectWrite | ❌ 出局（新约束） | Windows-only，跨平台约束下不再作为备选 |
| 6 | §7 IME 高风险 | ✅ 证实并量化 | Win 2-4 天可通 / mac 1-2 周（0.30 线带 4 open bug）/ Linux 数周+长尾；Zed 全职团队修了两年多 |
| 7 | §2 内存账本（WebView2 底盘 ~400MB） | ✅ 外部印证 | 社区实测同量级（HN ~400Mb 进程树）；微软无官方数且底盘不可拆是官方立场（#315 closed） |
| 8 | §2.1 Fixed Version +100~150MB | ✅ 证实 | 官方原文 binaries **>250MB**；允许随包、仅配对自家应用；更新责任自负；Win10 AppContainer icacls 坑在案 |
| 9 | B 档 TrySuspend 接口 | ❌ 修正 | 在 **ICoreWebView2_3**（非 _6）；语义=只省 renderer、须 IsVisible=false、可见即自动恢复；官方示例恰是「最小化即挂起」 |
| 10 | §6 E2 替换 Monaco 的动机 | ✅ 数字坐实 | monaco#5311：50MB 文件 JS 堆 385MB、advanced 换行原生 4-6GB 不还；硬闸 20MB/30 万行/2.56 亿字符 |
| 11 | E2 路线（纯自研 JS 内核） | 🔶 新选项待决策 | CM6 加速器路线：118KB gzip、虚拟滚动/撤销/多光标/diff 三大件齐、Monarch 引擎可整体移植（cm6monarch 先例） |
| 12 | 从零写 web 引擎已否决 | ✅ 佐证 | Ladybird 仍 pre-alpha（44.56% 是 2022 快照）；Servo 组件级非成品；5 年+全职团队量级 |
| 13 | E4 候选 3「Fixed Version + WebView2」 | ⚠️ 跨平台冲击 | **仅 Windows 成立**：macOS WKWebView 锁 OS 版本；Linux WebKitGTK 重灾区（wry 145 open，Linux 项最多） |

---

## 1. 逐项核验（对照设计文档章节）

### 1.1 技术栈三件套（§5）——证实，含一处重要 API 变化

- **wgpu**：最新稳定 v30.0.1（2026-08-22），v29（2026-03）、v28（2025-12），节奏
  ≈3-5 个月一个 major，**无 1.0**；后端 Vulkan/Metal/DX12/GLES 三桌面全覆盖。
  本项目「wgpu 30」记法与官方版本号一致，无需改口径。
  来源：https://github.com/gfx-rs/wgpu/releases
- **cosmic-text**：0.19.0（2026-04-22，crates.io API 确认），此后 5 个月无 release
  但 main 持续 push（2026-09-20）。**0.19 已把 rustybuzz 换成 harfrust 0.5**（纯 Rust
  HarfBuzz 官方移植）——shaping 引擎与 Linebender parley 趋同，跨平台无 C 依赖可行。
  生产用户：COSMIC、iced（0.12 起）、Lapce（fork floem-cosmic-text）、glyphon。
  已知短板（issue 一手）：竖排未支持（#11 open 自 2022）、性能欠账（#308/#298/#345
  open）——编辑器横向文本场景不受竖排缺失影响，长行性能在 M2 帧时延 gate 里盯。
- **Taffy**：Zed/Dioxus 生产在用（此前已核实），Blitz 易主承诺续维护的组件名单含 Taffy。
- **文字栈备选 parley**（新增对照）：0.11.1（2026-08-16），2026 年发 5 版节奏优于
  cosmic-text，被 Blitz/Xilem/Masonry 采用；但只是布局库（换行/编辑器语义自建），
  cosmic-text 是一体化 Buffer/Editor。**维持 cosmic-text 选型，parley 列为观察项。**
- **atlas 配件现成**：guillotiere 0.7.0 与 etagere 0.3.0 **同日复活发版 2026-03-18**
  （同作者 nical）；Zed 的 gpui_wgpu crate 实证 swash 光栅 + etagere 分配是可用组合。
  M2.1 glyph atlas 管线有现成参照，不必自研分配器。
  来源：https://crates.io/api/v1/crates/guillotiere 、
  https://raw.githubusercontent.com/zed-industries/zed/main/crates/gpui_wgpu/Cargo.toml

### 1.2 E4 候选复核（§4.1）——gpui 风险上调，Blitz 判据持续触发

- **gpui**：crates.io 有独立 crate（与 Zed 锁步 0.212.0）但文档稀薄、无 API 承诺；
  HN 帖引 Zed 团队 Discord 原话 **"GPUI development is getting some major brakes put
  on it"**（2026 重心转业务）；Nathan Sobo（Zed 元老）建社区续命 fork **gpui-ce**
  （2026-01 建，活跃至 2026-09）；无内置文本输入控件仍属实（PR #43576 关闭未合并），
  实践靠第三方 gpui-component（longbridge）；gpui 本体 Apache-2.0 但 Zed 仓库组件层
  GPL。**设计原判「~70% 完成度 + 设计税高」之外，新增「官方缓滞、生态靠 fork 续命」
  风险维度——E4 拍板时 gpui 的选项实为 gpui-ce（押社区）而非官方 gpui。**
  来源：https://news.ycombinator.com/item?id=47002825 ｜ https://github.com/gpui-ce/gpui-ce
- **Blitz**：README 原话 **"Blitz is in pre-alpha. Do not use for production."**；
  crates.io 仅 0.1.0-alpha 系列（首发 2025-07，最新 alpha 2026-08-24，共 11 版），
  GitHub 无正式 release；**Dioxus Labs 全队 2026-09 上旬加入 Cognition**（beri.net
  2026-09-14 报道），官方声称继续维护 Dioxus/Blitz/Taffy——属「口头承诺续命」。
  **设计出局判据（PoC 时仍「有提交没发版」即出局）持续触发，且人事信号比预判更重。**
  来源：https://raw.githubusercontent.com/DioxusLabs/blitz/main/README.md ｜
  https://crates.io/crates/blitz/versions
- **Floem 表述修正**：GitHub API `archived: false`、push 2026-09-19——「2025-11 归档」
  不成立；实情 = 低活跃（HN《Lapce needs devs》2026-02：「floem 自 2025-10 无提交」；
  Lapce 本体维护人力不足是社区共识）。归档代码作「翻版教材」的价值判断不变。
  来源：https://api.github.com/repos/lapce/floem ｜ https://news.ycombinator.com/item?id=47070320
- **格局结论**：2026 无比 gpui/Blitz 更亮的「编辑器宿主」级新秀（masonry/xilem 未 1.0、
  iced 文本编辑与 IME 短板、egui 观感上限、slint 稳但 DSL、makepad 小众）。
  **保 winit+wgpu+cosmic-text+Taffy 自研栈是三平台风险最低解**——与设计 §3/§5 一致，
  且在跨平台约束下优势扩大（见 §4）。

### 1.3 Zed wgpu 迁移（§5 引证）——属实，口径细化

PR #50734 "[GPU] Add a wgpu-based renderer behind a feature flag" **2026-02-06 合入**
（HN 帖 2026-01 末，steveklabnik 提交）；Linux 端社区实证已切换，HN 帖中团队口径
macOS/Windows 暂保留原生后端（Metal/DX，更省内存）。Zed 最新 v0.212.4（2026-09-24）。
**对本项目的意义**：wgpu 渲染编辑器主界面在 Zed 生产验证成立；「wgpu 省内存」
说法要精确——Zed 保留 Metal/DX 恰因 wgpu 后端更吃内存（HN 多条提到 wgpu 底盘
~100MB 级 vs 原生更省），**我们 M2.2 内存对撞表必须把这一点计入解读**。
来源：https://github.com/zed-industries/zed/pull/50734 ｜
https://api.github.com/repos/zed-industries/zed/releases

### 1.4 IME 风险（§7 第一行）——证实并量化为三平台矩阵

winit 0.30 API 面完整（`Ime` 事件 Preedit/Commit/Enabled + `set_ime_cursor_area` +
`set_ime_allowed`，默认关）；后端机制 Windows=IMM32 / macOS=NSTextInputClient /
X11=XIM / Wayland=zwp_text_input_v3。难度矩阵：

| 平台 | 定级 | 依据（一手 issue） |
|---|---|---|
| Windows | ★☆☆ 2-4 天 | winit IMM32 路径成熟，open 少（#4508 漏 KeyboardInput、#2569 切换后定位失效）；候选窗定位 = ImmSetCompositionWindow 一个调用 |
| macOS | ★★☆ 1-2 周 | 机制成熟但 0.30 线带 4 个 open bug（#3814 中文标点行为相反、#4524 hanja 候选窗、#4537 dead-key 吞键、#4626 teardown panic）；0.31 正重设计 IME API（未发布） |
| Linux | ★★★ 数周+长尾 | compositor×IME 组合矩阵（GNOME mutter 不支持 input-method-v2）、X11 XIM 遗产路、多窗/DPI 定位；Zed（自建窗口层）修了一年半仍有 2026 open |

**Zed 先例最有分量**：2024 Windows 版发布后 IME 是最大抱怨源，两年持续修复才收敛
（大 PR #41259 2025-11 放弃自处理 dead keys 回归 OS 行为；2026 仍有多 open）。
**结论**：设计把 IME 列为全程最大风险、前置独立 spike 的判断被完全印证；跨平台
约束下 spike 扩为三平台清单（组合上屏/候选窗四角与多屏跟随/DPI 换算/开关切换/
焦点丢失清理），Windows 先行结论不受影响，Linux 建议「Wayland+X11 双模式、
GNOME 记录已知降级」或明确不做 X11 原生。
来源：winit v0.30.x 源码/issue 列表、https://github.com/zed-industries/zed/pull/41259 、
https://learn.microsoft.com/en-us/windows/win32/api/imm/nf-imm-immsetcompositionwindow 、
https://wayland.app/protocols/text-input-unstable-v3

### 1.5 内存账本与 WebView2 底盘（§2/§2.1/B 档）——外部印证 + 两处修正

- **底盘数字外部印证**：微软从未公布 WebView2 空闲内存基准（这本身是结论）；社区
  实测同量级——HN 2026-06「WebView2 spawns ~400Mb worth of various browser
  processes」、Tauri 宿主 6MB + WebView2 简单页 ~100MB、Windows 11 天气组件
  「1GB 的 WebView2 应用 vs 150MB commit 原生 UWP」对照。**本项目 smoke-mem 账本
  （S0 440MB、browser 134+GPU 96+renderer 105+utility 67）是可找到的最细粒度公开
  口径之一，数字可信。** 底盘不可裁剪是官方立场（WebView2Feedback #315 closed
  不提供特性裁剪；#2920 open 反复导航内存只增）。
- **Fixed Version**：官方原文 binaries **over 250 MB**（设计估「+100~150MB 压缩级」
  与之相容）；明确允许随应用打包且仅供自家应用使用；`CreateCoreWebView2Environment-
  WithOptions` 首参 = browserExecutableFolder 官方确认；更新责任转移给应用方；
  坑：120 起 Win10 上渲染进程进 AppContainer，部署后须 icacls 授权 ALL APPLICATION
  PACKAGES。来源：https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution
- **Evergreen 一致性**：应用层无法钉版本（官方明确）；管理员可经 EdgeUpdate 策略
  组 `Update{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}` 禁更——「跨机器不一致」是
  Evergreen 设计内属性。设计的层析判断成立。
- **TrySuspend 两处修正**：① 接口在 **ICoreWebView2_3**（2021 年 SDK 1.0.774.44 即有），
  非此前记忆中的 _6；② 语义：前置条件 `Controller.IsVisible == false`（否则
  ERROR_INVALID_STATE）；省的是 **renderer 进程**内存（browser/GPU/utility 底盘仍在）；
  可见即自动恢复（无超时）；官方示例恰是「最小化 → put_IsVisible(FALSE)+TrySuspend、
  还原 → Resume」——**与已落地的「最小化即修剪」（PSAPI EmptyWorkingSets）是同模式
  官方等价物，两者可叠加**；但注意挂起期间宿主不可再喂消息（与 CrabPad 常驻计时/
  轮询语义冲突场景要甄别）。来源：
  https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2_3

### 1.6 E2 替换 Monaco 的动机与路线（§6/§8）——数字坐实 + 重大新选项

**动机数字坐实**（此前设计只有自测 +138MB/20 万行的单点证据，现在有官方/社区硬数）：
- monaco-editor issue #5311（2026-04，官方成员认领）：50MB/90 万行 TXT → JS 堆
  **~385MB**；`wrappingStrategy:"advanced"` 下渲染进程原生内存 **4-6GB 且 GC 不还**。
- VS Code 官方博客（piece tree 重写，2018）：旧行数组模型内存 ≈ 文件体积 20 倍、
  10 万行以上吃不消；piece tree 后 ≈ 文件体积——**全文常驻模型的省内存天花板**，
  CrabPad 现行 500 行窗切片是更激进的子集方案，内存上无需羡慕 CM6/Monaco。
- Monaco/vscode 硬编码闸（textModel.ts main 一手）：20MB 拒 token 化、30 万行阈值、
  2.56 亿字符直接 throw、`maxTokenizationLineLength` 默认 20000。
  来源：https://github.com/microsoft/monaco-editor/issues/5311 ｜
  https://code.visualstudio.com/blogs/2018/03/23/text-buffer-reimplementation

**🔶 重大新选项——CM6 加速器路线（待用户决策，见 §3-D3）**：
- CodeMirror 6 全家桶（state/view/commands/language/search/autocomplete/lint）
  **118KB gzip**、MIT；视口渲染默认行为；撤销（ChangeSet 增量+时间隔离分组）、
  多光标（原生多 range+块选）、diff（@codemirror/merge，Myers 字符级+超限降级）
  三大件全齐且口碑扎实；IME 采用「观察 DOM 而非拦截输入」路线，CJK 总体扎实，
  残余 bug 多属 Chromium 层宿命（WebView2 同底，踩坑存量可直接复用）。
- **Monarch 兼容有先例**：`Monkatraz/cm6monarch`（Monarch 引擎级移植到 CM6
  StreamLanguage，2021 后归档、10★、非标 license 需审查）——证明「把 vscode 源里
  monarchCommon/monarchCompile/monarchLexer 三文件抽出挂到别的宿主」可行；独立
  standalone Monarch npm 包无维护中的成品，但引擎依赖面小（vs/base 工具+token 模型），
  **自持引擎是低风险件**（CrabPad 插件 monarch JSON 管线已就绪，换引擎宿主即可）。
- **Lezer ≠ Monarch**：LR 增量语法树 vs 正则状态机，语法级机械翻译不存在——
  「100% Monarch 兼容」只能走引擎移植，不能走语法转换。
- **路线含义**：E2「自研 JS 内核 MVP」若以 CM6 为底 + 自持 Monarch 引擎，虚拟滚动/
  撤销/多光标/diff/IME 五项直接获得，自研工作量收缩为「Monarch 引擎移植 + 大文件
  窗口调度 + CrabPad 编辑语义适配」；代价 = 引入 CM6 抽象层（model/view 二层、
  StateEffect 体系）与「自研」成色下降。纯自研路线不变的话，CM6 三大件实现仍是
  最优质参考实现（merge/history/selection 源码公开 MIT）。

**Rust 侧零件**（供 E3 对照/未来原生内核）：ropey 1.6.x 稳定（2.0 长期 beta 是
选型风险）；imara-diff 0.2.0（Helix 钉死依赖，行+字符两相）；similar 3.2.0；
xi-editor《Rope Science》系列 + CRDT 事务模型（多光标×undo 的最严格形式化公开材料）；
Zed《Rope & SumTree》等四篇官方解码文。E3 的 diff/undo 设计「抄作业」素材充分。

### 1.7 从零写 web 引擎否决（§4.1 注）——佐证

Ladybird 现 README 仍 "pre-alpha state, only suitable for use by developers"
（44.56% wpt 数字是 Wikipedia 记载的 2022 快照，现行不再公布单一百分比）；
Servo 在 Igalia 下活跃（2026-09-27 当日有提交）但定位是引擎组件非成品浏览器。
**全职团队数年到不了可用水准——否决结论维持。**

---

## 2. 技术增量：直接反哺 M2 的四条硬信息

1. **M2.1 atlas**：不必自研分配器——etagere 0.3.0（2026-03 复活）即 Zed gpui_wgpu
   同款（swash 光栅 + etagere 分配）；cosmic-text 侧 SwashCache 的 image_cache 按
   CacheKey（字体实例+字号）跨帧复用，fractional DPI 各倍率天然分桶。
2. **M2.3 DPI**：cosmic-text 0.19 **已无 scale_factor 字段**，`Metrics{font_size,
   line_height}` 单位是像素，正确姿势 = `font_size × scale_factor` 物理像素进
   Metrics（`Metrics::scale(factor)`）；M1 代码 `font_size: 24.0` + glyph scale 写死
   1.0 在 150% 下必发虚——**M1 遗留项升级为 M2.3 已知修法明确的任务**。
   来源：https://docs.rs/cosmic-text/latest/cosmic_text/struct.Metrics.html
3. **M2.3 字体矩阵结论已有答案**（原定「干净机器落档再决策」，现在可直接落）：
   Windows 11 系统字表必含 Microsoft YaHei + SimSun（DengXian/SimHei/KaiTi/FangSong
   是 Feature-on-Demand **不可依赖**）；macOS PingFang 自 10.11 必装；**Linux 无任何
   必装 CJK**（fontconfig 只是偏好匹配，server/minimal 可零字体）→ **跨平台确定性
   = 随包捆绑 OFL 中文字体**（Noto Sans CJK / Sarasa Gothic 均 SIL OFL 1.1 允许随包，
   子集化控体积）；先例：Zed 随包仅 IBM Plex+Lilex 无 CJK（走系统回退），VS Code
   亦系统栈。来源：https://learn.microsoft.com/en-us/typography/fonts/windows_11_font_list
4. **IME spike 清单**（§1.4）：七项验证点直接可执行（组合上屏/候选窗四角多屏/
   DPI 换算含无边框窗专项/开关切换复测 #2569/#4508/焦点清理/多标签跟随/Linux 双
   模式/mac 标点与 dead-key 容忍度）。

---

## 3. 待用户决策的修正/新决策点（v1.2 版本注记候选）

| # | 决策点 | 选项与建议 |
|---|---|---|
| D1 | 设计文档 §4 表述修正 | Floem「归档」→「低活跃」；gpui 行补「官方缓滞、gpui-ce 接棒，E4 实际押的是社区 fork」；Blitz 行补「Cognition 收编（2026-09）」。**建议采纳（纯事实修正）** |
| D2 | Blitz 候选地位 | 出局判据持续触发 + 人事信号加重。**建议维持「不押时间表」，E4 PoC 时按判据执行，不提前除名**（zero cost） |
| D3 | **E2 路线：CM6 加速器 vs 纯自研**（§1.6） | A. CM6 为底 + 自持 Monarch 引擎（五项能力直得，工作量收缩大半，「自研」成色下降）；B. 纯自研 MVP（原路线，CM6 源码作参考实现）。**此为工时量级差异的最大分叉，需用户拍板后改 §6** |
| D4 | 跨平台 E4 决策矩阵重构（§4） | 「Fixed Version + WebView2」仅 Windows 成立；macOS/Linux 对应物 = 自研栈 / gpui-ce / CEF（Linux 唯一可捆绑全 Chromium 项）。**建议 E4 三候选改为按平台矩阵表述** |
| D5 | Linux 随包字体 | 证据已齐（OFL 允许随包、Linux 无必装 CJK）。**建议 M2.3 直接落「Linux 随包 Noto/Sarasa 子集」结论**，是否全平台统一随包（一致性强、体积 +~10-20MB）另行确认 |
| D6 | B 档 TrySuspend 接口号 | 修正为 ICoreWebView2_3（冻结接口若 _3 已在 HostApi.h 声明面内则零扩口成本，需查证）；与「最小化即修剪」可叠加但须甄别常驻计时场景 |

---

## 4. 跨平台新约束的冲击面（2026-09-27 新增硬约束「不只 Win」）

### 4.1 结论：自研栈路线在跨平台下**更**正确，WebView 保守路线只在 Windows 成立

| 维度 | Windows | macOS | Linux |
|---|---|---|---|
| 系统 WebView | WebView2（Evergreen/Fixed） | WKWebView（随 OS） | WebKitGTK（发行版碎片） |
| 版本主动权 | **Fixed Version 可捆绑**（唯一有此出口的平台） | 无（引擎锁 OS 版本） | 无（包管理器决定；Flatpak/Snap 内又不同） |
| 引擎碎片风险 | Evergreen 漂移（可 Fixed 对冲） | 旧 OS 无法补新特性 | **重灾区**：webkit2gtk 4.0/4.1 ABI 断裂、DMABUF 黑屏、Wayland 泄漏、IME preedit 不可配（wry 145 open，Linux 居首） |
| 自研栈（wgpu/cosmic-text） | DX12/Vulkan ✅ | Metal ✅ | Vulkan/GL ✅；**字体需随包**（无必装 CJK） |
| IME（自绘窗） | ★ 2-4 天 | ★★ 1-2 周 | ★★★ 数周+长尾 |

- wry（Tauri 的 webview 层）issue 分布是 Linux 痛度的直接量化：platform:Linux 25 /
  macOS 30 / Windows 15（且 Linux 多为系统性问题而非个例）。
- 「系统 WebView 跨平台」公认格局：三平台三引擎（Chromium/WebKit/WebKitGTK），
  CSS/JS/IME/文字渲染行为各异——**CrabPad 现有 UI 层（Vue/CSS）若要跨平台，Linux
  上 WebKitGTK 的行为差异是 WebView 保守路线的真实成本**；自研渲染栈反而是唯一
  三平台行为一致的路线（像素完全自决）。
- E4 决策门含义：三候选在跨平台下变为——①自研栈（三平台一致，投入最大）；
  ②gpui-ce（三平台后端随 Zed 验证，设计税照旧）；③「Windows=WebView2(+Fixed)、
  macOS=WKWebView、Linux=WebKitGTK/CEF」的混合保守路线（每平台行为不一致，
  Linux 最弱）。**证据倾向：跨平台诉求下自研栈的相对优势扩大，E4 门天平向 ①/② 移。**

### 4.2 设计文档需按跨平台口径修订的点（并入 v1.2）

1. §5「备选基座 Direct2D+DirectWrite」删除（Windows-only）。
2. §2.1 Fixed Version 段标注「仅 Windows」；跨平台一致性层析补 Linux/macOS 行。
3. §5 M 里程碑补：M2.3 字体矩阵结论直接落档（§2 增量 3）；IME spike 扩三平台清单。
4. §4.1 E4 三候选 → 平台矩阵（§4.1-D4）。
5. §7 风险表增补：Linux IME/字体/compositor 长尾（高，E4 后若做 Linux 版才计价）；
   cosmic-text 长行性能（中，M2.1 gate 盯）。

---

## 附录 A：GUI 框架生态核验（要点）

- Zed→wgpu：PR #50734（2026-02-06 合入，feature flag，Linux 先行）；v0.212.4
  （2026-09-24）。https://github.com/zed-industries/zed/pull/50734
- wgpu：v30.0.1（2026-08-22）；28/29/30 = 2025-12/2026-03/2026-07；无 1.0。
  https://github.com/gfx-rs/wgpu/releases
- gpui：crates.io 0.212.0 与 Zed 锁步；官方踩刹车（HN 引 Discord 原话）；gpui-ce
  （2026-01 起，活跃）；gpui-wgpu 统一后端 fork（nestrilabs）；无内置文本输入；
  Apache-2.0（组件层 GPL）。
- Blitz：pre-alpha（README）；crates.io 0.1.0-alpha×11（最新 2026-08-24）；GitHub
  无正式 release；Dioxus 团队 2026-09 入 Cognition（beri.net 2026-09-14）。
- Floem：未归档（push 2026-09-19）；2025-10~2026-08 一度无提交（HN 47070320）；
  Lapce 低活跃共识。
- 其余：masonry/xilem 未 1.0；slint 1.x 稳（DSL）；iced 活跃 0.x（文本/IME 短板）；
  egui 高频发版（观感上限）；makepad 小众；vello 组件级成熟中。无更优新秀。

## 附录 B：文字渲染栈核验（要点）

- cosmic-text 0.19.0（2026-04-22）：harfrust 0.5 替换 rustybuzz；fontdb 0.23；
  swash 0.2.6 optional。生产：COSMIC/iced/Lapce(fork)/glyphon。短板：竖排 #11、
  性能 #308/#298/#345。https://crates.io/api/v1/crates/cosmic-text
- parley 0.11.1（2026-08-16，2026 年 5 版）：fontique+harfrust+skrifa+ICU4X；
  Blitz/Xilem/Masonry 采用。布局库定位（无 Buffer/Editor 语义）。
- guillotiere 0.7.0 / etagere 0.3.0（2026-03-18 同日复活）；Zed gpui_wgpu =
  swash+etagere。SwashCache image_cache 按 CacheKey 跨帧复用。
- 字体矩阵：Win11 必含 YaHei+SimSun（DengXian/SimHei/KaiTi/FangSong 是 FoD 不可
  依赖）；macOS PingFang（10.11+）；Linux 无必装（fontconfig 仅偏好）→ 随包 OFL
  字体（Noto Sans CJK/Sarasa 均 SIL OFL 1.1，子集化分发）。Zed/VS Code 均不随包 CJK。
- DPI：cosmic-text 0.19 Metrics=物理像素（无 scale_factor 字段）；发虚根因=逻辑
  像素光栅再放大；Zed #25195（Sway 125%）同类实证；参照实现 glyphon 0.12.0。

## 附录 C：三平台 IME 核验（要点）

- winit 0.30：Ime 事件族完整；set_ime_allowed 默认关；X11 只支持 position；
  set_ime_purpose 桌面端全平台不支持；0.31（未发）正重设计 IME API。
- 后端：Win=IMM32（ImmSetCompositionWindow + ImmSetCandidateWindow(CFS_EXCLUDE)）；
  mac=NSTextInputClient（firstRectForCharacterRange 是候选窗定位唯一通道）；
  X11=XIM；Wayland=text-input-v3（set_cursor_rectangle 两段式提交）。
- 关键 issue：Win #4508（漏 KeyboardInput，open）/ #2569（切换后定位失效，open）；
  mac #3814/#4524/#4537/#4626（全 open，0.30 线带病；修复 PR #4651 已进 master，
  0.30 回移 #4650 open）；Wayland #4355/#4510（closed）；X11 #4525（fcitx5 key-release
  泄漏，open）；GNOME mutter 不支持 input-method-v2。
- 先例口碑：Alacritty 最弱（mac CJK 输入坏 #6942 open 等）；WezTerm 最佳仍有长尾；
  Zed 两年修复史（#36972→#41259→2026 仍 open 多枚）；Lapce 2023 重实现。
- 结论矩阵与 spike 清单见 §1.4/§2。

## 附录 D：编辑器内核先例核验（要点）

- Monaco 内存：#5311（50MB 文件→385MB JS 堆；advanced 换行 4-6GB 原生不还）；
  vscode 博客（2018 piece tree：旧模型 20 倍体积、10 万行吃不消）；硬闸 20MB/
  30 万行/2.56 亿字符/maxTokenizationLineLength 20000。
- CM6：全家桶 118KB gzip（bundlephobia 实测）；视口渲染；官方无行数上限（
  「自己试」口径）；三大件 = merge（Myers 字符级+scanLimit 降级）/history（ChangeSet
  +时间隔离）/selection（原生多 range+块选）；IME 观察 DOM 路线扎实（残余属
  Chromium 层）；MIT。
- Monarch：无维护中 standalone 包；引擎三文件（monarchCommon/Compile/Lexer）可抽；
  cm6monarch（归档，10★）证明引擎级移植可行；Lezer≠Monarch 无机械翻译；shiki 用
  TextMate（确认非 Monarch）。
- Rust 零件：ropey 1.6.x/2.0-beta（1218 万下载）；imara-diff 0.2.0（3276 万下载，
  Helix 钉死）；similar 3.2.0（2 亿下载）；xi Rope Science 00-12 + CRDT 事务模型
  （多光标×undo 最严格形式化）；Zed rope/sumTree 四篇解码文。

## 附录 E：WebView2 与跨平台系统 WebView 核验（要点）

- 内存地板：微软无官方基准；社区 ~400Mb 进程树实测（HN 2026-06）；#315（裁剪
  请求 closed=底盘不可拆官方立场）；#2920（导航内存增长 open）。
- Fixed Version：>250MB 官方；允许随包仅自用；首参 browserExecutableFolder 确认；
  责任自负+只保最新次新版本下载；Win10 AppContainer icacls 坑。
- Evergreen：应用不可钉版本；管理员策略组可禁更；不一致=设计内属性。
- TrySuspend：**ICoreWebView2_3**；前置 IsVisible=false；省 renderer；可见自动
  恢复；官方示例=最小化挂起模式（与本项目「最小化即修剪」同构可叠加）。
- 跨平台：macOS WKWebView 锁 OS 版本；Linux WebKitGTK 重灾区（wry 145 open，
  Linux 系统性问题最多：4.0/4.1 ABI 断裂 #1382、DMABUF 黑屏 #1366/#1827、Wayland
  泄漏 #1731、IME preedit #1724）；CEF 是 Linux 唯一可捆绑全 Chromium 项。
- 自研 web 引擎成本：Ladybird pre-alpha（44.56% 为 2022 快照）；Servo=Igalia 组件级；
  5 年+全职团队量级——「从零写 web 引擎已否决」维持。
- 全 UI WebView2 案例：新 Teams（微软自报省 30-50%，口径=不重复起底盘）、Win11
  Widgets/天气（社区 1GB 实测对照原生 30MB WS）；均无官方逐进程数据。

---

## 方法与局限

- 五路调研均为「搜索层给线索、API/官方文档钉数字」两段式；搜索层多次出现幻觉
  条目（Zed 1.0/1.21.0、zed.dev/blog/zedx-wgpu 等无法一手证实，已弃用）。
- 未钉死项如实标注：egui/iced/slint/xilem 精确版本号（抓取截断）；beri.net 与
  Cognition 官宣原文（直连超时，标题+日期经搜索层交叉）；Ladybird 现行 wpt 百分比
  （官方不再公布）；Zed wgpu 是否已在 stable 设为 Linux 默认（仅 flag 合入+社区
  切换实证，保守表述）。
- 本报告不修改设计定稿；§3 决策项经用户确认后以 v1.2 版本注记落回设计文档。
