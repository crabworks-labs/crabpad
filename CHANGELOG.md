# Changelog

本项目遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.0.0/)，版本号遵循 [语义化版本](https://semver.org/lang/zh-CN/)。

## [未发布] - 2026-12-01

### 产品包携带第三方许可证清单，帮助菜单可查看

- **产品包 `third-party/`**：`build-ui.cjs` 把三档随包 bundle 的 esbuild metafile 合并为 `<target>/ui-metafile.json`；`package-app.cjs::writeThirdParty` 在写 assets.manifest 前用 `captureCargo`（Cargo 包表）+ `writeDistribution`（bundle 实际消费的 npm 包 + 组件表声明输入 naive-ui/vueuc/css-render/@css-render/plugin-bem，lockfile 身份与许可原文）生成 `third-party/`（inventory.json、texts/、NOTICES.md），随 zip 与安装器分发；安装器载荷闸门把 `third-party/inventory.json` 与 `NOTICES.md` 列为必需（缺件 RED 留样）。产品包此前编入 naive-ui 却无任何许可声明，这是合规缺口。
- **app 内可查看（主流惯例）**：新增桥命令 `licenseNotices` → `licenseNoticesResult{ok,text|error}`（host `license_notices_reply` 读 exe 同级 `third-party/NOTICES.md`；开发态/裸 exe 如实 ok=false），帮助菜单新增「第三方许可」打开 `LicensesDialog.vue`（逐行展示，缺件时显示提示不伪造）。协议镜像 `plugins.ts`、`client.ts::sendLicenseNotices`、ui store `licensesOpen/openLicenses`、i18n zh/en 同批；派发面 80→81（`coverage.rs EXPECT_NEW`、台账 §0 新增一行）。

### 退役「生成物料」证明链，许可证清单改为构建时从依赖图生成

- **决策（用户拍板）**：与主流脚手架/SBOM 做法对齐——保留并前置「第三方许可证清单 + 许可原文 + NOTICES」，退役比主流严得多的「验货程序自指指纹 + A/B 逐字节复现」证明层；它因校验器指纹被钉死而无法演进，且从未完成分发许可审核。
- **删除**：`licenses/generated-materials.cjs`、`crabpad/tools/materials/`（collect/trace/check/capture-generated-components）、`assets/licenses/generated-components/`（90 文件，清单归档 `.tmp/test-evidence/2026-12-01-materials-retirement/retired-generated-components-sha256.txt`，字节留在 git 历史）、六个物料测试文件与三个夹具 helper、`generated-distribution.test.cjs`（其 STARTER_INCOMPLETE 证明迁入新建的 `starter-incomplete.test.cjs`），`.gitattributes` 对应钉规则。
- **改动**：`license-materials.cjs` 回到 distribution schemaVersion 1（Cargo 包表 + esbuild metafile 实际消费的 npm 包，lockfile 身份与许可原文不变），移除 `generatedComponents` 条目与 componentBytes 绑定；`scaffold-package.cjs`/`scaffold-project.cjs` 去掉物料读取与 v2 绑定；`create-scaffold.cjs` 不再要求/复制物料快照，`components.tbl` 作为普通构建产物复制；`material-git-roundtrip.test.cjs` 缩为只保护两张规则表与许可原文的字节往返。
- **副作用**：M1（4096 文件边界）用例随测试一并退役；此前阻塞它的「钉身份校验器不能改」问题不复存在。

## [未发布] - 2026-11-30

### 发布成品收口到 target/release/ + 安装器默认生成

- **成品布局**：`npm run release` 默认产出解压版 `target/release/crabpad-app-v<版本>.zip`（解压即用，含 `Data\portable.marker`）与安装器 `target/release/crabpad-app-v<版本>.exe`（Inno Setup 6，整包目录树减 `Data\` 作为载荷编进单个 Setup exe），附 `SHA256SUMS.txt`；解压树留在 `target/dist-app/crabpad-app-v<版本>/`，既是 ZIP 内容也是安装器载荷源。文件名单一来源 `旧仓库 crabpad 子目录的 lib/release-names.cjs`，版本来自 `Cargo.toml`。`--installer` 保留为幂等兼容，`--no-installer` 显式跳过安装器并在终态自曝 SKIPPED。
- **首跑 RED → GREEN**（证据 `.tmp/test-evidence/2026-11-30-installer-release-r1/`）：① `.iss` 的 `SetupIconFile=..\assets\crabpad.ico` 是迁移前按 `tools/` 位置写的相对路径，ISCC 在 Updating icons 处报「系统找不到指定的路径」→ 图标改由脚本 `/DCrabpadIcon` 传绝对路径（手工编译回落上四级）；② 沙箱 `LOCALAPPDATA` 为空时 `findIscc()` 把已装的 Inno Setup 6.7.1 报成缺失 → 增加 `%USERPROFILE%\AppData\Local\Programs` 回退。GREEN：ISCC 165.7 s 编出 192.5 MB（68 载荷文件，排除 Data\ 2 件）。
- **闸门**：`verifyInstallerPayload` 对照包目录树核对载荷清单（exe/三档 bundle/manifest/README/fonts/plugins/asr 必在）与体积下限（≥0.4×ZIP，自曝为启发式）；`publishRelease` 只搬运已验成品、按白名单清理 `release/` 内旧成品（含迁移前的 `CrabPad-VLine-*`/`crabpad-vline.zip`），移动后复核哈希再写 `SHA256SUMS.txt`；「ISCC 返回 0 但无 Setup / 只剩壳体积 / 陈旧 Setup 顶包 / 缺 bundle / 缺整个资产族」五种塌样有单测。
- **静默安装探针（可选 `--installer-probe`，默认不开）**：静默装到 `<target>/tmp/`（子进程 TEMP/TMP 同指向该处）、逐文件 sha256 比对、静默卸载并确认卸载键消失；机器上已注册同 AppId 时拒绝运行。本沙箱对新 exe 做进程级写过滤（建开始菜单目录与写 HKCU 均 `错误 5`），Setup 按设计回滚并 exit 4；Setup 日志显示 68 个载荷文件全部成功安装后才在登记阶段被拒——属环境阻塞而非安装器缺陷，需在普通终端跑一次留证。
- **测试**：新增 `tests/package/{build-installer-vline,publish-release,verify-installer-vline}.test.cjs`，更新 `build-paths`/`build-all`/`seal-bundles` 锁；定向 77/77。r1 的 8 条 RED 留样：6 条是 `clean-target` 夹具根无 `Cargo.toml` 被 `buildPaths` 急切读版本打坏（改为惰性 getter），1 条抓到探针 `walk()` 读了 Dirent 不存在的 `.size`。

### SDK 回归提速（用户拍板：worker/线程/缓存/证明形状四项）

- **根因（上轮收据 95 文件 / 71.9 min CPU / 37.5 min 墙钟实测）**：①共享夹具 `generated-material-fixture.cjs` 每写一个文件从盘符根重走祖先（一次 create 12,765 次 fs 调用，波及 8 文件 ≈1,700 s）；②每例重建逐字节相同的夹具/脚手架/捕获；③`gpu-renderer` 锁包住整进程而进程内 ≈90% 是 CPU（饿等 ≈185 s）；④cargo 重复冷编（`runtime-source-package` 隔离冷编 505 s + `--test-threads=1` 串行 430 s，同一套 Rust 用例一轮跑两遍）；⑤2 worker 字母序调度，15.6 min 单文件霸住 42% 墙钟。
- **策略层**：并发度未配置时按机器推算（`deriveConcurrency`：RAM/8 GiB → cargo jobs 与 Node worker、RAM/5 GiB → Rust 测试线程，四舍五入，上限逻辑核数−2 与硬上限；本机 22 核/31.5 GiB → 4/6/4，机器未知回落 2），`crabpad.config.cjs` 的 `build.{cargoJobs,rustTestThreads,nodeTestWorkers}` 显式配置时优先；runner 按上轮收据逐文件时长最长优先排程（`CRABPAD_NODE_TEST_ORDER`）；`--fresh-sdk` 改为保留 Cargo 缓存（`release/`、`tools-tests/`），只清 scratch。
- **用例级（安静窗口实测，用例数与断言不变，均配塔样）**：generated-materials 547→159 s、review 480→291 s、followup 112→18 s、capture 104→5 s、starter-package 227→74 s、generated-distribution 155→55 s、license-materials 110→34 s、image-events 93→23 s、webref 107→77 s、styles 热态 4 s、message-lifecycle 116→114 s（36 例矩阵是真墙钟下限）；`runtime-source-package` 保留隔离冷编，运行改 `--list` 维持分母（89 块/879 用例）+ 只跑非 GPU 二进制（−≈535 s）；offscreen notification/overlays 经 3 对并发对照字节一致后不持 GPU 锁（两文件并发 123 s vs 串行 322 s）。生产侧 `noLinks` 记忆化（M1 根因）阻塞：真实捕获链脚本（`prepare-real-materials-r2.sh` / `capture-promote-real.cjs`）从未入库、checkpoint 不在工作树，无法重新提升；M1 应改用夹具嵌套布局（校验器 `walk` 支持嵌套相对路径）在不碰校验器的前提下消掉 O(N²)。
- **正式实测（node 22，本机 22 核/31.5 GiB）**：`sdk:build` 12.4 min（原 ≈60：Rust 测试 1389 例 125–129 s @6 线程、Node 98 文件/1252 用例 600–660 s @4 worker 最长优先、release 构建命中缓存 1 s），两组收据写入；`npm run release` 136 s（验收 25 s、组包 17 s、ISCC 72–85 s 出 192.5 MB、publish <1 s），成品落 `target/release/`。`resource-lock.cjs` 修复 4 worker 下的 `.reclaim` 竞态（Windows 把「他人正打开」报成 EPERM，原只认 EEXIST）；`cargo-output-isolation` 探针的假 cargo 同步到 `--list`/metadata/JSON 工件/直接执行 exe 的新协议（14/14）。
- **路径校验改主流脚手架模式**：`webref-browser-results`/`scaffold-package`/`package-scaffold`/`license-materials`/`incremental-evidence`/`build-paths`/`clean-target` 不再逐段重走祖先，只保留叶子/条目级检查与删除根/树内链接拒绝；junction 迁移 `target/` 等环境从「拒绝」变「跟随」。被物料记录钉住身份的三个校验器仍走旧口径（starter-package 的链接输出父目录因此仍被 `GENERATED_PATH_INVALID` 拒）。证据：`.tmp/test-evidence/2026-11-30-sdk-test-speed/`（analysis-*.md、impl-*.md、probe/、mainstream-paths-r*.txt）。

## [未发布] - 2026-11-29

### 构建与测试工具收敛

- **统一入口**：根 `crabpad.config.cjs` 声明应用 bundle 入口和发布保护参数，`npm run release` 由 SDK 串接 UI bundle、CSS 表校验、Rust workspace tests、release、manifest seal、14 项自动验证与目录包/ZIP；Node 测试唯一入口 `../crabpad-sdk/check/test.cjs`，UI 业务测试位于 `ui/tests/`，产品验收和 SDK 回归位于 `../crabpad-sdk/tests/`。根目录不再保留 `tests/` 或 `tools/`。
- **资源与人工检查**：Cargo jobs / Rust 测试线程 / Node worker 均限为 2，系统可用内存预留 4096 MiB；这是系统余量闸，不是 4 GiB 进程硬上限。截图与桌面交互不列入自动验收，留用户人工检查。
- **全量轮次如实记录**：2026-11-29 03:40:57—04:07:46（26 分 49 秒）构建/验证轮未完成；停止时 D 盘可用空间仅约 153 MiB，未触及 40 分钟上限。Rust workspace tests **退出 0 / 422.7 秒**，release build、bundle seal 与规则表字节对比完成；自动验证 **12/14**（`coverage-sheet` 报告路径错误；Node 测试未完成）。Node 已运行 **103/126 文件**，无完整终态；正式打包**未运行**。该轮不能称为全量通过。
- **随后两轮未组包**：r2 停在 CSS 表校验；r3 在 **37 分 27 秒**内完成前端 bundle、CSS 表校验、Rust workspace tests、release 与 bundle seal，14 项自动验证通过 13 项。Node 用例 1,348 条通过、29 条失败，另有 95 份逐文件回执缺统计，未生成正式目录包或 ZIP。后续修复和定向回归不替代全量验收；见[构建实施记录](docs/build-release/plan.md)。

## [未发布] - 2026-10-19

### 原生脚手架批次（2026-11-18/19 隔夜收口）

- **独立 starter 全链打通（真实物料）**：`tools/create-scaffold.cjs` 生成 starter
  （模板 + native 运行时/编码器二进制 + 生成物料继承 + 许可捕获）→ starter 内
  `npm install --prefer-offline`（46 包，纯离线缓存）→ `native/cli.cjs build`
  生产构建 PASS（esbuild + SFC + CSS 审计 + stylec + 原生 --check）→
  `native/cli.cjs package` = build + writeDistribution v2 + packageStandalone
  ⇒ CANDIDATE_ONLY 228 文件 / 36.6 MB。候选自曝未验证边界（干净机器、
  独立依赖分发、再分发许可终审）
- **生成物料真实捕获与提升**：`assets/licenses/generated-components/`（80 文件）
  由封存 checkpoint（`target/native-autonomous-20261115/`，只读）经
  `prepare → captureGeneratedMaterials 唯一授权提升口` 落地；
  component = 活表 166657/683e3b2a，A/B 封存原件 byteEqual。捕获工具要求
  ordinary 单链文件 ⇒ nvm4w 硬链接 node.exe 需字节级单链副本（身份由
  size+sha256 钉住）；record 自指钉住当前校验器身份 ⇒ 校验器再改动必须
  重跑 prepare+promote
- **闸门补修（全部 RED→绿留痕）**：① build 入口消费门控 `STARTER_INCOMPLETE`
  （失败 marker 此前无消费端拒绝）；② `scaffold-project.cjs` 错误行补
  `componentPath`（同族唯一缺者）；③ followup 三族：重复 `--tools` 单次钉死、
  保留名大小写别名折叠拒绝（公共读口的 INCOMPLETE.txt 标记改精确拼写判定，
  精确名 pending 语义保持）、原始标量校验先于缺声明；④ raw trace `coverage`
  自曝键两处放行（夹具没有、真机 checkpoint 有）；⑤ capability-snapshot
  竞态单测的依赖白名单补物料预检桩（create-scaffold 新增
  generated-materials 依赖后该单测「Unexpected generator dependency」红）；
  ⑥ 手动重打 bundle 后必须重写 `target/bundles/assets.manifest.json`
  （`crabpad.exe --write-manifest`，build-id/banner/manifest 三处同一值——
  verify 全量闸门抓到 11-14 旧清单 vs 11-18 新 build-id 的真实违约）；
  ⑦ followup 子进程探针迁入 `tools/tests/helpers/`，隐藏旧 `target/` 脚本
  复跑 25/25，清空构建目录不再丢失测试依赖；遗留 UI 诊断副本已移出工作树；
  ⑧ 哈希物料/规则表/捕获校验器与钉住的输入源码禁 Git 文本转换，真实
  add→write-tree→checkout-index 负控：无保护 84/110 文件变字节而 Git 报干净，
  有保护 0/110；独立新增往返测试 4/4（不冒充封存的全量 1083 条结果）
- **验收终态**：`cargo test --lib --workspace` **771/0/1**（拆分后裸 `--lib`
  只测根包 430，必须 `--workspace`）；五套物料回归 **253/253**；ui **434/434**
  + vue-tsc 干净；`verify.cjs` **16/18**（门 13 全量 tools/tests 1083/1083；
  webref 跨引擎保真与 layout 布局数学两门为设计上的 fail-closed——缺官方
  Browser Use 采集结果即 FAIL，属目标明示保留的浏览器边界，冻结采集目录
  已备好 `target/webref-capture-20261119/`）；smoke **7/7**（含新增 scaffold
  活窗例）
- **本地证据**：批次索引与 `checksums.json` 曾留本机（历史证据目录已于 2026-11-19 文档整理清理），
  不随源码提交。逐文件复核 72,950 个文件，零差异。
  Rust、vue-tsc 和七例 smoke 的本轮原始日志未找回；上述三项为运行记录，旧批次
  日志不替代本轮证据。

### 会议语音整改（2026-10-25）

- **语种透传**：`asrLang` 默认改 `zh` 并一路传到引擎实例；引擎复用键加入 language
  （此前换语种仍复用语种不符的旧 recognizer）。同一份真实会议录音：`auto` 解出英文、
  `zh` 解出中文 ⇒「中文被识别成英文」根因是设置未透传，不是翻译覆盖
- **句级时间轴**：VAD 段起点改为 `timeline_origin + 段局部起点`，不再用识别完成时游标估算；
  强制 flush 后正确推进周期；实时输入不再以「开场白可丢」为由丢弃
- **采集会话**：新增 `captureId` 代次，宿主按代次丢弃旧采集线程的
  started/ended/deviceLost/audioLevel；续录起点按真实尾片 WAV 长度计算（不再按片数 ×15s
  虚增静音）；启动握手改为等待真实 `IAudioClient::Start` 结果
- **回放**：Seek 走 stop/reset/start 清设备缓冲；起播位置按样本预置（不再先放开头几十毫秒）；
  播放进度由播放线程约 100ms 上报并扣除设备排队量；新增 `meetingStartSample` 回包字段，
  点文跳转/进度条统一用会议全局样本由宿主换算片内偏移；旧 `playbackId` 事件不再误停新播放器
- **range 控件**：原生绘制轨道/已播段/滑块；按下拖动发 `input` 预览、松开发一次 `change`；
  命中几何与 `paint_range` 同一套滑块半径（此前按整条 rect 线性映射，两端差半个滑块）；
  `inputSet` 支持 range 的 `value` 通道（此前只读 `text`，拖动完全不生效）
- **说话人**：合并判据由显示名改为稳定 `speakerTag`（改备注名后同一人不再被拆成新段）；
  `sourceLang` 独立于 `translation` 落库与下发
- **LLM**：新增 `src/meeting/llm.rs`（WinHTTP，零新增 crate）：翻译/纪要后台线程 + UI 线程
  校验落盘；纪要写 `minutes.md`；原文在等待期间被修改则丢弃译文；`llmConfigured` 按真实配置上报；
  生产端点强制 https，明文仅测试 loopback 放行
- **闸门**：`check-asr` 支持 `--lang` / `--expect` 并打印输入电平；`verify.cjs` 增至 16 项
  （新增 ASR 装载链路 + 真中文内容断言两条）；真语音语料入库 `assets/asr/fixtures/`

**原生渲染架构融合**：`gui/` 原生方案（Rust + wgpu + QuickJS 承载 Vue 3）定为最终形态，融合为
仓库根工程；旧 WebView2 宿主退出主干（冻结前 HEAD `e19fb49`，仅存于 Git 历史，仓库外副本已于
2026-10-20 删除）。Cargo package 版本仍为 `gui-poc 0.1.0`
（未发布正式版本号），本条记录的是工程结构与功能面对齐的里程碑。

### 架构（融合后）

- 窗口外壳：Rust + winit（无边框圆角窗口、边缘缩放、DPI 感知、单消息循环）
- UI 渲染：wgpu（Vulkan）+ cosmic-text + Taffy，CSS 规则表编译成盒模型自绘（`src/vline/`）
- JS 运行时：rquickjs 承载 Vue 3 组件树（`*-entry.js` → 已提交的 `*-bundle.cjs`）
- 编辑内核：Monarch 语法移植（`src/edit/monarch/`，16 语言）+ 自研 doc/find/diff/大文件切片
- 桥协议：`src/appshell.rs` 白名单分发 ↔ `ui/src/bridge/protocol/` 镜像（前端仅保留协议镜像、
  插件资源与 vendored 编辑资源，不再是运行主体）
- 工程布局：`gui/src`→`src/`、`gui/tools`→`tools/`、`gui/assets`→`assets/`；构建缓存建议外置
  （`CARGO_TARGET_DIR`），`tools/*.ps1` 已按该变量解析产物路径

### 会议纪要（原生面补齐）

- **A.23 设置与参会人档案**：`meetingSettingsGet/Set`、`meetingProfilesGet/ProfileSave/ProfileDelete`
  五条落地——沿用 `settings.json` 的 `editor.meeting` / `editor.meetingProfiles` /
  `editor.meetingStorageHistory` 子树，白名单清洗（长度上限、`asrFormat` 白名单、端口 1..=65535），
  写盘走 `persist_checked`（失败如实回「设置已生效但落盘失败」）
- **A.24 会议存储根迁移**：`meetingStorageMigrate` 落地——源集合 = `<数据根>\meetings` + 历史根
  （按路径键去重、剔除目标自身）；逐源先全校验后动文件（同 id 同内容跳过、同 id 不同内容拒绝覆盖、
  同/嵌套根拒绝）；提交期失败整轮回滚；源侧内容校验通过才删除；非会话文件原样保留；
  进行中会议拒绝迁移。回包 `{ok,retryable,sources[{source,copied,verified,deleted,error}]}`
- **A.25 设置改存储根 ⇒ 自动迁移**（用户语义收口）：A.24 只做到「命令能迁」，但前端唯一的迁移
  发送点（设置弹窗重试按钮）在**首次改路径时渲染条件不成立** ⇒ 迁移实际永不发生。A.25 在宿主补
  触发接线：两个设置写入口（`settingsPut` 全量镜像 + `meetingSettingsSet` 独立配置）都用
  `meeting_root_key()`（`storage_path_key` 归一）做改根判定，命中即 `queue_auto_migrate`，
  `pump_bridge` 在**回包投递完毕后** `flush_auto_migrate` 复用 A.24 的 `meeting_storage_migrate`
  （后台线程 + `Deferred`）——顺序语义与老架构「先 `post_to_ui_local(reply)` 再 spawn」一致，
  否则前端会先收迁移账目再收设置确认。进行中会议 `queue`/`flush` 两处各拒一次（旧根留在
  `meetingStorageHistory`，结束会议后可显式重试）。前端 `MeetingSettingsDialog.finishSave()`
  相应改为「目录一变就进等待态」+ 15s 安全闸；A.23 两条断言「设置变更不创建或迁移会议目录」
  与用户最终语义相反，已改写
- **A.25 复核收缴（独立只读复核后发现并修复的三处并发/数据安全问题，均带 RED→GREEN 实证）**：
  - **无并发门控**（P1）：自动迁移**不经前端**，前端 `storageMigrationBusy` 挡不住「自动 × 自动」
    「自动 × 重试按钮」；两线程同扫一批源根会看到对方搬了一半的目录（间歇「会议目录缺少
    meeting.json」）。新增 `MEETING_MIGRATE_BUSY` + `MigrateBusyGuard` RAII 释放，忙时回
    `ok=false/retryable=true`（源根留历史可重试）
  - **历史改写是整体覆盖**（P1）：`apply_storage_migrate` 原把 `meetingStorageHistory` 直接
    覆盖成本次失败源——两次结果乱序到达时后到的（failed 为空）会把先到的失败源**整片抹掉**，
    而该源下会议可能根本没迁过去。改**并集**语义：只有「本次 `error` 为 null **且**
    `deleted=true`」的源才摘除，未出现在本次结果里的旧源原样保留
  - **被挡下的 pending 静默丢弃**（P2）：`flush_auto_migrate` 先 `take()` 再因活跃会议 `return`，
    pending 直接丢弃且无日志/回包——用户侧「改了路径但什么都没发生」，且前端只在收到迁移结果
    后才渲染重试按钮 ⇒ 无重试入口。改为把 target **放回 pending**，会议结束后的下一次桥活动
    再发起
  - 另修三处**断言目标漂移**：`..._share_authority_and_history`、`..._ui_two_packet_sequence_preserves_authority`、
    `..._history_retains_all_unmigrated_roots` 原用 `replies.last()` 取设置受理回包，A.25 之后
    `bridge_cmds` 尾部会追加迁移回包 ⇒ 实际验的是迁移 `ok`。统一改走 `assert_action_ok(&replies, "settingsSet")`
  - 复核第二轮再补两处口径 + 一处注释：① 顺序契约从「首个设置广播 < 迁移」扩到**全部设置类
    回包**（广播 + `meetingActionResult{action:"settingsSet"}`）都必须先于迁移结果；②
    `..._history_retains_all_unmigrated_roots` 原先只验「结果应用前」的历史中间态，现补
    「结果应用后历史为空」的生产终态断言（19 个空源根迁移干净后被摘除）；③ `fn pump_bridge`
    增三条位置硬约束注释（chrome 早退在派发前 / flush 在 `push_host` 之后 / `deliver_bg` 在 flush 之后）
  - 复核第二轮再收两处（N1 真实缺口 + N3 测试缺口）：**N1** 自动路径被忙位拒绝时那条
    `BridgeOutcome::Reply` 无人投递（派发循环已跑完），若同时 `take` 掉 pending 则这次自动
    迁移彻底静默丢失——`meeting_storage_migrate` 改返回 `(BridgeOutcome, bool)`，`flush_auto_migrate`
    按「是否真的发起」决定放回 pending；**N3** 补 `apply_storage_migrate` 边界断言
    （`deleted` 缺失/字符串/`null` 均不得误判为「已搬干净」、无数据根时干净源仍摘除但不误伤）
- **桥命令面 75/75 = 100%**（`coverage-bridge.py` 实测）；`meetingSummarize`/`meetingTranslateSeg`/
  `meetingRetrySeg` 已接线并如实回「LLM/ASR 未配置」，真实调用面仍是缺口

### 修复

- 迁移回包 `copied` 由数字改为 boolean——前端 `meetingStorageMigrateResult` 校验器要求布尔，
  否则整包被丢弃、UI 永停在「迁移中」（新增桥层线形类型断言锁住）
- **跨卷复制中途失败会在目标侧留半截会议目录**（P1 数据安全）：`MigrateTxn::commit` 的复制分支
  逐文件 `copy`，任一步 `?` 提前返回时已复制的文件不在 `moved` 里，回滚不覆盖 ⇒ 残目录被下一轮
  校验判成「meetingId 内容冲突」，该会议**永久迁不过去**。修复 = 目标目录在动第一个文件前整体
  记账 + 复制失败即 `remove_dir_all` 清残片（`copy_tree` 提炼，注入接缝走 thread_local，生产
  构建无分支）；新增两条用例（中途失败 → 目标无残留且重试成功 / 跨卷正常路径逐字节到达）
- `check-stores.cjs` 的 UI 路径由硬编码绝对路径改为基于 `__dirname` 解析（工作树/融合后布局均可用）
- 五个 Python 工具补 UTF-8 stdout 守卫（GBK 控制台下打印 `✓`/`⚠` 会 `UnicodeEncodeError` 崩溃）
- `coverage-bridge.py` / `coverage-reach.py` 命令提取只取 `=>` 左侧——右侧字面量（如
  `"meetingPause" => self.meeting_ev(..., "pause")` 的 `"pause"`）曾被误计为命令
- `package-app.ps1` 插件源与产物路径适配融合后层级（`..\ui\public\plugins`、`CARGO_TARGET_DIR`）
- 三个窗口脚本（`smoke-app-window.ps1` / `smoke-vline-window.ps1` / `capture-window-content.ps1`）
  的 exe 定位改为 `CARGO_TARGET_DIR` 感知
- `.gitignore` 融合后路径失效两处：`gui/assets/fonts/*.ttf`（应 `assets/fonts/*.ttf`，否则
  17.7MB 下载字体变可提交）、`gui/*.bmp`（应 `/*.bmp`）；另新增块曾把 HEAD 已跟踪的
  运行期必需 bundle（`旧 app 入口 bundle（已退役）` / `旧多入口 app bundle（已退役）` / `旧 chrome 入口 bundle（已退役）`）误列忽略，
  连带 `旧 ui 入口 bundle（已退役）` / `旧 vue 入口 bundle（已退役）` 保持忽略（与旧 `gui/.gitignore` 同口径）
- 工具与源码文档串里残留的 `gui/src`、`gui/tools`、`gui/stubs` 提及统一改根相对
  （仅保留解释「融合前路径」的历史叙述）
- `coverage-reach.py` 老分母**降级态自证**：融合后 `src/bridge.rs` 归档到仓库外，
  首版用 `cmds = sorted(impl)` 兜底 ⇒ 表头「老架构入站命令: 75」实为新架构的数，
  漂移告警因两侧同源恒不触发（工具用自己的数自证自己）。改为显式 `degraded` 记账、
  表头打「不可用（bridge.rs 已归档，未校验）」、老侧比对加 `not degraded` 门控、
  输出末尾标注降级态结论不可当老侧校验；`check-coverage-tools.py` 增**断言 C** 锁住
  这三处（RED 3 条 → GREEN 0 条）。非降级路径已用 `git show HEAD:src/bridge.rs`
  取回后实测 75/75 且无漂移告警
- 同族补齐：`check-ledger-complete.py` 降级态原仅打印「跳过」而 `exit=0`，绿灯易被读成
  「75 条已逐条核对」——现明示「⚠ 本次未做任何台账完整性校验」并给出恢复方法
  （`git show HEAD:src/bridge.rs` 到归档目录后作为第 1 参数传入）；`check-coverage-tools.py`
  断言 C 同步扩到该文件（RED 注入旧文案 → 1 条问题）。已按该方法完成真实核对：75/75
  命令在台账中逐一出现
- `coverage-reach.py` **宣称的恢复路径实际不可执行**（同一失效模式第三处）：降级文案叫
  读者「从 Git HEAD 取回 `src/bridge.rs` 再跑」，但工具只认工作树死路径、无 argv/无 env
  入口——照做只能把归档文件拷回工作树，制造可被误提交的未跟踪文件。改为三级解析
  `_resolve_old_bridge()`（`argv[1]` > `CRABPAD_OLD_BRIDGE` > 工作树缺省，argv 收目录或
  文件）；实测四种入口均 exit=0 且目录/文件/env 三条路径都正确显示老分母 75。断言 C 增
  **C5**（必须有外部指向入口），RED 注入 → 1 条问题
- 断言 C 再增 **C5b**（防形式化绕过）：光有 argv/env 字样不够，源码必须含
  `OLD_BRIDGE = _resolve_old_bridge()`，否则「解析函数写了不接线」也能骗过 C5。
  RED（赋值改名 `OLD_BRIDGE = OLD_BRIDGE_UNUSED`）→ 1 条问题；GREEN → 0 条。
  静态锁上限如实注明：仍可被「赋值后又覆盖」绕过，拦的是最可能的退化形态
- 断言 C 再增 **C6（行为探针，字面锁的逃生口）**：C1–C5c 全是源码字面/结构匹配，
  实测在 `_resolve_old_bridge()` 首行插一句 `return <工作树死路径>` 短路即可让三处
  字面标记全在、**全部断言全绿而入口彻底失效**（已实测复现 2 条问题并修复断言）。
  C6 改为真起子进程：造只含 `src/bridge.rs` 的临时归档目录，分别以 `argv[1]` 与
  `CRABPAD_OLD_BRIDGE` 两种入口 import 该模块，读回 `OLD_BRIDGE` 并断言 `normcase`
  后等于归档内真实文件。RED（首行短路注入）→ **2 条问题**；GREEN → 0 条；耗时
  0.32s（`subprocess.run` 带 60s 超时，环境异常如实上报不静默放行）。
  **教训（同一失效模式第四次，换了个方向）**：这次失效的是「锁」本身——静态断言
  锁的是文本形态，不是行为；只要锁的判据不覆盖「真的能跑」，绕过就只需一行。
  凡静态锁都必须配一个最小行为探针，否则锁只证明「字面还在」。
- 路径解析歧义已实测：归档目录内同时放顶层假 `bridge.rs` 与真 `src/bridge.rs` 时取后者
  （表头 75，未被同名文件劫持）；`region()` 对 `OSError` 返回 `[]`，不存在的路径只降级不崩
- **C6 只锁「解析到哪个文件」，不锁「打印的分母取自哪个文件」（A.27）**：实测在
  `old_commands()` 里写「解析为空就 `return implemented_commands()`」，表头仍打
  「老架构入站命令: 75」（其实是新架构的数）、降级文案消失、**C1–C6 全绿且 exit=0**——
  自证缺陷换了条路径复发。修法 = 断言 C 增 **C7–C12 数据来源行为探针**（真跑工具、
  核对打印数字与退出码）：
  - **C7** 造只含 2 条臂的假归档 ⇒ 打印的老分母必须是 2（否则分母另有来源）；
  - **C8** 归档**存在**但提取不到命令 ⇒ 必须非零退出并说明「存在，但从中提取不到任何
    入站命令」。原实现只要 `cmds` 为空就打印「跳过：文件已归档」并 `exit=0`——把最该
    报错的「解析口径失效」说成了仓库事实；
  - **C9** 归档内 `src/bridge.rs` 是假文件、顶层 `bridge.rs` 是真的 ⇒ 必须选中能解析的
    那份（原候选只按 `os.path.exists` 取首个 → 拿到假文件 → 误报「找不到」并降级放行）；
  - **C10** 文件确实缺失 ⇒ 仍须降级 `exit=0` 且标注「不可用（未校验）」；
  - **C11** 归档是**非 UTF-8 二进制** ⇒ 必须走 broken 分支的非零退出并给出归因，不能抛
    `UnicodeDecodeError` traceback（`region()` 曾严格解码：退出码对但归因信息全丢，现场看起来
    像工具自己坏了）。修法 = 该处改 `errors="replace"` 并容 `(OSError, ValueError)`。
  六个变异体分别被 2/3/1/2/1/3 条断言抓住，还原后 0 条。`coverage-reach.py` 同步把
  「老分母为空」拆成 `degraded`（文件不存在）与 `broken`（存在但解析失败，`return 1`）
  两态，`_resolve_old_bridge()` 候选改为「优先取含 `fn parse_inbound` 的那份」；
  - **C12**（自查追加的第三处）：**显式**指定路径（argv/env）但该路径不可用 ⇒ 必须非零
    退出且不得套用「已归档到仓库外」那句仓库事实。旧实现实测 `python tools/coverage-reach.py
    D:\no\such\archive` ⇒ **exit=0** + 「跳过：找不到老架构权威面 …（融合后已归档到仓库外…）」
    ——一次误配置看起来像一次正常降级。修法 = `_explicit_old_bridge_requested()` + 第三态
    `typo = not cmds and not exists and explicit`，`degraded` 加 `and not explicit`。
    断言 C 增 **C1b**（三态字面）与 **C12**（argv/env 双入口真跑，核退出码 + 禁降级文案），
    并把 C10 改为「不带 argv」跑真降级。RED（`typo = False` 退回两态）→ **3 条问题**
- **C13 同族工具同一失效模式（A.27 自查第四处）**：`check-ledger-complete.py` 也是「显式给
  路径」的工具且**没有**三态区分——实测 `python tools/check-ledger-complete.py D:\no\such\dir`
  ⇒ **exit=0** + 「跳过：找不到旧宿主 src/bridge.rs（D:\no\such\dir\src\bridge.rs）；融合后
  该文件已归档到仓库外…」；显式给的归档存在但解析不出 `enum Inbound` 时同样降级
  exit=0——与 C12 是同一缺陷的两个实例。修法 = `EXPLICIT_ROOT` 记账 + 三态分支（degraded exit=0
  并明示「本次未做任何台账完整性校验」 / broken 非零 / typo 非零），`enum_variants()`
  与台账读取同 coverage-reach 改 `errors="replace"`（归档指向二进制不得抛解释器栈）。
  断言 C 增 **C13** 真跑三态（degraded / typo / broken），RED（`if EXPLICIT_ROOT:` 改 `if False:`）
  → **1 条问题**；七个变异体累计被 2/3/1/2/1/3/1 条断言抓住，还原后 0 条。
  A.28 追加第九/第十个变异体（`region()` 不记录读失败原因 / ledger-complete 回退成
  `open` 直接抛），分别被 C15 / C14 抓住 1 条。
  **教训**：修了一处同族缺陷，必须把同族其余成员一起收。
- **C14/C15「文件在」不等于「读得出来」（A.28，同一失效模式第六次）**：归档里
  `src/bridge.rs` 是**目录**时 `os.path.exists()` 仍返回 True，`open()` 抛
  `PermissionError: [Errno 13] Permission denied`（Windows）——`check-ledger-complete.py`
  整工具崩栈退出 1、`coverage-reach.py` 则经 `region()` 的 `except` 静默吞掉、只在归因段说
  「提取口径失效」。退出码恰好都是非零，所以既有「非零退出」断言抓不住；问题在于**归因指错方向**
  （把「你给的是个目录」说成「top_arm_names 提取口径坏了」）。
  修法 = `check-ledger-complete.py` 增 `READ_ERROR` 全局 + `except OSError` 记账；
  `coverage-reach.py` 增 `READ_ERRORS` dict（键=路径）+ `region()` 记账，broken 分支按
  `READ_ERRORS.get(OLD_BRIDGE)` 先打印「读取失败：<原因>」。断言 C 增
  **C14**（ledger-complete 目录输入：禁 traceback / 须非零 / 须含「读取失败」）与
  **C15**（coverage-reach 同上，且「读得到但没有命令臂」时**不得**出现「读取失败」——
  两因不可折叠）。RED（`region()` 不记录原因）→ **1 条（C15）**；RED（ledger-complete
  回退 `except ValueError`）→ **1 条（C14）**；还原后 SHA256 与备份一致、exit=0。
  **教训**：`exists()` 只回答「这个名字有没有东西」，不回答「它是不是可读的文件句柄」；
  「退出码对」与「归因对」是两件事。
- `.gitignore` 补 `__pycache__/` + `*.pyc`（Python 工具被 import 后落地的字节码缓存属本地产物）

### 原生渲染基础盘 M2（主题 / 字体 / 字号接线，2026-10-21）

- **主题**：`settings.editor.theme`（`light`/`green`/`dark`）→ chrome 样式层与编辑器 token
  同源解析；`Theme::light()/green()/from_setting()` 落地；已开标签即时换肤。
  新增 `theme-light`/`theme-green`/`theme-dark` 三帧，同时断言 titlebar、statusbar 与
  编辑器行号栏底色（防止 chrome 与编辑区割裂）。
- **字号/行距/界面字号**：`Scale` 由设置派生（字号 8–40、行距 1.0–3.0、界面字号 9–24，
  非法回退 14/1.5/13）；`settings_put` → `apply_render_settings` 单点应用并重绘。
  新增 `fontsize-20` 帧：`fs=40 lh=60 dpi=2`，行号字形顶距 60 像素实证。
- **字体族**：`Style.font_family`（回退列表）+ 继承 + 绘制/测量双端同族；
  `fontFamily → cjkFontFamily → monospace`。修复根因：原生根节点 CSS key 的 tag 为 `"ROOT"`
  导致 `body` 规则永不命中（字号/字体继承断链），现映射为 `"body"` 并保留 `:root`/主题属性。
- `--shot-app-full` 由十一帧扩至 **十五帧**；单测 349 → **369**。

### 原生渲染基础盘 M1 → M3.2（布局 / 状态注入 / select，2026-10-21）

- **M1 布局引擎（A3.1–A3.3 + A.4）**：`Style` 补 display/position/inset/z-index/overflow/
  flex-wrap/border 简写/box-shadow/white-space/text-overflow；缺省 display 由 `Flex` 改 **`Block`**
  （CSS 语义，塌陷根因）+ `display:none` 子树过滤；渲染层 scissor 裁剪 + CSS box-shadow 绘制；
  CSS 规则表切**权威层**（`apply_path` 覆盖 `sheet.rs`，逃生门 `CRABPAD_CSS_LAYER=0`/
  `CRABPAD_CSS_AUTHORITY=0`）；`calc/clamp/min/max` + `vw/vh/%` 按逻辑视口定值。
  规则生效率 **655/656 = 99.8%**；设置/查找**几何断言**入帧。执行记录 §6.2/§6.3。
- **M3.1 hover/focus 状态注入**：`:hover`（悬停链）/`:focus`/`:focus-within`/`:disabled` 以注入
  标记进 `Key.attrs` 参与匹配，`:not(...)` 参数在编译器保留（tbl 673 条、13 处 `:not`）；
  新增 `hit_test_deep`（非 clickable 控件与 hover 命中）；AppShell 维护
  mouse_inside/hover/focus/overlay_layout。执行记录 §6.4。
- **M3.2 select 展开与选中**：`<select>` 改单行控件（`__selectedLabel` 绘制 / `__selectMaxLabel`
  量宽，option 子树不进布局）+ 新建 `Overlay::Picker` 下拉接层（几何按 dpi、底部空间不足向上翻）+
  真实点击回写（`act('picker.pick')` → JS `selectPick` → 合成 `change` → `v-model`）；
  新增 `pick-frame`/`pick`/`pick-applied` 三帧，帧序列 **十五 → 十八**。执行记录 §6.5、台账 A.33。
- **收缴的跨模块缺陷**：overlay 挂载根 `OVL` 被 `body{background}` 盖成不透明全屏板（只摘底色）；
  `scale` 必须置于 props 顶层否则静默退化成 1（行高/字号减半）；**布局测量与绘制不同源**
  （measure 闭包漏 `font-family`，rect 按窄给、paint 按宽折行、第二行被单行高裁掉 = 选项/hint/
  标题栏尾部消失），修复 = `paint::attrs_of` 提 `pub(crate)` 并加回归锁。

### 验证基线

（以下为 M3.2 收口后 2026-10-21 复测；M2 收口时为 369 单测 / 十五帧）

- `cargo test --offline --release --lib`：**392 passed / 0 failed / 1 ignored**
- `--shot-app-full`：十八帧 `fails=0`（2160×1440；含三主题 + 字号 + settings/find 几何断言 +
  `pick`/`pick-applied` 下拉选中），终态行 `PASS(App 骨架十八帧含主题/字号/下拉)`
- `node tools/check-{bridge,chrome,app,kernel,stores,ui}.cjs` 全 PASS（各自打出终态行）；
  `node --test "tools/tests/*.test.cjs"` 9/9 pass
- `python tools/{coverage-bridge,coverage-reach,check-ledger-complete,check-coverage-tools}.py` 与
  `python tools/vue-nativec/coverage-sheet.py` 全部 exit 0（`check-coverage-tools.py` 三断言全过）
- `tools/package-app.ps1`：31.9 MB 目录 + zip（M3.1 期实测；M3.2 未涉打包资产，本轮未重跑）

### 真机保修真改与打包（2026-10-21，热修批次 P0 + §6）

设计规格已随 2026-11-19 文档整理删除，相关要点并入 `docs/build-release/design.md`（git 历史可查）。
（用户四点真机反馈驱动：exe 入口 / 黑底 / 弹窗接层与卡顿 / 版面错位）。

- **默认亮色**：呈现层缺省主题由 dark 改 light，与在产版本一致；`app-base` 取证帧亮色像素断言在场。
- **接层改造**：菜单/弹窗按「dialog scale + 锚点坐标契约」合成在**最前端**，六菜单接真实模型
  （`chrome_frame_tree` / `subtree_first_with_class`）；`CRABPAD_FORCE_DPI=1.25/1.5/2` 三档
  各 24 帧全 PASS（锚点 ±2px、面板宽与 dialog 尺寸随 dpi 线性）。
- **帧调度（卡顿底座）**：`FrameScheduler` 脏标记 + `RedrawRequested` 空转闸 + blink 线程门控
  （需「窗口前台 + 编辑区焦点」）+ 移动合并。实测零输入 30s `composed=1`（旧实现 ≈300 帧），
  光标在场 2.0 帧/秒（旧实现恒 10 帧/秒）。仪表为两个环境变量门控探针
  （`CRABPAD_DIAG_FRAMES` / `CRABPAD_DIAG_BLINK`），未设置时行为与主干完全一致。
- **打包与运行入口**：`crabpad.exe` 零参启动 == `--app-full`（真实整壳，`run.bat` 从包里删除）；
  bundle 解析序新增第 0 候选 `CRABPAD_BUNDLE_DIR`；资产对账在**建窗之前**完成
  （错位资产不再先给用户一个空白窗）。
- **资产对账（§6.3）**：`assets.manifest.json`（每文件 sha256 + size + 整包 buildId）由
  `tools/package-app.ps1` 生成；exe 侧纯 Rust `crates/crabpad-runtime/src/sha256.rs`（FIPS 180-4，**零新增依赖**）+
  `crates/crabpad-runtime/src/asset_manifest.rs` 校验，不符走一次性 MessageBoxW 可读错误并 exit 2，**不静默加载**；
  清单缺席 = 源码树/开发布局，跳过校验。
- **一键编译管线**：`tools/build-all.ps1 [-Installer] [-Test] [-SkipUi|-SkipStyles|-SkipPackage]`
  固化「bundle → CSS 规则表 → cargo release → 组包 → ISCC」五步，任一步非零即中止；
  `tools/build-ui.cjs` 产 buildId（git 短 sha + UTC 时间戳）并写进 bundle 首部与 `build-id.txt`。
- **安装器**：`tools/crabpad-vline.iss` + `tools/build-installer-vline.ps1` →
  `CrabPad-VLine-Setup-0.1.0.exe`（13.7 MB，独立 AppId/AppName/DefaultDirName，与老版并排共存）。
- **数据根改判（用户拍板）**：安装版（无 marker）落 **`%APPDATA%\CrabPadVline`**，不再与老架构
  共用 `%APPDATA%\CrabPad`——两边用同一组文件名 `settings.json` / `session.json`，同源会让
  预览版覆盖用户在用老版的设置与会话快照。
- 验收：单测 **412 passed / 0 failed**（+sha256 3、+资产对账 6）；`cargo check` 0 warning；
  `target/pkg-smoke.ps1` 七档真机进程 **11 断言全绿**（含篡改被拦 + exit=2 + 数据根 sha256 前后不变）。

### 工具整合：探针折入闸门 + 窗口取证四合一（2026-10-22）

用户指令「分析 tools 下的工具，删除没用的，整合同类的」。先逐个跑一遍拿证据，再动手——
`tools/` 下**没有一个是死代码**，但有三处「同族多副本」和一处「真孤儿」。

- **`tools/probe-app.cjs` 删除**（唯一真孤儿）：全仓库零引用，且判据严格弱于
  `check-app.cjs`（后者是前者的超集）。
- **`probe-chrome.cjs` / `probe-stores.cjs` 的依赖面 survey 折进 `check-chrome.cjs` /
  `check-stores.cjs`**，两个探针删除。折入而非保留的理由：这两个探针的全部产出就是
  「组件用了哪些浏览器 API / store 用了哪些编辑器 API」的计数，而这两句话正是
  仓库根 `editor-shim.js` 头注释里「设计判据（实测，非推测）」的**出处**——
  探针不被任何闸门调用，出处就会随一次清理蒸发（同 `sha256-const.mjs` 那条血训）。
  折入方式：只打印、不进 `failures`、退出码不变（survey 是账目不是判据）；路径改按
  仓库相对取（探针曾写死 `D:/cache/...`，仓库一挪就静默扫到别的树）。
  已核对折入前后计数逐项相同（`setValue x11 / createModel x3 / 编辑器全局 API x14 /
  pushEditOperations x4`），两个 check 仍 `exit 0`。`editor-shim.js` 两处引用改指
  `check-*.cjs` 的 survey 段。
- **`probe-find.cjs` / `probe-settings.cjs` / `probe-workspace.cjs` 保留**：R2/R3/R4
  三批的证据链，被台账与 R3 调查文档点名引用，且**没有**对应的 `check-*` 成员可折。
- **四个窗口脚本 → 两个 + 一份共享底盘**：
  `smoke-app-window.ps1` + `smoke-vline-window.ps1` → **`tools/smoke-window.ps1`**
  （`-Suite app-full|app|vline|all`，`all` 一次跑六例）；
  `capture-window-content.ps1` + `probe-window-style.ps1` → **`tools/probe-window.ps1`**
  （`-What styles|content|both`）；两者的 user32 声明、按 PID 找窗、exe 定位统一进
  **`tools/winprobe-lib.ps1`**。合并的触发点不是「文件多」而是**同一个坑有四个副本且
  两样判据**：两条 smoke 用 `$p.MainWindowHandle` 找窗，而 `probe-window-style.ps1`
  自己的头注释就写着它「只给一个句柄、曾据此误判无边框不生效」——改对一侧、另一侧照旧。
  逐档对过：`-Suite all` 六例 PASS 且比原件多打 window/client 几何与类名；
  `-What styles` 与原 `probe-window-style.ps1` 输出同构（4 个顶层窗、样式位、
  无边框判定 `True`），且对 `--vline-ui about` 正确判 `False`（那批演示窗带系统标题栏，
  边框差 36px）——判据有区分度，不是恒真。
- 顺手修三处（都是合并时实测撞到的）：① `PostMessage` 的 P/Invoke 未标
  `SetLastError` 却读 `GetLastWin32Error()`（读到的是垃圾值）；② `-Mode` 原设计成
  `string[]`，但 `pwsh -File` 不做表达式求值，`-Mode '--vline-ui','about'` 会并成一个
  token 交给 exe ⇒ 退回缺省 demo 窗而**标题仍含 CrabPad**，光看「有没有窗」查不出来；
  改为一整串按空格拆并把 `argv=[..] [..]` 打出来；③ 取像 `Save` 的父目录不存在时
  GDI+ 抛 `directory does not exist`，而 ⓪ 步每次编译清空 `target/` ⇒ 「先构建再取证」
  必然踩到，改为建目录。
- **PrintWindow 档的能力边界写进脚本头注释**（实测，不是推测）：同一 exe 连跑两次的
  两张实拍，采样差异 **90.4%**、maxChannelDelta=216，其中一张几乎空白、另两张各带一个
  「没人点过」的浮层，三张顶部都有一条**不存在的**系统标题栏。故 content 档只能证明
  「窗口在不在画」，UI 保真判据一律走 `--shot*`（宿主内存采样）或 BitBlt 桌面真值——
  与热修第四批那条血训同源，此前只写在文档里、工具自己不说。

### 闸门收口一条命令 + 截图档指针独占（2026-10-23）

用户拍板「写 `tools/verify.cjs` 一条命令（推荐）……并在 `tools/build-all.ps1` 加一个 `-Checks`
步，让 AGENTS.md 里那串记忆化基线变成一条命令」。同批收口 `menu_sub` 的偶发塌红。

- **新增 `tools/verify.cjs`（15 项一条命令）**：6 个 `check-*.cjs` + 5 个 Python 工具 +
  `node --test tools/tests/*.test.cjs` + 三套 `--shot*`，逐条打印 `PASS/FAIL` 与退出码/帧数/
  verdict 真值，失败项附原始红行，任一红即 `exit 1`。`TEMP`/`TMP` 钉到仓库内 `.tmp`
  （**不是** `target/`——那个每次编译前被 ⓪ 步清空），否则新构建的 exe 在沙箱里写不出图。
- **退出码不对称是这条命令唯一不显然的地方**：`--shot-ui` 失败 `std::process::exit(1)`，
  而 `--shot-app-full`（打完终态行走 `el.exit()`）与 `--shot-vline`（在 join 回来的线程里
  `return`）**失败也退 0**。结论只在 stdout 的 verdict 行里 ⇒ 闸门一律按「exit=0 **且**
  verdict 为真」双闸收口；只改 Rust 的退出码解决不了「打印与判据分家」，口径写在闸门这一边。
  缺 release 二进制时三条截图档**照记 FAIL**（缺件不能是静默绿），并提示先跑 `build-all.ps1`。
- **`tools/build-all.ps1` 加 `-Checks`**，位置在 **Rust release 之后、组包之前**：闸门红了就别
  组包——30+ MB 的红产物会以「上一代目录包」的形态活到下一轮，正是 ⓪ 步清空要防的那类骗人
  留底。步骤号随之重排（③ release → ④ checks → ⑤ 组包 → ⑥ 安装器），头注释同步。
- **闸门自己的判据必须有区分力**（AGENTS A.26b「静态锁必须配行为探针」同一口径）：新增
  `tools/tests/verify-gates.test.cjs` 用**真实红/绿日志**直接喂三个 gate 函数——`menu_sub`
  塌红那一轮的原样输出为 RED、`fails=0 帧=32` 为 GREEN，另加「终态行缺失」「verdict 少一行」
  「场景表 failed 非空」三类。变异验证：删掉 `gateShotAppFull` 里「终态行 + fails==0」这条
  子句，第 3 个用例立刻红（`# pass 5 # fail 1`），复原后 `# pass 5 / # fail 0`。
- **`menu_sub` 偶发塌红的根因是 OS 光标，不是渲染**：`--shot-app-full` 第 24 帧实测 7/24 轮
  塌（此前 3/7）。归因行显示整个父下拉缺席；临时 setup 探针证明**塌点与绿色轮的状态逐字相同**，
  于是范围收到 assert 之前的事件臂——出图窗口是**真的桌面窗口**，人手工把鼠标掠过 chrome 会经
  `CursorMoved`/`CursorEntered`/`CursorLeft` 改 `mouse`/`mouse_inside` → `refresh_hover` →
  向 Vue 派发 mouseleave 链 → 「`<nav>` 移出立即收起」把 harness 刚点开的下拉收掉。
  修复 = **截图档独占指针**：这三条臂在 `self.shot.is_some()` 时 no-op，与同一档里关掉 blink
  线程（6100）、`load_sync_all` 关图像装载（6118）是同一口径——**凡是异步或外部事件能改视觉
  状态的通道，出图窗口要么关掉、要么由 harness 驱动**，否则闸门测的是「这段时间里谁碰了鼠标」。
  修后连续 24 轮全绿；临时探针按约定清理，未进主干。
- **`menu_sub` 判据拆条**：原先四条（host 在场 / 二级菜单几何贴边 / 悬停归属 / 父下拉含「新建」）
  串成一条 `&&`，红了只答「塌了」。现在 `menu_sub PASS=<bool>` 无条件打印，塌时另打
  `menu_sub 归因 host=… submenu=… sub_x=… dd_right=… 贴边=… 悬停归属=… hover=… 父下拉含新建=…`，
  verify 闸门把「归因」行一并算进红行。
- **终态行不再写死帧数**：`PASS(App 骨架十八帧含主题/字号/下拉)` → `PASS(app-full 帧表全绿)`。
  帧表实际已长到 32，那句串里的数字早就对不上而**数错了没人会发现**；条数由闸门自己数，
  判据只认 `fails=0`。
- **一次观测、未复现的外部改窗**：某轮 25 fails、surface 报 314x50 而布局仍按 2160x1440 算，
  60 轮里只出现这一次且无法复现 ⇒ **不臆断归因**，改为在截图档的 `WindowEvent::Resized` 分支
  自曝 `shot-app: RESIZED 外部改窗 WxH（当前面 WxH）`，复发即可归属。
- **折入段落的回归收缴**（第十三批遗留）：survey 折进 `check-stores.cjs` 后直调
  `fs.readFileSync`，而 `tools/tests/check-stores-completion.test.cjs` 的 VM 夹具**按设计**给
  `fs: {}` ⇒ `预检异常: TypeError` + `exit 1`，`node --test` 两项红。改为 try/catch +
  如实打印「未统计（读 documents.ts 失败）——不含结论，勿当『无依赖』引用」。教训：
  闸门里「只打印、不进 `failures`」的段落不得有任何路径能改终态与退出码。
- **基线（本批收口，`tools\build-all.ps1 -Checks` 一条命令从零跑完）**：
  `cargo test --offline --release --lib` **468 passed / 0 failed / 1 ignored**；
  `node tools/verify.cjs` 对**本轮新建的二进制** **15 项 / 失败 0**（app-full `帧=32 fails=0`、
  vline `verdict=2/2`、ui `ALL PASS`）；全量一轮用时 ⓪7.0 / ①1.8 / ②0.3 / ③114.9 /
  ④23.6 / ⑤5.5 s ≈ **153 s**；包 `target/dist-app/crabpad-vline` **36.7 MB** + zip 19.6 MB，
  包内 `crabpad.exe` 与 `target/release/gui-poc.exe` 逐字节相同
  （exe MD5 `dc6243d3197a137ab7aabbf5b11b3053`，zip MD5 `fbdbf5e281562e09261471a1bcdcf07b`）。

### 目录归位与工具同源（2026-10-23，第十五批 A–E）

用户诉求原文：「分析根目录下的 js 文件，删除没用的，合并功能类似的；stubs 文件夹中的 vue 文件
不应在 ui 目录下吗？我理解应该是只有两类，一类是前台、一类是后台 rust；其他的 py ps1 等文件
我希望优化为 rust 代码；单元测试我希望单独存档」。四项拍板范围：证据归档（非把 `#[test]` 搬出
源码）、桶 A 纯计算工具全量 Rust 化 + `check-*.cjs` 改宿主档、`stubs/` 删目录改注释、
根 JS 收成一档（`dom-ops` 并入 + `ops-core` 抽取）。**编排类 `.ps1`（桶 B）与 Win32/GDI
取证探针（桶 C）本轮不做**，需用户决策。

- **A｜`stubs/` 目录删除**：`stubs/EditorHost.vue` / `stubs/PreviewPane.vue` 是第十一批前后
  计划的「打包态替身」，**从未进过任何 bundle**（`旧多入口 app bundle（已退役）` 里 8 条 import 全部指向
  主工作树真实组件）。留着它们会让人以为「打包的是桩、所以界面缺功能是设计使然」——本轮取证
  的直接产物是把这条错误认知从 AGENTS/README/CHANGELOG 三处文档里拔掉；真实缺口（`paste` 未合成 /
  无 `FileReader` / `IntersectionObserver` 桩 / `v-html` 通道未实现）原样保留在「已知缺口」。
- **B｜根 JS 三档合一**：`dom-ops.js` 并入 `renderer-ops.js`（两者的调用方一直是同一批
  `*-entry.js`，分开只是历史偶然），公共原语抽到新的 `ops-core.js`（`OP_SEP`/`FIELD_SEP`
  与 op 编解码）。**三条有意的行为变化**（不是重构副产物）：`ui`/`chrome`/`app` 三档的 `tap`
  现在都带 `target = element`（对齐热修 §13「单事件 + 带坐标」）；`ui-entry` 补 focus→`q` op
  通道；四份化石 entry 补 `setScopeId` / `cloneNode` / `insertStaticContent`（缺一个就是
  静默不渲染，而不是报错）。
- **C｜8 个纯计算工具进 `src/tools/`**（原 `tools/*.py` × 4、`tools/vue-nativec/*` × 4、
  `prepare-fonts.ps1`、`sha256-const.mjs`），控制台壳 `crates/crabpad-check/src/bin/crabpad-check.rs`；逻辑留在
  `gui_poc::tools` 因此被 `cargo test --lib` 直接覆盖（原 py/mjs 自带零测试，靠外部脚本起子进程代跑）。
  **验收口径 = 与旧工具产物 `cmp` 逐字节相同**：`native-styles.tbl` 707 条规则与 node 版只差
  第一行 provenance 注释。搬 `sha256-const` 时顺手把「打印常量表由人贴进 Rust」升级成
  「推导 + 与 `crates/crabpad-runtime/src/sha256.rs` 编译期常量对账，不等即非零退出」——原形态里「贴错一位」只会让
  校验恒失败且没有任何闸门会发现。
- **D｜装载预检五档从 Node V8 搬进产品真正跑的 QuickJS**（`src/tools/check.rs`，
  `crabpad-check check-{bridge,app,chrome,kernel,stores}`）：同一个 rquickjs、同一份
  `VlineHost` 装载代码 ⇒ 「预检绿、真机红」的环境差消失。`check-ui.cjs` **删除**而非搬迁——
  它的四条场景判据已被 `--shot-ui` 场景表逐条覆盖且更强（带像素对账）。逐条判据对账见
  归档 `batch15-context/criteria-diff.txt`（五面 15→16 / 17→14 / 19→14 / 6→13 / 20→22，
  每条「旧有新无」写明去向）。
- **E｜测试证据按批次归档**：`verify.cjs` 现在把每档**原始 stdout+stderr** 写
  `target/verify/logs/<序号>-<闸门名>.txt`、结论汇总写 `target/verify/verdict.txt`，开跑前先清空
  `logs/`（否则改了名的上一轮日志会与新一轮凑成假配平）；新增 `crabpad-check archive-evidence <批次>`
  把整棵 `target/verify` + 打包对账（含「打包 exe 与被测二进制是否逐字节相同」）搬到
  `.tmp/test-evidence/<批次>/`（2026-11-19 起改落该 Git 忽略目录）并自列 `checksums.txt`。**为什么必须搬**：`build-all.ps1` 的 ⓪ 步
  每次编译前清空 `target/`（第十二批定的规矩），不搬则「本轮 32 帧 fails=0」只剩一句口头结论。
  四条 fail-closed 判据全部在写入**之前**拒绝：缺结论表 / 日志数 ≠ 闸门行数 / 打包三件套不齐 /
  批次目录已存在且非空。
- **三类假绿（本批收缴）**：
  ① 探针读数判据 `!s.starts_with("ERR")` 放过两种「缺件」线形——`js()` 的求值失败串以
    `EVAL_ERR` 开头、`probeStore` 对不存在的键返回 `'null'`，于是「store 可访问」在探针整个
    缺席时仍然绿。改成按判据真正要的形状收口（`probe_count` / `probe_string` / `theme_valid`），
    由单测 `probe_readings_reject_the_missing_seam_line_shapes` 锁住；同时把两条编造的 FAIL
    detail（`typeof=…` / `len=…`）换成探针原样读数——归因行不能写没测的东西。
  ② `archive-evidence` 第一次真跑就红：我把 zip 当目录**内**文件找，真实落点是
    `target/dist-app/crabpad-vline.zip`（与 `crabpad-vline/` **同级**）。修正的同时暴露更贵的
    一类：测试 fixture 把 zip 摆在了同一个错位置，于是「缺 zip 必须拒」那条断言对着一个
    从不存在的路径空过——fixture 与实现共谋的错，单测永远抓不住。现在三件套逐个缺一次，
    且断言「拒绝时必须还没有写出批次目录」。
  ③ 沙箱里旧的宿主样式生成工具（已退役，今由 SDK `crabpad-stylec --compile-ui` 取代）写旧 SDK runtime 的 `native-styles.tbl` 被拒（os error 5），
    `build-all.ps1` 的 ②b 步红而**产物仍是上一代**：这类「工具写不进自己的产物目录」必须用
    scratch-root 复算 + `cmp` 证明在场版本仍是当前 CSS 的编译产物，而不是靠 `-SkipStyles` 跳过。
    同一条写过滤也挡住 `archive-evidence` 写 `docs/`（90 个目标文件逐个「拒绝访问」+ exit=1，
    **拒绝是正确行为**）；跑法是临时根 + 目录 junction + `--root`，见 AGENTS 与 §26.7。
- **依赖与许可**：零新增 crate 依赖（`src/tools/*` 只用已有的 `regex`/`serde`/`serde_json` 与
  自研 `sha256`）。`python tools/check-coverage-tools.py` 暂留（它要在 crate 之外真起 release
  工具壳做行为探针，`cargo test --lib` 无法依赖自己尚未构建的兄弟 bin），已是 `tools/` 下唯一 `.py`。
- **基线（本批收口，一条命令从零跑完）**：`cargo test --offline --release --lib`
  **532 passed / 0 failed / 1 ignored**（468 → 532 全部来自本批新增的 `src/tools/` 六模块
  64 条单测：`css` 17 / `coverage` 11 / `check` 9 / `evidence` 9 / `styles` 8 / `assets` 6 /
  `mod` 4）；
  `node tools/verify.cjs` 对**本轮新建的二进制** **14 项 / 失败 0**（app-full `帧=32 fails=0`、
  vline `verdict=2/2`、ui `ALL PASS`）；`node --test "tools/tests/*.test.cjs"` 7/7；
  `tools/smoke-window.ps1 -Suite all -WaitSec 12` 六例 PASS（杀软在场时新 GUI exe 冷启动实测
  21.7s，等待秒数取小了会把「还没建窗」读成「建窗失败」）；
  包 `target/dist-app/crabpad-vline` 38,402,933 B（36.6 MiB）+ zip 19,589,039 B（18.7 MiB），
  清单 buildId `10f6a72+2026-10-23T02-37-47-945Z`、25 项资产；包内 `crabpad.exe` 与
  `target/release/gui-poc.exe` 逐字节相同（exe MD5 `cf1f9c55ea325af16e361cd274320403` /
  SHA-256 `cfe3b7c7743ba06e7df3831981df258e39b57f41c8de6690c3a76c68ee903dea`，
  zip MD5 `9ca4282666b7b09710bc15f022f586cd` / SHA-256 `23bc87012b346c4822210e2172a4d7cc6ea7c6ef49984b18ccda92b1e9a13a66`）；
  证据归档已随 2026-11-19 文档整理清理（结论表 + 14 份日志 + 单测/活窗日志 +
  三套截图 + `batch15-context/` + `package.txt` + `checksums.txt` 89 条，复制后
  逐文件复核无一条不符）。执行记录：设计规格 §26；台账 A.35。

### 已知缺口（本轮不做，用户明示）

- 宿主原生大文件窗口入口（`fileLarge` 已发出，前端窗口 UI 仍为桩）
- 两个编辑器/DOM 深耦合组件 `EditorHost` / `PreviewPane`：**真实组件已随 app-full 打包**
  （2026-10-23 取证：曾计划的 `stubs/` 桩从未进 bundle，桩目录与打包插件已删），但其依赖的
  事件与 API 面在假 DOM 上未覆盖——宿主不合成 `paste`、无 `FileReader` /
  `IntersectionObserver` 桩、`v-html` 的 HTML 通道未实现 ⇒ 粘贴图片与前端预览仍不可用
- 插件系统执行形态（第三方 `main.js` 的 `CrabPadPlugin.activate(ctx)` 不在原生侧执行）

## [1.0.0] - 2026-09-02

首个正式发布版本。CrabPad 为 **Rust 薄宿主 + WebHost Evergreen + 编辑器** 的轻量文本编辑器（Windows 优先、单文件 exe）。

> **档案说明**：本节及其下各节记录的是**已冻结的旧 WebView2 宿主**（`WebHost COM + 编辑器全量前端`）
> 1.0.0 的形态，源码已退出主干，仅存 Git 历史与仓库外快照。阅读时按历史背景理解。

### 架构

- Rust 窗口壳：无边框圆角窗口、边缘缩放、DPI 感知、单消息循环
- WebHost Evergreen（系统 Runtime，不随包分发 Chromium），手写 COM FFI 集成（零封装 crate）
- 前端：Vue 3 + Vite + TypeScript + Pinia（`ui/`）
- 编辑内核：编辑器（vendored 静态资源）；Markdown 预览：marked.js + DOMPurify（vendored）
- 桥协议：postMessage JSON 白名单分发（`src/bridge.rs` ↔ `ui/src/bridge/protocol.ts` 镜像）
- 前端资源内嵌：build.rs 升序字节表 + 二分查找，单文件 release 链路端到端

### 编辑

- 多标签页：新建/关闭/切换、脏标记圆点、标签类型图标（Lucide SVG）
- 编码自动检测与写回：UTF-8 / GBK / UTF-16LE / UTF-16BE（BOM 优先 → chardetng 启发式）
- 格式识别与语法高亮：JSON / JSONC / Markdown / SQL / XML / YAML / INI / Shell / 脚本 / 主流编程语言
- 大文件模式：超阈值只读窗口、切片编辑（偏移写回）、流式全文查找、滚动驱动自动换窗
- 列模式（columnSelection，Alt+Shift+Insert）+ Alt+滚轮纵向列选择；自动换行开关
- 同文件分屏对照（双视图）、彩虹括号、内容嗅探（无扩展名标签自动判定语言）

### 行操作与编辑增强（IDEA 键位）

- 注释：行注释 / 块注释（Ctrl+/、Ctrl+Shift+/）
- 大小写：大写 / 小写 / 标题（Ctrl+Shift+U/L/T）
- 行变换：排序（数字感知）/ 去重 / 删空行 / 行转置（Alt+Shift+S/D/R/E/T）
- 复制 / 删除 / 上下移动行（Ctrl+D / Ctrl+Y / Alt+Shift+↑↓）
- 编辑器右键菜单接管（JSON 压缩 / escape / unescape + 格式化，随界面语言）

### 格式化（经桥调 lang.rs）

- JSON：格式化 / 压缩 / escape / unescape（serde 快路径 + JSONC 容错）
- SQL：CASE WHEN 缩进、子查询跟随式、多字符运算符修正
- Markdown：格式化
- XML：格式化

### 查找与替换

- 单文件查找/替换：区分大小写、正则、命中全量高亮、失败反馈
- 多条件查找面板：包含/开头/结尾/整词 × 并且/或者/排除（汉字规则组合）
- 查找历史、深浅主题
- 跨文件查找/替换：工作区根目录 + 通配过滤 + 全词匹配 + 部分成功语义

### 预览

- Markdown 预览：分屏 + 滚动同步，本地图片 base64、远程图片懒加载，GFM 表格/任务列表/嵌套列表折叠
- SVG 预览：img + data URL，实时刷新，残缺 SVG 错误占位
- 截图粘贴落盘：微信/QQ 截图 Ctrl+V → 自动存 `assets\截图-时间戳.png` 并插入 Markdown 链接

### 工作区

- 打开文件夹为工作区、侧栏目录树（懒加载展开）
- 最近的工作区子菜单（置顶去重截断 10、单条删除、重启自动恢复上次工作区）

### 会话与安全

- 自动保存（可配间隔）+ 会话恢复
- 定时备份（.bak）+ 崩溃恢复横幅（逐个恢复/忽略清除）
- 文件丢失保存守卫（fileSaveMissing 确认重建）
- 桥协议安全：`shellOpen` 仅 http/https；资源路径拒绝 `..`/`localhost`

### UI 与设置

- 单行标题栏菜单（文件/编辑/视图/运行/帮助）
- 状态栏（编码 / 格式 / 光标 / 大文件徽标 / 列模式徽标）
- 设置面板：字体 / 中文字体 / 界面字体 / 行间距四档 / 深浅主题 / 快捷键录制（冲突检测）/ 大文件阈值 / 远程图片直载
- 深浅主题三处同步（chrome / 编辑器/ 预览）、界面语言中英文
- 运行外部命令（RunDialog 宏替换）
- 原生启动画面（消除白屏）

### 分发与平台

- 单文件 release exe
- Inno Setup 安装包（安装/卸载/快捷方式/文件类型关联：txt·log·sql·md·json·jsonc·xml·svg）
- 便携模式（exe\Data\ 一键迁移）
- 可选双层代码签名（`CRABPAD_SIGNTOOL_CMD` 门控）
- `--shot` CapturePreview 截图回归基建
