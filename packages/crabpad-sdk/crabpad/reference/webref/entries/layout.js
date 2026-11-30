// Browser-only oracle: measured DOMRects, never expected geometry.
import { createApp, h, nextTick } from 'vue'
import '../../../../../../ui/src/styles.css'
import LayoutFixture from '../../../../../../ui/src/scaffold/LayoutFixture.vue'
import manifest from '../layout-cases.cjs'

export function collectLayout({ document, view, caseSpec, runId, sourceHash }) {
  const seal = view.__layoutBuild
  const fields = ['browserSourceHash', 'browserJsHash', 'browserCssHash']
  if (!seal || fields.some((key) => !/^[a-f0-9]{64}$/.test(seal[key] || ''))) {
    throw new Error('Invalid browser build seal')
  }
  return {
    schemaVersion: 1, runId, sourceHash, caseId: caseSpec.id,
    ...Object.fromEntries(fields.map((key) => [key, seal[key]])),
    viewport: { width: view.innerWidth, height: view.innerHeight },
    dpi: view.devicePixelRatio,
    rects: [...document.querySelectorAll('[data-layout-id]')].map((node) => {
      const r = node.getBoundingClientRect()
      const css = [r.x, r.y, r.width, r.height]
      const parent = node.parentElement?.closest('[data-layout-id]')
      return {
        id: node.getAttribute('data-layout-id'),
        parent: parent?.getAttribute('data-layout-id') ?? null,
        css, physical: css.map((n) => n * view.devicePixelRatio),
      }
    }),
  }
}

export async function waitForLayoutViewport({ view, caseSpec, maxFrames = 120 }) {
  let previousDpi
  let last
  for (let frame = 0; frame < maxFrames; frame++) {
    await new Promise((resolve) => {
      const timer = view.setTimeout(resolve, 50)
      view.requestAnimationFrame(() => { view.clearTimeout(timer); resolve() })
    })
    last = { width: view.innerWidth, height: view.innerHeight, dpi: view.devicePixelRatio }
    const matches = last.width === caseSpec.width && last.height === caseSpec.height
      && Number.isFinite(last.dpi) && last.dpi > 0
    if (matches && previousDpi === last.dpi) return
    previousDpi = matches ? last.dpi : undefined
  }
  throw new Error(`Layout viewport did not settle: actual=${JSON.stringify(last)} expected=${caseSpec.width}x${caseSpec.height}`)
}

async function runPage() {
  const query = new URLSearchParams(window.location.search)
  const runId = query.get('run')
  const sourceHash = query.get('source')
  const selected = manifest.cases.filter((c) => query.get('case') === c.id
    || (query.get('case') === 'all' && c.width === Number(query.get('width'))))
  const errors = window.__layoutErrors
  if (!runId || !/^[a-f0-9]{64}$/.test(sourceHash || '') || selected.length === 0) {
    throw new Error('Missing layout case/run/source identity')
  }
  document.documentElement.dataset.theme = 'dark'
  await waitForLayoutViewport({ view: window, caseSpec: selected[0] })
  const results = []
  for (const caseSpec of selected) {
    const app = createApp({ render: () => h(LayoutFixture, { caseId: caseSpec.id }) })
    app.config.errorHandler = (e) => errors.push(String(e?.stack || e))
    app.config.warnHandler = (msg) => errors.push(String(msg))
    app.mount(document.getElementById('app'))
    await nextTick()
    await document.fonts.ready
    const result = collectLayout({ document, view: window, caseSpec, runId, sourceHash })
    results.push(result)
    app.unmount()
    await nextTick()
  }
  return selected.length === 1 ? { ...results[0], errors: [...errors] }
    : { rects: [], runId, sourceHash, results, errors: [...errors] }
}

if (typeof window !== 'undefined' && typeof document !== 'undefined') {
  const publish = (result) => {
    const el = document.createElement('script')
    el.id = 'layout-result'
    el.type = 'application/json'
    el.textContent = JSON.stringify(result).replace(/</g, '\\u003c')
    document.body.appendChild(el)
  }
  runPage().then(publish, (error) => publish({ error: String(error?.stack || error) }))
}
