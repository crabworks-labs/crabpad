<script setup>
import { ref } from 'vue'
const active = ref(false)
const widthTile = ref(null)
const done = ref(false)
const events = ref([])
function record(event) {
  events.value.push({ type: event.type, property: event.propertyName, elapsed: event.elapsedTime })
  if (event.type === 'transitionend' && event.propertyName === 'width') done.value = active.value
}
function toggle(value) { active.value = value; done.value = false }
globalThis.__transitionFixture = {
  snapshot: () => ({ active: active.value, done: done.value, events: [...events.value] }),
  rects: () => ({ width: widthTile.value.getBoundingClientRect() }),
  command(raw) { toggle(JSON.parse(raw).active); return '' },
}
</script>
<template>
  <main class="transition-page">
    <h1>Native Vue · CSS transition</h1>
    <p class="intro">Rust timeline / one layout, paint and hit snapshot</p>
    <section class="transition-panel first">
      <h2>Width · color · shadow</h2>
      <div ref="widthTile" data-probe="width" class="width-tile" :class="{ active }"
        @transitionrun="record" @transitionstart="record" @transitionend="record" @transitioncancel="record" />
      <p class="caption">{{ done ? 'Completed by transitionend' : 'Real intermediate frames' }}</p>
    </section>
    <section class="transition-panel second">
      <h2>Function-preserving rotation</h2>
      <div data-probe="rotation" class="rotate-tile" :class="{ active }"><span class="marker" /></div>
      <p class="caption">0° → 180° · no matrix shrinking</p>
    </section>
    <div data-probe="pulse" class="pulse-tile" />
    <button data-probe="toggle" @click="toggle(!active)">{{ active ? 'Reverse' : 'Animate' }}</button>
    <p class="status">{{ events.length }} lifecycle events · no JavaScript animation timer</p>
  </main>
</template>
<style scoped>
.transition-page { position: absolute; left: 0; top: 0; width: 640px; height: 360px; background: #f0f4f8; color: #20384c; font-family: sans-serif; }
h1 { position: absolute; left: 24px; top: 14px; margin: 0; font-size: 24px; line-height: 32px; }
.intro { position: absolute; left: 24px; top: 48px; margin: 0; font-size: 12px; line-height: 20px; }
.transition-panel { position: absolute; top: 84px; width: 284px; height: 188px; background: #ffffff; border-radius: 10px; }
.first { left: 24px; }
.second { left: 332px; }
h2 { position: absolute; left: 16px; top: 12px; margin: 0; font-size: 14px; line-height: 22px; }
.width-tile { position: absolute; left: 20px; top: 58px; width: 80px; height: 56px; background-color: #ff0000; border-radius: 6px; box-shadow: 0 2px 4px rgba(0,0,0,.1); transition: width 400ms linear, background-color 400ms linear, box-shadow 400ms linear; }
.width-tile.active { width: 160px; background-color: #0000ff; box-shadow: 0 8px 16px rgba(0,0,0,.3); }
.rotate-tile { position: absolute; left: 92px; top: 62px; width: 100px; height: 52px; background: #16a394; transform: rotate(0deg); transform-origin: 50% 50%; transition: transform 400ms linear; }
.rotate-tile.active { transform: rotate(180deg); }
.marker { position: absolute; left: 8px; top: 8px; width: 12px; height: 12px; background: #ffffff; }
.caption { position: absolute; left: 16px; top: 150px; margin: 0; font-size: 12px; line-height: 20px; }
.pulse-tile { position: absolute; left: 20px; top: 258px; width: 60px; height: 24px; background-color: #ff0000; animation: pulse 400ms linear forwards; }
@keyframes pulse { from { background-color: #ff0000 } to { background-color: #0000ff } }
button { position: absolute; left: 24px; top: 294px; width: 104px; height: 34px; background: #20384c; color: #ffffff; border: 0; border-radius: 6px; font-size: 14px; cursor: pointer; }
.status { position: absolute; left: 144px; top: 301px; margin: 0; font-size: 12px; line-height: 20px; }
</style>
