<script setup lang="ts">
import { computed } from 'vue'

const props = defineProps<{ caseId: string }>()
const families = new Set([
  'flex-row-center', 'flex-column-center', 'grid-center', 'padding-margin-px',
  'margin-auto-block', 'margin-auto-flex', 'negative-margin',
  'percentage-padding', 'percentage-margin', 'percentage-gap',
  'align-self-stretch', 'border-box', 'content-box', 'border-edges',
  'flex-grow', 'em-short-long', 'em-long-short',
])
const family = computed(() => {
  const match = /^(.*)-(960|480)$/.exec(props.caseId)
  if (!match || !families.has(match[1])) throw new Error(`Unknown layout case: ${props.caseId}`)
  return match[1]
})
</script>

<template>
  <div data-layout-id="root" class="layout-fixture-root">
    <div v-if="family === 'flex-row-center'" data-layout-id="row" class="layout-fixture-box layout-fixture-row">
      <div data-layout-id="row-a" class="layout-fixture-a" />
      <div data-layout-id="row-b" class="layout-fixture-b" />
    </div>
    <div v-else-if="family === 'flex-column-center'" data-layout-id="column" class="layout-fixture-box layout-fixture-column">
      <div data-layout-id="column-a" class="layout-fixture-a" />
      <div data-layout-id="column-b" class="layout-fixture-b" />
    </div>
    <div v-else-if="family === 'grid-center'" data-layout-id="grid" class="layout-fixture-box layout-fixture-grid">
      <div data-layout-id="grid-item" class="layout-fixture-b" />
    </div>
    <div v-else-if="family === 'padding-margin-px'" data-layout-id="padded" class="layout-fixture-box layout-fixture-padded">
      <div data-layout-id="padded-item" class="layout-fixture-b layout-fixture-margin-px" />
    </div>
    <div v-else-if="family === 'margin-auto-block'" data-layout-id="block" class="layout-fixture-box layout-fixture-block">
      <div data-layout-id="block-item" class="layout-fixture-b layout-fixture-auto-block" />
    </div>
    <div v-else-if="family === 'margin-auto-flex'" data-layout-id="flex" class="layout-fixture-box layout-fixture-flex">
      <div data-layout-id="flex-left" class="layout-fixture-a" />
      <div data-layout-id="flex-right" class="layout-fixture-b layout-fixture-auto-flex" />
    </div>
    <div v-else-if="family === 'negative-margin'" data-layout-id="negative" class="layout-fixture-box layout-fixture-flex">
      <div data-layout-id="negative-a" class="layout-fixture-b" />
      <div data-layout-id="negative-b" class="layout-fixture-a layout-fixture-negative" />
    </div>
    <div v-else-if="family === 'percentage-padding'" data-layout-id="percent" class="layout-fixture-box layout-fixture-percent-padding">
      <div data-layout-id="percent-item" class="layout-fixture-b" />
    </div>
    <div v-else-if="family === 'percentage-margin'" data-layout-id="percent" class="layout-fixture-box layout-fixture-flex">
      <div data-layout-id="percent-item" class="layout-fixture-b layout-fixture-percent-margin" />
    </div>
    <div v-else-if="family === 'percentage-gap'" data-layout-id="percent" class="layout-fixture-box layout-fixture-flex layout-fixture-percent-gap">
      <div data-layout-id="gap-a" class="layout-fixture-a" />
      <div data-layout-id="gap-b" class="layout-fixture-b" />
    </div>
    <div v-else-if="family === 'align-self-stretch'" data-layout-id="stretch" class="layout-fixture-box layout-fixture-stretch">
      <div data-layout-id="stretch-item" class="layout-fixture-stretch-item" />
    </div>
    <div v-else-if="family === 'border-box' || family === 'content-box'" data-layout-id="sized" class="layout-fixture-box layout-fixture-sized" :class="family === 'content-box' ? 'layout-fixture-content-box' : 'layout-fixture-border-box'">
      <div data-layout-id="sized-item" class="layout-fixture-a" />
    </div>
    <div v-else-if="family === 'border-edges'" data-layout-id="bordered" class="layout-fixture-box layout-fixture-bordered">
      <div data-layout-id="bordered-item" class="layout-fixture-a" />
    </div>
    <div v-else-if="family === 'flex-grow'" data-layout-id="grow" class="layout-fixture-box layout-fixture-flex layout-fixture-grow">
      <div data-layout-id="grow-a" class="layout-fixture-grow-a" />
      <div data-layout-id="grow-b" class="layout-fixture-grow-b" />
      <div data-layout-id="grow-c" class="layout-fixture-grow-c" />
    </div>
    <div v-else-if="family === 'em-short-long'" data-layout-id="em" class="layout-fixture-box layout-fixture-em layout-fixture-em-short-long">
      <div data-layout-id="em-item" class="layout-fixture-a layout-fixture-em-margin" />
    </div>
    <div v-else-if="family === 'em-long-short'" data-layout-id="em" class="layout-fixture-box layout-fixture-em layout-fixture-em-long-short">
      <div data-layout-id="em-item" class="layout-fixture-a layout-fixture-em-margin" />
    </div>
  </div>
</template>

<style>
.layout-fixture-root {
  position: relative;
  display: block;
  box-sizing: border-box;
  width: 100%;
  height: 100%;
  margin: 0;
  padding: 0;
  border: 0;
  font-size: 16px;
}
.layout-fixture-box,
.layout-fixture-a,
.layout-fixture-b,
.layout-fixture-stretch-item,
.layout-fixture-grow-a,
.layout-fixture-grow-b,
.layout-fixture-grow-c {
  box-sizing: border-box;
  margin: 0;
  padding: 0;
  border: 0;
  flex-shrink: 0;
}
.layout-fixture-box {
  position: absolute;
  left: 40px;
  top: 24px;
  width: 320px;
  height: 180px;
  display: block;
}
.layout-fixture-a { width: 40px; height: 20px; }
.layout-fixture-b { width: 60px; height: 40px; }
.layout-fixture-row {
  display: flex;
  flex-direction: row;
  justify-content: center;
  align-items: center;
  gap: 12px;
}
.layout-fixture-column {
  display: flex;
  flex-direction: column;
  justify-content: center;
  align-items: center;
  gap: 12px;
}
.layout-fixture-grid { display: grid; place-items: center; }
.layout-fixture-padded { padding: 11px 17px 23px 29px; }
.layout-fixture-margin-px { margin: 7px 13px 19px 24px; }
.layout-fixture-auto-block { margin-left: auto; margin-right: auto; }
.layout-fixture-flex { display: flex; align-items: flex-start; }
.layout-fixture-auto-flex { margin-left: auto; }
.layout-fixture-negative { margin-left: -12px; margin-top: -5px; }
.layout-fixture-percent-padding { padding: 10% 5%; }
.layout-fixture-percent-margin { margin: 10% 0 0 5%; }
.layout-fixture-percent-gap { column-gap: 10%; }
.layout-fixture-stretch { display: flex; align-items: flex-start; }
.layout-fixture-stretch-item { width: 60px; align-self: stretch; margin-top: 10px; margin-bottom: 30px; }
.layout-fixture-sized { width: 200px; height: 120px; padding: 10px; border: 5px solid #234567; }
.layout-fixture-border-box { box-sizing: border-box; }
.layout-fixture-content-box { box-sizing: content-box; }
.layout-fixture-bordered {
  width: 220px;
  height: 140px;
  border-top: 2px solid #234567;
  border-right: 4px solid #234567;
  border-bottom: 6px solid #234567;
  border-left: 8px solid #234567;
}
.layout-fixture-grow { gap: 10px; }
.layout-fixture-grow-a { flex: 1; height: 20px; }
.layout-fixture-grow-b { flex: 1; height: 30px; }
.layout-fixture-grow-c { flex: 1; height: 40px; }
.layout-fixture-em { display: flex; align-items: flex-start; font-size: 16px; }
.layout-fixture-em-short-long { padding: 1em; padding-left: 10px; }
.layout-fixture-em-long-short { padding-left: 10px; padding: 0.5em; }
.layout-fixture-em-margin { margin-left: 2px; margin: 0 0 0 0.5em; }
.layout-fixture-em-long-short .layout-fixture-em-margin { margin: 0.5em; margin-left: 6px; margin-top: 6px; }
</style>
