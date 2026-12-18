// Cross-platform desktop window API for CrabPad Native Vue SDK.
// Exposed as `globalThis.crabpad.window` and importable via `crabpad-sdk/window`.
//
// Commands are queued and flushed through the root node's `__windowCommands`
// private prop on the next `VLINE.take()` boundary, keeping the existing
// runtime ABI intact with zero extra QuickJS globals required.

import { reactive } from 'vue'

const MIN_DIM = 200
const MAX_DIM = 4096
const MAX_TITLE_LEN = 512

function assertDimension(name, value) {
  if (!Number.isSafeInteger(value) || value < MIN_DIM || value > MAX_DIM) {
    throw new RangeError(`Invalid window ${name}: expected integer in ${MIN_DIM}..${MAX_DIM}`)
  }
  return value
}

function assertOptionalDimension(name, value) {
  if (value == null) return null
  return assertDimension(name, value)
}

function assertBool(name, value) {
  if (typeof value !== 'boolean') {
    throw new TypeError(`Invalid window ${name}: expected boolean`)
  }
  return value
}

function assertTitle(value) {
  const title = String(value ?? '')
  if (title.length > MAX_TITLE_LEN) {
    throw new RangeError(`Invalid window title: exceeds ${MAX_TITLE_LEN} characters`)
  }
  if (/[\x00-\x08\x0b-\x1f\x7f]/.test(title)) {
    throw new TypeError('Invalid window title: control characters are not allowed')
  }
  return title
}

export function createWindowApi({ enqueue, onError }) {
  const state = reactive({
    title: 'Native Vue',
    width: 960,
    height: 640,
    scaleFactor: 1,
    maximized: false,
    minimized: false,
    focused: true,
    decorations: true,
    resizable: true,
    alwaysOnTop: false,
    visible: true,
  })

  const stateListeners = new Set()
  const closeListeners = new Set()

  const api = Object.freeze({
    state,

    setTitle(title) {
      const next = assertTitle(title)
      state.title = next
      enqueue({ op: 'setTitle', title: next })
    },

    setSize(width, height) {
      enqueue({
        op: 'setSize',
        width: assertDimension('width', width),
        height: assertDimension('height', height),
      })
    },

    setMinSize(width, height) {
      enqueue({
        op: 'setMinSize',
        width: assertOptionalDimension('minWidth', width),
        height: assertOptionalDimension('minHeight', height),
      })
    },

    setMaxSize(width, height) {
      enqueue({
        op: 'setMaxSize',
        width: assertOptionalDimension('maxWidth', width),
        height: assertOptionalDimension('maxHeight', height),
      })
    },

    setResizable(resizable) {
      const next = assertBool('resizable', resizable)
      state.resizable = next
      enqueue({ op: 'setResizable', resizable: next })
    },

    setDecorations(decorations) {
      const next = assertBool('decorations', decorations)
      state.decorations = next
      enqueue({ op: 'setDecorations', decorations: next })
    },

    setAlwaysOnTop(alwaysOnTop) {
      const next = assertBool('alwaysOnTop', alwaysOnTop)
      state.alwaysOnTop = next
      enqueue({ op: 'setAlwaysOnTop', alwaysOnTop: next })
    },

    minimize() { enqueue({ op: 'minimize' }) },
    maximize() { enqueue({ op: 'maximize' }) },
    unmaximize() { enqueue({ op: 'unmaximize' }) },
    toggleMaximize() { enqueue({ op: 'toggleMaximize' }) },
    center() { enqueue({ op: 'center' }) },
    show() {
      state.visible = true
      enqueue({ op: 'show' })
    },
    hide() {
      state.visible = false
      enqueue({ op: 'hide' })
    },
    focus() { enqueue({ op: 'focus' }) },
    startDragging() { enqueue({ op: 'startDragging' }) },

    /** Request a graceful close (triggers `onCloseRequested` handlers). */
    close() { enqueue({ op: 'close' }) },

    /** Force-close immediately without invoking `onCloseRequested` handlers. */
    destroy() { enqueue({ op: 'destroy' }) },

    onStateChange(listener) {
      if (typeof listener !== 'function') throw new TypeError('onStateChange listener must be a function')
      stateListeners.add(listener)
      return () => { stateListeners.delete(listener) }
    },

    /**
     * Register a close interceptor. Handlers receive `{ preventDefault() }` and
     * may return a Promise (e.g. awaiting an unsaved-changes confirmation modal).
     * Returns an unsubscribe function.
     */
    onCloseRequested(listener) {
      if (typeof listener !== 'function') throw new TypeError('onCloseRequested listener must be a function')
      closeListeners.add(listener)
      return () => { closeListeners.delete(listener) }
    },
  })

  function applyState(snapshot) {
    if (!snapshot || typeof snapshot !== 'object') return
    for (const key of [
      'title', 'width', 'height', 'scaleFactor', 'maximized', 'minimized',
      'focused', 'decorations', 'resizable', 'alwaysOnTop', 'visible',
    ]) {
      if (key in snapshot) state[key] = snapshot[key]
    }
    for (const listener of [...stateListeners]) {
      try { listener(state) } catch (error) { onError?.(error) }
    }
  }

  function handleWindowEvent(payload) {
    if (!payload || typeof payload !== 'object') return 'allow'
    if (payload.type !== 'closeRequested') return 'allow'
    const requestId = Number(payload.requestId)
    if (!Number.isSafeInteger(requestId) || requestId <= 0) return 'allow'
    if (closeListeners.size === 0) return 'allow'

    let prevented = false
    const event = Object.freeze({
      get defaultPrevented() { return prevented },
      preventDefault() { prevented = true },
    })

    const pending = []
    for (const listener of [...closeListeners]) {
      try {
        const result = listener(event)
        if (result && typeof result.then === 'function') pending.push(result)
      } catch (error) {
        onError?.(error)
      }
    }

    if (pending.length === 0) {
      return prevented ? 'prevent' : 'allow'
    }

    Promise.allSettled(pending).then(results => {
      for (const item of results) {
        if (item.status === 'rejected') onError?.(item.reason)
      }
      enqueue({ op: 'closeResponse', requestId, allow: !prevented })
    })
    return 'pending'
  }

  function dispose() {
    stateListeners.clear()
    closeListeners.clear()
  }

  return { api, applyState, handleWindowEvent, dispose }
}

/** Module helper so components can `import { useWindow } from 'crabpad-sdk/window'`. */
export function useWindow() {
  const win = globalThis.crabpad?.window
  if (!win) throw new Error('crabpad.window is only available inside the CrabPad native runtime')
  return win
}
