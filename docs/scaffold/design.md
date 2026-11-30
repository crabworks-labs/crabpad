# 组件脚手架 — 设计

## 目标

用 Rust/winit/wgpu/QuickJS/Vue 提供轻量单页面桌面脚手架，无 Chrome/WebView 运行依赖。作者按 Vue + Naive 派生 API 的有界能力开发，不实现路由栈，不将 Naive 适配宣称为任意 Web 组件库兼容。

## 作者项目与职责

`packages/crabpad-sdk/export/create-scaffold.cjs` 消费 `packages/crabpad-sdk/templates/vue`、runtime/stylec 二进制、物料与能力快照。SDK 导出和源码模式初始化共用这个生成器。它从 SDK 目录复制共享模块，并保留模板中的 `native/cli.cjs` 作为作者项目入口。

生成项目默认入口为 `src/crabpad.vue`，由 `crabpad.config.cjs` 配置；其余结构为 `native/cli.cjs`、`native/components.tbl`、`bin/`、`target/build/`、`target/package/`。仓库 backend 前缀不进入分发拓扑。

失败保留根 INCOMPLETE.txt；dev/build/package 的 STARTER_INCOMPLETE 门控同源。构建使用现有 esbuild/SFC 与 Rust stylec，真实输入图、原始字节快照、最终源/复制校验和最后指针提交保留；不引入 Vite 或新语言编译器。

安装依赖后运行 `native/cli.cjs` 的 `dev/test/build/run/package`。`test` 与仓库复用同一个 Node 执行器、逐文件收据和判据；只扫描作者项目的 `tests/`，报告落在 `target/verify/`。`package` 先要求该次测试完整通过，再执行 build + writeDistribution v2 + packageStandalone，始终 CANDIDATE_ONLY，runtimeVerified:false、licensesComplete:false；不是再分发许可或干净机器放行。

`packages/crabpad-sdk/cli/package-sdk.cjs` 使用同一个脚手架生成器导出 Windows SDK 候选目录。候选携带已构建的宿主和 CSS 编译器、Vue 原生适配、构建逻辑与由文件清单和哈希核对的模板。`packages/crabpad-sdk/cli/crabpad-sdk.cjs` 从候选模板执行 `init`，其他命令委托给生成项目已有入口。CrabPad 仓库内的产品发布由根 `npm run release` 调用 SDK 的 CrabPad profile；独立 SDK 候选用于生成项目，不作为 CrabPad 产品包的运行时输入。两条发布目标共享 SDK 构建、测试、资源校验与封包实现，不搬动 Rust 真源，也不发布到注册表。

产品和 SDK 共用 `packages/crabpad-sdk/vue-native/` 下的 Vue 与 CSS-render 适配。脚手架将共享原生适配、编译、测试与项目命令模块原样复制到生成项目的 `native/`。产品构建与生成项目各自传入自己的 Node 依赖目录。

## 生成物料

产品专用实现位于 `packages/crabpad-sdk/crabpad/tools/materials/`；SDK 与产品验收回归统一在 `packages/crabpad-sdk/tests/`。工具目录只放实现，不放测试；仓库根不保留 `tests/` 或 `tools/`：

1. collect-generated-components：实际两轮提取与编译器/Node 普通文件副本，加载来源记录、源码钉住与表字节对比；只生成 checkpoint。
2. trace-generated-modules / check-generated-modules：记录真实 nextLoad 返回字节，七个独立子进程分组核对完整模块集合、源/磁盘哈希、输入与 trace 绑定、最终再读；明确 OS/非模块闭包、历史生成和法律未验证。
3. prepareGeneratedComponentCapture：读取真实固定原件/证明和当前校验器，生成 UNVERIFIED 准备目录；不提升。
4. captureGeneratedMaterials：唯一提升口，重新核对当前身份与最终源/复制字节后移除 INCOMPLETE 标记。

历史 A/B/receipts/proofs 先封存，不手工补新哈希或“已通过”字段。当前 helper/normalizer/采集源码或声明输入改变必须重新真实捕获；反例使用声明数据夹具，不冒充真机生成。

## 界限

- 缺件或错 seal 可读失败，不静默回退。bundle 手工重打后通过 packages/crabpad-sdk/crabpad/build/seal-bundles.cjs 重新对账。
- 能力 JSON 是声明/证据指针，不是本轮执行证明；生成前验证原始快照再复制同一字节。
- 源码构建迁移、离屏 GPU、单组件合同、模块来源证明各自报告，不能替代官方 browser/DPR、真实桌面/输入、性能、全部依赖和再分发许可。
- 产品预览公开十项与独立 starter 更大内部 barrel 是不同分母，兼容范围见 ui/src/scaffold/COMPATIBILITY.md。
