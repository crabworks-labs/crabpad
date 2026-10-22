<template>
  <!-- PreviewPane 桩（E5 新架构）：插件预览渲染器宿主。
       预览内容由插件 ctx.preview 提供（registry 已随 App.vue 打包，插件装载
       链路保持真实），但**渲染落地**需 DOM/v-html 通道——新架构由 Rust 侧
       绘制预览区（R4 实现），故此处留占位。 -->
  <div class="preview-pane preview-pane-stub"></div>
</template>

<script setup lang="ts">
/**
 * PreviewPane 桩：仅占位，满足 App.vue 的引用契约（无必需 props/emits）。
 *
 * 为什么是桩：真实 PreviewPane 依赖 `v-html` + 图片懒加载（IntersectionObserver）
 * + anchor 滚动同步——全是 DOM 能力，QuickJS 无 DOM。
 * 新架构的预览落地路径（R4）：插件预览器产出结构化节点 → Rust 控件层绘制
 * （与 SVG 图标同款：vline/svg.rs 已有 SVG 子集渲染能力）。
 */
</script>
