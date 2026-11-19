<script setup>
import { onMounted, ref } from 'vue'
const props = defineProps({ scale: { type: Number, default: 1 } })
const nodes = new Map()

const shown = ref(true)
const visible = ref(true)
const items = ref(['a', 'b'])
const events = []
onMounted(() => {
  globalThis.__vueTransitionFixture = {
    command(value) {
      if (value === 'leave') shown.value = false
      else if (value === 'show-hide') visible.value = false
      else if (value === 'show-enter') visible.value = true
      else if (value === 'reorder') items.value = ['b', 'a']
      else if (value === 'group-remove') items.value = ['b']
      else if (value === 'group-add') items.value = ['b', 'c']
      else if (value === 'group-reset') items.value = ['a', 'b']
      else if (value === 'enter') shown.value = true
      else throw new Error('unknown transition fixture command')
    },
    snapshot: () => ({ events: events.slice(), shown: shown.value, visible: visible.value, items: items.value.slice(),
      rects: Object.fromEntries([...nodes].map(([name, el]) => [name, el.getBoundingClientRect()])),
    }),
  }
})
</script>

<template>
  <main class="transition-page" :style="{ transform: `scale(${props.scale})`, transformOrigin: '0 0' }">
    <Transition name="fade" appear @after-enter="events.push('entered')" @after-leave="events.push('left')">
      <div v-if="shown" :ref="el => { if (el) nodes.set('fade', el); else nodes.delete('fade') }" class="fade-tile" data-probe="fade" @click="events.push('clicked')" />
    </Transition>
    <Transition name="fade" appear @after-enter="events.push('show-entered')" @after-leave="events.push('show-left')" @leave-cancelled="events.push('show-cancelled')">
      <div v-show="visible" :ref="el => { if (el) nodes.set('show', el); else nodes.delete('show') }" class="show-tile" data-probe="show" />
    </Transition>
    <TransitionGroup name="rows" tag="section" class="rows">
      <div v-for="item in items" :key="item" :ref="el => { if (el) nodes.set('row-' + item, el); else nodes.delete('row-' + item) }" class="row" :class="'row-' + item" :data-probe="'row-' + item" @click="events.push(item)">{{ item }}</div>
    </TransitionGroup>
  </main>
</template>

<style scoped>
.transition-page { width: 360px; height: 240px; background: #000; position: relative; }
.fade-tile, .show-tile { position: absolute; top: 20px; width: 60px; height: 40px; background: #ff0000; }
.fade-tile { left: 20px; }
.show-tile { left: 100px; background: #00ff00; }
.fade-enter-active, .fade-leave-active { transition: opacity 100ms linear; }
.fade-enter-from, .fade-leave-to { opacity: 0; }
.fade-enter-to, .fade-leave-from { opacity: 1; }
.rows { position: absolute; left: 20px; top: 100px; display: flex; flex-direction: column; gap: 8px; }
.row { width: 100px; height: 32px; background: #0000ff; color: #fff; }
.row-b { background: #ff8800; }
.row-c { background: #00cc88; }
.rows-move { transition: transform 100ms linear; }
.rows-enter-active, .rows-leave-active { transition: opacity 100ms linear; }
.rows-enter-from, .rows-leave-to { opacity: 0; }
</style>
