// Native compatibility surface consumed by Naive UI and Vueuc. Keep the
// browser build on its own directives; these use the native renderer's event path.
function isOutside(el, event) {
  const target = event.composedPath?.()[0] ?? event.target
  return !target || !el.contains(target)
}

function outsideDirective(connect, captureOf = () => false) {
  const bindings = new WeakMap()
  function remove(el) {
    const current = bindings.get(el)
    if (!current) return
    current.disconnect()
    bindings.delete(el)
  }
  function update(el, { value, modifiers }) {
    const capture = captureOf(modifiers)
    const current = bindings.get(el)
    if (current && current.capture === capture && typeof value === 'function') {
      current.callback = value
      return
    }
    remove(el)
    if (typeof value !== 'function') return
    const state = { capture, callback: value }
    state.disconnect = connect(el, state)
    bindings.set(el, state)
  }
  return { mounted: update, updated: update, beforeUnmount: remove }
}

function listen(state, events) {
  const doc = document
  for (const [type, handler] of events) doc.addEventListener(type, handler, state.capture)
  return () => {
    for (const [type, handler] of events) doc.removeEventListener(type, handler, state.capture)
  }
}

export const clickoutside = outsideDirective((el, state) => {
  let mouseOutside = false
  let touchOutside = false
  const primary = event => (event.button ?? 0) === 0
  const down = event => {
    if (!event.__vlineTapPress && primary(event)) mouseOutside = isOutside(el, event)
  }
  const up = event => {
    if (event.__vlineTapPress || !primary(event)) return
    const startedOutside = mouseOutside
    mouseOutside = false
    if (startedOutside && isOutside(el, event)) return state.callback(event)
  }
  return listen(state, [
    ['mousedown', down], ['mouseup', up],
    // Product chrome fires its control actions on press, sometimes with a
    // synthetic mouseup. Outside gestures track the actual physical edges.
    ['vline-outside-down', down], ['vline-outside-up', up],
    ['touchstart', event => { touchOutside = isOutside(el, event) }],
    ['touchend', event => {
      const startedOutside = touchOutside
      touchOutside = false
      if (startedOutside && isOutside(el, event)) return state.callback(event)
    }],
    ['touchcancel', () => { touchOutside = false }],
  ])
}, modifiers => !!modifiers?.capture)

export const mousemoveoutside = outsideDirective((el, state) => {
  const move = event => { if (isOutside(el, event)) return state.callback(event) }
  return listen(state, [['mousemove', move], ['vline-outside-move', move], ['touchstart', move]])
})

const firstZIndex = 2000
let nextZIndex = firstZIndex
const autoLayers = new Set()
const layerState = new WeakMap()

function releaseLayer(el) {
  autoLayers.delete(el)
  if (!autoLayers.size) nextZIndex = firstZIndex
}

function raiseLayer(el) {
  autoLayers.delete(el)
  autoLayers.add(el)
  el.style.zIndex = String(nextZIndex++)
  // Keep the allocator bounded when other, long-lived layers stay mounted.
  if (nextZIndex - firstZIndex - autoLayers.size > 512) {
    nextZIndex = firstZIndex
    for (const layer of autoLayers) layer.style.zIndex = String(nextZIndex++)
  }
}

function updateLayer(el, { value }) {
  const { enabled = false, zIndex } = value ?? {}
  const previous = layerState.get(el)
  if (zIndex !== undefined && (enabled || previous?.enabled)) {
    releaseLayer(el)
    el.style.zIndex = String(zIndex)
  } else if (enabled && (!previous?.enabled || previous.manual)) {
    raiseLayer(el)
  }
  // Leave the layer in place during hide/leave transitions, until unmount.
  layerState.set(el, { enabled, manual: zIndex !== undefined })
}

export const zindexable = {
  mounted: updateLayer,
  updated: updateLayer,
  beforeUnmount(el) {
    layerState.delete(el)
    releaseLayer(el)
  },
}
