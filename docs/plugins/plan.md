# 插件体系 — 实施状态

## 已完成

| 批次 | 内容 |
|---|---|
| P-A（2026-09） | 清单校验/扫描/设置持久化/桥命令/前端注册表/管理面板/TOML 示例，端到端验收 |
| P-B | 右键 context 命令组 + MenuBar 槽位 + 快捷键冲突跳过 + 选区感知写回保 undo |
| P-C | 预览器 + 状态栏插件项 + 插件主题（持久化/子菜单/CSS 变量覆盖层） |
| A.36（2026-10-23） | 原生插件体系：发现/校验/执行/打包全链落地（用户要求执行形态落地） |
| 系统插件树 | `ui/public/plugins/` 当前 17 个插件：原 16 个语言/功能插件 + `crabpad-lang-log` 独立日志视图；打包整目录拷到 `exe\plugins\` |

已修血训（保留为约束）：内核 registerLanguage 只登记不消费 → 同步注册工厂修复；
`file:` 自备 SVG 相对路径 404 → registry 绝对化 + svgUrl。

## 历史状态（2026-10-23）

- 当时系统扩展点（命令/预览器/主题/状态栏）已全量接入；后续如加 zip 安装需新批设计。2026-11-27 的新架构适配复核与当前边界见下。


## 新架构适配复核（2026-11-27）

对现有系统插件逐项核对：共 16 个清单，11 个静态语言/代码插件，5 个动态功能插件（JSON、Markdown、SQL、SVG、XML）。插件入口、Monarch 资源路径、格式化命令引用和命令唯一性审计均通过；动态插件的嗅探器、格式化/JSON 操作及预览器通过原生运行时回归。代码语言插件以外的动态功能入口没有发现未接线项。

本轮修复了原生 QuickJS 预览面：
- Markdown 在 DOMPurify 不支持无 DOM QuickJS 时不再调用缺失的 `sanitize`；原生 `v-html` 最终插入点改用标签/属性/URL 白名单过滤，丢弃脚本等危险子树。
- 预览图片改由 DOM 无关的 HTML 字符串扫描器识别；本地图片仍经既有 `readImage` 路径，SVG 插件的 data-SVG 图片沿原生图像路径显示。补齐预览锚点所需的 `children` 和基于宿主几何的逻辑 `offsetTop`，Escape 遮挡判断读取消息状态，不再依赖缺失的浏览器 DOM API。
- 未新增桥命令、外部依赖或网络权限。

**首轮记录**：原生宿主为离线图片 IO，Markdown 的 HTTP(S) 外链图片不会被下载；设置为自动加载时明确显示不支持提示，非自动加载时点击占位后显示同一提示。若未来要恢复联网加载，需另行设计权限、安全校验和宿主 IO，不应绕过当前边界。Rust 插件注册 crate 的 11 项测试中 1 项通过、10 项因 Windows 临时目录创建返回 `Os code 5 PermissionDenied` 失败；这轮无法据此确认 Rust 注册测试全绿，需在可写临时目录环境复跑。

**本轮证据**：`D:/cache/code_agent/.tmp/te/plugin-compatibility-20261127/`。其中原生插件兼容回归 3/3、UI 测试 438/438、`vue-tsc --noEmit` 退出码 0、release formatter 桥定向测试 1/1、五档 UI bundle 构建成功；Rust 测试失败与 debug QuickJS/MSVC D8050 构建失败的原始日志亦保留。Webref/Layout/整套框架闸门本轮未重跑；按用户要求，后续仅在相关实现改动时运行对应测试，不重复复杂框架全量验收。

### 产品实窗补验（2026-11-27）

- Markdown 首轮实窗出现预览库全局缺失。QuickJS 产品包初始化的 CommonJS 绑定让两个 UMD 库走了模块分支。原生插件脚本装载时暂时隐藏模块加载器绑定，执行结束后恢复。以普通文件打开和分屏按钮复验，标题及相对路径 PNG 均上屏。
- 独立 SVG 首轮实窗显示图片错误。解码器拒绝 `rect` 的 `rx`，外部 SVG 现支持数值 `rx`/`ry`、缺省半径互补及半边长钳制。分屏实窗核对了圆角外侧留白、圆形和路径颜色。SVG 仍按有界子集解析。外链图片继续使用离线提示。
- Release `a4a1a47` 用默认 bundle 和隔离数据分别打开两份文件。Markdown 标题、相对路径 PNG 的三色色块、SVG 圆角留白及图形颜色通过截图核对。两窗退出码均为 0，默认 bundle 清单的 6 项资产哈希匹配。
- Markdown 的行内加粗与后续正文仍分行。`ua_display` 对 `p` 使用块布局，对行内标签使用 Flex 近似。行内流支持列为共享布局后续项，复验应覆盖混合文本同一行和窄窗自然折行。
- Debug 构建给 `rquickjs-sys` 单包关闭调试信息，以规避本机 MSVC 19.50 的 `D8050`。定向格式化桥 **1/1**，既有 SVG 相关单测 **8/8**，圆角 SVG 解码及非法属性拒绝探针通过。图像单测 **15/16**，路径测试在创建临时夹具时返回 `OS error 5`。
- Rust 注册表对 **16 个在场清单**的只读装载、五种扩展名映射、各自声明的高亮资源和 Markdown/SVG 脚本读取已验。注册与卸载单测的写入限制仍待解决。新建项目临时目录的对照中，Node 读写成功，Rust 新建目录仍返回错误 5。原始归档确认 **2026-11-23** 的工作区测试通过了插件 crate 的 11 项及图像路径用例。当前写入型复测仍待可写的 Windows 执行环境。

红绿截图、Release 像素核对与进程退出回执、历史 Rust 原始日志及 SHA-256 清单见 [测试证据索引](D:/cache/code_agent/.tmp/te/self-service-20261127/evidence-summary.md)。既有动态插件回归和框架证据沿用原批次。

## 独立日志视图（2026-12-08）

- 分支 `feat/log-viewer-plugin`：通过现有预览入口进入日志只读视图，提供到头、到底、上/下翻页与逐来源尾部跟踪；手动阅读暂停跟踪，到底恢复。普通大文件的分窗/区域编辑机制不变。
- 支持跨目录选择、同源轮转发现、来源重排与文件名/mtime 排序；虚拟拼接不落实体合并文件。联合查找支持大小写、整词与正则，命中携带来源坐标，点击定位原文，不给各来源建立编辑器标签。
- Rust `LogBook` 执行 IO、稀疏索引、排序、拼接、检索与取消；UI 只持有显示和交互状态。复用已有桥命令，派发仍为 81 条，没有新增依赖。
- 补齐编译期日志样式、按最新布局滚到底、来源相对换窗及新帧定位；保留替换/清空来源通知、超长行与窗口字节预算、压缩来源可读错误。浏览期间输入、保存、另存为、编码/BOM、格式化及自动保存均不得写回隐藏编辑快照。
- 定向验证：Rust 日志服务 **15/15**；原生窗口/身份/导航/只读回归 **5/5**，另有真实 QuickJS → Rust 跨目录查找/来源定位 **1/1**；UI 日志行为 **12/12** 与 SDK 输入身份 **3/3**；Vue/TypeScript 检查退出码 0。SDK 测试命令漏传线程数的收据一致性红样已修，构建回归 **13/13**。这些是定向结果，不代替完整工作区或正式发布验收。
- 正式应用发布 `npm run release` 退出码 0，**14/14 自动验收通过**；产品 Node **190/190**（9 个文件，含日志 UI 12 项）、Vue/TypeScript、五档真实 QuickJS 装载、当前覆盖率/台账及两条 ASR 检查均通过。目录包 **319.3 MB**，随包 **17 个插件 / 16 份 Monarch**；ZIP 与 Inno Setup 安装器生成成功，实际 SHA-256 与 `target/release/SHA256SUMS.txt` 一致。本轮总耗时 **171.2 s**，4096 MiB 内存保护未放宽。
- 首版成品在 `target/release/crabpad-app-v0.1.0.zip`、`target/release/crabpad-app-v0.1.0.exe`；未执行可选的静默安装探针。真实 UNC/多机环境未验证。只覆盖本地、下载或已挂载文件；远程采集、压缩读取和日志事件时间归并不在本批范围。
- 首版产品原始证据在 `.tmp/test-evidence/2026-12-08-log-viewer-product-final/`（14 份逐门原始日志，190 项 Node 收据、verdict、发布原始输出、包清单与 SHA-256；21 份归档文件的副本哈希已核对）。旧 `archive-evidence` 因仍固定历史 `crabpad-vline` 路径而退出 1，失败原始日志也保留；未改写 verdict，也未把归档工具失败算作通过。旧架构 75 条的对账仍因缺老源未校验，当前桥派发仍为 81 条。
- 修复 `archive-evidence`：从发布清单派生版本化路径，尊重所选 target，拒绝 ZIP 与清单哈希不一致。工具回归 **13/13**；对首版真实成品归档 **14/14**，23 份清单项逐一核对 SHA-256 与长度。版本化路径、ZIP 篡改红样和真实归档记录见 `.tmp/test-evidence/2026-12-08-log-viewer-fixed-archive/`。`crabpad-tools.exe` 是构建机工具，不在正式 ZIP 或安装器载荷中；归档修复本身不需要重打应用包。
- 首轮完整 SDK 已完成 release 编译，在 `crabpad-runtime` 的 `image-svg` 测试进程发生 `0xc0000094 / STATUS_INTEGER_DIVIDE_BY_ZERO` 后停止；相同二进制/6 线程单独复跑 **11/11**，未复现，不能据此宣称崩溃原因已修复。
- 第二轮完整 Rust `--workspace --all-targets` **1412 通过 / 0 失败 / 4 忽略**；SDK Node **967 通过 / 13 失败**，失败均归因于 tar 兼容：GNU tar 把夹具的 Windows 盘符当作远端，stdin 中的 gzip `.crate` 又缺少显式 `-z`。夹具归档改为相对文件名 + 明确 cwd，生产成员读取保持已校验的归档字节通过 stdin 输入并显式解 gzip，未放宽校验。相关 9 个文件的行为与许可证负控 **18/18**，证据见 `.tmp/test-evidence/2026-12-08-log-viewer-sdk-portability/`。第三轮在同族检查发现应用 ZIP 的未限定 tar 调用后主动中止，未计为 SDK 通过。应用 ZIP 改用 Windows 系统 bsdtar，PATH 替身（exit=87）、ZIP 签名及解包探针的红绿记录见 `.tmp/test-evidence/2026-12-08-log-viewer-zip/`，相关回归 **17/17**。
- 第四轮 SDK 强制全量通过：Rust **1412 通过 / 0 失败 / 4 忽略**（104 个测试二进制、6 线程），SDK Node **981/981**（97 个文件、4 workers），规则表逐字节核对、bundle 封印、脱仓 SDK 导出及成品源码身份核对均通过。完整结果和收据见 `.tmp/test-evidence/2026-12-08-log-viewer-sdk-final/`（67 份文件已核对副本 SHA-256）。
- 归档工具修复后，第五轮 SDK 全量通过：Rust **1416 通过 / 0 失败 / 4 忽略**（104 个测试二进制），SDK Node **981/981**，成品和测试收据身份 `f41093a36bb4`。本轮 **1214.7 s**，最小可用内存 **6450 MiB**，未触发 4096 MiB 保护。原始日志见 `.tmp/test-evidence/2026-12-08-log-viewer-archive-resume/sdk-build.log`；它不代替实窗或后续源码版本的验证。
- 定向原始 RED/GREEN、TAP、逐文件收据及首轮 SDK 失败日志已归档至 `.tmp/test-evidence/2026-12-08-log-viewer-pre-release/`（58 份原始文件，拷贝前后 SHA-256 一致；`scope.json` 明示仅诊断证据，不是正式产品验收）。

### 日志视图实窗补验（2026-12-09）

- 首版便携副本（`c626f5f+2026-12-07T19-52-58-988Z`）在隔离数据目录打开 1600 行日志。实窗观察：预览按钮可进入，能上下翻页，开启跟踪抵达第 1600 行、上翻暂停；发现同目录的 `app.log.1` 后，`ERROR` 联合查找在两份来源各命中一次，点击 `app.log:778` 居中显示并高亮原文。再用系统文件选择器加入另一目录的同名 `app.log`，三份来源各命中一次，第三份命中定位到第 2 行，未新增编辑器标签。三个测试来源的 SHA-256 与初始值一致。此处是实窗观察，不计入自动验收，亦不替代用户的视觉确认。
- 实窗发现两处缺陷：初次 `Ctrl+Shift+V` 被原生粘贴当成 `Ctrl+V`，只修改了未保存的测试缓冲区；上翻暂停后点「到底」，即使已恢复跟踪，尾窗内容不变时也没有回到末行。
- 修复后，默认预览键先送 Vue 匹配，`Ctrl+V` 保持原生粘贴；主动到底不以尾窗内容变化为前提，无变化的后台轮询仍不重复滚动。真实 QuickJS/原生宿主回归 **211/211**，日志 UI 回归 **13/13**；两处修复的红绿证据见 `.tmp/test-evidence/2026-12-09-log-viewer-live-regressions/`。
- 两处修复后的 SDK 全量：Rust **1416 通过 / 0 失败 / 4 忽略**，SDK Node **981/981**，源码收据 `f9522bc15910`。上一包在 `target/log-viewer-recheck-20261209/release/` 独立生成，应用自动验收与真实归档均 **14/14**；原始结果见 `.tmp/test-evidence/2026-12-09-log-viewer-recheck-build/`、`.tmp/test-evidence/2026-12-09-log-viewer-recheck-release/`。这两个目录对应五项阅读交互改动之前的版本。

### 日志阅读交互修复（2026-12-09）

- 自动换行复用视图菜单设置；关换行可用滑块、触控板横滑及 `Shift+滚轮`。来源名默认隐藏，点按钮可显示，切换列宽会更新横向范围。当前行取视口首个可见的日志行，而非加载窗口起点。
- 已加载的正文支持原生跨行拖选及 `Ctrl+C`；空行、Unicode、制表符和正文空格保留，不拷贝来源列、截断提示或软折行。换掉正文窗口后旧选区失效；正文拒绝粘贴，日志查找框单独支持全选、复制和粘贴。
- 定向真实 QuickJS/Rust **9/9**、Vue/TypeScript 检查通过，后补列宽变化用例后日志 UI **16/16**。原生长行滚到末端、ASCII/CJK 软折行、正文跨行复制内容及高亮、查找框键位隔离均有行为断言。日志与哈希见 `.tmp/test-evidence/2026-12-09-log-reading-controls-targeted/` 和 `.tmp/test-evidence/2026-12-09-log-reading-controls-extent/`。这些检查不代表实窗和 Windows 系统剪贴板已验。
- 首次编译在 **3867 MiB** 可用内存时按 4096 MiB 闸门停止，未执行用例。原始中止记录见 `.tmp/test-evidence/2026-12-09-log-reading-controls-memory-stop/`；单并发新轮未沿用旧测试结果。之后一次 SDK 构建因查出列宽切换缺陷，在进入测试之前主动停止，不计为通过。
- 最终源码的全量 SDK 构建完成 Rust release 编译和两张样式表逐字节检查，但 `crabpad-runtime` 的 `image-svg` 测试进程再次以 `0xc0000094 / STATUS_INTEGER_DIVIDE_BY_ZERO` 异常退出。已完成的 38 个 Rust 测试二进制合计 998 项通过、3 项忽略，其中宿主套件 **214/214**，不代表工作区全量通过。SDK Node 阶段和应用打包未执行，没有产生本轮应用成品。原始日志和范围记录见 `.tmp/test-evidence/2026-12-09-log-reading-controls-final-build/`。
- 同一个 `image-svg` 二进制在 GDB 子进程下用 2 个测试线程单独运行 **11/11**，没有复现异常；部分 GDB 命令参数未生效，也没有可归因的调用栈。Windows 应用事件日志无同名匹配，未找到对应转储。保留隔离诊断于 `.tmp/test-evidence/2026-12-09-log-reading-controls-svg-diagnostic/`。
- 单线程强制全量也停在 Rust 阶段：这次 `affine-contract` 在 `affine_singular_transform_does_not_paint_or_hit` 运行时以同一个 `0xc0000094` 退出，尚未执行 `image-svg`，也未执行 SDK Node 或应用发布。14 个已结束的测试二进制累计 836 项通过、3 项忽略。原始记录及哈希见 `.tmp/test-evidence/2026-12-09-log-reading-controls-serial-build/`。命令文件已在合成算术样例上成功捕获 `SIGFPE` 并打印栈（`.tmp/test-evidence/2026-12-09-log-reading-controls-gdb-self-check/`）。
- 两个原始二进制依次在 GDB 下隔离运行，`affine-contract` **9/9**、`image-svg` **11/11**，均正常退出且未复现除零。原始输出见 `.tmp/test-evidence/2026-12-09-log-reading-controls-gpu-diagnostic/`；这不是全量验收，仍无真实故障栈。未改渲染器、跳过用例或续跑失败轮次。
- 按全量顺序挂接 Windows 异常观察器的诊断先遇到会议实时 ASR 的「flush 前必须有整句」断言，进程退出 101，未到达图形用例。诊断捕获能力已用合成除零验证，但该次重放不提供 GPU 结论，不改变正式测试口径。原始记录见 `.tmp/test-evidence/2026-12-09-log-reading-controls-observer-asr-stop/`。
- 仅重放 `crabpad-runtime` 至 SVG 测试，保留原相对次序且只观察 `affine-contract`、`image-svg`，28 个测试二进制 **604 通过 / 0 失败 / 2 忽略**，未观察到整数除零。详见 `.tmp/test-evidence/2026-12-09-log-reading-controls-runtime-replay/`。该结果不改变失败轮次的正式结论，也不能归因驱动或宣告已修复。
- 在保留完整测试集合的强制 SDK 新轮中，只给 `affine-contract`、`image-svg` 设置异常观察器。`affine-contract` **9/9**；下一组未挂观察器的 `border-contract` 在 GPU 像素断言用例中以 `0xc0000094` 异常退出，无栈。已完成的 15 个测试二进制累计 845 项通过、3 项忽略。未到达 SVG、SDK Node 或应用发布。证据（含观察器退出码传递对照）见 `.tmp/test-evidence/2026-12-09-log-reading-controls-observed-build/`。
- 无外部调试器的进程内探针链接同一份 release 渲染库：合成除零能记录异常模块并保留原退出码；48 次离屏绘制与像素回读未复现。保留原断言的边框诊断副本 **6/6**，GPU 用例另复跑 8 次均正常，也未取到真实故障栈。见 `.tmp/test-evidence/2026-12-09-log-reading-controls-no-debugger-probe/` 和 `.tmp/test-evidence/2026-12-09-log-reading-controls-border-replay/`。本机全量 SDK 仍未通过，未生成新版 ZIP 或安装器，旧包未覆盖。建议在另一台已验证 Vulkan 的 Windows 环境做完整对照，不把隔离结果当正式验收。
