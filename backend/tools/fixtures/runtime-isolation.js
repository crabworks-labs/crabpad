import { createRenderer, h, ref } from 'vue'
import { createShell, createTap } from '../../../ui/native/components/ops-core.js'
import { installPreviewTimers } from '../../../ui/native/components/host-shims.js'

const shell = createShell()
const timers = installPreviewTimers(shell.onError)
const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
let app
const Page = {
  setup() {
    const count = ref(0)
    return () => h('button', {
      class: 'runtime-counter',
      onClick: () => { count.value += 1 },
    }, `Runtime count: ${count.value}`)
  },
}

globalThis.VLINE = {
  mount() {
    if (globalThis.__kb !== undefined || globalThis.__crabpadPluginAsset !== undefined) {
      throw new Error('standalone runtime must not install product services')
    }
    app = renderer.createApp(Page)
    app.config.errorHandler = shell.onError
    app.config.warnHandler = shell.onWarn
    app.mount(shell.makeRoot('ROOT'))
    return shell.join()
  },
  tap: createTap(shell),
  take: () => shell.take(),
  diag: () => JSON.stringify(shell.errs),
  pumpTimers: () => timers.pump(),
  timerWaitMs: () => String(timers.waitMs()),
  unmount() {
    try { app.unmount() } finally { timers.dispose() }
    return shell.join()
  },
}
