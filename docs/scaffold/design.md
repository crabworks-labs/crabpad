# 组件脚手架 — 设计

## 目标

用 Rust/winit/wgpu/QuickJS/Vue 提供轻量单页面桌面脚手架，无 Chrome/WebView 运行依赖。作者按 Vue + Naive 派生 API 的有界能力开发，不实现路由栈，不将 Naive 适配宣称为任意 Web 组件库兼容。

## 作者项目与职责

`../crabkit/export/create-scaffold.cjs` 消费 `../crabkit/templates/vue`、runtime/stylec 二进制、随包许可原文与能力快照。SDK 导出和源码模式初始化共用这个生成器。它从 SDK 目录复制共享模块，并保留模板中的 `native/cli.cjs` 作为作者项目入口。

生成项目默认入口为 `src/crabpad.vue`，由 `crabpad.config.cjs` 配置；其余结构为 `native/cli.cjs`、`native/components.tbl`、`bin/`、`target/build/`、`target/package/`。仓库 backend 前缀不进入分发拓扑。

失败保留根 INCOMPLETE.txt；dev/build/package 的 STARTER_INCOMPLETE 门控同源。构建使用现有 esbuild/SFC 与 Rust stylec，真实输入图、原始字节快照、最终源/复制校验和最后指针提交保留；不引入 Vite 或新语言编译器。

安装依赖后运行 `native/cli.cjs` 的 `dev/test/build/run/package`。`test` 与仓库复用同一个 Node 执行器、逐文件收据和判据；只扫描作者项目的 `tests/`，报告落在 `target/verify/`。`package` 先要求该次测试完整通过，再执行 build + writeDistribution + packageStandalone，始终 CANDIDATE_ONLY，runtimeVerified:false、licensesComplete:false；不是再分发许可或干净机器放行。

`../crabkit/cli/package-sdk.cjs` 使用同一个脚手架生成器导出 Windows SDK 候选目录。候选携带已构建的宿主和 CSS 编译器、Vue 原生适配、构建逻辑与由文件清单和哈希核对的模板。`../crabkit/cli/crabpad-sdk.cjs` 从候选模板执行 `init`，其他命令委托给生成项目已有入口。CrabPad 仓库内的产品发布由根 `npm run release` 经 `crabpad.config.cjs` 声明、由 SDK `cli/build-all.cjs` 的 `project/app-*.cjs` 阶段执行（`loadApplicationConfig`、`buildApplicationFrontend`、`packageApplication`、`buildInstaller`、`publishRelease` 等）；独立 SDK 候选用于生成项目，不作为 CrabPad 产品包的运行时输入。两条发布目标共享 SDK 构建、测试、资源校验与封包实现，不搬动 Rust 真源，也不发布到注册表。

产品和 SDK 共用 `../crabkit/vue-native/` 下的 Vue 与 CSS-render 适配。脚手架将共享原生适配、编译、测试与项目命令模块原样复制到生成项目的 `native/`。产品构建与生成项目各自传入自己的 Node 依赖目录。

## 第三方许可证清单

与主流脚手架一致，许可证清单在打包时从依赖图生成，实现在 `../crabkit/licenses/license-materials.cjs`：Cargo 包表（`export/cargo-licenses.cjs` → `captureCargo`）与 esbuild metafile 里实际消费的 npm 包（`licenses/audit-scaffold-licenses.cjs::jsPackages`，lockfile 身份 + 许可原文）合并为 `third-party/`（inventory.json、texts/、NOTICES.md），每个未解析输入如实列出；候选按文件哈希清单整体核对。`native/components.tbl` 是 UI 编译步骤（`extract-naive.mjs` + stylec）的普通构建产物。

2026-12-01 退役了此前的「生成物料」证明链（自指校验器、A/B 逐字节复现、collect/trace/check 工具与 `assets/licenses/generated-components/`）：它比主流 SBOM 严得多，却因校验器指纹被钉死而无法演进，且从未完成分发许可审核。清单不是再分发放行：`CANDIDATE_ONLY`、`runtimeVerified:false`、`licensesComplete:false` 保留。

## 界限

- 缺件或错 seal 可读失败，不静默回退。前端改动后由 SDK `npm run build` 重编单一 `app.cjs` 并重写 `assets.manifest.json` 封印。
- 能力 JSON 是声明/证据指针，不是本轮执行证明；生成前验证原始快照再复制同一字节。
- 源码构建迁移、离屏 GPU、单组件合同、模块来源证明各自报告，不能替代官方 browser/DPR、真实桌面/输入、性能、全部依赖和再分发许可。
- 产品预览公开十项与独立 starter 更大内部 barrel 是不同分母，兼容范围见 ../crabkit/docs/scaffold/COMPATIBILITY.md。
