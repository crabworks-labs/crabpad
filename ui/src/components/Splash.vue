<script setup lang="ts">
/** 启动加载层（P2 Task 2）：Monaco 装载期间的全屏遮罩。
 * 显隐与 300ms 淡出由 App.vue 控制（v-if + <Transition name="splash">），
 * 进度条为纯 CSS 不定态动画。
 * 文案/配色/布局与宿主壳 paint_splash（src/main.rs）严格对齐：WebView2 孵化期
 * 原生绘制同构画面，就绪后无缝接管，用户不感知两段切换。 */
</script>

<template>
  <div class="splash" role="status" aria-label="正在启动，请稍候">
    <div class="splash-brand">
      <span class="splash-logo">&#x1F980;</span>
      <span class="splash-word">CrabPad</span>
    </div>
    <div class="splash-bar"><div class="splash-bar-fill"></div></div>
    <div class="splash-text">正在启动，请稍候…</div>
  </div>
</template>
