// Cross-platform host RPC & Event Bus client for CrabPad Native Vue SDK:
// - `crabpad.invoke(command, params)`: extensible custom backend RPC
// - `crabpad.events`: emit(event, payload) / emitTo(label, event, payload) / listen(event, cb) / once(event, cb)
// - `crabpad.windows`: open(label, options) / close(label) / focus(label) / list()
// - `crabpad.clipboard`: readText() / writeText(text)
// - `crabpad.store`: get(key) / set(key, value) / remove(key) / keys() / clear()
// - `crabpad.dialog`: saveFile(options) / openFolder(options) / message(options)
// - `crabpad.shell`: openExternal(url)
// - `crabpad.app`: getInfo()
//
// Requests are batched through the root node's `__hostRequests` prop and settled
// when the native host replies via `VLINE.hostResult(json)`. Cross-window events
// arrive via `VLINE.hostEvent(json)`.

const MAX_PENDING = 128

function assertKey(key) {
  if (typeof key !== 'string' || !key.length || key.length > 128 || /[\x00-\x1f\x7f]/.test(key)) {
    throw new TypeError('Invalid store key: expected non-empty string (1..128) without control characters')
  }
  return key
}

function assertExternalUrl(url) {
  if (typeof url !== 'string') throw new TypeError('shell.openExternal expects a URL string')
  const trimmed = url.trim()
  if (!trimmed || trimmed.length > 2048 || /[\x00-\x1f\x7f]/.test(trimmed)) {
    throw new RangeError('Invalid external URL')
  }
  if (!/^(?:https?:\/\/|mailto:)/i.test(trimmed)) {
    throw new TypeError('shell.openExternal only allows http://, https://, and mailto: URLs')
  }
  return trimmed
}

function assertCommand(command) {
  if (typeof command !== 'string' || !command.length || command.length > 64
    || command.startsWith('.') || command.endsWith('.') || command.includes('..')
    || !/^[A-Za-z0-9._-]+$/.test(command)) {
    throw new TypeError('Invalid command name: expected ASCII identifier (1..64)')
  }
  return command
}

function assertEventName(event) {
  if (typeof event !== 'string' || !event.length || event.length > 128
    || !/^[A-Za-z0-9.:_/-]+$/.test(event)) {
    throw new TypeError('Invalid event name: expected non-empty ASCII event name (1..128)')
  }
  return event
}

function assertWindowLabel(label) {
  if (typeof label !== 'string' || !label.length || label.length > 64 || !/^[A-Za-z0-9_-]+$/.test(label)) {
    throw new TypeError('Invalid window label: expected ASCII letters, digits, -, or _ (1..64)')
  }
  return label
}

export function createHostApi({ enqueue, onError }) {
  let seq = 0
  let disposed = false
  const pending = new Map()
  const eventListeners = new Map()

  function call(method, params = {}) {
    if (disposed) return Promise.reject(new Error('Native host runtime is unmounted'))
    if (pending.size >= MAX_PENDING) return Promise.reject(new Error('Too many pending host requests'))
    const id = ++seq
    return new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject })
      enqueue({ id, method, params })
    })
  }

  function invoke(command, params = {}) {
    try {
      const name = assertCommand(command)
      if (params != null && (typeof params !== 'object' || Array.isArray(params))) {
        throw new TypeError('invoke params must be a plain object')
      }
      return call(name, params || {})
    } catch (error) {
      return Promise.reject(error)
    }
  }

  const clipboard = Object.freeze({
    readText() {
      return call('clipboard.readText')
    },
    writeText(text) {
      if (typeof text !== 'string') return Promise.reject(new TypeError('clipboard.writeText expects a string'))
      return call('clipboard.writeText', { text }).then(() => undefined)
    },
  })

  const store = Object.freeze({
    get(key) {
      try {
        return call('store.get', { key: assertKey(key) })
      } catch (error) {
        return Promise.reject(error)
      }
    },
    set(key, value) {
      try {
        return call('store.set', { key: assertKey(key), value: value === undefined ? null : value }).then(() => undefined)
      } catch (error) {
        return Promise.reject(error)
      }
    },
    remove(key) {
      try {
        return call('store.remove', { key: assertKey(key) })
      } catch (error) {
        return Promise.reject(error)
      }
    },
    keys() {
      return call('store.keys')
    },
    clear() {
      return call('store.clear').then(() => undefined)
    },
  })

  const dialog = Object.freeze({
    saveFile(options = {}) {
      if (options != null && (typeof options !== 'object' || Array.isArray(options))) {
        return Promise.reject(new TypeError('dialog.saveFile expects an options object'))
      }
      return call('dialog.saveFile', options || {})
    },
    openFolder(options = {}) {
      if (options != null && (typeof options !== 'object' || Array.isArray(options))) {
        return Promise.reject(new TypeError('dialog.openFolder expects an options object'))
      }
      return call('dialog.openFolder', options || {})
    },
    message(options) {
      const normalized = typeof options === 'string' ? { message: options } : options
      if (!normalized || typeof normalized !== 'object' || typeof normalized.message !== 'string') {
        return Promise.reject(new TypeError('dialog.message expects a message string or { message } object'))
      }
      return call('dialog.message', normalized)
    },
  })

  const shell = Object.freeze({
    openExternal(url) {
      try {
        return call('shell.openExternal', { url: assertExternalUrl(url) }).then(() => undefined)
      } catch (error) {
        return Promise.reject(error)
      }
    },
  })

  const app = Object.freeze({
    getInfo() {
      return call('app.info')
    },
  })

  const events = Object.freeze({
    emit(event, payload = null) {
      try {
        return call('events.emit', { event: assertEventName(event), payload }).then(() => undefined)
      } catch (error) {
        return Promise.reject(error)
      }
    },
    emitTo(target, event, payload = null) {
      try {
        return call('events.emit', {
          target: assertWindowLabel(target),
          event: assertEventName(event),
          payload,
        }).then(() => undefined)
      } catch (error) {
        return Promise.reject(error)
      }
    },
    listen(event, handler) {
      const name = assertEventName(event)
      if (typeof handler !== 'function') throw new TypeError('events.listen handler must be a function')
      let set = eventListeners.get(name)
      if (!set) {
        set = new Set()
        eventListeners.set(name, set)
      }
      set.add(handler)
      return () => {
        set.delete(handler)
        if (set.size === 0) eventListeners.delete(name)
      }
    },
    once(event, handler) {
      if (typeof handler !== 'function') throw new TypeError('events.once handler must be a function')
      const unsub = events.listen(event, envelope => {
        unsub()
        handler(envelope)
      })
      return unsub
    },
  })

  const windows = Object.freeze({
    open(label, options = {}) {
      try {
        const clean = assertWindowLabel(label)
        if (options != null && (typeof options !== 'object' || Array.isArray(options))) {
          throw new TypeError('windows.open options must be an object')
        }
        return call('windows.open', { ...(options || {}), label: clean })
      } catch (error) {
        return Promise.reject(error)
      }
    },
    close(label) {
      try {
        return call('windows.close', { label: assertWindowLabel(label) }).then(() => undefined)
      } catch (error) {
        return Promise.reject(error)
      }
    },
    focus(label) {
      try {
        return call('windows.focus', { label: assertWindowLabel(label) }).then(() => undefined)
      } catch (error) {
        return Promise.reject(error)
      }
    },
    list() {
      return call('windows.list')
    },
  })

  function handleResponses(responses) {
    if (!Array.isArray(responses)) return
    for (const item of responses) {
      if (!item || !Number.isSafeInteger(item.id)) continue
      const waiter = pending.get(item.id)
      if (!waiter) continue
      pending.delete(item.id)
      if (item.ok) waiter.resolve(item.result)
      else waiter.reject(new Error(String(item.error || 'Native host request failed')))
    }
  }

  function handleEvent(envelope) {
    if (!envelope || typeof envelope !== 'object' || typeof envelope.event !== 'string') return
    const listeners = eventListeners.get(envelope.event)
    if (!listeners || listeners.size === 0) return
    const frozen = Object.freeze({
      event: envelope.event,
      source: typeof envelope.source === 'string' ? envelope.source : 'host',
      payload: envelope.payload ?? null,
    })
    for (const fn of [...listeners]) {
      try { fn(frozen) } catch (error) { onError?.(error) }
    }
  }

  function dispose() {
    disposed = true
    for (const waiter of pending.values()) {
      waiter.reject(new Error('Native host runtime unmounted'))
    }
    pending.clear()
    eventListeners.clear()
  }

  return { invoke, clipboard, store, dialog, shell, app, events, windows, call, handleResponses, handleEvent, dispose }
}

export function invoke(command, params) {
  const fn = globalThis.crabpad?.invoke
  if (typeof fn !== 'function') throw new Error('crabpad.invoke is only available inside the CrabPad native runtime')
  return fn(command, params)
}

export function useClipboard() {
  const api = globalThis.crabpad?.clipboard
  if (!api) throw new Error('crabpad.clipboard is only available inside the CrabPad native runtime')
  return api
}

export function useStore() {
  const api = globalThis.crabpad?.store
  if (!api) throw new Error('crabpad.store is only available inside the CrabPad native runtime')
  return api
}

export function useDialog() {
  const api = globalThis.crabpad?.dialog
  if (!api) throw new Error('crabpad.dialog is only available inside the CrabPad native runtime')
  return api
}

export function useShell() {
  const api = globalThis.crabpad?.shell
  if (!api) throw new Error('crabpad.shell is only available inside the CrabPad native runtime')
  return api
}

export function useApp() {
  const api = globalThis.crabpad?.app
  if (!api) throw new Error('crabpad.app is only available inside the CrabPad native runtime')
  return api
}

export function useEvents() {
  const api = globalThis.crabpad?.events
  if (!api) throw new Error('crabpad.events is only available inside the CrabPad native runtime')
  return api
}

export function useWindows() {
  const api = globalThis.crabpad?.windows
  if (!api) throw new Error('crabpad.windows is only available inside the CrabPad native runtime')
  return api
}
