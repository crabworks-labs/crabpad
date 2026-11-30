// 编译期 css-render SSR 适配层：让 naive-ui 的样式挂载**永不触碰 document**。
//
// naive-ui 的每个组件在 setup 里经 `useStyle`/`useTheme` 调 css-render 的
// `mount()`。浏览器里 mount 会 `document.head` 查询/插入 <style>；SSR 环境下
// `@css-render/vue3-ssr::useSsrAdapter()` 返回适配器，mount 识别到它之后**立即
// 返回**（css-render/esm/mount.js：`if (ssrAdapter) { adapter.adapter(id, css); return }`），
// 不再碰 DOM。而官方 useSsrAdapter 用 `typeof document !== 'undefined'` 判定浏览器、
// 有 document 就返回 undefined —— QuickJS 里我们既没有真 document 也不想造一个，
// 故在构建期把该模块整体替换成本文件：useSsrAdapter() 恒返回一个**丢弃样式**的
// 空适配器，mount 走 SSR 早退路径。
//
// 样式真源不在这里：naive 的规则表由 `packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs` 在
// Node 里用同一 SSR 通道提取成 `crates/crabpad-runtime/src/vline/native-naive.tbl`，由 Rust 引擎消费。
// 运行时再挂一份 CSS 既无消费者也无处可放，所以 adapter 是 no-op。

const context = { ids: new Set(), styles: [] }

/** naive/vueuc 在 setup 期调用；恒返回适配器 = 恒走 SSR 早退分支。 */
export function useSsrAdapter() {
  return {
    adapter(id, style) {
      // 去处：extract-naive.mjs 在构建期提取。运行时丢弃。
      void id
      void style
    },
    context,
  }
}

/** 兼容 `app.use(setup)` 用法：提供上下文占位，collect 恒空。 */
export function setup(app) {
  app.provide('css-render-ssr-context', context)
  return {
    collect() {
      return ''
    },
  }
}
