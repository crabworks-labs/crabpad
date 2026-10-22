<template>
  <!-- EditorHost 桩（E5 新架构）：Monaco 深耦合组件的替身。
       真实编辑视口由 Rust EditorSurface 绘制——App.vue 布局里这块区域是
       「留给宿主画编辑表面的洞」（tag editorarea 的语义在新架构由 Rust 侧
       按 chrome layout rect 推导）。 -->
  <div class="editor-host editor-host-stub"></div>
</template>

<script setup lang="ts">
/**
 * EditorHost 桩：仅满足 App.vue 的接口契约，不实现编辑器。
 *
 * 契约（从真实 EditorHost.vue 提取，必须一致，否则 App.vue 门控卡死）：
 *   - emit('ready')：真实组件在 Monaco 装载完成（或失败放行）时发；
 *     App.vue 用 monacoReady/editorReady/pluginsReady 三段门控冲刷排队的
 *     sessionRestore/fileOpened。**桩若不发 ready，会话恢复与启动文件将永久
 *     排队不出**（血训：静默功能缺失，表现为「打开文件没反应」）。
 *   - 无必需 props。
 *
 * 新架构下的编辑能力入口：Rust 编辑内核（gui/src/edit：rope+txn+monarch+
 * 大文件换窗）→ EditorSurface 绘制。前端不持有文本（见 monaco-shim 的 __kb
 * 双向转发），故本桩无 model 交互面。
 */
import { onMounted } from 'vue'

const emit = defineEmits<{ ready: [] }>()

onMounted(() => {
  // 与真实组件同语义：装载即放行（新架构无 Monaco 装载阶段，立即就绪）
  emit('ready')
})
</script>
