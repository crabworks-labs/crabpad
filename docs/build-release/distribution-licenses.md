# CrabPad 分发许可核验

## 独立复核与覆盖边界

两项只读复核均有可用结果，并已与本轮构建/清单证据交叉核对：

- 资产研究员按 `package-app.cjs` 的实际复制和跳过规则，核对了 **62 个**字体/ASR/插件随包文件（fonts 3、ASR 20、plugins 39），与当时现有解压包及其资产清单逐项比较，大小与 SHA-256 无差异；也检查了字体元数据、OFL、模型/库及插件来源。该复核使用既有解压版 build ID `8a61328+2026-12-01T02-59-24-127Z`，**不代表本轮新构建 ID 的产品包**。
- 许可审阅者独立复核了 **200 项**依赖清单（Cargo 177、npm 23），确认 Cargo.lock 身份、165 个 registry 包的缓存归档摘要，及其所见 398 份归档副本摘要；重点指出 `regex-syntax` 和 `tracing-core` 两个实际启用的嵌套许可原文。本轮已将这两份原文补入清单材料和哈希校验。
- 审阅者还核实 `fontdb` 中未入分发的测试夹具许可，以及 `vendor/wasi-libc/NOTICE.md` 属于本轮 Windows 目标未选用的 WASI 路径；这不构成本轮遗漏的随包文件。审阅者建议把 `dpi` 的 MIT/libm 说明、`encoding_rs` 的 BSD-3-Clause 和 `unicode-ident` 的 Unicode-3.0 单独讲清；下方表达式审阅保留了这些义务，未替任何分发方选支。

**本轮未覆盖 ZIP、安装器内部资产及干净机器实际分发验收**：没有执行正式 release 或组包，因而不能把既有解压版文件集合、隔离清单或审阅报告外推成当前 ZIP/安装器逐文件核验。当前清单生成/读取、bundle 身份和源树资产覆盖有验证；最终包体核验待获准的正式打包轮次。上述技术来源核验也不是律师出具的许可适用性或再分发授权意见。

## 权利人批准的范围

权利人 `swords` 已批准按现行 Apache-2.0 分发 **CrabPad 自有应用材料**。原始决定、适用范围和会话引用记录在 [crabpad-distribution-approval.json](../../assets/licenses/crabpad-distribution-approval.json)。12 个 CrabPad 自有 Cargo 包均以 Apache-2.0 声明，并附有原文。生成器将批准声明的文件哈希、应用 `buildId` 和 `crabpad.exe` 的 SHA-256 一同写入 `third-party/inventory.json`，并在 `NOTICES.md` 单列。缺失或改写批准材料、包声明不符、构建或运行时身份不符均拒绝。这是记录在会话里的决定，不是外部签名，不授权第三方材料，也不会将应用批准带入 SDK starter。

## 证据如何生成与复核

- `package-app.cjs::writeThirdParty` 从 `cargo metadata --offline --locked` 的 Windows 产品 normal/build 闭包以及三份实际随包 JS 的 esbuild metafile 生成包级清单。组件规则表的声明输入另行标识；保留 Naive UI、Vueuc，未从真实依赖图手工扣除 `vdirs`。metafile 代际和三份随包 JS 哈希不匹配时拒绝组包。`app-esbuild-inputs.json` 保存可移植的输入名及 bundle 哈希，完整 metafile 留在构建目录。
- `cargo-source.cjs::lockedChecksum` 按名称、版本、registry 来源精确关联锁项。清单携带 Cargo.lock 原件及 SHA-256；生成时先用锁定摘要验证可用的 `.crate` 缓存归档，再用同一份归档逐字节核对实际采集的 `Cargo.toml`、包内许可及补录关联的包内材料。缺归档记为未观察，错配即拒。成品复读核对随包锁项和清单哈希，不重新读取审核机上的归档或绝对路径。针对激活的嵌套材料，另收录 `regex-syntax` 的 Unicode 许可和 `tracing-core` 的 spin 许可；两份原文均对过锁定归档内的对应成员。
- [asset-license-sources.json](../../assets/licenses/asset-license-sources.json) 单列字体、模型、运行库以及独立 vendor 和派生语法文件，不把它们混进 Cargo/npm 分母。实际待打包路径、大小、SHA-256、上游许可原文件和通知一起核对；新增未登记的字体、ASR DLL/模型、vendor 或 Monarch 文件，以及缺件或字节变动会被拒绝。本轮 9 组许可关联逐项列出 27 个第三方载荷文件及 13 条许可/通知材料引用；它们是许可索引中的重点资产，不是全部产品包资产。独立复制规则核验的产品总范围是 62 个随包文件（fonts 3、ASR 20、plugins 39）。

## 自动补齐及剩余义务

| 材料 | 本轮核验结果 | 还需要什么 |
|---|---|---|
| 两份 Noto Sans SC 字体 | 内嵌版权、保留名、OFL 版本与随包原文一致；[Google Fonts 固定版 OFL](https://raw.githubusercontent.com/google/fonts/2894aab31764f10f29c421bdfd2340d3b382d384/ofl/notosanssc/OFL.txt) 与随包文本仅换行不同 | 两份静态 TTF 尚未找到确切上游发布件或可复现转换 |
| ONNX Runtime / sherpa-onnx | 三份 DLL 与 [sherpa-onnx 发布归档](https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-no-tts-lib.tar.bz2) 成员逐字节一致。两份 ONNX Runtime DLL 又与 [1.28.2 MT Release 归档](https://github.com/csukuangfj/onnxruntime-libs/releases/download/v1.28.2/onnxruntime-win-x64-MT-Release-1.28.2.tar.bz2) 一致；已收录该归档内实际 LICENSE 和 ThirdPartyNotices，未用同版本镜像文本代替 | sherpa-onnx 归档没有许可或 NOTICE 成员；根许可已在场，静态编入组件的额外署名/通知仍须核实 |
| SenseVoice / Silero VAD | SenseVoice 模型和词表均与 [官方 int8 发布归档](https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17.tar.bz2) 成员逐字节一致，已收录其 LICENSE 指针和 FunASR 全文。Silero 模型对上[发布资产摘要](https://api.github.com/repos/k2-fsa/sherpa-onnx/releases/assets/271935959)，MIT 全文在场 | SenseVoice 的发布归档身份已闭合；不能据此代替基础模型条款和再分发义务的审查 |
| CAM++ | 已保存 [3D-Speaker 许可原文](https://raw.githubusercontent.com/modelscope/3D-Speaker/065629c313eaf1a01c65c640c46d77e61e9607b4/LICENSE)。实际下载 [当前上游发布资产](https://api.github.com/repos/k2-fsa/sherpa-onnx/releases/assets/766772457) 后发现，随包文件不只是少 1 字节：ONNX 的 producer version 和 graph 字段均有差异 | 找到与本地文件确切吻合的历史发布件或转换记录，不能用当前源 URL 声称字节身份，也未更换权重 |
| marked / DOMPurify / Monaco | marked、DOMPurify 与 npm 发布文件逐字节一致；补入两库精确版本许可（DOMPurify 两份均保留，清单保留原始 OR 表达式，不要求为取证选支）。Monaco 16 份派生 JSON 对上历史输出，原始输入对上 0.56.0 npm 发布摘要；补入 npm 发布包中的 LICENSE 和完整 ThirdPartyNotices | Monaco notices 在派生子集及内嵌语法中的具体适用项仍待核实 |
| 其他生成或供应商材料 | QuickJS 本体、Atomics 与 Unicode 原文有锁定归档或固定修订证据。`ash` 归档有 Apache 和 MIT 根原文；`spirv` 已有固定修订补录原文，生成文件声明取自 SPIR-V JSON grammar | `ash`、`spirv`、Naive 规则表等生成输入的额外署名或通知未视为已经穷尽；Windows Cargo normal/build 图也不是最终链接映射 |

## 待证清单：所需证据与自动核验边界

下表中的“自动”只指可用脚本按固定输入验证来源身份、字节、覆盖率或一致性；它不等于系统能决定许可是否适用、条款是否满足或是否获得再分发授权。每项闭合后都应保留原件、来源身份、哈希和生成/复核记录。标 `[ ]` 的项目仍未闭合。

| ID / 待证事项 | 需要补齐或确认的证据 | 能否自动核验 | 关闭标准 / 人工边界 |
|---|---|---|---|
| [ ] F1 — Noto Sans SC 静态 TTF 来源 | Regular、Bold 各自精确上游发布 URL/版本/归档成员及 SHA-256；若由可变字体或源文件转换，提供输入、工具/版本、参数和可重放脚本 | **部分可自动**：下载归档成员哈希、重放转换后逐字节比对；需先找到准确发布件/转换链 | 两个 TTF 都由上游字节或确定性转换复现；字体授权仍按已记录 OFL 条款人工核对。OFL 原文和字体元数据匹配已完成，不代替二进制出处 |
| [ ] M1 — SenseVoice 权重许可适用性 | 发布归档/权利人对该模型权重的许可声明、模型卡/使用条款与再分发条件；与权重、tokens 的归档成员身份关联 | **来源身份可自动，适用性不能**：归档 digest、成员哈希和文件清单可脚本核对 | 当前模型与词表已匹配官方 int8 归档；仍须确认 FunASR LICENSE 是否覆盖该权重、是否有额外模型条款和分发限制。由权利人/法律审阅确认 |
| [ ] M2 — CAM++ 权重出处及许可适用性 | 与本地 `campplus.onnx` 精确匹配的历史发布归档/原始下载件，或完整可复现转换记录；对应权重许可声明及可再分发范围 | **部分可自动**：对锁定归档与重放产物计算 SHA-256；不能推断差异成因或许可范围 | 当前 URL 资产与本地文件的 ONNX producer version、graph 有差异；找到能逐字节复现本地文件的证据并由权利人/法律确认权重许可。不得用近似哈希替代 |
| [ ] R1 — sherpa-onnx 与运行库的依赖通知义务 | 与已核 DLL 归档身份相连的构建依赖清单、启用 feature/静态或动态链接信息、上游 notices；如上游无 NOTICE，需能说明如何确定适用依赖 | **技术部分可自动**：归档成员哈希、Cargo/CMake 构建依赖和 features 可机器抽取；最终二进制包含/静态编入判断需专门构建产物或人工复核 | sherpa 根 Apache LICENSE 已在场；尚无其归档 NOTICE 成员。需确认是否有额外依赖署名/通知义务，以及随包 notice 覆盖是否充分。ONNX Runtime 已从匹配的 1.28.2 MT 归档补入 LICENSE/ThirdPartyNotices 原文，但“实际适用范围”仍不能只靠文件存在证明 |
| [ ] V1 — Monaco 0.56.0 ThirdPartyNotices 适用项 | 16 份 Monarch JSON 对应的上游输入 chunk/提取脚本版本与哈希；逐项识别 npm 发布包 ThirdPartyNotices 中适用于这些语言定义/提取代码的条目 | **部分可自动**：重放 `040863c` 提取流程、核输入输出哈希、解析 notice 条目；条款是否适用及需保留哪些归属需人工判断 | 输入输出身份已经对应；LICENSE 与完整 npm ThirdPartyNotices 已补入。仍需审核 notice 条款对派生数据/嵌入语法的适用性，不能把“整个文件随包”当作适用性结论 |
| 信息项 — marked / DOMPurify | 两个 vendor 文件、版本及两份许可证原文身份 | **可自动核身份**：发布版本、字节哈希和清单覆盖可脚本核验 | DOMPurify 的声明是 `MPL-2.0 OR Apache-2.0`。清单保留原始 OR 表达式并同时随包收录两份原文；为列入清单不需要替分发方选支。若分发方希望记录采用哪条合规路径，再由权利人/法律顾问决定。 |
| 信息项 — 自研原生 DOM 与 DOMPurify 的边界 | CrabPad 原生 QuickJS shim/`v-html` allowlist 与 Markdown 插件 vendored sanitizer 的调用关系 | **代码路径可自动核**：检查插件调用、`isSupported` 分支和随包文件 | CrabPad 的原生 DOM/渲染兼容层是自研；`DOMPurify` 是另一个独立第三方库。原生 QuickJS 没有 HTML parser，插件注释说明 DOMPurify 不支持该环境；原生 `v-html` 由 CrabPad 自己的闭合标签/属性/URL allowlist 处理。该 vendor 文件仍随 Markdown 插件分发，故仍需保留其来源及许可原文记录。 |
| [ ] G1 — 生成/派生材料与最终二进制的通知充分性 | `components.tbl`（Naive UI、Vueuc、CSS-render）、`ash`、`spirv` 等生成输入/派生文件身份；目标 Windows 的依赖/features、最终链接映射或可靠 SBOM；各上游所需归属/notice | **部分可自动**：依赖闭包、feature、生成输入、哈希和构建产物关联可测试；notice 是否适用及最终法律充分性需人工/专业审阅 | Cargo registry 与真实 esbuild 输入已有证据，不是最终 linker map。逐项确认生成数据、静态/动态库及派生内容需要哪些归属；不能因根 LICENSE 在场即视为通知穷尽 |
| [ ] L1 — 137 条 SPDX 复合/历史声明的分发处理 | 锁定版本的原始许可表达式及相应文本；逐类确定采用的许可策略，特别是 3 条 AND（含各自附加条件）、6 条旧式 `/`、118 条 MIT/Apache 家族 OR，以及其余可选分支 | **分类、表达式漂移、原文与归档匹配可自动；合规策略不能** | 清单保留原表达式、原文和 `REVIEW_REQUIRED`，未替分发方选支。`self_cell` 的 `Apache-2.0 OR GPL-2.0-only` 不是强制 GPL；这不消除其余条款审查。分发方/法律审阅决定采用策略后才可更新审阅状态 |
| [ ] D1 — 当前版本 ZIP/安装器最终包体验证 | 获准正式打包生成的当前 ZIP 与安装器；包内 `assets.manifest.json`、第三方 inventory/NOTICES、62 项资产及运行时/build ID/哈希；解压/安装后的逐文件清单与干净机器启动结果 | **包生成后大部分可自动**：解包、哈希、清单覆盖和 manifest 比较；干净机器启动、安装行为及视觉/交互需专门环境/人工 | 本轮明确未执行正式 release/组包，审阅员也未检查 ZIP/安装器内部；旧解压包 62 项核对不能充当本轮成品证明。需在单独获准的正式打包轮次完成，不在当前清单状态下视为分发放行 |

## SPDX 表达式审查

实际清单有 137 条复合或历史声明（128 条纯 `OR`、6 条旧式 `/`、3 条含 `AND`）。`expressionReview` 保留原表达式和对应原文，不把 `/` 改写到依赖声明，不预选许可。118 条是 MIT/Apache-2.0 二选一；其余可区分额外的 Zlib、Unlicense、BSD-2-Clause、0BSD 等许可选项。唯一出现 GPL 的 `self_cell` 是 `Apache-2.0 OR GPL-2.0-only`，并非强制 GPL。三条 `AND` 已核对锁定归档内材料：

- `dpi`：`Apache-2.0 AND MIT`，保留 `LICENSE` 与 `LICENSE-LIBM-MIT`。Cargo 本轮启用 `std`；归档说明额外 MIT 文本关联备用 `libm` 路径，本轮仍不删其材料。
- `encoding_rs`：`(Apache-2.0 OR MIT) AND BSD-3-Clause`，任意选支都仍需处理 BSD-3-Clause，保留 `COPYRIGHT` 与 `LICENSE-WHATWG`。
- `unicode-ident`：`(MIT OR Apache-2.0) AND Unicode-3.0`，任意选支都仍需处理 Unicode-3.0，保留 `LICENSE-UNICODE`。

审阅复核计数为全清单 63 条单许可、128 条纯 OR、6 条旧式 `/`、3 条含 AND（混合 AND/OR 只按原式计一次）；`MIT OR Apache-2.0` 家族共 118 条，其中 112 条显式 OR、6 条旧式 `/`。历史斜线仅统计归并，原表达式未被改写或当作已确认等价选项。

**分发状态仍为 `INVENTORY_NOT_DISTRIBUTION_CLEARANCE`，`licensesComplete:false`。** 此处的 `missing: []` 只说明依赖取证规则未发现缺件，不能代替剩余出处、通知适用性或第三方授权审查。
