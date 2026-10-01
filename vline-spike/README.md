# vline-spike — E5 议题 2.3「V 线」技术悬崖验证（2026-10-01，10/10 PASS）

rquickjs 0.14（QuickJS）+ Vue 3.5 production runtime + `createRenderer` 自定义渲染器，
验证「原生 Rust 展示现有 Vue 组件」路线的唯一技术悬崖：**QuickJS（非 V8）能否完整跑 Vue 3**。

## 结论

全过：Proxy 响应式 / computed / watch / 组件嵌套（setup+expose+emits）/
Promise 微任务调度（`Runtime::execute_pending_job` 驱动）/ createRenderer patch 序列
（首帧 mount → 点击增量 patch → 连点调度合并 → unmount remove）。

## 复跑

```sh
# 1. 打包（需在有 node_modules 的 ui/ 目录下跑；ui/vline-spike.entry.js 是 JS 侧源码）
cd ../ui && node node_modules/esbuild/bin/esbuild ./vline-spike.entry.js --bundle \
  --format=cjs --platform=browser \
  --define:process.env.NODE_ENV='"production"' \
  --define:__VUE_OPTIONS_API__=true --define:__VUE_PROD_DEVTOOLS__=false \
  --define:__VUE_PROD_HYDRATION_MISMATCH_DETAILS__=false \
  --outfile=../vline-spike/bundle.js
# 2. 跑断言
cd ../vline-spike && cargo run --release
```

## 关键坑

- rquickjs `ctx.with` 闭包存活期 runtime 处于「活动」状态，闭包内调
  `rt.execute_pending_job()` 会 RefCell 重入 panic——**JS 调用与微任务泵必须交替放在 with 外**。
- `createRenderer({ patchProp, ...nodeOps })`——patchProp 是与 nodeOps 并列的必传项。
- Vue 调度器载体是 `Promise.resolve().then`；QuickJS 原生支持，rquickjs 同步 Runtime
  用 `execute_pending_job()` 循环泵出。
