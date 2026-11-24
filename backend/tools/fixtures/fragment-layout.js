import { createRenderer, h, ref, Fragment } from 'vue'
import { createShell } from '../../../ui/native/components/ops-core.js'

const shell = createShell()
const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
let app, items
const Page = {
  setup() {
    items = ref(['a', 'b', 'c', 'd', 'e'])
    return () => h('div', {
      class: 'fragment-grid',
      style: { display: 'grid', gridTemplateColumns: 'repeat(3, 40px)', gap: '10px', width: '140px' },
    }, [h(Fragment, null, items.value.map(name => h('div', {
      key: name, 'data-item': name, style: { width: '40px', height: '20px', background: '#ff0000' },
    }, name)))])
  },
}

globalThis.VLINE = {
  mount() {
    app = renderer.createApp(Page)
    app.config.errorHandler = shell.onError
    app.config.warnHandler = shell.onWarn
    app.mount(shell.makeRoot('ROOT'))
    return shell.join()
  },
  reorder(value) {
    items.value = JSON.parse(value)
    return ''
  },
  take: () => shell.take(),
  diag: () => JSON.stringify(shell.errs),
  unmount() { app.unmount(); return shell.join() },
}
