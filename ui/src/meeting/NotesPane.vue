<script setup lang="ts">
/** 手工记录区（会议模式左栏）：
 * 原生渲染器不给第二编辑器实例（editor-shim 的 create() 是空壳，把内容画不出来），
 * 故改为「只读纪要行 + 单行输入」的真控件模型：每行是普通文本节点（自动折行），
 * 底部输入框走宿主表单焦点管线（点击 → FormState → 键盘输入），Enter/添加把
 * 新行写回 meeting.notes 并立即落盘。
 * 「标记要点」/「引用到笔记」经 store.insertRequest 追加为末尾新行。
 * 内容镜像进 meeting store 并节流经 meetingNotes 落盘会话目录。
 * 组件形态（naive 批次二）：「添加」钮 `.np-add`（min-height 30px 实心主色）改
 * `AppButton size="small" type="primary"`（naive small = 28px/14px 字，`.n-button`
 * 自带 `flex-shrink: 0`，原族的布局属性无需另补）。输入框留 chrome 原生 `<input>`：
 * 宿主表单焦点管线（点击 → FormState → IME/键盘）按原生控件建模。 */

import { computed, onMounted, ref, watch } from 'vue'
import { AppButton } from '../components/native'
import { useMeeting } from '../meeting/store'
import { t } from '../i18n'

const meeting = useMeeting()
const draft = ref('')

const lines = computed(() => (meeting.notes === '' ? [] : meeting.notes.split('\n')))

/** 写回 notes：store 内 2s 节流发送，插入类操作随后 flush 立落盘 */
function commit(next: string): void {
  meeting.onNotesInput(next)
}

function addLine(): void {
  const line = draft.value.replace(/\s+$/, '')
  if (line.trim() === '') return
  commit(meeting.notes === '' ? line : `${meeting.notes}\n${line}`)
  meeting.flushNotes()
  draft.value = ''
}

/** 插入请求（标记要点 / 引用到笔记）：以新行追加，去掉两侧包裹的空行 */
function appendInsert(text: string): void {
  const payload = text.replace(/^\n+/, '').replace(/\n+$/, '')
  if (payload === '') return
  commit(meeting.notes === '' ? payload : `${meeting.notes}\n${payload}`)
  meeting.flushNotes()
}

/** 组件挂载前到达的请求已由 store 持有，此处只消费挂载后的新 tick */
let lastTick = 0
onMounted(() => {
  lastTick = meeting.insertRequest?.tick ?? 0
})
watch(
  () => meeting.insertRequest?.tick,
  (tick) => {
    if (tick === undefined || tick === lastTick) return
    lastTick = tick
    if (meeting.insertRequest !== null) appendInsert(meeting.insertRequest.text)
  },
)
</script>

<template>
  <div class="notes-pane">
    <div class="np-list">
      <p v-if="lines.length === 0" class="np-empty">{{ t('meeting.notesEmpty') }}</p>
      <p v-for="(line, i) in lines" :key="i" class="np-line" :class="{ 'np-blank': line === '' }">{{ line === '' ? ' ' : line }}</p>
    </div>
    <div class="np-compose">
      <input
        v-model="draft"
        class="np-input"
        type="text"
        :placeholder="t('meeting.notesPlaceholder')"
        spellcheck="false"
        @keydown.enter="addLine"
      />
      <AppButton :disabled="draft.trim() === ''" @click="addLine" size="small">{{ t('meeting.notesAdd') }}</AppButton>
    </div>
  </div>
</template>

<style scoped>
.notes-pane {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.np-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding: 12px 16px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.np-empty {
  margin: 0;
  padding: 24px 0;
  text-align: center;
  color: var(--text2);
  font-size: var(--fs-m);
}
.np-line {
  margin: 0;
  min-height: 20px;
  color: var(--text);
  font-size: var(--fs-m);
  line-height: 1.65;
  white-space: pre-wrap;
  text-align: left;
}
.np-blank { min-height: 12px; }
.np-compose {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 10px 12px;
  border-top: 1px solid var(--border);
  background: var(--chrome);
  flex-shrink: 0;
}
.np-input {
  flex: 1 1 200px;
  min-width: 0;
  min-height: 30px;
  padding: 0 10px;
  border: 1px solid var(--border);
  border-radius: 7px;
  background: var(--surface);
  color: var(--text);
  font-size: var(--fs-m);
}
</style>
