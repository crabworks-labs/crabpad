# 组件库与渲染兼容边界

更新：2026-11-29（SDK 工具归并）。当前 Rust 实现位于 `backend/crates/`，CrabPad 专项工具在 `packages/crabpad-sdk/crabpad/tools/`；Rust 探针由运行时自己的 examples/tests 持有。下文带日期的批次数值是历史结果，不是本次重新验收；完整 SDK 验收仍未完成。

> **证据留痕说明（2026-11-19）**：本文引用的历史证据已随文档与构建目录整理清理，不再在盘上；各批次结论文字保留为历史记录，git 历史可查。当前验收口径见 `docs/build-release/design.md`。

## 先说结论

- **运行时不依赖 Chrome、Chromium 或 WebView2。** 链路是 Vue runtime-core → 原生节点操作 → QuickJS → Rust/Taffy/cosmic-text → wgpu/winit。浏览器只用于开发期对照验证，不是安装或运行产品的前提。
- **渲染内核不限定 Naive UI，但现成组件适配与样式提取明显面向 Naive UI。** 能渲染普通 Vue 组件，不等于任意 Web 组件库可直接替换。
- 产品内预览入口仍为 `ui/src/scaffold/App.vue`；`ui/src/index.ts` 精确公开十项源码导出（原八项加 AppNotificationProvider/useAppNotification），依赖 Vue 与原始 Naive UI 组件的运行时代码。独立 starter 默认使用 `src/crabpad.vue`，可在 `crabpad.config.cjs` 中选择项目内 `.vue` 或 `.js` 组件；构建别名目前指向复制的 native barrel，但未验的内部别名不等于已支持；不启动编辑器/会议服务。无 Chrome 依赖与无 JavaScript/组件库依赖是两回事。
- 独立 `init/dev/build/run/package`、外置样式和 Vue HMR 已有开发态实现与真实作者用例；不是只有点击的旧预览切片。完整输入、CSS 合成/动画、消息矩阵、许可/干净机器和轻量指标仍未形成完整验收。

## 已有作者链路

```text
ui/src/scaffold/App.vue
  ├─ import { ref } from 'vue'
  └─ import App* from 'crabpad-ui'
       ↓ SFC + esbuild（packages/crabpad-sdk/crabpad/build/build-ui.cjs）
target/bundles/ui-bundle.cjs
       ↓ VlineApp::new_scene / VlineWindowApp
QuickJS + Vue runtime-core
       ↓ ops / resolve / layout / paint / input
Rust 原生窗口
```

上图是产品内预览，不是独立项目的默认入口。它的使用命令与静态样式重编顺序见 [README](README.md)。独立项目由 `packages/crabpad-sdk/export/create-scaffold.cjs` 生成，默认入口为 `src/crabpad.vue`，由 `crabpad.config.cjs` 选择 `.vue` 或 `.js` 组件；通过项目内 `native/cli.cjs` 执行 dev/build/run/package。bundle、作者样式、组件样式和清单作为同一 generation 落 `target/build/`，不要求每次 CSS 修改重编 Rust。模板/CSS 更新使用 Vue HMR，script/模块身份变化按明确的重挂载语义重置状态。

## 哪些组件库能用

| 来源 | 现状 | 接入前必须验证 |
|---|---|---|
| 自写 Vue 3 组件，使用已支持标签、CSS 与交互 | 已有真实渲染、响应式和点击回流 | 具体 CSS/DOM/输入/定时依赖；新增组件的实际行为与绘制 |
| `crabpad-ui` 产品预览页十项导出 | AppButton、AppCard、AppSwitch、AppSelect、AppConfigProvider、appDarkTheme，加Message/Notification的Provider及use函数 | 通知已增加真实多位置/主题/DPI/动画/hover矩阵；完整消息/控件参数与独立starter的更大barrel不据此认证 |
| Naive UI 其他组件 | 不能仅补 export 就宣布支持 | 深路径解析、CSS 提取清单、Transition 钩子、定时器、焦点、滚动、Teleport 与 DOM 操作 |
| Element Plus、Ant Design Vue、其他 Vue 组件库 | 没有完成适配与验收 | DOM 查询/事件委托、运行时 CSS 注入、弹层定位、CSS 子集、焦点与键盘链路；可能需要库专用适配 |
| Headless Vue 组件 | 无外观不代表无 DOM 依赖 | focus trap、aria 状态、键盘导航、事件传播、Teleport、滚动锁 |
| React、Svelte 等非 Vue 框架 | 没有现成宿主适配 | 分别实现 renderer/compiler/事件与生命周期适配；复用 Rust 绘制底座不等于换 import 即用 |

产品构建将 `vue` 指向 `packages/crabpad-sdk/vue-native/vue-native.js`；生成项目使用同一适配的 `native/vue-native/` 副本。两者均禁止 `@vue/runtime-dom` 进入原生包。Naive 使用组件级 ESM 深路径；`css-render` 的运行时挂载由适配层接管，样式依赖构建期提取，而不是任意网页 `<style>` 都能自动生效。

关键实现：`packages/crabpad-sdk/build/ui-build-plugins.cjs::{nativeVuePlugin,naiveEsmPlugin,createVueSfcPlugin}`、`packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs`、`packages/crabpad-sdk/vue-native/{vue-native,cssr-native}.js`。

## CSS 与视觉效果：已消费不等于浏览器完全一致

下表中的缺口来自当前代码审查。未列为本轮动态复现的反例，不冒充已运行的红样。

| 能力 | 当前实现 | 明确边界 |
|---|---|---|
| 常用块/Flex/Grid、盒模型、px/%/em | 有真实解析、Taffy 布局和数学断言 | 空盒矩阵只覆盖列明的 family；不是完整 CSS 认证 |
| 外阴影 / inset | 独立 80B 阴影流保留统一圆角快速路径；四角/椭圆外阴影与 inset 复用共享 caster/owner 曲线遮罩，正负 spread、透明本体挖空、DPI 与祖先裁剪有真实 GPU 回归，Quad 仍为48B | 圆角实体边界与空洞有行为反例；模糊是有界距离衰减，椭圆距离为近似，不宣称完整 Gaussian 或跨引擎逐像素等价 |
| opacity | HTML 与有界 SVG DOM/innerHTML 内部组：后代先合成再乘一次 alpha；SVG形状先合成fill/stroke；嵌套、裁剪、文字、图片、阴影已有GPU反例与回归 | 已修分数端点scissor、脏行bounds缓存、实际纹理格式预算；SVG内部六项与原21颜色断言通过。未认证全部SVG语法、复杂跨层合成及完整性能预算 |
| transform | 已接通2D translate/scale/rotate/skew/matrix、顺序组合、px/%原点与DPI；绘制、DOMRect、逆命中及裁剪同源，DOM布局尺寸单独回传；变换字形有独立双线性采样真值；initial/unset重置、显式inherit与非有限组合隔离已补；有界 affine `translate(calc(px + %))` 在自身盒布局后求值，Naive通知三DPI中点实证 | 2D列表最多128函数、绘制变换最多32层；仅零z的translate3d作为平面等价支持。calc限有限px/%加减，不接受乘除/嵌套/其他单位；3D/perspective、transform-box、完整calc与revert-layer仍有边界；产品/活窗验收另记 |
| 层叠与命中 | 正/负 z 子上下文按所属 frame 排序；负层在自身背景之上、普通流之下；paint/click/deep-hit 与祖先裁剪同源，有三DPI联合像素/命中回归 | 不外推完整 CSS 层叠语义；非定位 z、完整 SVG 嵌套坐标和外置编辑器跨组合成仍有边界 |
| overflow / 圆角子树 | 矩形裁剪与提升层祖先恢复；四角 px/%/em、slash 椭圆语法、长短写顺序与同系数半径归一已接通；合成遮罩、背景/边框/阴影/outline/图片裁剪与逆命中消费同一角几何 | 四角13项真实GPU/数学回归含非方形50%椭圆、彩色弧段、透明中心、继承/DPI、过渡中点和零边宽反例；不外推完整CSS圆角/overflow组合，产品与活窗终验另记 |
| 图片 / 外部 SVG | 外部SVG有界子集已复用共享矢量绘制器；后台预解析根样式/内部组/几何，自然尺寸与viewBox分开；fill/contain/cover/none/scale-down、object-position、内容圆角与变换裁剪已有三DPI回归；图集降采样保留原尺寸、缺图索引保留空槽；load/error与只读complete/currentSrc/naturalWidth/naturalHeight已接通；JPEG按EXIF IFD0方向1–8转正；GIF/WebP有界帧合成、循环与截止调度 | 图片显示20项、事件JS11项及真实Vue/QuickJS/后台解码/离屏回退有行为回归；JPEG7项、动图14项与可见性2项，完整运行时495项通过。外部SVG限64KiB/128元素/8层/8192点；动图限256帧/32MiB多帧RGBA、最短20ms，隐藏暂停、同src共享相位。srcset/new Image/decode、PNG/WebP方向仍未完成；不宣称完整SVG/EXIF或浏览器级动图语义 |
| 内联 SVG 颜色 | CSS/展示属性按优先级进入 fill/stroke；HTML祖先与g/path继承currentColor，局部颜色、rgba及填充/描边透明度有真实GPU回归 | 默认黑与none保留；innerHTML有界组栈仅解析展示属性/inline及变量，不为markup后代跑全CSS选择器；内部组已接共享离屏合成，不实现SVG滤镜或完整颜色/几何语法 |
| transition | 实例级Rust时间轴，目标与呈现分离；delay/easing/取消/反向、47项typed插值入口（含 signed letter-spacing、四边颜色与四角半径）、结束事件与三宿主截止已接通；百分比尺寸数学端点在同一包含块中求值后混合 | 有界支持而非完整CSS：32项列表/24h时间/8192字符；auto及不兼容类型离散；数学表达式及连续打断有独立深度/节点预算。减弱运动已有作者GPU矩阵，合成线程动画、活窗时长/CPU仍未终验 |
| animation / keyframes | `@keyframes` 具备同名定义边界、from/to/百分比与逐段 easing；animation 简写及8个longhand、列表身份/重复名/参数更新、累计迭代时间、fractional fill、隐藏取消与暂停恢复已接；字距与百分比尺寸数学同样进入原生采样 | 有界：最多32列表项、24h时间、128定义、单帧迭代追补最多256事件；普通作者GPU中间帧与prefers-reduced-motion已验，不外推animation-composition、完整CSS颜色/类型或活窗时长/CPU |
| Vue Transition / TransitionGroup | 直接import与SFC共享runtime-core `BaseTransition` 与原生类/帧反馈；普通作者专属夹具已验证appear、v-if/v-show、取消、keyed增删及真实FLIP，祖先scale1/1.5×DPI1/1.5/2共84阶段PNG | 无move规则/无opacity规则两负控各自真实失败；不是仅数值样例。复杂class-only transform、组合mode及全部减弱运动组合仍按具体用例验收 |
| visibility | `visible/hidden` 继承、可见子项重开、布局保留但绘制/命中跳过隐藏自身；HTML hidden/input hidden 不建盒 | 有定向行为回归；`collapse` 和全部 SVG/布局组合不作完整标准承诺 |
| outline / outline-offset | 实线空心环：solid/none、px 宽度、正负偏移、currentColor、变量/calc、DPI及四角几何；不占布局、不扩大命中区，受祖先裁剪 | 原5项与四角outline真实GPU回归；dashed/dotted/auto 与显式 inherit 未支持；不外推完整规范 |
| 四边 border | 独立上右下左颜色/宽度；border-color一至四值展开、长短写覆盖、最终currentColor、原子拒绝非法值、各边过渡/关键帧与空心半透明绘制同源 | 6项边框合同与曲线彩色边负控；仅solid/none/hidden，不认证dashed/dotted或完整CSS边框样式 |
| user-select / 静态选区 | auto/text/none/all与-webkit别名、祖先auto used-value及显式text重开；独立宿主真实按压/拖动、Unicode字素、复制、Ctrl+A/Esc、卸载/文本改变/焦点切换撤销；共享塑形与高亮 | 当前一个文本拥有者内的选区，不提供跨节点DOM Range、完整浏览器Selection或contain；系统拖动/复制活窗另验 |
| 作者 CSS 诊断 / 撤销 | 名称台账独立于值 parser；supported/bounded/unsupported/invalid回到原SFC文件/行/列/选择器，非法作者CSS拒编，非法inline值保持旧有效声明，撤销清理em/math并回到级联 | 名称覆盖率只证明登记，不能认证空分支；var在元素环境后定值，不把未求值状态当支持证明 |
| filter | 认名但不消费 | 不可当作已支持；声明被接受不是能力证明 |
| white-space / text-overflow | 显式 `display:block`、直接持有文本且无非注释子节点：normal/nowrap/pre/pre-wrap/pre-line 与统一塑形；保留空白的块容器唯一文本子节点也复用全源字形与行位置。normal/nowrap按CSS折叠，不拆NBSP；pre不软换行，pre-wrap/pre-line保留空行，单行hidden省略号复用塑形 | 定向16+3项通过，normal/pre-wrap换行用最终未取整宽度，省略号仍按精确可见宽度；原始文本/DOM身份不变。日志长行的静态 pre-wrap 路径验证了 `overflow-wrap:anywhere` 的超宽长词字形断行；行内混排、normal/nowrap文本子节点、匿名flex/grid及完整 min-content 行为不据此认证 |
| letter-spacing / 文本装饰 | signed px/em字距、normal/继承、静态与输入塑形/光标/命中、transition/keyframes同源；下划线/上划线/删除线、实/双/点/虚/波浪样式、currentColor与祖先传播、thickness/offset、DPI和GPU组透明裁剪已有行为测试 | 不认证完整inline formatting或装饰skip-ink；波浪为有界列细分，非浏览器逐像素等价。输入是替换控件，仅消费自身装饰；未列相对单位/完整文本装饰动画不外推 |
| absolute / fixed / sticky | absolute包含块跨static祖先、fixed视口与transform包含块；fixed后代不跟普通祖先滚动。sticky保留流内占位，在最近滚动视口约束top/bottom/横向及px/%/有界calc，父容器末端、重建与同帧paint/hit/DOMRect已有测试 | fixed裁剪祖先的完整CSS例外与全部书写模式仍未认证。sticky限当前水平书写/盒布局模型，不声明完整table/grid区域、margin边界或浏览器同源实测 |
| 百分比尺寸 min/max/clamp | width/height及min/max尺寸保留类型化数学树，布局按实际包含块定值；嵌套min/max/clamp与affine calc、DPI、static祖先/fixed、关键帧及端点分支切换均有反例回归 | 作者表达式≤4096字符/128节点/16层，连续插值≤1024节点/32层；calc仅px/%加减。无完整内在尺寸循环、任意单位、grid数学轨道或calc乘除认证 |
| :active | 共享状态/选择器与独立宿主已接通，目标和相连祖先随主键按压激活；几何回调引起的禁用/移除也在呈现前清理 | 定向红绿测试与复审通过；产品宿主仍传 None，活窗验收及其他输入设备不外推 |

实现定位：

- `backend/crates/crabpad-runtime/src/vline/style.rs::Style::apply`：属性解析与认名空分支。
- `backend/crates/crabpad-stylec/src/css.rs` 与 `table.rs::keyframe_rows`：规则提取、关键帧主体与定义边界编码。
- `backend/crates/crabpad-runtime/src/vline/paint.rs::{paint_frame,walk_inner}`：上下文、alpha、clip、阴影路径。
- `backend/crates/crabpad-runtime/src/render/quad.wgsl`：阴影 coverage 与 SDF 衰减。
- `backend/crates/crabpad-runtime/src/vline/layout.rs`：frame/flow 的命中顺序与裁剪传播。

有界布局矩阵、DPI 缺测和历史记录见 [CSS-SUPPORT](CSS-SUPPORT.md)。其中原生 102 组合通过与浏览器只取得部分 DPR 的结果必须分开陈述。

### 静态选区与文件拖入（2026-11-13，开发增量）

- 静态选择与input/textarea选区分开：Rust保有字素安全范围，`document.getSelection()`只读回当前文本/UTF16偏移；`removeAllRanges()`也要等宿主确认。文本归一化与paint使用同一塑形宽度、字距和行对齐，滚动后的仿射逆命中三DPI通过。当前限一个文本拥有者，不提供跨节点Range编辑；产品主壳尚未接普通静态选区宿主状态，不能把独立starter合同外推给产品。
- Windows文件拖拽经winit的HoveredFile/Cancelled/DroppedFile；采样OS客户区物理坐标，仅拖拽期间有16ms截止，取消/隐藏后回Wait。`dragover.preventDefault()`才允许宿主后台快照，批次≤32、单文件≤8MiB、已存快照总计≤64MiB；路径必须绝对、无`..`/链接/目录/设备，原路径不传给JS。组件拿只读name/type/size/lastModified与本runtime本代次句柄，`text()`只接受UTF-8、`arrayBuffer()`保留原字节、`release()`回收；没有任意路径IO或网络读取。
- 文件读取请求按一帧有界批量编码，防止Tree同名prop只留最后一项导致并发await丢失；队列满/坏文件给可读失败。已卸载/隐藏目标的晚到入站只回收本次未发布句柄，不撤销此前已交付文件；重挂载先改变generation，旧回调不能进入新组件。
- 新普通scoped Vue SFC经esbuild、共享stylec、真实QuickJS/FileWorker跑通静态选区、`@dragover.prevent`、两项并发读取、响应式文本上树和卸载。最新定向：独立宿主84/84、文件快照9/9、worker3/3、Windows只读坐标1/1、user-select4/4；相关JS35/35。原始证据在`target/tmp/native-file-selection-final-r12.log`、`native-file-selection-js-final-r6.log`、`native-file-author-fixture/run.log`；红样同批留在`file-drop-contract-red-r2.log`/`file-drop-host-batch-red-r4.log`/`starter-file-concurrent-red-r3.log`等。这些尚未新封印归档或clean release，不替代产品完整闸门、真实Explorer拖入、活窗选区/IME、许可与性能验收。

### 图片事件合同（2026-11-10，开发态）

- 图片源变化立即清空旧自然尺寸并置 pending；无源的 complete 为 true。普通 `@load/@error`、事件属性及 addEventListener 共用事件通道，先更新元数据再回调；事件不冒泡、不可取消，捕获仍生效。
- Rust 资源上下文/代次与每节点源请求号共同隔离晚到结果；已卸载节点或整棵应用不再收到回调。普通重绘和缓存回收不会重复触发同一次终态。Vue 微任务在每张图片回调后排空，再检查后续目标，避免回调卸载另一张图后仍向它投递。
- 活窗口仍由后台 ImageLoader 读取/解码，UI 线程仅投递事件和重排。`--check/--shot` 的离屏工具最多执行 8 轮解码与回调收敛；error 换备用图、load 再换图都可完成，不收敛则可读非零退出且不留下成功 PNG。
- currentSrc 目前读回选定源字符串，不提供浏览器完整 URL 归一化、响应式图片选择或 new Image/decode API；用户不能给只读自然尺寸赋值来伪造解码结果。
- 本轮 UI296/296、vue-tsc0、runtime471/0、workspace库743/0/1、产品入口15/15；独立入口60/61仍受选区宿主安全阻塞。完整闸门15/18（tools453/454、产品47帧/V线2/组件6通过；缺浏览器6帧和102pair），337输入前后无漂移。
- 普通作者页 r1 真红为备用图空白/按钮溢出，r2 直接看图已显示96×64备用图且布局恢复；不冒充活窗点击、完整分发或clean release验证。证据归档已随 2026-11-19 文档整理清理。

### JPEG 方向信息（2026-11-10，开发态）

复用现有 zune-jpeg 的 EXIF 数据，只读 TIFF IFD0 的 Orientation（SHORT/count=1），支持 II/MM 端序与1–8。缺失方向按1；非法头、越界偏移、截断、重复或非法方向给可读JPEG EXIF错误，不遍历缩略图IFD1及其他元数据值。后台旋转/镜像解码RGBA，方向5–8交换自然宽高；图集降采样和load元数据仍同源。

非正方形六色JPEG逐像素独立置换、三DPI图集、普通Vue作者load反馈均通过；作者八方向图由当前助手直接核验。runtime478/0（31targets）、workspace743/0/1；完整闸门15/18（tools454/455仅选区，产品47/V线2/组件6通过，缺官方6帧/102pair），340输入前后无漂移。首轮已有SVG测试在adapter创建处NotFound而非像素断言失败；同一exe三轮11/11及后续全量478通过，**未据此宣称偶发根因已修复**。原始失败与本轮证据已随 2026-11-19 文档整理清理。不外推完整EXIF、颜色管理、PNG/WebP方向或活窗认证。

### GIF/WebP 动图（2026-11-10，开发态）

- 现有解码库在后台合成全部允许帧；每图最多256帧、多帧RGBA总计32MiB，超限或坏后帧整图可读失败。单帧保持静态图原限制；GIF透明像素/恢复上一帧/清背景、WebP透明混合/清背景已有反例修复。背景处置按透明画布，最短帧间隔20ms，不宣称所有浏览器的细微兼容策略。
- 帧选择由Rust Instant驱动，有限播放停末帧，无限播放直接计算当前帧，不按错过的帧逐项补跑；JS load只在资源就绪时触发。新挂载DOM节点可接收一次缓存load，不是每帧新load。
- 同一资源共用播放相位；可见源集合之外暂停，恢复继续，不按每个IMG独立重头播放。图集键包含资源代次及独立frame域，不与静态源名字碰撞。
- 三个宿主接同一present_at帧/键快照与截止调度；离屏固定首帧。窗口遮挡与尺寸非零分开记账，交错事件不能错误恢复。可见性是复用变换/裁剪计划的保守AABB，圆角角隙或被不透明兄弟覆盖不作精确遮挡剔除。
- runtime495/0（33targets）、workspace743/0/1、产品bin16/16，native63/64仍为旧选区阻塞；完整15/18（tools455/456、产品47/V线2/组件6通过，缺官方6帧/102pair），345输入无漂移。
- 真实Vue/QuickJS/worker/GPU固定时刻、多图有限/循环/卸载重挂载测试通过，主助手直接查看四张关键帧。普通作者候选已构建，但官方Computer Use启动被SmartScreen“发布者未知”阻止；未点仍要运行/未改启动方式。**本轮真实活窗播放、CPU与输入验收仍阻塞**。证据已随 2026-11-19 文档整理清理。

### CSS keyframes / animation（2026-11-11，开发态）

- `@keyframes` 经 stylec 编译进作者/组件规则表（`@name\t进度基点\t属性\t值` 行）：from/to/百分比、逗号共享块、非法与越界选择器按规范丢弃、`!important` 拒绝；同名定义后者整体替换，四表按 ua→components→author→theme 合并。
- `AnimationTimeline` 与 transition 同合同：目标/呈现分离、动画在声明生效帧起跑（不从页面加载起算）、同名不重启、换名 cancel+reseed、alternate/alternate-reverse 按迭代奇偶、fill none/forwards/backwards/both、play-state paused 冻结且暂停时长不计时、start/iteration/end/cancel 经真实 QuickJS `animationEvent` 派发（白名单校验、冒泡不可取消、已卸载目标不投递）；隐藏窗口暂停恢复、离屏固定基线值、卸载即清。
- CSS 级联顺序：动画呈现先应用、transition 后应用（transition 胜）；三宿主截止取四源最小（JS/图片/transition/animation），动画结束后回到事件驱动空闲。
- 真实普通 Vue SFC scoped CSS 作者夹具（@keyframes 脉冲图块红→蓝、fill forwards）在 DPI 1/1.5/2 共 24 张固定时刻 PNG，关键帧中间色与宽度/旋转过渡同一快照；主助手直接查看 frame-0（红）与 frame-3（紫中点）。
- 初始切片的 runtime 542/0、workspace 751/0/1、native bin65/1 和15/18闸门是历史记录，后续修正见下一段。旧文档的 `UI 299+6` 不可当独立全量总数（定向文件含既有测试），`37 targets` 不代表新增后当前分母；其归档包含累计前一切片文件，不能当后续同代源码封印。

### Vue 生命周期 / keyframes 整体修正（2026-11-11，开发增量）

- 直接import和SFC统一原生Transition出口；类/appear/manual done/explicit duration/v-show取消、作者class/style更新、Group keyed增删/真实帧后FLIP及卸载有行为回归。默认完成只由Rust时间轴的宿主帧确认：目标类尚未应用、展开测量待消费或帧仍有运动时不能结束；短属性 end/cancel、子节点事件或JS时间推进不能越过较长的原生运动。显式duration与手动done仍按各自合同完成，不解析作者CSS猜时长或安装固定5s看门狗。
- keyframes补齐正delay/零时长、参数更新与列表匹配、fractional fill/累计迭代时间/同名定义边界/逐段easing；关键帧变量使用元素级环境。Naive的4个、产品5个定义与生成器逐字节对账；真实波纹t60ms透明度0.3/扩散2.25px/颜色及两个loading quarter-turn、移除后无截止通过，缺主体静态负控保留。
- 截图由显式冻结的FrameClock按16ms推进真实JS/CSS/layout/frame feedback（最多128帧，超限FAIL）。真实运行仍是默认Rust单调时钟。产品callback在同帧删除input时同时清focus/IME，保留离场期间焦点。
- 工作区库753 passed/1 ignored（产品422/runtime307/stylec24），runtime integration40 targets/258 passed，UI318/318、vue-tsc0、产品bin17/17；这些分母独立，不简单叠加为全仓总数。完整verify首轮13/18，后两轮15/18：产品47帧/fails0、V线2/2、组件6/6（Scaffold57/57）；tools456/457仅脱仓选区红。两条浏览器闸门仍缺官方6帧/102pair，未变成skip。
- 同代363输入前后0漂移，1184文件/94,809,137字节归档逐文件0 mismatch（证据已随 2026-11-19 文档整理清理）。这是开发增量证据，不是clean release或SDK终验。
- 新普通Vue生命周期/GroupGPU专用示例仍被安全钩子拦截，不借已有CSStransitionGPU替代真实FLIP；消息夹具冻结时钟接线被拦，恢复后仅用原路径128帧有界条件等待（真实QuickJS7/7）。SmartScreen活窗、reduced-motion、通知/控件矩阵、性能、许可/干净机器及其他平台保持未完成。

### 控件第一批与尺寸链（2026-11-12，开发增量）

- `packages/crabpad-sdk/tests/fixtures/controls.vue` 是普通 Vue SFC：原 Button/Card/Checkbox/Radio/RadioGroup/Switch/Tag 对象、props/slots/v-model 与作者状态；`AppConfigProvider` 注入真实明暗主题，不以页面颜色冒充组件主题。普通与 primary 共用计数处理器，disabled/loading 同一处理器不得执行；Radio 不含作者 click 改状态的绕行。
- SVG 单轴声明（含 `%`）保留 viewBox 比例给 Taffy，在真实宽/高定值后求 auto 轴；两轴都无声明保留现役裸图标回退，显式双轴不被改写。14×100 越界、单轴 28×40 与 GPU 盒外着色三条红样 → 三DPI几何/像素/命中绿。
- `border-radius` 单值百分比在当前统一圆角路径按 used box 求值，继承、unset、百分比动画、阴影/outline/图像/祖先裁剪与命中同源。三条新行为红绿及圆角家族12项通过；**非正方形百分比椭圆与四角半径仍不宣称标准兼容**，多值不再静默取第一值冒充支持。
- 真实 label 的显式 `for`/隐式 control 激活经过统一事件通道；checkbox/radio pre-activation、preventDefault 回滚、按 name＋form＋根范围的互斥、disabled 与交互后代不转发有8条行为红绿。它是 DOM 交互规则，不是产品桥或前端业务；本批未认证系统键盘/焦点默认行为。
- Radio 内点原为上游 `::before`。原生构建仅对该模块的精确锚点展开真实装饰节点，css-render 提取的三条原规则映射为后代选择器；组件 identity、onChange 与原 node_modules 不变。源码/样式锚点缺少或重复拒编，通用引擎仍不支持任意伪元素。
- 有界 `width/height:calc(px + %)` 保留加减系数，布局重算实际包含块，再由同一呈现树绘制/回传/命中；支持同类型表达式中点。无乘除/嵌套/其它单位或完整 min/max/clamp 声明。现役 em 挂账与旧 calc-inset 行为不删除。
- 六组合＝明暗×DPI1/1.5/2，六阶段36PNG；真实 QuickJS/CSS/GPU 的状态、Radio内点/阴影、中心点击、keyed Tag 身份、卸载清理通过。移除checkbox43条和Radio checked3条规则分别非零失败。矩阵解析器另有12条正/负控，不靠数量相同掩盖漏例、错主题或错DPI。
- 本切片运行时库309/309、UI386/386、vue-tsc exit0；完整集成分母、产品总闸门与封印另留在 `target/verify/controls-20261112-r2-svg-sizing/`。主助手直接看图确认圆形Radio与复选框图标不越界。**尚未 clean release、完成全部控件/键盘/活窗/浏览器/性能验收或SDK终验。**

### 控件第二批：NInput/textarea 作者矩阵（2026-11-13，开发增量）

- `packages/crabpad-sdk/tests/fixtures/inputs.vue` 是普通 Vue SFC：原 NInput（default/textarea/disabled/readonly 变体）、v-model、明暗主题注入；焦点/输入事件经宿主 input 通道（载荷与 native bin `focus_node`/`commit_input` 同形）。六例＝明暗×DPI1/1.5/2，六阶段36PNG：聚焦态（focus 类、state-border 焦点色=上游 primaryColorHover、caret 上屏）、输入往返（Insert"Hi 好"→v-model、`__inputValue` 绘制、占位符让位）、字素退格/全选替换、禁用不可聚焦/只读编辑被拒且无 input 事件、textarea 多行值与卸载清理。GPU：caret 像素≈值前景色且与合成底色对比>0.2（暗色 caret 是亮的）；字形墨水与可见底色差>60。负控删 104 条 n-input 规则照红。键盘编辑核心（Home/End/Ctrl 系/IME）由 native bin 单测持有，本批不重复认证；活窗键盘/IME 未验。
- 三项引擎级修复（各有红样）：① host-shims 补 DOM 事件构造器族——QuickJS 无 `InputEvent`，naive Input 的 `e instanceof InputEvent` 首步即 ReferenceError，v-model 输入链断；桩只承诺可实例化/可 instanceof/init 落位，派发事件仍是普通对象。② CSS specificity 计分修正（stylec + 提取器两侧）：属性选择器/伪类与类同权、伪元素按元素——此前组件 `.a.b`(2000) 压过作者同权 `.c[attr]`(1000)，浏览器平手由源序决、作者后到胜；产品表 220 行 spec 随之修正，产品三套截图全过。③ `::placeholder` 声明通道：提取层重编码为 `__placeholder-color`（naive 上游用它隐藏原生占位符、由 placeholder span 接管显示，此前伪元素被静默丢弃导致双份占位符）；引擎声明优先、缺省 0.62 降透明不变，透明声明不产字形行，caret 恒用值文本色。
- 本切片同代：workspace 库 756/0/1（+stylec spec-scoring 2）、UI 389/389、vue-tsc 0、inputs 闸门 1/1；完整 verify 15/18（产品47帧/V线2/组件6；三条红均为已登记阻塞）。证据归档已随 2026-11-19 文档整理清理。**尚未 clean release、未认证 Select/Slider/Menu/Modal 键盘矩阵、活窗键盘/IME、reduced-motion 或 SDK 终验。**

### 控件第三批、滚动回流与媒体条件（2026-11-13，开发增量）

- `overlays.vue/overlays.rs`：明暗×DPI1/1.5/2，共36阶段PNG；原 NModal 的 Teleport、mask clickoutside、Escape、堆叠遮挡、顶层/底层各自关闭和卸载通过；NSlider 实际 rail 点击、跨目标 document 拖动、松开不再响应、宿主 handle focus 与方向键步进、disabled 指针/键盘拒绝通过。正式闸门逐阶段/主题/DPI/文件名校验，另12项账目反例；移除Modal/Slider样式两负控非零失败。Modal初始焦点、背景焦点拦回与Escape返回 opener已真实QuickJS/native矩阵验证；系统AX与活窗输入仍另记。
- 元素身份由实际节点原型链表达（HTML/SVG不混，文本/注释不是Element），补childNodes/nodeName/tabIndex与HTML属性名不分大小写。vueuc FocusTrap 的同步activeElement假设通过精确构建锚点改为“已确认或待宿主确认的有效focus请求”；读取activeElement仍等Rust回流，不伪装已聚焦。锚点缺/重复拒编，node_modules未改。
- `navigation.vue`：原NSelect/Dropdown 六例36PNG，Tab可达/disabled跳过/Arrow/Enter/Escape、子菜单左右进入与选择、v-show关闭和卸载通过；禁用原键盘处理器的负控真实失败。此矩阵只认证列明的键盘合同，不宣布所有菜单API或任意组件库兼容。
- 滚动面不再是JS可写暂存：scrollTop/scrollLeft/scrollTo/scrollBy经既有私有prop请求，Rust按当前布局/DPI钳位，同帧DOMRect/绘制/命中回传offset与content extent；事件非冒泡/不可取消，同值不重复、feedback不回环、卸载清除。smooth明确报不支持。普通通知8条溢出，明暗×960/360宽×三DPI共12例72PNG，滚轮/窗口级thumb拖拽/释放/上下边界/滚后action/清理通过；缺滚动回流/缺scrollbar样式两负控各非零。首帧thumb的all过渡与新top呈现不同钟误读已用固定宿主钟中间帧核验，不放宽位移判据。
- 有界@media支持screen/all/print（native print=false）、and/not/逗号or、嵌套交集、px宽高min/max/equality、orientation、prefers-color-scheme与prefers-reduced-motion。条件同用于根变量/普通规则/关键帧定义；无已知视口时尺寸条件不猜。未知条件/其它@组拒编，非法表内条件不漏成无条件。!important保留独立优先级：同权源序，胜normal inline，inline important胜表，keyframes低于important而transition更高。styleAbi升2防旧consumer静默丢扩展；runtimeAbi与产品桥表未改。
- 24组普通Vue作者媒体矩阵＝明暗×reduce/no-preference×960/360×三DPI，共72PNG；动画中点/终点颜色、width、DOMRect、截止清理与reduced-motion零运动通过，缺reduced偏好负控非零。Windows只读系统动画偏好、winit系统主题及显式配置已接；动画偏好在启动与窗口恢复焦点时重读，没有安装系统库或持续轮询。其它OS系统偏好返回未实现，不宣称认证。
- 独立starter已补AppInput/AppRadio/AppRadioGroup/AppSlider/AppModal的真实深路径导出；生成入口先求值native runtime/shims再求值作者页，修复首次直接导入Naive时ResizeObserver被提前绑定到降级polyfill的真实红样。新中文/空格目录作者仅写SFC，经build/--shot真实QuickJS/GPU通过；不要求改Rust。产品预览十项barrel未因此扩成同分母。
- 本批是开发增量，完整SDK/clean release仍未完成。最新UI397/397、作者build/HMR/package29项通过；目录候选33,671,562字节，较40,475,547基线减少16.8%，字体约21.1MB。首帧present 838/571/698ms、空闲单核CPU1.40/0.40/0.29%三轮均保留；首轮201帧的额外事件未查明，后两轮3/2帧不是对首轮的修复证明。未把这组不受控桌面开发态采样当性能预算终验。第四轮已捕获67个真实CursorMoved事件，空闲CPU0.80%因此不符合“无输入”前提；10次真实dev pipe HMR均被宿主接受，private从150.19MB到153.66MB（+3.47MB，后半段稳定），没有通过删首轮制造CPU通过。采样器现为有输入另记IDLE_INTERRUPTED_BY_INPUT。许可盘点17个实际JS包与147项Windows Cargo normal/build图，10项未齐（含主仓许可证未定），不是最终链接集合或分发放行。

### 消息展开测量 / 根级 fixed 边界（2026-11-12，开发增量）

- 真实 Naive `FadeInExpandTransition` 与 `MessageEnvironment` 的同步 reflow 假设改为构建时窄适配：入场量高/折叠播种与离场起点都等待真实宿主布局帧；待测回调按元素持有并在 hide/afterEnter/beforeLeave/afterLeave/unmount/cancel 全部清理；width/reverse/group 变体与 v-show 取消分别有红绿。全部被替换锚点少/多均拒编（fade 18 负控、message 8 负控、provider 引用 4 负控）。
- 消息完整公开面：Provider/use 保留原组件 identity；create/info/success/warning/error/loading、缺省/0/Provider duration、keepAliveOnHover 悬停重计、reactive 更新不换 owner、closable/showIcon 不建盒、max 淘汰并**释放 provider 引用**（上游 ref 回调漏删 null 的窄适配）、六 placement 原容器类、onClose 同步异常与 **Promise 拒绝都进所属 Vue 诊断**（消息语义是通知不是 veto）。JS 生命周期 78/78、构建保护 40/40、真实 QuickJS 生命周期回归通过。
- 消息真实 GPU 矩阵 36 例（明暗 × 六位置 × DPI 1/1.5/2）：进退场中点按真实单调时钟采样，max-height 插值、scale(0.85↔1)、opacity 缓动与 GPU 组透明合成色独立断言；堆叠不重叠、更新不换 owner、error/success 类型、全部关闭后容器消失。共 180 PNG；缺 transform/缺 opacity 规则两条负控分别塌在 `message original scale/opacity transition`。
- **历史根级 fixed 边界（2026-11-12，已被后续 ICB 修复取代）**：当时 `position:fixed` 解析为 absolute，Teleport 容器以根元素盒为包含块；消息旧夹具根高为0时 bottom y=-42.29。2026-11-13 已增加独立 Fixed 变体与视口 ICB 布局遍：absolute 跳过 static 祖先，fixed 仅被 transform 祖先劫持。旧采样只作修复前证据，不再描述当前实现；完整滚动定位/ sticky 仍不外推。
- 本轮同代：运行时库 308/0（含边界锁）、UI 374/0、vue-tsc 0、清理后重建的五档 bundle/stylec/tools/规则表逐字节对账、bundle 封印 `03825c9+2026-11-11T13-20-06-383Z`、372 输入封印；完整 verify 见批次 README。消息中点不认证活窗/真实鼠标；全部通知 type/custom avatar、溢出滚动、任意内容尺寸仍待专项。
- 2026-11-13 采样健壮性收口：完整套件并行负载实测一次采样迭代消费 165ms 真实时间，90–180ms 中点窗会被整体跨过——采样器改为临近窗口热采样＋同钟连续性证明（消费量≤流逝＝采样停顿，重新驱动触发事件后有界重试≤4 次且每次自曝；消费量>流逝＝时间线跳变当场红），outsider 定时器 10s→60s 消除与套件墙钟的赛跑。判据不放宽：窗口内帧仍过全套自洽物理/GPU 断言；36 例矩阵＋两条负控在独立与并行负载下均过。红样与归档已随 2026-11-19 文档整理清理。

### 通知与保留空白正文（2026-11-11，开发增量）

- 两个公开出口保留真实Naive组件/函数身份，不引入runtime-dom或产品store。30个真实样式模块共947普通规则、4个keyframes，通知82规则；生成表逐字节对账。原安装node_modules未修改。
- 通知Naive的同步reflow假设改为构建时窄适配：真实宿主布局帧量高→无transition折叠起点→下一真实帧启动展开；离场先确认max-height起点再置0。待测帧在hide/afterEnter/beforeLeave/afterLeave/unmount清理，Provider卸载只取消自己定时器。全部被替换锚点少/多均拒编，20条构建测试（含18条锚点少/多负控）通过。onClose Promise拒绝进入所属Vue诊断，不静默丢弃或误删通知。
- 36组原组件Vue/QuickJS/native CSS/GPU矩阵：top/bottom/四角、明暗、DPI1/1.5/2；每组保留进退场中点及终态。own-box affine calc位移、easing/缩放、opacity与实际GPU合成色独立验证；堆叠/尺寸/文字/命中/单项和全部关闭、真实deep-hit+PointerTracker hover续存、reactive更新和局部卸载通过。共216张矩阵PNG；另三DPI默认滚动容器与多行通知各3帧。缺位移/缺透明度规则两条同consumer负控照红。
- 缺省duration和0保持持久；hover取消deadline、mouseleave重计完整duration。onClose=false veto、max淘汰、caption/meta/action与错误反馈有真实组件生命周期测试。局部卸载前/待测阶段destroy的取消也已验，不借无关任务dispose冒充清理。
- 多行文本最初只有高度绿但字形错：末行位置156.8、期望179.2（漏中间空行）；实际字形位置红样保留。明确block直接文本和保留空白的唯一text child共用全源Buffer，pre不软换行、pre-wrap/pre-line保留空行；DOM文本/节点身份不改。16条静态文本与3条分数宽度回归通过，普通Vue通知三DPI末行与全源shaped真值通过。
- 本轮同代workspace库753/0/1、runtime integration40 targets/262 passed、产品bin17/17、独立native bin65/66（旧选区回显仍红）；UI338/338、vue-tsc0。完整verify仍15/18：tools477/478仅脱仓选区红，产品47帧/fails0、V线2/2、组件6/6（Scaffold57/57），官方浏览器6帧/102pair缺件照FAIL。368个输入前后0漂移；1220文件封印当时已保全并逐文件复核0差异（留存目录已随 2026-11-19 文档整理清理）。此前复制操作被安全钩子阻止，后在用户明确要求清理缓存时通过目录外移保全，没有改写原始封印；旧target路径不再作为在场证据指针。
- 这是开发增量，不是clean release或SDK终验。默认scrollable目前只验短通知容器/关闭/清理，不外推溢出滚轮/滚动条拖动；任意窄视口/长词/混排行内、全部通知type和真实活窗/性能仍需逐项验。已批准计划的其它控件、reduced-motion、许可/干净机器/非Windows仍未完成。

### CSS transition（2026-11-10，开发态）

- `TransitionTimeline` 按实例/节点/属性持有逻辑域目标值；每帧在解析副本中插值，测量/绘制/命中/DOMRect用同一份呈现结果。首次挂载不从缺省值入场，同目标不重启；父颜色、字号和em尺寸按呈现链继承，DPI变化不成为新目标。
- 支持属性列表、longhand循环、最后匹配优先、正负delay、linear/ease/cubic-bezier/steps、打断/反向缩短、display:none/节点移除取消；run/start/end/cancel通过真实QuickJS和公共事件分发，elapsedTime不含正delay。逐事件排空Vue微任务，已卸载的后续目标不再接收。
- 插值面包括opacity、颜色（预乘sRGB通道）、同单位数值尺寸/spacing/flex、混合px/%inset、边框/outline宽度、统一圆角、多层匹配shadow、二维transform/origin。不匹配shadow inset、auto/未定尺寸和一般跨单位尺寸立即离散；不是CSS `allow-discrete`。
- transform匹配函数保留角度圈数与身份padding；不匹配后缀按二维矩阵分解/短角路径，百分比仍在布局时取当前参考盒；连续打断表达式限制1024操作/16层，超界停止插值而非无限增长。仅平面2D和零z translate3d，不扩充3D。
- 隐藏窗口暂停CSS时间，恢复续播；无运行过渡后没有CSS截止。离屏None直接取目标，不污染活窗进度；截图回归不靠墙钟碰巧走到某一帧。产品整壳点击优先消费绘制快照，另用live连接性/禁用信息拒绝已移除或失效目标。
- 真实普通Vue SFC/scoped作者夹具在DPI1/1.5/2共24张固定时刻PNG，像素、DOMRect、命中、结束回调、反向与idle均通过；主助手直接查看四张关键图。夹具用Vue ref读取几何，**通用document.querySelector仍为桩**。
- 当前定向行为与第一轮全量runtime529项通过；后续整壳点击修复已2/2，冻结版本全量验证进行中。原始红绿日志在 `target/verify/css-transition-20261110/`；本轮不声称完整SDK、keyframes、Vue Transition类切换、活窗时长/CPU或浏览器对照验收。

### 2026-11-07 已修复的实际契约

- `createShell` 的 formatter 接线、Vue/命令式样式写入与撤销、属性/class 读回、keyed 节点移动（同批 remove → insert）、静态片段首尾锚点与异步 click 拒绝诊断已补行为回归。UI 测试由 169 增至 214，生产 runtime-core 定向测试 118 项。
- `paint.rs` 的 `context_state_*` 初始五项测试先全部失败，再修复同一上下文链的状态传递。真实 GPU 在祖先裁剪外从错误的红色恢复为白底；三层 opacity 的单绘制项 alpha 从错误的 0.25 修正为 0.125；嵌套高 z 的点击和悬停与实际绘制次序一致；pointer-events 继承及显式 auto 重开均测试。随后补了第六条禁用父层回归：禁用父控件仍阻止子层点击，但不屏蔽悬停几何。
- 这些修复没有新增依赖、桥命令或拆分模块；**没有实现 CSS transition/animation、inset/负 spread 阴影、group opacity、消息系统或完整 DOM。**
- 首次全量 Rust 验证为 692 通过、1 失败、1 忽略，失败是未修改的 LLM loopback 测试 `Win32 error 12030`；同一二进制该测试复跑 3/3，通过后的整套复跑为 693 通过、0 失败、1 忽略。补完第六条禁用父层回归后的最终干净构建为 **694 通过、0 失败、1 忽略**。保留首次红轮，不宣称已查明或修复其偶发根因。

## 消息提醒与定时器

脚手架源码 API 已增加 `AppMessageProvider/useAppMessage`，现有预览页通过普通按钮调用固定 top-right 成功消息。产品的 `alertBox` / `confirmBox` 仍是独立的单槽模态确认框，未被改造成消息队列。完整 toast/notification API 与全部参数仍不属于已认证范围。

2026-11-08 预览入口新增显式 `installPreviewTimers`，不再把旧桩当作当前能力：

- 只 import `host-shims.js` 仍保留旧策略；只有 `ui.js` 显式启用预览队列。没有导入产品 `editor-shim`，没有改变产品禁用周期轮询的策略。
- timeout/interval/rAF 可执行、可取消；Rust `Instant` 提供每 runtime 单调时钟，`performance.now()` 和 rAF 时间戳同源。interval 最小 1ms，每 pump 最多一次；rAF 使用 16ms 边界而非显示器同步保证。
- 每次 pump 最多 256 回调；本批中新排的任务到下批，微任务在批后排空。支持同步抛错与回调返回 Promise 的拒绝诊断，不承诺浏览器逐 task/microtask 顺序。
- 活窗接上截止时间 → pump → sync → 有 ops 才 rebuild/redraw；无待办使用 `Wait`，有待办使用 `WaitUntil`。回调安排本身为零 ops 的例子由 `AppButton text` 提供，排除波纹的即时变更与额外定时器干扰。
- 卸载清空待办，晚到的异步任务不能重新登记有效 timer；示例组件自身仍以 `onBeforeUnmount` 清理句柄。同 runtime 卸载后再次 mount 的复用场景尚未认证。

该合同与示例见 [README 的延时回调章节](README.md#延时回调与帧回调)。**真实 timer 不等于 CSS 动画或公开消息 API 已完成。** 后续消息生命周期回归已直接挂载真实 Naive Provider/useMessage：普通按钮调用、独立到期、手动关闭、空容器/记录清理，以及 Provider 子树卸载不误取消其他组件定时器均有行为测试；不是 mock 消息实现。

生命周期批次补两处已有适配：平台单项 `Transition` 复用 `BaseTransition` 的 JS 生命周期；`nativeVuePlugin` 在构建时为 `MessageEnvironment` 注入卸载取消，原安装包不变，依赖源码锚点缺失/重复时拒编。测试夹具位于 `packages/crabpad-sdk/tests/fixtures/message-lifecycle.js` 与 `backend/crates/crabpad-runtime/examples/message-lifecycle.rs`，Node 与真实 QuickJS 宿主消费同一作者组件。后续展示批次增加两个公开别名、页内消息按钮与真实 message 样式提取（28模块，message 33规则）；展示/关闭/命中必须另由当批原生像素与活窗验证，不能外推全部Naive消息功能。

消息生命周期批次最终为 Rust 695/0/1、主程序11/11、UI232/232、tools186/186、原生16/16、窗口7/7及已有scaffold活窗56/56；后两者仅是共享适配的回归，不是消息视觉证据。136份校验归档及红绿/审查记录已随 2026-11-19 文档整理清理。

后续最小消息展示批次已完成固定960×640、top-right消息的真实像素验证：消息盒[724,12,224,42]、9408像素变化、文字421亮像素，自动关闭后恢复基线0差异；手动关闭和背景命中通过。活窗59/59，其中消息可见及无输入自动关闭与本次基线0/9408差异；Rust696/0/1、bin12、UI234、tools191、原生16/16。首轮手动关闭红样定位并修复了“空BaseIcon事件抢父按钮命中”。134份归档已随 2026-11-19 文档整理清理。该展示批次当时未单独认证图标颜色；后续图标批次已用真实红样定位CSS fill及SVG组级继承断链，原生消息两枚图标颜色恢复（success206色素/close20色素，零黑），并增加独立主题色与色覆盖上界检查。后续图标批次最终为Rust700/0/1、bin13、UI234、tools194、原生16/16、窗口启停7/7；SVG21条GPU子判据及scaffold57/57通过。本轮BitBlt活窗两次在输入前被前台保护拒绝，官方桌面查询显示Windows锁屏为active，**本轮活窗颜色未验证**；不能借用旧展示批次活窗结果。详情记录已随 2026-11-19 文档整理清理。多消息像素堆叠/全部placement/DPI/内容、动画与整套消息API仍不外推通过。

2026-11-08 后续解锁复验：同一严格候选在正常桌面已由当前助手直接查看，消息成功图标为绿色、关闭图标为浅灰色，点击后可见，下一次不发送输入的观察中已消失；这是直接视觉观察，不是精确RGB/定时认证。原BitBlt脚本r3因首个点击前鼠标偏移2px中止，r4因前台丢失中止，两轮都未到消息检查，没有完整活窗PASS。r5官方桌面操作未控制观察间隔或监测外部输入，不能替代严格2.2s无输入判据；观察后测试窗口已正常退出，候选身份不变。15份校验证据与工具图像对应关系记录已随 2026-11-19 文档整理清理。本次未调用外部视觉模型，锁屏不再是最终阻塞原因。

2026-11-04 的旧预览计划将 timer、键盘/IME、滚轮与拖拽完整性放在切片之外；11月8日是后续有界时钟扩展，不倒推为旧切片违约。完整输入、消息与动画仍是长期目标缺口。

本批最终验证：Rust 695/0/1、主程序 11/11、UI 224/224、tools 179/179，前16项原生闸门通过；scaffold 离屏 48/48，七窗口 7/7，真实点击/BitBlt 两轮各 56/56。定时小区域两轮均与本轮参照逐像素一致。首轮活窗前台丢失的失败保留，两个浏览器闸门仍 NOT_RUN。详细红绿及 154 份校验归档已随 2026-11-19 文档整理清理。

## 独立轻量脚手架当前状态

1. **共享源码已物理迁出。** 通用实现由 `crabpad-runtime` / `crabpad-stylec` 持有一份权威源码，产品薄适配复用；2026-11-13文本/定位批次最新运行时库313、原生入口69、51集成目标319项全部通过。脱仓构建与产品完整回归仍须用最终同代产物复验。
2. **作者开发闭环已有实现。** 新目录初始化、固定依赖版本、独立 build/run/package、模板/CSS HMR、script 重挂载和编译错误恢复均有真实构建/QuickJS/活窗开发态证据。发行包仍是本地候选，不是已认证分发。
3. **输入是有界实现，不是完整 DOM。** Unicode/grapheme、键盘、IME 状态、焦点、指针捕获与事件传播有定向回归。UTF-16选区请求现已消费、合法边界归一并回传；非法/未聚焦/组合期间请求、鼠标与键盘选区回显均有宿主锁，不再把历史安全钩子阻塞描述成当前缺口。活窗单击曾复现按下/聚焦后被取消，系统键盘/IME与完整输入验收仍需实测。
4. **渲染回归仍需逐面收口。** 新全局 preflight、字体继承、实线 outline 与独立宿主 :active 已有定向回归及复审。累积坐标舍入已修复会议设置正文/页脚 1px 重叠，新封印产品三套截图通过（产品47帧/fails=0、V线2/2、组件6/6）。有界组透明度、二维变换、阴影、动画与通知已有上文逐批证据，仍不外推完整CSS、任意组件内容或活窗/性能认证。
5. **跨引擎不能借旧绿。** 最新真实同轮浏览器参照为 11/12，关于对话框亮字 1339 像素低于既有 1500 闸门；随后源变更要求重新采集。102 组合真实 DPR 1/1.5/2 矩阵未完成，缺件照记失败。
6. **轻量与分发尚未验完。** 系统运行库/干净机器、完整许可、目录体积与冷暖首帧、工作集/private、空闲 CPU、重复 HMR 的资源增长仍需本轮实测。无 Chrome 不等于已经量化“轻量”。

`packages/crabpad-sdk/crabpad/package/package-scaffold.cjs` 是保留的产品内预览候选工具；独立 starter 的候选通过项目内 `native/cli.cjs package` 创建。二者都不能把清单合法直接等同于许可证齐全或干净机器可运行。共享 crate 拆分在后续实施计划中已获准，不再等待旧提案中的边界选择；新增第三方依赖、产品桥变化、主仓许可选择与公开发布仍需另行确认。

2026-11-09 静态文本批次开发态核验：workspace lib **708 passed / 1 ignored**（另有符号链接用例因当前环境不能创建链接而自报未执行）、UI **284 passed**、vue-tsc exit0。静态文本及分数宽度修复后的完整闸门为 **15/18**，三套产品截图均通过；剩余工具404/405（脱仓选区红项）和两条未提供真实浏览器导入的闸门仍失败。此前14/18红轮、指针/active 增量证据、静态文本最终程序及截图、产品测试构造修复/全量库输出均已随 2026-11-19 文档整理清理。这些都是开发态证据，不是完整 SDK 或最终发行验收。

## 后续阴影批次（2026-11-09，开发态）

独立阴影流已实现透明本体挖空、inset、正负扩展及正确源顺序；真实 GPU 先红后绿，当前库 **716 passed / 0 failed / 1 ignored**、主程序 **15/15**。同一普通 Vue 作者组件替换新运行时后的离屏和真实窗口均由当前助手直接看图；窗口正常退出。新封印 `03825c9+2026-11-09T09-05-37-564Z` 的三套产品截图仍为 **47 帧 fails=0 / V线2/2 / 组件6/6**。

完整闸门仍 **15/18**，但本轮工具明细是 **402/405**：除未绕过的选区宿主红项外，新增一次 Cargo 子进程120秒超时和 watcher 退出5秒超时。两条超时分别复跑通过，原整轮失败仍保留，不能据此称已修复。两个浏览器导入闸门仍缺真实采集。阴影独立审查两次遇到模型服务限流，**尚无 Spec/Quality 批准**；实现和回归通过不替代它。

普通作者页面暴露的 `v-for` 网格首格空白已另批修复：仅空文本锚点不生成 Taffy 盒，DOM 锚点保留，真实 Vue/QuickJS 重排、删空、重插及三档 DPI 回归通过；同一作者新图恢复两行四列。该批完整闸门仍15/18，工具405/406仅选区红项，但工具阶段改写了共享构建目录的独立运行时 exe，已记录身份漂移，不称最终冻结验收。阴影形状仍限统一圆角和二次 SDF 模糊，不等同全 CSS 阴影、组透明度或圆角子树裁剪。证据已随 2026-11-19 文档整理清理。

## 组透明度 r5（2026-11-09，待审查修复）

HTML 与 svg 根改为真正的离屏组，不再逐项乘祖先 alpha；保留 Quad 48B、Shadow 80B。四个原始 GPU 合同先失败三项、正控制通过一项，修后连同文字/图片/outline/池复用共 **327 项通过**。完整库为 **724 passed / 0 failed / 1 ignored**，UI **284 passed**、vue-tsc exit0。

同一份普通 Vue 组件与同一 generation，用归档旧 runtime 和新 runtime 分别出图：旧程序在重叠、父背景、嵌套三项颜色断言失败，新程序 **9/9**；官方 Browser Use 的真实 DPR1 同源页面也 **9/9**。活窗初始四例由当前助手直接看图，后来窗口最小化，未强行恢复做点击，最终通过系统关闭控件正常退出。最早命名 `opacity-before.png` 的图实际已使用新实现，明确不作红样。

本批完整闸门仍 **15/18**：产品 **47 帧 fails=0 / V线2/2 / 组件6/6**，工具 **428/430**。一个 integration Cargo 仍共用父 target，改写了 `crabpad-native.exe`；另一个 watcher 协议负控遇到 startup timeout。脱仓原始日志仍为 runtime289通过、native58通过/选区1失败，哈希断言遮住了 child 失败，不代表选区已修复。两个真实浏览器导入闸门仍缺采集。

独立 Spec/Quality 均要求修复：分数 clip 与向外取整 scissor 不同源、clean upload 仍扫全部 glyph、实际纹理格式未计入64MiB预算，以及深度/组数边界测试缺区分力。r6 正在处理，SVG 内部 g/innerHTML 仍是独立功能缺口。新图还暴露方盒 positive-spread 外阴影被画圆，不能拿组透明度通过替代阴影形状正确。冻结 r5 证据（299文件、0哈希差异）已随 2026-11-19 文档整理清理；不是完整SDK或clean release认证。

## 框架能力矩阵（2026-11-15）

当前能力边界由机器可读清单 `packages/crabpad-sdk/export/framework-capabilities.json` 和 fail-closed 校验器 `packages/crabpad-sdk/export/framework-capabilities.cjs` 固定；`packages/crabpad-sdk/export/create-scaffold.cjs` 在写出 starter 前校验清单，并把同一文件复制到生成项目的 `native/framework-capabilities.json`。`packages/crabpad-sdk/tests/scaffold/framework-capability.test.cjs` 直接覆盖正常矩阵、未知框架降级和过度宣称/缺件/重复项红样。

| 框架/入口 | 状态 | 范围 | 结论 |
|---|---|---|---|
| Vue 3 普通 `.vue` SFC | `supported` | `renderer-subset` | 当前唯一认证的编译器/运行时路径；仍受本表其余有界 DOM、输入和 CSS 限制约束 |
| 仓库本地 Naive 派生 `App*` / `useApp*` | `targeted` | `adapter-scoped` | 只覆盖清单和已有证据中的适配面，不等于通用 Naive UI |
| React / Preact / Svelte / Angular | `unsupported` | `not-certified` | 没有编译器/运行时适配器和直接原生证据；不得因 JS/JSX loader 存在而推断支持 |
| 未列出的框架或组件库 | `unsupported` | `not-certified` | 校验器 fail-closed，不自动接受 |

这回答“是否只能 Native UI”：运行时不是只支持固定 Native UI 页面，普通 Vue/SFC 作者页可迁移；但当前认证入口是 Vue，Naive 只是定向适配，其他框架尚未获得支持声明。新增框架必须同时增加编译器/运行时适配器、直接行为证据和矩阵条目，不能只改枚举文字。

## 组件库/API 声明（2026-11-15）

框架条目不等于组件库的全量兼容。独立脚手架的公开入口由 `ui/src/index.ts` 固定为以下十项；它们都标为 `targeted`，表示仓库本地 Naive 派生适配面，而不是通用 Naive UI。表中的证据只认证列出的场景和参数，未覆盖的 props、slots、组件方法及深路径不自动继承结论。

| 公开 API | 适配范围 | 直接证据 |
|---|---|---|
| `AppButton` / `AppCard` | controls 的展示、状态和命中子集 | `packages/crabpad-sdk/tests/runtime/controls.test.cjs`、`packages/crabpad-sdk/tests/scaffold/starter-controls.test.cjs` |
| `AppSwitch` / `AppSelect` | v-model:value、选项、菜单键盘与选择回流子集 | `packages/crabpad-sdk/tests/runtime/controls.test.cjs`、`packages/crabpad-sdk/tests/runtime/navigation.test.cjs`、`packages/crabpad-sdk/tests/runtime/native-file-author.test.cjs` |
| `AppConfigProvider` / `appDarkTheme` | 明暗主题注入及主题令牌子集 | `packages/crabpad-sdk/tests/runtime/controls.test.cjs`、`packages/crabpad-sdk/tests/runtime/navigation.test.cjs` |
| `AppMessageProvider` / `useAppMessage` | fixed top-right 消息的调用、自动/手动关闭、卸载清理与错误诊断子集 | `packages/crabpad-sdk/tests/compiler/ui-build-message-provider.test.cjs`、`packages/crabpad-sdk/tests/compiler/ui-build-message-lifecycle.test.cjs` |
| `AppNotificationProvider` / `useAppNotification` | placement、堆叠、更新、hover、关闭和滚动容器的已测子集 | `packages/crabpad-sdk/tests/compiler/ui-build-notification-lifecycle.test.cjs`、`packages/crabpad-sdk/tests/runtime/notification.test.cjs` |

`ui/src/components/native/index.ts` 还包含更深的原生组件出口（例如 Input、Modal、Slider、Table、Dropdown）；这些不是 `ui/src/index.ts` 的脚手架公开 API，除非单独加入声明与直接证据，否则按未认证处理。固定的五个 Naive/通知场景不能代表组件库整体兼容。

## 判据必须对应目标

| 目标 | 所需直接证据 | 不能替代它的绿色信号 |
|---|---|---|
| 只写组件可运行 | 从新目录按文档构建/启动作者页并改动组件；输入、重排、卸载均有效 | 本机硬编码目录中的固定演示页启动 |
| 无 Chrome 运行依赖 | 包内独立原生启动及资产/运行依赖检查 | 开发机恰好装了浏览器 |
| 阴影正确 | 外/inset、正/负 spread、透明本体、裁剪、DPI 的像素与参照 | parser 接受声明或一个模糊斜坡 |
| 过渡正确 | 同一确定时钟的起点/中点/终点、取消/反向/卸载采样及空闲停止 | 只有起点与终点截图 |
| 消息提醒正确 | 普通组件调用、堆叠、自动/手动关闭、清理、命中穿透及错误反馈 | 一个 alert 模态框出现 |
| 组件库兼容 | 声明的库/组件/API 矩阵逐项执行 | 固定六项 Naive 示例通过 |
| 完整验收 | 当轮匹配源码/资产的必需闸门全部完成 | 少量工具测试、旧轮截图、部分 DPR 或 16/18 子集 |
