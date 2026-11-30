<script setup>
import { defineComponent, h, onBeforeUnmount, onMounted, ref } from 'vue'
import { AppButton, AppConfigProvider, AppNotificationProvider, appDarkTheme, useAppNotification } from '../../../../ui/src/components/native'
const props = defineProps({ placement: { type: String, default: 'top-right' }, dark: Boolean, scrollable: Boolean, stack: Boolean,
  overflow: Boolean, viewportWidth: { type:Number, default:960 }, viewportHeight: { type:Number, default:640 } })
const visible = ref(true)
const events = []
const content = new Map()
const Content = defineComponent({
  props: ['label'],
  setup(value) {
    onBeforeUnmount(() => { content.delete(value.label); events.push('unmounted:' + value.label) })
    return () => h('span', { ref: el => { if (el) content.set(value.label, el) }, 'data-probe': 'body-' + value.label }, 'Body ' + value.label)
  },
})
const Author = defineComponent({
  setup() {
    const notification = useAppNotification()
    onMounted(() => {
      if (!props.overflow) return
      for (let index = 0; index < 8; index++) notification.create({
        title:'Long notice ' + index, duration:0,
        content:() => h('div', { ref:el => { if (el) content.set('long-' + index, el); else content.delete('long-' + index) },
          style:{ display:'block', whiteSpace:'pre-wrap' }, 'data-probe':'long-' + index },
          Array.from({ length:4 }, (_, line) => 'Notice ' + index + ' content line ' + line).join('\n')),
        action:() => h('button', { 'data-probe':'long-action-' + index, onClick:() => events.push('long-action:' + index) }, 'Action ' + index),
      })
    })
    let timed
    const show = (label, type, duration = 0, closable = true) => notification[type]({
      title: 'Title ' + label, description: props.stack ? undefined : 'Description ' + label,
      content: props.stack ? 'Native notification body. Close or activate its action.' : () => h(Content, { label }), duration, closable, keepAliveOnHover: true,
      action: () => props.stack
        ? h(AppButton, { 'data-probe': 'action-' + label, onClick: () => events.push('action:' + label) }, { default: () => 'Notice action' })
        : h('button', { 'data-probe': 'action-' + label, onClick: () => events.push('action:' + label) }, 'Action'),
      onAfterEnter: () => events.push('entered:' + label),
      onAfterLeave: () => events.push('left:' + label),
    })
    return () => h('section', { class: 'notification-controls' }, [
      h('button', { 'data-probe': 'first', onClick: () => show('first', 'success') }, 'Success notice'),
      h('button', { 'data-probe': 'second', onClick: () => show('second', 'error') }, 'Error notice'),
      h('button', { 'data-probe': 'destroy-all', onClick: () => notification.destroyAll() }, 'Close all'),
      h('button', { 'data-probe': 'timed', onClick: () => { timed = show('timed', 'info', 1000, false) } }, 'Timed'),
      h('button', { 'data-probe': 'update', onClick: () => {
        timed.title = 'Updated title'
        timed.description = 'Updated description'
        timed.content = () => h(Content, { label: 'updated' })
      } }, 'Update'),
      h('button', { 'data-probe': 'outsider', onClick: () => setTimeout(() => events.push('outsider'), 10000) }, 'Other timer'),
      h('button', { 'data-probe': 'multiline', onClick: () => notification.create({
        title: 'Multiline', description: 'First line\nSecond line',
        content: '  Alpha  Beta\nSecond line\n\nLast line', meta: 'Meta', duration: 0,
        action: () => h('button', { 'data-probe': 'action-long', onClick: () => events.push('action:long') }, 'Action long'),
        onAfterEnter: () => events.push('entered:long'),
      }) }, 'Multiline'),
    ])
  },
})
globalThis.__notificationFixture = {
  snapshot: () => ({ visible: visible.value, events: [...events],
    rects: Object.fromEntries([...content].map(([label, el]) => [label, el.getBoundingClientRect()])),
  }),
}
</script>
<template>
  <AppConfigProvider abstract :theme="dark ? appDarkTheme : null">
    <main class="notification-page" :class="{ dark, overflow }" :style="{ width:viewportWidth + 'px', height:viewportHeight + 'px' }">
      <h1>Native notification</h1>
      <p>Original component · Rust frame clock · no browser runtime</p>
      <button class="provider-toggle" data-probe="provider" @click="visible = !visible">Toggle provider</button>
      <AppNotificationProvider v-if="visible" :placement="placement" v-bind="stack ? {} : { scrollable }" :max="overflow ? 12 : 3"
        :container-style="overflow ? { width:Math.min(409, viewportWidth) + 'px' } : null">
        <Author />
      </AppNotificationProvider>
    </main>
  </AppConfigProvider>
</template>
<style scoped>
.notification-page { position: absolute; left: 0; top: 0; width: 960px; height: 640px; background: #f0f4f8; color: #20384c; font-family: sans-serif; }
.notification-page.dark { background: #18181c; color: #e8e8ea; }
h1 { position: absolute; left: 32px; top: 300px; margin: 0; font-size: 24px; line-height: 32px; }
p { position: absolute; left: 32px; top: 342px; margin: 0; font-size: 12px; line-height: 20px; }
.notification-controls { position: absolute; left: 32px; top: 400px; display: flex; gap: 12px; }
button { padding: 8px 12px; border: 1px solid #86868b; background: transparent; color: inherit; font-family: inherit; font-size: 14px; line-height: 20px; cursor: pointer; }
.provider-toggle { position: absolute; left: 32px; top: 456px; }
.notification-page.overflow .notification-controls { left:16px; top:16px; flex-direction:column; }
.notification-page.overflow h1, .notification-page.overflow p { display:none; }
.notification-page.overflow .provider-toggle { left:16px; top:480px; }
</style>
