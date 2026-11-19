# 组件作者脚手架

在 `ui/src/scaffold/App.vue` 写一个纯 UI 页面，通过现有原生组件窗口预览，再用同一页面的截图行为场景验证点击回流。它复用 `ui-bundle`、QuickJS 中的 Vue 和 V 线渲染，不启动产品 AppShell 或文件、会议等业务服务。

**先看能力边界：** [组件库与渲染兼容说明](COMPATIBILITY.md) 区分无 Chrome 运行依赖、Naive UI 定向适配、阴影/过渡/消息的真实支持范围，以及当前预览与未来独立脚手架的差距。

## 源码 API

页面从仓库内包自引用 `crabpad-ui` 导入，入口是 `ui/src/index.ts`，当前精确导出以下十项：

```ts
import {
  AppButton,
  AppCard,
  AppSwitch,
  AppSelect,
  AppConfigProvider,
  AppMessageProvider,
  AppNotificationProvider,
  appDarkTheme,
  useAppMessage,
  useAppNotification,
} from 'crabpad-ui'
```

不要把内部 `ui/src/components/native` barrel 或 `naive-ui` 深路径当作产品预览页作者入口。App* 与两个 useApp* 目前是原始 naive 组件/函数的重命名导出，props、插槽和运行时依赖仍来自 naive；这只是本仓库的源码 API，不是已发布的公共 SDK，也不承诺可独立分发或没有组件运行时依赖。`ScaffoldApp` 是宿主内部注册名，不属于公开导出。独立 starter 的构建别名目前指向其复制的 native barrel，范围更大，但未逐项验证的别名不等于已支持。

## 框架能力矩阵（机器可读）

[框架能力清单](../../../tools/framework-capabilities.json) 是当前脚手架的唯一框架声明，由 [框架校验器](../../../tools/lib/framework-capabilities.cjs) 在生成 starter 前严格校验；生成的项目会在 `native/framework-capabilities.json` 保留同一份清单。校验失败会在创建输出目录前终止，不会把旧产物或不完整项目报成成功。

- **Vue 3 普通 SFC：supported / renderer-subset。** 这是当前唯一被认证的作者编译器与运行时边界；认证的是本渲染器已覆盖的有界 DOM、输入和 CSS 子集，不是完整浏览器 DOM。
- **仓库本地 Naive 派生 API：targeted / adapter-scoped。** `App*` 与 `useApp*` 是经过审计的本地适配面，不是通用 Naive UI 兼容承诺；未列出的组件/API 不得从固定示例通过推断支持。
- **React、Preact、Svelte、Angular：unsupported / not-certified。** 当前没有对应的编译器/运行时适配器和直接原生证据；esbuild 能加载 `.jsx` 等后缀不代表这些框架可运行。清单外的框架同样按 unsupported 处理。

## CSS 与反馈能力矩阵（机器可读）

[CSS 能力清单](../../../tools/css-capabilities.json) 记录当前 CSS/反馈能力的证据边界，由 [CSS 校验器](../../../tools/lib/css-capabilities.cjs) 校验；生成器在创建输出目录前拒绝非法声明，并把原始清单复制到 starter 的 `native/css-capabilities.json`。两份能力清单均先读取并验证字节快照，再复制和核对同一份字节，避免校验后重新读盘把并发修改带入输出；[并发修改行为探针](../../../tools/tests/capability-snapshot.test.cjs) 覆盖这两条路径，但不是实际许可证/运行时生成验收。

- 盒模型、Flex/Grid 与 scoped 样式：`bounded / renderer-subset`，仅覆盖声明的渲染器子集。
- 阴影、过渡、消息与通知：`targeted / evidence-scoped`，仅限已有直接合同，不能外推任意浏览器效果或组件库。
- 完整跨引擎浏览器保真：`unsupported / not-certified`；缺失 DPR 的真实采集和当前源码复采仍是验收缺口，不能由原生测试代替。未列出的能力同样不认证。

清单中的 `evidence` 是仓库相对的测试/边界说明引用，不是本次测试通过记录；生成时的校验不执行渲染测试，不补造浏览器或活窗证据。历史 CSS 数字与完整限制见 [CSS 能力与验证边界](CSS-SUPPORT.md)，当前组件合同见 [兼容说明](COMPATIBILITY.md)。

## 写页面

- 页面只包含展示、交互编排与本地 UI 状态。不要导入产品 store、bridge 或宿主服务；IO、持久化、业务规则留在 Rust。本例的计数、开关、选择和遮罩开关都只保存在 Vue `ref` 中。
- `AppSwitch` 和 `AppSelect` 使用 **`v-model:value`**，不是原生控件的 `v-model` / `selectedIndex`。Select 的 options 使用 `{ label, value }` 对象。

```vue
<AppConfigProvider abstract :theme="appDarkTheme">
  <AppSwitch v-model:value="enabled" />
  <AppSelect v-model:value="selection" :options="options" />
</AppConfigProvider>
```

上例的 `enabled` 是布尔 ref；`selection` 初值为 `'native'`；`options` 为 `[{ label: 'Native', value: 'native' }, { label: 'Web', value: 'web' }]`。改动示例时保留可见状态读数，让点击前后的结果能被验证，而不是由探针直接改 ref 冒充交互。

- 独立 starter 支持普通 `<style>` 与 `<style scoped>`，已引用组件样式经共享编译器按 generation 输出；不要求作者手工使用 `scaffold-*` 前缀。产品内固定预览例仍保留 `scaffold-*` 限定以隔离已有多场景工装，勿以裸全局选择器改变其他场景。
- 示例遮罩在同一棵树内，用按钮打开/关闭、`@click.self` 处理背景点击；遮罩打开时必须阻挡底下的计数按钮，关闭后背景按钮恢复可点。

## 延时回调与帧回调

组件预览显式安装自己的定时器队列，不导入产品 `editor-shim`，也不启动产品服务。可以在组件内使用 `setTimeout`、`clearTimeout`、`setInterval`、`clearInterval`、`requestAnimationFrame` 和 `cancelAnimationFrame`；`performance.now()` 与帧回调时间戳使用同一个 Rust 单调时钟。

示例中的 **Delay +1** 在 1000ms 后更新 `Delayed` 读数，**Cancel** 撤销待办；重新点击 Delay 会替换上一次待办。组件用 `onBeforeUnmount` 清理句柄，预览卸载还会清空整个队列。两按钮使用 `AppButton text`，不触发 Naive 波纹自己的状态变化/定时器，完整按压链的即时 `ops=0` 有专门断言。

当前调度合同不是完整浏览器事件循环：

- timeout 只接受函数，支持参数转发、到期顺序和取消；0ms 不同步执行。
- interval 最小 1ms，每次宿主 pump 最多执行一次，错过的间隔不连续补跑。
- rAF 排到下一个 16ms 边界，同批回调共用时间戳；不是显示器刷新率同步保证。
- 每次 pump 最多执行 256 个到期回调，回调中新排的任务等下一次 pump；微任务在该批回调之后排空。
- 同步异常和回调返回 Promise 的拒绝写入 `diag.error`，不阻塞其他回调；卸载后的晚异步任务不能重新启动队列。
- 活窗有截止时间才使用 `WaitUntil`，没有待办使用 `Wait`；不是空闲时永久轮询。回调产生节点操作后才重建场景并请求重绘。

CSS transition/keyframes 已使用共享 Rust 单调时间轴；直接 import 与 SFC 的 `Transition`、`TransitionGroup` 共用原生适配。默认生命周期完成消费宿主帧反馈，不解析 CSS 猜时长。已验范围及专用 Group GPU、reduced-motion 和活窗时长/CPU 等未验面见 [兼容矩阵](COMPATIBILITY.md)，不能把 timer 能用等同于全部动画效果已认证。

运动源码的单独行为探针见 [生成 helper](../../../tools/prepare-native-live.cjs) 和 [Vue 行为回归](../../../tools/tests/native-motion-source.test.cjs)。`motionSource` 用 SFC AST 提取唯一的原生 `.motion-box`，将 `shown` 绑定到过渡子节点，按 1000ms 间隔切换六次后停止，并在卸载时清理 interval；保留作者的 scoped 300ms 样式，慢速 RED 控制只追加 3000ms `!important` 覆盖。完整作者页含嵌套插槽 template 时也不能靠截断模板的正则生成。缺失/重复的运动根节点、非原生元素、异名条件以及会屏蔽状态绑定的根节点 `v-pre`/`v-once` 均按不支持拒绝。

该回归使用真实 Vue 编译器和核心渲染器的 `BaseTransition`，以内存 host/受控计时器检查节点生灭；不执行浏览器 DOM transition hooks，也不证明 Rust/QuickJS、原生 CSS 帧/时长、桌面像素或 CPU。

[准备命令](../../../tools/prepare-native-live.cjs) 现在可显式选择以下三种作者页（项目路径必须是 `target/` 下的新目录；命令仍走真实 scaffold/许可证检查与开发构建，下面是用法而不是已执行成功的原生取证记录）：

```sh
node tools/prepare-native-live.cjs target/native-live-interactive
node tools/prepare-native-live.cjs target/native-motion-normal --motion
node tools/prepare-native-live.cjs target/native-motion-slow --motion-slow
```

不带参数时仍逐字复制完整交互页；`--motion` 把真实作者页的 `.motion-box` 与 scoped 300ms 样式交给 `motionSource`，六次状态变化后停止；`--motion-slow` 保留同一作者声明，额外追加 3000ms 覆盖，仅作负控。慢速模式仍以 1000ms 切换状态，可能重叠/反转，不是六段独立完成的慢动画证明。非法模式/额外选项在创建目录前拒绝。结果以 `fixture` 记录 `interactive`、`motion` 或 `motion-slow`，状态一律为 `PREPARED_NOT_LIVE_ACCEPTED`。

[准备/CLI 接线回归](../../../tools/tests/native-motion-preparation.test.cjs) 执行真实准备函数、真实 `motionSource` 与 Vue 编译器，但用内存文件系统及明确的外部 create/build 适配器隔离输出；它只证明选源、构建调用顺序、元数据和参数拒绝，不证明实际 scaffold/许可证/构建完成。

[观察命令](../../../tools/native-live-session.cjs) 已接通 `--motion` 自动观察入口，只接受已准备的 `motion`/`motion-slow` 页面；下面仍只是用法，不是本机执行成功的取证记录。项目必须先完成真实准备；证据目录必须是 `target/` 下的新目录：

```sh
node tools/native-live-session.cjs target/native-motion-normal target/native-motion-normal-evidence --motion
node tools/native-live-session.cjs target/native-motion-slow target/native-motion-slow-evidence --motion
```

观察器收到首帧后按名义 20ms 间隔请求现有 `measure` 快照，窗口为 8000ms、最多 401 次；不驱动作者任务，不加入命令目录 watcher 或 PowerShell 进程采样。之后只发送现有 `close`，等待真实进程及输出管道关闭，再以完整 stdout/stderr 调用 `transitionTimingSummary`。正常关闭等待上限 10000ms；超时记录失败并请求终止自己启动的子进程，记录实际终止请求结果，不合成原生 complete 终态。

结果写入新证据目录的 `motion.json`，保留 `native.log`/`protocol.log`。CSS 来源缺失、快照错误、输入干扰、管道错误、非零退出、缺失终态或关闭超时均不能发布时长 PASS。默认不带 `--motion` 的交互命令目录模式保留。该模式只能回答受采样扰动的原生计数时长，不能证明桌面可见性/遮挡、像素、空闲 CPU、进程树、浏览器对照或整体验收。

[观察/CLI 行为回归](../../../tools/tests/native-motion-observation.test.cjs) 执行真实观察器和分类器，但使用假进程、内存输出与受控时钟；合成的六段 340ms 只是单元正控。反例包括退出后才到达的 stderr 输入、断管道及不响应正常关闭，不能把这些单元日志记成原生现场测量。

时长分类器另有 [CSS 时钟来源反例](../../../tools/tests/native-motion-window.test.cjs)：宿主的 `nextDeadlineMs` 合并作者 timer、拖拽、图片和 CSS，不能单凭它接近到期就断言 CSS 正在动画。`transitionTimingSummary` 现在要求每条 snapshot 明确携带独立的 `cssDeadlineMs`（`null` 或有限非负毫秒数），只按该字段分段；没有该字段的旧日志明确拒绝，不回退混合时钟。原生 [measurement_snapshot](../../../crates/crabpad-runtime/src/bin/crabpad-native.rs#L223-L246) 现已直接读取现有 `VlineApp::css_deadline()`，与混合截止时间使用同一个 `Instant::now()` 换算；CSS 空闲明确为 `null`，已到期但尚未消费的截止时间饱和为 `0`，读取不推进时间轴或执行作者任务。旧二进制/旧日志仍缺该字段，必须重建运行器并重新取证，不能回退混合时钟。

原生快照回归位于同一 [Rust bin 测试](../../../crates/crabpad-runtime/src/bin/crabpad-native.rs#L1653-L1751)，使用真实 QuickJS 和 transition/keyframes 时间轴、受控 `Instant` 检查空闲/仅 timer/拖拽、独立 CSS 来源、结束和只读快照。本轮真实离线 release 编译后快照回归 **7/7**；同一编译产物的完整 bin 测试 **102 passed / 0 failed / 2 ignored**（两个 sealed 作者夹具测试仍未执行），[原始日志](../../../docs/superpowers/plans/2026-11-15-native-css-snapshot-output.txt) 已移出 `target/` 留底。快照回归本身不是活窗口时长、GPU 像素或空闲 CPU 证明。后续现场执行结果见下段；正常无输入正控仍未通过。构造日志里 340ms 正控与 440ms 倒计时污染反例也只证明分类器区分力，不能当成原生实测时长。

2026-11-15 的当前 runtime/stylec 真实准备与现场执行已记录在[执行记录](<../../../docs/superpowers/plans/2026-11-15-real-motion-preparation.md>)。先前两次 `Cargo license graph failed: spawnSync cargo EPERM` 的未完成项目与[原始 stderr](<../../../docs/superpowers/plans/2026-11-15-real-motion-preparation-output.txt>)保留；随后原始 Node/Cargo 诊断实际成功，并在两个新项目走完不变的完整准备、作者构建及原生 --check，分别得到正常/慢速封存 buildId。没有用缓存 metadata 或跳过许可证检查把旧失败改绿；结果仍为 `PREPARED_NOT_LIVE_ACCEPTED`，Cargo inventory 的 `licensesComplete:false` 不是分发许可完成。

真实正常窗口两次各得到六段完整 CSS 活动：首次 306.8–339.5ms、一次复核 298.1–354.2ms，均在不变 [260,420]ms 预算内；但原始入站 CursorMoved 分别为 314 / 77（MouseInput 和 KeyboardInput 均为 0），两次都保留 input FAIL，没有正常无输入 PASS。真实慢速负控所记录三类入站输入为 0、四段 1002.5–2490.6ms CSS 活动（最后一段未完成），另有段数和三条采样间隙失败，正确拒绝为正常时长；不能称为六段完整的 3000ms 动画。输入计数仅覆盖当前日志的 CursorMoved/MouseInput/KeyboardInput，不扩展为未记录输入族的无干扰证明。完整原始日志与[逐字节分类器复算](<../../../docs/superpowers/plans/2026-11-15-real-motion-raw-recheck.json>)已移出 target。两个正常观察和慢速负控均为观察退出 1 / 原生退出 0；正常关闭不是判据通过，也不是桌面像素、浏览器/DPR、空闲 CPU 或整体验收。

### 当前运行器身份与一次空闲计数观察（开发证据）

[性能入口](<../../../tools/measure-scaffold.cjs>)现在每次调用解析 CARGO_TARGET_DIR（未设仍用仓库 target），接受可选 API 参数 runtimeSha256；启动前读所选文件并校验期望 SHA，等待真实 close 与完整 stdio 后复读同一路径，结果记录 runtime.path/sha256/expectedSha256。缺失、不可读、错 SHA 或收口时字节改变均不能发布身份结果。旧仓库 release 未被覆盖，文件身份不等于 OS 已加载进程映像或干净分发证明。

[行为探针](<../../../tools/tests/measurement-runtime-binding.test.cjs>)最终31/31、同族集成81/81；假文件/进程/时钟仅为单元边界，不能充当硬件数据。另有一个使用既有封存 generation 与当前字节的真实原生样本：[完整记录与索引](<../../../docs/superpowers/plans/2026-11-15-measurement-runtime-binding.md>)已移出 target 保留。7个真实进程样本覆盖35.899秒，累计CPU均为0.59375秒、差值0，得到采样精度内的单核心0%叶判据（预算0.5%），**不是物理零CPU或能耗**。原生快照括住36,750.1163ms，空闲差值为0帧/0截止唤醒/**8次唤醒**；驱动与原生正常退出均为0。不是所有唤醒都可归因两次读取。

**所有样本 foregroundPid 都为0**；visible=true/minimized=false/responding=true 不证明受控前台、遮挡、桌面真值或全部输入族。峰值工作集209.765625MiB、私有148.17578125MiB，也不证明轻量内存/GPU/冷缓存达标。单点进程树仅见原生根，不等于全机无Chrome。独立审查只确认此记录叶；既有正常运动314/77输入失败、慢速负控失败、浏览器102/DPR、包体/许可及干净发布待验均保留。不能只看保存JSON中的CPU PASS，还须核对调用成功及 exit.code=0/signal=null。

### 独立生产候选：真实包体与一帧（非发布认证）

[本轮候选记录](<../../../docs/superpowers/plans/2026-11-15-native-distribution-candidate.md>)从全新默认计数器项目走完一次现有生产 main/package。实际 **141个文件/34,822,867字节（33.20967388153076MiB）**，包含分发清单；低于不变40,475,547字节基线5,652,680字节。源码/资产/ABI/原文哈希和隐藏文件/启动器字节闸门均匹配，绘制后再核对仍不变。候选始终为 CANDIDATE_ONLY、runtimeVerified:false、licensesComplete:false；包体叶通过不等于内存轻量、许可或干净发布。

首次离屏控制器传入相对 --root .，被现有绝对路径闸门拒绝1且无图像；[原失败](<../../../docs/superpowers/plans/2026-11-15-native-distribution-candidate-relative-root-stderr.txt>)保留，没有移除保护。手工指定 --root 必须是绝对路径，不能用 .；不指定则按 exe 同级目录。仅去掉该覆盖参数后，原生按 exe 安装目录默认解析资产，单次更正调用退出0、得到[原始960x640/DPI1计数器帧](<../../../docs/superpowers/plans/2026-11-15-native-distribution-candidate-native.png>)。背景/按钮精确色值、尺寸、32px左距和可见圆角的[源码令牌检查](<../../../docs/superpowers/plans/2026-11-15-native-distribution-candidate-pixel-stdlib-result.json>)匹配；不是精确圆角半径、字体抗锯齿或浏览器像素保真；分析器的 templateSha256 是字面标记，作者源码哈希由独立文件读取/stat核对，不是该分析器计算。附加 NumPy 统计工具曾因 C-extension 导入失败而未评估像素；原错误保留，标准库原图读取没有安装依赖或重绘。

[归档索引](<../../../docs/superpowers/plans/2026-11-15-native-distribution-candidate-evidence-index.json>)列出190份不可覆盖字节副本（记录合计1,223,958字节，不含索引自身98,844字节及后续报告），含全部125份交付许可文本。[独立既有材料审查](<../../../docs/superpowers/plans/2026-11-15-native-distribution-candidate-license-materials-audit.txt>)的语义覆盖仍为124份Cargo原文及13份补充材料，不因归档125份而扩大。唯一显式 missing 是本项目 runtime 未声明许可，并非只剩一个法律问题；本项目授权、五个旧式斜杠表达式、vendored/生成组件样式/非Cargo资产义务仍待核对，三包Vue JS图不能代表全部数据材料。没有替权利人选择许可证，也未认证完整Naive/其他框架、交互、浏览器102/DPR、前台/遮挡/全部输入、冷GPU内存或clean-machine；上节运动/空闲边界不被这一帧改绿。

消息自动关闭/手动关闭/Provider 卸载清理的真实组件回归在 `ui/tests/message-lifecycle.test.mjs`，可独立运行 `node --test ui/tests/message-lifecycle.test.mjs`。`node --test tools/tests/ui-build-message-lifecycle.test.cjs` 还会用当前 release 库编译一个真实 QuickJS 宿主探针（需先完成下述构建，缺库明确失败），消费同一作者夹具。生命周期测试本身不能替代消息像素与命中验收。

## 最小消息展示

现有页面在 `AppMessageProvider placement="top-right"` 的子组件中调用 `useAppMessage()`。点击 **Show message** 显示 `Preview message N`，2000ms 后自动关闭；消息有独立编号、关闭按钮，Provider 卸载会清理其定时器。

```ts
const message = useAppMessage()
message.success('操作完成', { duration: 2000, closable: true })
```

调用函数必须位于 Provider 后代组件的 setup 中；在同一组件 setup 调用、再在该组件模板里包 Provider，不能取得子级 injection。示例使用页内局部 `MessageDemo`，无需引入产品 store 或桥。

消息样式通过现有 `tools/vue-nativec/extract-naive.mjs` 从原始 Naive CSS 提取进 `native-naive.tbl`，不是页面手写近似皮肤。消息当前仍以固定右上角展示及已有生命周期为认证范围；通知的独立矩阵见下节，不反向代替完整消息类型、placement、悬停和多条像素验收。

图标颜色有独立闸门：dark success 取真实主题 `#63e2b7`；close 为白色 `.52` 叠消息背景 `(72,72,78)`，完全覆盖像素约 `(167,167,170)`。离屏与活窗都检查各自 SVG 小区域的正确色像素数、零黑色残留与不超过75%的色覆盖率，避免文字/大背景或纯色矩形冒充图标。此合同针对示例两枚固定图标，不是任意 SVG 形状与浏览器抗锯齿认证。

## 通知（开发态有界 API）

`AppNotificationProvider` / `useAppNotification` 是原始 Naive 通知组件与函数。必须在 Provider 后代的 setup 中调用；与消息不同，通知的缺省 `duration` 和 `0` 都表示持久显示。

```vue
<!-- App.vue -->
<script setup>
import { AppConfigProvider, AppNotificationProvider } from 'crabpad-ui'
import NotificationActions from './NotificationActions.vue'
</script>
<template>
  <AppConfigProvider abstract>
    <AppNotificationProvider placement="top-right" :scrollable="false" :keep-alive-on-hover="true">
      <NotificationActions />
    </AppNotificationProvider>
  </AppConfigProvider>
</template>
```

```vue
<!-- NotificationActions.vue -->
<script setup>
import { h } from 'vue'
import { AppButton, useAppNotification } from 'crabpad-ui'
const notification = useAppNotification()
const show = () => notification.success({
  title: '操作完成', description: '任务已完成', content: '结果可在当前页面查看',
  duration: 4000, closable: true,
  action: () => h(AppButton, { text: true, onClick: () => notification.destroyAll() }, () => '关闭全部'),
})
</script>
<template><AppButton @click="show">显示通知</AppButton></template>
```

返回句柄可更新 title/description/content，或调用 `destroy()`；API `destroyAll()` 关闭当前队列。`onClose` 返回 false 可阻止关闭，允许 Promise；hover 开启时取消原截止，mouseleave 重新计完整 duration，不是只恢复剩余时长。局部 Provider 卸载只清自己的定时器/待测帧，不 dispose 无关任务。

原组件的同步 reflow 假设由构建适配转换为真实宿主帧测量：先取布局尺寸，播种折叠帧，再启动展开；离场也先确认起点，避免同一 ops 批把起点覆盖为 0。依赖源码锚点漂移拒编，未改写 node_modules；运行时不读取作者 CSS 猜时长。

定向验证：`node --test ui/tests/notification-lifecycle.test.mjs`、`node --test tools/tests/ui-build-notification-lifecycle.test.cjs`、`node --test tools/tests/notification.test.cjs`。后者原生 36 组＝6 placements×明暗主题×DPI1/1.5/2，含真实 CSS/GPU 入场/离场中点、own-box 位移/缩放、组透明度、堆叠/文字/操作/关闭、原生 hover/更新与局部卸载；另有三 DPI 默认滚动容器及多行内容用例。缺位移/缺透明度规则两条负控必须失败。默认滚动容器的溢出滚轮、拖动滚动条、任意内容宽度和真实活窗输入仍不据此认证，完整状态见 [兼容矩阵](COMPATIBILITY.md)。

## 可迁移源码与纯模板组件

构建入口按脚本所在仓库解析 `ui/node_modules` 和组件源码，不再绑定开发机的工作区路径。可在包含空格、中文的新目录中使用同样的仓库结构；先通过现有锁文件准备 `ui/node_modules`，再从任意工作目录用绝对路径调用 `tools/build-ui.cjs`。输出仍在该仓库自己的 `target/bundles/`，不是调用者的当前目录。

不需要为了编译而给展示型组件补空 `<script>`：

```vue
<template>
  <section class="scaffold-greeting">你好，原生桌面</section>
</template>

<style>
.scaffold-greeting { padding: 16px; }
</style>
```

`tools/tests/ui-build-portability.test.cjs` 会真实编译纯模板组件和导入它的父组件，在原生渲染器中挂载并检查文本。它还复制作者/构建源码到新目录，从无关 cwd 执行五档原生、五档 webref 和一档 layoutref 构建；逐次检查真实 esbuild 输入，只允许共享已安装的第三方包，禁止读回原目录作者源码。将原目录 import 加回测试副本必须变红。测试用依赖 junction 在 finally 中仅删除链接本身，不递归删除实际依赖。

这证明**源码构建可迁移**，不是独立 SDK、离线依赖包或已切断原生运行时资产回退的分发证明。完整构建步骤和缺失资产边界仍见下文。

## 构建顺序（仓库根目录）

先按 `AGENTS.md` 保存 `target/` 中需要留底的独有证据，再开始一次从零构建。不要在有其他构建任务或尚未归档的截图时清理目录。推荐使用已有管线，其 ⓪ 步清空构建目录，后续按顺序重造 bundle、规则表和 release：

```powershell
pwsh -File tools/build-all.ps1 -SkipPackage -Checks
```

手动分步时，先完成同样的构建前清理，再依次执行以下命令；不要在这些相互依赖的步骤之间再次清空 `target/`：

```powershell
node tools/build-ui.cjs
cargo build --offline --release --bin crabpad-tools
target/release/crabpad-tools.exe styles
node tools/vue-nativec/extract-naive.mjs .
cargo build --offline --release --bin crabpad
```

`build-ui.cjs` 重打五档 bundle 到 `target/bundles/`。`styles` 从包含 SFC `<style>` 的 UI 源重新生成 `crates/crabpad-runtime/src/vline/native-styles.tbl`（以及 `target/native-styles.json` 报告）；`extract-naive.mjs` 重算 `native-naive.tbl`，当前31个模块含 message/notification/radio-group、Radio内点的三条窄适配规则及4个keyframes。两张规则表均由 `include_str!` 编进 Rust，**改完规则表必须再编 release**。只改 Vue/JS 源、只打 bundle 或继续看上一轮 PNG 都不算完成。仅使用 `--release`；debug 构建存在 QuickJS 工具链问题。运行/编译产物放在 `target/`，不要另建产物目录；`.tbl` 是仓库规定的生成源码输入。

### Windows agent 沙箱

新构建的 exe 可能只能写 `target/`，直接运行 `styles` 写 `src/` 会报拒绝访问。这是进程级写过滤，不应靠 `-SkipStyles` 或吞掉错误变成绿色。应在 `target/styles-scratch/` 准备当前 `ui/src/` 的完整副本和空的 `crates/crabpad-runtime/src/vline/` 目录，再从仓库根运行：

```powershell
target/release/crabpad-tools.exe styles target/styles-scratch target/native-styles.json
```

成功后用 Git Bash 的 `cp` 把生成表搬回源码，并用 `cmp` 确认逐字节一致，再编译主程序：

```sh
cp target/styles-scratch/crates/crabpad-runtime/src/vline/native-styles.tbl crates/crabpad-runtime/src/vline/native-styles.tbl
cmp target/styles-scratch/crates/crabpad-runtime/src/vline/native-styles.tbl crates/crabpad-runtime/src/vline/native-styles.tbl
```

不要绕过失败闸门，也不要在 GUI 程序的 PowerShell 调用之后直接读 `$LASTEXITCODE`；它可能尚未退出。需要退出码时用 PowerShell 7 的 `Start-Process -NoNewWindow -Wait -PassThru` 读取进程对象的 `ExitCode`，或使用 `System.Diagnostics.Process` 等待进程。PS 5.1 的 `-NoNewWindow` 返回对象有退出码为空的已知坑。

## 预览与验证

构建成功后，在仓库根打开独立组件预览：

```sh
target/release/crabpad.exe --vline-ui scaffold
```

窗口标题为 `CrabPad component scaffold`。本切片支持鼠标点击驱动的计数递增、Switch 状态切换、Select 展开/选择、同树遮罩的阻挡与关闭，以及上述延时/取消示例。Select 选项需要宿主布局和 ResizeObserver 反馈收敛后才会出现；菜单关闭可能是 `display:none`，不一定卸载节点。

截图命令跑的是全六场景表，不只是 scaffold，输出前缀及截图均在 `target/`：

```sh
target/release/crabpad.exe --shot-ui target/verify/shot-ui
```

判定通过必须同时满足进程退出码 0、恰好一条有效终态、六个所需名字各一次、`failed=[] ALL PASS`，且所有场景行都没有 `FAIL` token（裸 `FAIL` 也不行）。预期终态为：

```text
shot-ui: scenes=[mbox,banner,fileicon,about,naiveselect,scaffold] failed=[] ALL PASS
```

已有总闸门 `node tools/verify.cjs` 负责核对退出码与输出，当前为 **18 项**；scaffold 仍包含在 `--shot-ui` 中，不是独立顶层闸门，新增第 18 项是同源 CSS 空盒布局 `layout` 对照。仅验证解析器可跑 `node --test tools/tests/verify-gates.test.cjs`；这些日志夹具不等于真实渲染或活窗交互证据。

本批 CSS 能力矩阵、102 组合的检查合同及 SDK 浏览器真实采集结果的导入用法，见 [ui/src/scaffold/CSS-SUPPORT.md](CSS-SUPPORT.md)。其中 34 个 DPR=1 组合通过不代表全矩阵通过：本次缺少的 68 个 DPR=1.5/2 浏览器记录仍计 FAIL，总闸门尚未全量验收。

原生场景还会输出 `target/verify/shot-ui-scaffold-targets.json`：记录本轮布局的控件坐标和读数区域，用于活窗口探针。该文件是测试产物，不是页面作者 API。

组件窗启动/关闭冒烟使用：

```powershell
pwsh -File tools/smoke-window.ps1 -Suite vline
pwsh -File tools/smoke-window.ps1 -Suite all -WaitSec 12
```

`vline` 包含五个组件窗，`all` 保留原六例并加入 scaffold，共七例。该脚本只核对可见窗口、标题和 WM_CLOSE 正常退出，不证明点击行为或画面保真。

全场景截图通过后，再运行真实窗口坐标点击和客户区 BitBlt 对照：

```powershell
pwsh -File tools/probe-scaffold-live.ps1 -Prefix target/verify/shot-ui
```

探针用本轮 targets 和截图作参照，验计数、开关、选项、遮罩及关闭后的状态；第二次打开遮罩后也先核对其可见性，再点击背景坐标。定时段要求 `timer.png`、`delay/cancelDelay` 坐标和 `delayedCount` 区域：先确认点击后读数未变，再保持无后续输入到超时并比较更新画面；另一次安排回调后及时取消，过期仍不得更新。消息段要求 `message-base/open/closed` 三帧与实际消息、成功 SVG、关闭 SVG 三个 ROI；关闭参照必须恢复基线，点击前另采本次活窗基线，先验消息确实显示及两枚图标颜色符合独立主题常量，再无输入等待关闭并与本次基线比较。比较分别覆盖小读数区域与覆盖层区域，不能用全屏大面积背景相同来掩盖读数错误。输出目录在启动前以独占 `run.claim` 预留，非空或已占用的目录直接拒绝；复跑请指定新的 `-OutDir target/verify/live-scaffold-r2`，不要删除上一轮红样后覆盖。探针会短暂移动指针并激活自己的窗口；运行时不要操作该窗口。它只验证固定 960×640、1:1 组件预览，不代表全部 DPI 或浏览器 parity。

## 本地目录候选（不是发行包）

完成上面的干净构建，并用现有 `--write-manifest` 入口生成 `target/bundles/assets.manifest.json` 后，可运行：

```sh
node tools/package-scaffold.cjs --out target/dist-scaffold-candidate
```

脚本只使用既有产物，不重编译、不安装运行库、不启动GUI。输出必须在仓库 `target/` 内，已有目录直接拒绝（复跑换新目录，不覆盖旧证据）。源 bundle 与 build-id 要通过源清单哈希和首部标识检查；字体/OFL由现有 `prepare-fonts` 校验。中途失败保留 `INCOMPLETE.txt`，不会报成成功候选。

候选位于输出下的 `crabpad-scaffold/`：exe、ui-bundle、build-id、两份字体/OFL、相对目录启动脚本、README、资产清单。清单生成后再次独立核对精确文件集合与每个哈希；`candidate-report.json` 在上一级，明确 `CANDIDATE_ONLY`、`runtimeVerified=false`、`licensesComplete=false`。

**不要把候选再分发为成品。** 它仍使用产品exe；默认双击exe不是预览模式，预览入口是 `run-scaffold.cmd`。仍需干净机器中的隔离启动、VC/UCRT/图形运行条件、完整主仓/Rust/JS许可汇总、活窗保真与运行内存/CPU/启动指标验证。运行时严格预览资源根见下节；未指定严格根的开发模式仍保留原有回退。

### 严格预览资源目录

候选启动脚本设置 `CRABPAD_PREVIEW_DIR` 为自身绝对目录。只有实际选中的 `--vline-ui <component>`、`--shot-ui`/`--shot-mbox`、`--layout-json` 消费它；产品模式、清单生成和其他诊断不因这个变量改变。`CRABPAD_BUNDLE_DIR` 仍是原开发候选覆盖，不是严格模式。

严格根必须含有效 `assets.manifest.json`、`build-id.txt`、`ui-bundle.cjs`、两份NotoSansSC字体及 `fonts/OFL.txt`。缺件、坏哈希/大小、重复路径或basename、目录链接、相对/越界路径以及bundle/header/build-id不一致都会在建窗/出图前以 `preview-assets: FAIL` 和非零退出拒绝；禁止回退开发副本。读取通过后，QuickJS和字体库消费同一批内存字节，后续不再沿路径读取另一份。

离屏例子（输出目录事先存在、仅在本仓库target下留证据）：

```powershell
$env:CRABPAD_PREVIEW_DIR = (Resolve-Path target/dist-scaffold-candidate/crabpad-scaffold).Path
$p = Start-Process -FilePath "$env:CRABPAD_PREVIEW_DIR/crabpad.exe" -ArgumentList @('--shot-ui', "$PWD/target/verify/strict-preview") -NoNewWindow -Wait -PassThru
$p.ExitCode
Remove-Item Env:CRABPAD_PREVIEW_DIR
```

该保证只覆盖显式预览根的必需资源完整性，不是清单签名、exe/JS协议版本认证、所有系统资源隔离或独立SDK交付。负测与正常根对照在 `tools/tests/preview-assets.test.cjs`；使用真实QuickJS/layout子进程，开发副本保持可见作为回退诱饵，不用“仅换cwd成功”冒充隔离。


生成器回归：`node --test tools/tests/package-scaffold.test.cjs`。小夹具只替代原生子进程，文件、拷贝、哈希、链接和拒覆盖均真实；最后一项调用真实release字体校验/清单生成，两个进程争用同一个目录，只能一个成功。任何打包测试都不启动GUI。

## 当前边界

这是支持点击与有界定时回调的原生组件预览，不是完整浏览器控件环境。本切片不保证键盘导航、IME、滚轮、拖拽、任意浏览器 CSS/DOM 或逐任务微任务顺序；没有新增 HUD，也不承诺 HUD 完整性。原生截图通过不代表新增页面与浏览器像素一致，已有 webref 对照不能外推成 scaffold 的浏览器 parity 证据。示例是单页，不等于未来禁止路由。
