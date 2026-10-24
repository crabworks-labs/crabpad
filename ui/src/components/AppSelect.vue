<script setup lang="ts">
/** 项目统一下拉（原生 <select> 的薄壳）：选中项文字与右侧 ▾ 由宿主绘制
 * （paint.rs 的 select 分支），点击由宿主开 Picker 浮层——这里只统一外观与取值，
 * 不重画弹层。布局壳与 AppInput 同构：父级 flex 决定宽度（.ai-grow / .ai-block），
 * 选项仍由插槽里的原生 <option> 提供（renderer-ops 维护 el.options）。
 * 样式在 ui/src/styles.css（.app-select，单源）。 */
const props = defineProps<{
  modelValue: string
  disabled?: boolean
  title?: string
}>()

const emit = defineEmits<{
  'update:modelValue': [value: string]
  change: [value: string]
}>()

function onChange(e: Event): void {
  const value = (e.target as HTMLSelectElement).value
  emit('update:modelValue', value)
  emit('change', value)
}
</script>

<template>
  <div class="app-select" :class="{ 'is-disabled': props.disabled }">
    <select
      class="app-select__control"
      :value="modelValue"
      :disabled="disabled"
      :title="title"
      @change="onChange"
    >
      <slot />
    </select>
  </div>
</template>
