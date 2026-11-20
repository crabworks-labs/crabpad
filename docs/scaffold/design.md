# 组件脚手架 — 设计

## 目标

用当前 Rust/winit/wgpu/QuickJS/Vue 渲染架构提供轻量桌面脚手架（无 Chrome/WebView），
作者按 Vue + naive-ui 习惯开发组件。单页面结构、不做路由栈、naive 只作设计源。

## 链路（tools/）

1. `tools/create-scaffold.cjs` 生成 starter：`templates/vue` 模板 + native 运行时/编码器二进制
   + 生成物料继承 + 许可捕获；失败保留根部 `INCOMPLETE.txt`（build 入口 `STARTER_INCOMPLETE` 消费门控）。
2. starter 内 `npm install --prefer-offline` → `native/cli.cjs build`（esbuild + SFC + CSS 审计 +
   stylec + 原生 --check，生产构建 PASS 才算数）→ `native/cli.cjs package` =
   build + writeDistribution v2 + packageStandalone ⇒ **CANDIDATE_ONLY** 目录包
   （`third-party/` 含 NOTICES/inventory/npm/texts；CANDIDATE_ONLY.txt 自曝未验证边界）。
3. 生成物料捕获链：封存 checkpoint → `captureGeneratedMaterials`（唯一授权提升口）→
   `assets/licenses/generated-components/`。**凡 helper/normalizer 再改动，必须重跑
   prepare+promote（record 自指钉住当前 verifier 身份）**。
4. `tools/lib/` starter 链（scaffold-project/license-materials/scaffold-package）+
   `tools/tests/` ~90 个闸门测试文件。

## 边界（fail-closed）

- 缺件可读 fatal，不静默回退；候选始终 CANDIDATE_ONLY（runtimeVerified:false、licensesComplete:false）。
- 手动重打 bundle 后必须重写 `target/bundles/assets.manifest.json`
  （`crabpad.exe --write-manifest`，build-id/banner/manifest 三处同一值）。
- 源码构建可迁移（任意含空格/中文目录、共享已装第三方包、禁读回原目录作者源码）≠ 独立 SDK。

## 组件面（crabpad-ui）

AppInput（含 textarea）/AppRadio(Group)/AppSlider/AppModal/AppSelect/AppDropdown/AppButton/
AppCard/AppCheckbox/AppSwitch + Message/Notification Provider 与 use 函数——原始 naive 对象，
非 web 皮肤。兼容矩阵见 `ui/src/scaffold/COMPATIBILITY.md`。
