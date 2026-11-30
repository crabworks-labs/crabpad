# Batch30 CSS 能力与验证边界

> **当前源码指针（2026-11-22）**：共享实现现位于 `backend/crates/crabpad-runtime/` 与 `backend/crates/crabpad-stylec/`，专项作者夹具位于 `packages/crabpad-sdk/tests/fixtures/`。本文 Batch30 的旧路径、日志与数值保留为历史记录，不表示旧目录或证据仍在场；后端当前索引见 [backend/README.md](../../../backend/README.md)。

> **证据留痕说明（2026-11-19）**：本文引用的历史证据已随文档与构建目录整理清理，不再在盘上；结论文字保留为历史记录，git 历史可查。当前验收口径见 `docs/build-release/design.md`。

> **机器可读清单注记（2026-11-15）**：[CSS 能力清单](../../../packages/crabpad-sdk/export/css-capabilities.json) 与 [校验器](../../../packages/crabpad-sdk/export/css-capabilities.cjs) 把当前有界/定向支持及未认证范围交给 starter 作者；生成的项目保留 `native/css-capabilities.json`，非法声明在输出目录创建前失败。清单是能力边界与仓库证据引用，不是本次渲染测试通过记录，不改变本文历史数字，也不能替代缺失的浏览器、活窗或 clean 发布验收。当前公开 API 与最新兼容状态以 [README](README.md) 和 [COMPATIBILITY](COMPATIBILITY.md) 为准。

> **后续接口注记（2026-11-13）**：absolute static祖先跳过/fixed视口ICB、有界@media与!important、减弱运动、Modal/Slider/Select/Menu键盘及通知溢出已有新开发态原生/GPU合同；这些不改变本文历史102组合与浏览器缺测结果。当前状态见 [COMPATIBILITY](COMPATIBILITY.md)。

> **后续接口注记（2026-11-09）**：本文保留 Batch30 历史数字，不代表后续脚手架计划已结束。当前实现/缺口见 [COMPATIBILITY](COMPATIBILITY.md)。布局检查器已删除 shell 浏览器采集分支，必须导入官方 Browser Use 的实际测量；缺导入立即失败，部分导入仍检查全部 102 组合。

> **本轮已关闭（2026-11-05）**：按用户要求结束本轮执行，状态为 `CLOSED_WITH_DEFERRED_VALIDATION`。下述失败、缺测及未认证边界保持原样，不表示完整验收通过。关闭记录已随 2026-11-19 文档整理清理（git 历史可查）。

本文补充 `ui/src/scaffold/README.md`，不是完整浏览器兼容性声明。文中命令与代码位置均从仓库根目录解释；链接按当前文档位置解析。scaffold 页面作者的源码 API **仍为六项**，没有因布局夹具或验证工具增加导出。Batch29 的组件点击、截图与活窗结论只覆盖当时的场景，不外推为本批 CSS、多 DPI 或浏览器全量保真结论。

## 本次实测（尚未全量验收）

以下均有原始日志。`postfix-35` 是 Card/行高修复后的**诊断增量轮**，不是最终 clean 构建、目录包或完整 18 档验收；历史红轮不覆盖、不与新轮拼账。

| 检查面 | 本轮结果 | 证据（仓库相对路径） |
|---|---|---|
| Rust 库测试 lib34 | **688 passed / 0 failed / 1 ignored**；行高专测 **7/7** | `target/verify/batch30-context/lib-card-regression-34.log`、`card-line-height-green-34.log` |
| 主程序测试 bin34 | **10 passed / 0 failed**；真实 Card 在 DPI=1/1.5/2 完整包围内容 | `target/verify/batch30-context/bin-card-regression-34.log` |
| UI / types / tools | UI **169/169**，vue-tsc exit 0；tools **169/169** | `target/verify/batch30-context/postfix-35/ui-test.log`、`ui-tsc.log`、`subset/logs/13-node---test-tools_tests.raw.txt` |
| 独立原生数学/父链矩阵 | **102/102**；1392 轴，最大物理偏差 0.5px、容差 1px；**native-only，NOT browser parity** | `target/verify/batch30-context/postfix-35/matrix/native-verdict.json` |
| 实际 CLI 集成 | **13/13**；2 个正控，11 个拒绝均有正确归因且无输出写入；包括合法 manifest 下的错封印/缺封印包 | `target/verify/batch30-context/postfix-35/cli/cli-verdict.json` |
| 前 16 档单轮检查 | **16/16 PASS**；包括 app-full **47 帧 / fails=0**、vline **2/2**、ui **六场景 ALL PASS**；scaffold **42 checks / failed=0** | `target/verify/batch30-context/postfix-35/subset/verdict.txt`、同目录 `logs/` 与 `screenshots/` |
| strict imported-browser layout 对照 | **102 pairs；34 PASS；68 FAIL；总 FAIL** | `target/verify/batch30-context/postfix-35/layout-import/verdict.json` |
| 窗口启动/关闭冒烟 | **suite=all PASS 7/7**；只证明对应窗口可见、标题及正常关闭 | `target/verify/batch30-context/postfix-35/smoke-window.log` |
| scaffold 活窗交互复验 | **两次未完成，均 exit 1**：首次初始画面比对通过后失去前台；第二次鼠标移出检查失败。不能引用旧轮 45/45 冒充本轮通过 | `target/verify/batch30-context/postfix-35/live-scaffold.log`、`live-scaffold-r2.log` |

### Card 与文字链路的修复证据

旧 `live-scaffold-25/scaffold-overlay.png` 的 Card 只有 **360×22px**，正文和关闭按钮在背景条外，而旧 `overlay-visible` 只检查非零，live 与 shot 两侧同错也能过关。本轮没有给示例加固定高度或局部背景，修复的是通用引擎语义：

- `flex:1` / `flex:1 1` 省略的 basis 保留 **0%**，不再写成 0px；显式 `0px` 不变。自动高度的纵向容器与确定高度的均分控制例分别验证。
- Tree 按**元素兄弟**每次重算 `:first-child` / `:last-child` / `:only-child` 标记；Text/Comment 不计，`display:none` 元素仍计。真实 Card 上 padding、分段 border 与 inline Form 尾项 margin 有重排/增删行为锁。这里不宣称支持 `nth-child` 或兄弟组合符全集。
- 行高区分 `Number`、`Px`、`Em`：倍率按消费节点自己的字号求值，em 在声明节点字号确定后转长度，只有长度参与 DPI 缩放。测量、绘制和宿主表单光标消费同一个 `Tree::text_line_height`。`inherit/unset` 清除旧声明，非法数值不覆盖有效值。

修复后的实际离屏 Card 为 **[300,239,360,162]**（960×640，中心 [480,320]）。标题、正文、关闭按钮均在 Card 内；三处内容高度对应的背景采样均为 **[24,24,28,255]**。已查看本轮 `subset/screenshots/shot-ui-scaffold-overlay.png`，背景完整覆盖三块内容，不再是标题窄条。这是本轮离屏场景的实证，**不能替代仍未完成的活窗交互复验、浏览器文字保真或完整 clean 构建**。

红绿证据均保留：`card-flex-layout-red-27.log` / `card-flex-layout-green-28.log`、`card-real-component-red-27.log` / `bin-card-regression-34.log`、`card-structural-red-29.log` / `lib-card-regression-34.log`、`card-line-height-red-32.log` / `card-line-height-green-34.log`（均位于 `target/verify/batch30-context/`）。`card-flex-layout-red-26.log` 是夹具/像素取整问题，不作为 flex 根因红样；`card-line-height-green-33.log` 实际是未适配宿主消费点的编译失败，名称不决定结论。lib30 的 **682/1/1** 旧 Card padding 期望失败同样保留，不能改写为绿色。

### 已闭合与仍缺失的验收

- QuickJS 原先只留 frames-only stack，吞掉 `Unknown layout case` message。五条真实错误路径 RED 为 **35/70 通过、35 失败**，修复后目标 **70/70**，随后重打 bundle，并在 postfix-35 的真实 CLI 中取得 **13/13**。证据为 `target/verify/batch30-context/ops-core-error-diagnostic-KxHRckNE/` 与 `postfix-35/cli/`；原 `native-validation-eBsSrm/verification-result.json` 的 **12/13 FAIL** 保持不变。
- postfix-35 真跑五档 bundle、工具壳、scratch styles、产品 release 构建；生成表与 `crates/crabpad-runtime/src/vline/native-styles.tbl` 逐字节相同，两张规则表哈希未变。`postfix-35/build-before.json` / `build-after.json` 记录实际产物身份，前 16 档检查前后输入哈希一致。**未 clean，不能当最终构建收口**。
- final23 原轮 **15/16**（缺样式报告）及另次 coverage-sheet 复跑的日志仍保留；postfix-35 的 **16/16** 是新产品上的完整子集单轮，不是把历史单项拼起来。
- strict import 重建浏览器参照后，三项来源封印与 `browser-final-23/browser-results.json` 原始采集一致，才复用这些**既有真实测量**与新产品对照；本轮未重新启动浏览器。34 个通过组合为 **17 family × 两种 CSS 宽度（480、960）× 实际 DPR=1**。其余 68 个唯一失败原因均为 `side=browser`、`kind=schema`、`message="Missing envelope"`：DPR=1.5 缺 34 条，DPR=2 缺 34 条。没有放宽 1 物理 px 阈值、缩矩阵或伪造 DPR。
- legacy webref 本轮 **NOT_RUN**，当前脚本的 shell 浏览器启动路径不在 agent 路径执行；完整 **18 项 verify 未完成**，无最终 clean 后验收、package 或 `archive-evidence` 产品收口。红闸不组包。

修复前稳定证据（2027 份原始文件、2029 条校验记录、0 mismatch，明确 **INCOMPLETE_NOT_RELEASE_EVIDENCE**）与本次 Card/行高修复、postfix-35 的新证据均已随 2026-11-19 文档整理清理（git 历史可查），同样标为未收口；不倒填或改变修复前快照结论。

## 有界能力矩阵

“有界支持”指已接入相应解析、布局或绘制路径，并有本批对应断言；不代表任意 CSS 组合均与浏览器一致。下表提到的跨引擎结果仅限上面的 **34 个实际 DPR=1 组合**。Rust 单测覆盖是另一层证据，不能代替缺失的 DPR=1.5/2 浏览器测量。

| 能力 | 本批覆盖范围与判据 | 不应外推的范围 |
|---|---|---|
| 类型化长度 `px` / `%` / `auto` | `backend/crates/crabpad-runtime/src/vline/style.rs` 的 `Dim` 保留单位；在已接线的尺寸、间距与布局属性中消费，不把百分比先伪装成 px。px 控制例逐轴检查。 | 不是所有属性、单位或复杂表达式都已支持。 |
| px padding / margin、负 margin | 简写与边长声明进入布局；`padding-margin-px`、`negative-margin` 检查位置与尺寸。 | 不认证完整块格式化上下文或 margin collapse。 |
| 自动 margin | `margin-auto-block` 的水平居中、`margin-auto-flex` 的可用主轴空间吸收；Rust 对应测试分别断言。 | 不承诺所有书写模式、auto 组合与内在尺寸情况。 |
| 百分比 padding / margin / gap | padding 与 margin 的上下左右百分比按包含块**宽度**解析；gap 区分行列轴。覆盖 `percentage-padding`、`percentage-margin`、`percentage-gap`。 | 不外推到不定尺寸、任意嵌套或完整百分比 sizing 算法。 |
| `content-box` / `border-box` | 宽高是否包含 padding、border 分别验证；四边独立参与盒模型。原始未经过 CSS resolve 的旧工具树有兼容缺省，不能与 CSS 初始值混称。 | 不宣称所有替换元素和 intrinsic sizing 均符合浏览器。 |
| Flex | 显式 row/column、主轴与交叉轴居中、`align-self:stretch`、确定空间均分，以及自动高度 column 的 `flex:1` / `flex:1 1` 省略 basis=0%；显式 0px 控制保留。 | 不是完整 flexbox 一致性认证；空盒浏览器矩阵不包含真实 Card。 |
| Grid 居中 | `grid-center` 验证固定空盒的 `place-items:center`；其它轨道/区域实现各有 Rust 测试。 | 不能由这一个 family 推出完整 grid 排版已通过浏览器矩阵。 |
| 跨表级联与通用选择器 | `backend/crates/crabpad-runtime/src/vline/cssrules.rs` 合并 naive/作者表命中，先 specificity，平手按表源序与表内源序；通用选择器 `*` 及已支持的后代/子级链有行为测试。 | 分表不是 CSS cascade layers；不认证任意选择器、`@media` 或完整 `!important` 优先级。 |
| 四边 border | 上右下左宽度分别到布局；长声明可以减小或清零简写的边，不再取第一边或最大边代替全部边。`border-edges` 与 Rust 布局/文本绘制测试覆盖对应路径。 | 不代表所有 border 风格、圆角与绘制组合均已认证。 |
| `em` 与声明源序 | 已覆盖字号解析后的 em 尺寸、padding/margin 简写与长声明互相覆盖；`em-short-long`、`em-long-short` 检查顺序，Rust 测试另覆盖字号及 DPI 处理。 | 不是所有相对单位、字体环境或样式重排的浏览器认证。 |
| 结构伪类 | `first-child` / `last-child` / `only-child` 消费 Tree 的元素首尾标记；首尾重排、移除、隐藏兄弟、注释/文本锚点与 `:not` 有行为覆盖。 | 不宣称 `nth-child`、`:has`、`+` / `~` 或完整伪类 specificity 已支持。 |
| 行高继承与 DPI | 无单位倍率按当前文本节点字号求值；px/em 继承为长度，em 使用声明节点最终字号，长度仅缩放一次；`inherit/unset`、非法数值不覆盖和 px 覆盖倍率有测试。 | 现有文本管线仍将 used line-height 钳到至少字号，**0 或低于字号的行高不符合完整 CSS**；`normal`、百分比、复杂表达式及完整 inline formatting 未认证。 |
| 文本测量与绘制 | 本批另有 Rust `layout.rs` / `paint.rs` 测试：内容盒起点、不对称 padding/border、flex/grid 匿名文本项、继承 line-height、滚动与裁切等。 | 下述浏览器矩阵是**空盒**，不认证文字像素、完整 inline formatting、字体一致性或键盘/IME。 |

### 百分比 padding 的独立数学口径

夹具的百分比 padding 容器在 `(40,24)`，声明 `width:320px; height:180px; box-sizing:border-box; padding:10% 5%`，包含块宽度为 `W`。左右 padding 各为 `0.05W`，上下各为 `0.1W`；内容高不能小于零，所以外盒 used height 为 `max(180, 0.2W)`，不是永远 180。子盒起点为 `(40+0.05W, 24+0.1W)`。

| W | 容器期望矩形 `[x,y,w,h]`（CSS px） | 子盒期望矩形（CSS px） |
|---|---|---|
| 480 | `[40,24,320,180]` | `[64,72,60,40]` |
| 900（临界公式测试，不新增矩阵 case） | `[40,24,320,180]` | `[85,114,60,40]` |
| 960 | `[40,24,320,192]` | `[88,120,60,40]` |

该公式及 W=480/900/960 的测试不从任一引擎测量结果生成；矩阵仍为 102 组合，不靠改期望或放大容差掩盖失败。

### 明确尚未认证

- absolute 元素查找 containing block 时跨过 static 祖先的完整语义（static-ancestor containing-block skip）；矩阵的 `position-static` 为显式边界。
- **历史 fixed 边界（2026-11-12；2026-11-13已修复视口ICB）**：当时fixed解析为absolute、根盒塌高时bottom落到视口外。后续Fixed独立变体与包含块遍已通过原生反例和Modal/通知矩阵；完整sticky/滚动定位与本文浏览器position-fixed family仍未认证，不能倒填旧102矩阵为绿。
- 完整 `calc()` / `min()` / `max()` / `clamp()`，尤其含百分比的 width/height；`calc-percent-size` 不算通过项。已存在的有界表达式实现不能外推为全量支持。
- 完整 inline formatting、margin collapse、媒体查询、完整 `!important` 级联与 `<style scoped>` 隔离契约。
- 完整键盘导航与 IME。本批布局矩阵没有把这些输入行为算作已认证能力。

## 102 组合究竟检查什么

真源是 `ui/src/scaffold/LayoutFixture.vue` 与 `packages/crabpad-sdk/crabpad/reference/webref/layout-cases.cjs`；比较器位于 `packages/crabpad-sdk/crabpad/lib/layout-parity.cjs`，入口为 `packages/crabpad-sdk/crabpad/reference/check-layout.cjs`。

- 固定 **17 family × 2 宽度 × 3 DPR（1、1.5、2）= 102 pairs**。17 family 为：`flex-row-center`、`flex-column-center`、`grid-center`、`padding-margin-px`、`margin-auto-block`、`margin-auto-flex`、`negative-margin`、`percentage-padding`、`percentage-margin`、`percentage-gap`、`align-self-stretch`、`border-box`、`content-box`、`border-edges`、`flex-grow`、`em-short-long`、`em-long-short`。
- 每个 case 包含 root 与 2–4 个无文本盒。清单保存独立数学期望矩形和明确的 `expectedParents`，不是把某引擎结果录为基准。
- 对每个元素的 x/y/w/h：原生与浏览器**各自对数学期望检查**，两侧之间再检查 parity；`css` / `physical` 必须满足实际 `physical=css×DPR`。最大容差为 **1 physical pixel**，不是 1 CSS px，更不是旧 webref 的宽松几何阈值。
- 父链也**逐侧对 `expectedParents` 检查**，不能靠两引擎同错通过。例如两侧都把 `row-a` 错挂到 root，仍必须失败。父链合同缺字段、多 ID、漏 ID、非法目标或循环都拒绝。
- schema、run、fixture hash、case、真实视口、真实 DPR、元素集合、矩形有限数、单位、运行时错误及当前原生规则表/bundle provenance 都必须符合合同。缺失浏览器记录按其具体 case/DPR 记 FAIL，不缩小分母。

## 使用真实浏览器结果导入（不由 shell 启动浏览器）

以下是验证工具的使用说明，**不是本轮已经全量执行的命令记录**。先确保当前原生二进制、bundle、规则表及浏览器构建输入配套；构建步骤仍见 `ui/src/scaffold/README.md`。SDK/agent 路径只由批准的浏览器 SDK 采集真实结果，不能为了跑闸门转去 shell 启动浏览器。

`packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs` 生成真实 DOM runtime 使用的页面与 `sources.json`；页面的 JS/CSS URL 带产物 hash query，并带 SRI。采集器从运行时 `view.__layoutBuild` 读取三个 seal 字段，记录实际视口、DPR 和 DOMRect。发现缓存件或完整性错误应保留为错误、修复后重采，不可删除校验或把当前构建 metadata 填回旧记录。

### 输入合同

`--browser-results` 接收一个 JSON **index**，不是单条 case 结果或随意拼接的 DOM dump。index 要有：

- `schemaVersion:1`、采集时的非空 `runId`、`sourceHash`（夹具源码 SHA-256）。
- `browserSourceHash`、`browserJsHash`、`browserCssHash`，均为采集页面实际 runtime seal 的 64 位 hex SHA-256。
- `results`：真实采集到的 case envelope 数组。**每条**都保留同样的 schema/run/fixture/三个 browser hash，以及 `caseId`、真实 `viewport:{width,height}`、实际 `dpi` 和测得的 `rects`（含 `id`、`parent`、`css`、`physical`）。

三个 browser hash 必须每条与 index 一致，并与检查器**本轮重新构建**的 source/build-input seal、JS、CSS hash 一致。重复 case/DPR、未知 case、非法 DPR、缺文件、格式错误、运行时 error 或过期 identity 都 FAIL；不回退启动 Edge。合法但缺部分 case/DPR 的 index 仍遍历全部 102 pairs，并为缺项逐一记 FAIL。

不能补造 DPR=1.5/2 envelope，不能把采集声明的 DPR 当实测 DPR，不能给旧 capture 事后补 seal，也不能给部分结果添加“已通过全矩阵”的结论。只有全部必需实际记录与断言通过，才可能得到总 PASS。

### 命令（仓库根）

```text
node packages/crabpad-sdk/crabpad/reference/check-layout.cjs --browser-results <实际capture index.json> --out <新的target子目录>
```

将两个占位符替换为已有的真实 index 与尚未使用的输出目录；输出必须在 `target/` 之下，已有非空目录会被拒绝。显式 `--browser-results` 优先于 `CRABPAD_LAYOUT_BROWSER_RESULTS` 环境变量，检查器复用输入 `runId`，只跳过浏览器二进制发现/启动，**仍运行全部原生 case 并执行比较**。

本次复验仍使用已有真实输入 `target/verify/batch30-context/browser-final-23/browser-results.json`，新产品对照输出为 `target/verify/batch30-context/postfix-35/layout-import/verdict.json`；早期 `layout-import-24/verdict.json` 保留不变。这些不是永久绿色基准：源码、实际构建输入及生成 JS/CSS 三项封印必须先由新构建严格核对，错配时拒绝复用并重新真实采集，不能事后补封印。每轮 `verdict.json` 保留 `browserResultsHash`（导入文件精确字节 hash）、浏览器三个 hash、原生 exe/表/bundle hash。

`--edge` 仅保留为可接受的兼容参数，不再启动任何浏览器。必须提供 `--browser-results` 或 `CRABPAD_LAYOUT_BROWSER_RESULTS`；缺导入时不会起原生测量进程或写入一套看似正常的矩阵。部分实际导入不会消除缺失 DPR 组合的 FAIL。

### source seal 的证明边界

seal 约束的是**有界夹具、明确源码与实际构建输入，以及生成的 JS/CSS**；runtime metadata、hash query 与 SRI 帮助识别错配和陈旧缓存。它不是完整供应链证明，不证明采集操作者、浏览器安装、操作系统或任意依赖发布来源可信，也不能把手工伪造的测量变成真实测量。

后续独立验收仍需在前台、指针均未受干扰的桌面上完成新产品活窗交互复验，补齐实际 DPR=1.5/2 浏览器测量与 legacy webref，并执行完整 clean 构建、总闸门及后续打包/产品证据归档。CLI、UI/类型、coverage-sheet 与离屏 Card 的本轮复验已通过，不再列为未跑项。**本轮按用户要求关闭，不继续执行上述后续事项**；事实结论仍为本次有界修复与原生验证通过、活窗交互未完成、浏览器测量仅部分通过、总矩阵 FAIL、完整验收未完成。
