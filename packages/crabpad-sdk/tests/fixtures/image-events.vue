<script setup>
import { ref, onMounted } from 'vue'

const first = 'data:image/svg+xml,%3Csvg%20width="12"%20height="8"%3E%3Crect%20width="12"%20height="8"%20fill="red"/%3E%3C/svg%3E'
const second = 'data:image/svg+xml,%3Csvg%20width="24"%20height="16"%3E%3Crect%20width="24"%20height="16"%20fill="blue"/%3E%3C/svg%3E'
const invalid = 'data:image/svg+xml,%3Csvg%3E%3Cfilter/%3E%3C/svg%3E'
const source = ref(first)
const visible = ref(true)
const image = ref(null)
const status = ref('waiting')
const events = []
const pair = ref(false)
const pairOther = ref(true)
const pairEvents = []
const firstOfPair = () => { pairEvents.push('first'); pairOther.value = false }
let fallback = false
let detached = null
const record = event => {
  events.push({ type: event.type, complete: event.target.complete, width: event.target.naturalWidth,
    height: event.target.naturalHeight, id: event.target.__id, bubbles: event.bubbles, cancelable: event.cancelable })
  status.value = event.type
  if (fallback && event.type === 'error') source.value = second
}
onMounted(() => {
  globalThis.__imageFixture = {
    command(raw) {
      const command = JSON.parse(raw)
      if (command.op === 'source') source.value = command.value === 'second' ? second : command.value === 'invalid' ? invalid : first
      else if (command.op === 'hide') { detached = image.value; visible.value = false }
      else if (command.op === 'show') visible.value = true
      else if (command.op === 'fallback') { fallback = true; source.value = invalid }
      else if (command.op === 'pair') { pair.value = true; pairOther.value = true }
      else throw Error('unknown image fixture command')
      return ''
    },
    snapshot() {
      const current = image.value || detached
      return { status: status.value, events: events.slice(), pairEvents: pairEvents.slice(), id: current?.__id, complete: current?.complete,
        width: current?.naturalWidth, height: current?.naturalHeight, source: current?.src,
        currentSrc: current?.currentSrc, request: current?.__imageRequest }
    },
  }
})
</script>
<template>
  <main @load="events.push('unexpected-bubble')" @error="events.push('unexpected-error-bubble')">
    <img v-if="visible" ref="image" :src="source" @load="record" @error="record" style="width:48px" />
    <output>{{ status }}</output>
    <section v-if="pair">
      <img :src="first" @load="firstOfPair" />
      <img v-if="pairOther" :src="second" @load="pairEvents.push('second')" />
    </section>
  </main>
</template>
