<script setup lang="ts">
/** 项目统一输入框（ElementUI n-input 同形，按 V 线约束实现）：
 * wrapper 扛布局（.ai-grow = flex:1 1 120px —— V 线法则：可打字 input 禁止
 * flex:1 1 0，basis 0 会把文字测量打没：占位符消失、无法输入），内层 input 只管文字。
 * API：v-model / placeholder / disabled / clearable / type / rule（失焦与回车触发，
 * 输入中仅清除已报错误）；插槽 prefix / suffix；事件 update:modelValue / enter /
 * focus / blur / clear / invalid。样式在 ui/src/App.vue 的全局 `<style>`（.app-input，单源）。 */
import { ref } from 'vue'
import type { InputRule } from './appInputRules'

const props = defineProps<{
  modelValue: string
  placeholder?: string
  disabled?: boolean
  clearable?: boolean
  type?: 'text' | 'password'
  rule?: InputRule
}>()

const emit = defineEmits<{
  'update:modelValue': [value: string]
  enter: []
  focus: []
  blur: []
  clear: []
}>()

const focused = ref(false)
const error = ref('')

function runRule(): void {
  if (props.rule === undefined) {
    error.value = ''
    return
  }
  const verdict = props.rule.validate(props.modelValue)
  error.value = verdict === true ? '' : verdict
}

function onInput(e: Event): void {
  const value = (e.target as HTMLInputElement).value
  emit('update:modelValue', value)
  if (error.value !== '') {
    // 已报错后输入中即时复检，改对即撤红（未报错时不在输入中打扰）
    const verdict = props.rule?.validate(value)
    error.value = verdict === true || verdict === undefined ? '' : verdict
  }
}
function onEnter(): void {
  runRule()
  emit('enter')
}
function onBlur(): void {
  focused.value = false
  runRule()
  emit('blur')
}
function onClear(): void {
  error.value = ''
  emit('update:modelValue', '')
  emit('clear')
}
/** 提交侧校验：点按钮不经过失焦/回车时，父组件用它把错误显示出来。 */
function validate(): boolean {
  runRule()
  return error.value === ''
}
defineExpose({ validate })
</script>

<template>
  <div class="app-input" :class="{ 'is-focus': focused, 'is-disabled': disabled, 'is-error': error !== '' }">
    <div class="app-input__box">
      <span v-if="$slots.prefix" class="app-input__side"><slot name="prefix" /></span>
      <input
        class="app-input__inner"
        :type="type ?? 'text'"
        :value="modelValue"
        :placeholder="placeholder"
        :disabled="disabled"
        spellcheck="false"
        autocomplete="off"
        @input="onInput"
        @keydown.enter="onEnter"
        @focus="focused = true; emit('focus')"
        @blur="onBlur"
      />
      <span
        v-if="clearable && !disabled && modelValue !== ''"
        class="app-input__side app-input__clear"
        role="button"
        aria-label="clear"
        @mousedown.prevent="onClear"
      ><svg width="12" height="12" viewBox="0 0 12 12"><path d="M3 3l6 6M9 3l-6 6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" fill="none" /></svg></span>
      <span v-else-if="$slots.suffix" class="app-input__side"><slot name="suffix" /></span>
    </div>
    <div v-if="error !== ''" class="app-input__error">{{ error }}</div>
  </div>
</template>
