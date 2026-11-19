<script setup>
import { ref, onMounted, onBeforeUnmount, isProxy } from 'vue'
import { on, off } from 'evtd'

const root = ref(null)
const text = ref('initial')
const count = ref(0)
const events = []
const record = name => event => events.push(`${name}:${event.key || event.type}:${event.eventPhase}:${event.target.__tag}:${event.currentTarget.__tag || 'document'}`)
const delegated = record('delegate')
const documentKey = record('document')
const childKey = event => {
  record('child')(event)
  if (event.ctrlKey && event.key === 'b') { event.preventDefault(); event.stopPropagation() }
}
onMounted(() => {
  on('keydown', root.value, delegated)
  document.addEventListener('keydown', documentKey)
})
onBeforeUnmount(() => {
  off('keydown', root.value, delegated)
  document.removeEventListener('keydown', documentKey)
})
globalThis.__nativeEventProbe = () => ({ text: text.value, count: count.value, rootTag: root.value?.__tag,
  windowKeys: globalThis.__listeners?.keydown?.length || 0, rootProxy: isProxy(root.value), events: events.splice(0) })
</script>
<template>
  <section ref="root" @keydown.capture="record('capture')($event)" @keydown="record('parent')($event)">
    <input v-model="text" @keydown="childKey" />
    <button @click.once="count++">Once</button>
    <output>{{ text }}:{{ count }}</output>
  </section>
</template>
