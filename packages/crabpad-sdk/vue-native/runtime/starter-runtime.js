import * as vue from 'vue'
import { createRenderer, h, reactive, Transition, TransitionGroup } from 'vue'
import { createShell, createTap, SEP_F } from './ops-core.js'
import { dispatchDomEvent } from './renderer-ops.js'
import { installPreviewTimers } from './host-shims.js'
import { createWindowApi } from './window-api.js'
import { createHostApi } from './host-api.js'

function nativeFileTransfer(values, readable, makeFile) {
  const keys = ['handle', 'name', 'size', 'type', 'lastModified']
  if (!Array.isArray(values) || values.length > 32 || values.some(file => !file || typeof file !== 'object'
    || Object.keys(file).length !== keys.length || keys.some(key => !(key in file))
    || typeof file.handle !== 'string' || !/^drop-[1-9]\d*-[1-9]\d*-[1-9]\d*$/.test(file.handle)
    || typeof file.name !== 'string' || !file.name || file.name.length > 1024 || /[\\/\x00-\x1f]/.test(file.name)
    || !Number.isSafeInteger(file.size) || file.size < 0 || file.size > 8 * 1024 * 1024
    || typeof file.type !== 'string' || file.type.length > 128 || /[\x00-\x1f]/.test(file.type)
    || !Number.isSafeInteger(file.lastModified) || file.lastModified < 0)) {
    throw new Error('Invalid native file transfer')
  }
  const files = readable ? values.map(makeFile) : []
  Object.defineProperty(files, 'item', { value: index => files[Number(index)] || null })
  Object.freeze(files)
  const items = Object.freeze(files.map(file => Object.freeze({ kind: 'file', type: file.type, getAsFile: () => file })))
  return Object.freeze({ files, items, types: Object.freeze(['Files']), effectAllowed: 'copy', dropEffect: 'copy', getData: () => '' })
}

function nativeFileBytes(value) {
  if (typeof value !== 'string' || value.length > Math.ceil(8 * 1024 * 1024 / 3) * 4
    || value.length % 4 || !/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(value)) {
    throw new Error('Invalid native file bytes')
  }
  const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/'
  const padding = value.endsWith('==') ? 2 : value.endsWith('=') ? 1 : 0
  const bytes = new Uint8Array(value.length / 4 * 3 - padding)
  for (let input = 0, output = 0; input < value.length; input += 4) {
    const a = alphabet.indexOf(value[input]), b = alphabet.indexOf(value[input + 1])
    const c = alphabet.indexOf(value[input + 2]), d = alphabet.indexOf(value[input + 3])
    const bits = a << 18 | b << 12 | Math.max(c, 0) << 6 | Math.max(d, 0)
    if (output < bytes.length) bytes[output++] = bits >>> 16 & 255
    if (output < bytes.length) bytes[output++] = bits >>> 8 & 255
    if (output < bytes.length) bytes[output++] = bits & 255
  }
  return bytes.buffer
}

export function mountNative(Component) {
  let nativeActivation = false, pickerSequence = 0
  const pickerPending = new Map()
  const shell = createShell({ requestFilePicker(el) {
    if (!nativeActivation) {
      const error = new Error('File picking requires a synchronous native click or keyboard activation')
      error.name = 'NotAllowedError'
      throw error
    }
    if (disposed || pickerPending.size) return
    const request = ++pickerSequence
    pickerPending.set(request, el)
    shell.ops.push(`p${SEP_F}${el.__id}${SEP_F}__filePickerRequest${SEP_F}${JSON.stringify({ request })}`)
  } })
  globalThis.__vlineActivePointers = new Set()
  globalThis.__vlinePointerCapture = new Map()
  globalThis.__vlinePendingPointerCapture = new Map()
  const timers = installPreviewTimers(shell.onError)
  const renderer = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps })
  globalThis.__crabpadVue = vue
  const props = reactive({})
  const files = new Map()
  const filePending = new Map()
  let fileQueued = []
  let fileQueueChanged = false
  const acknowledgeFiles = requests => {
    if (!Array.isArray(requests) || requests.length > 64 || requests.some(request => !Number.isSafeInteger(request) || request <= 0)) {
      throw new Error('Invalid native file admission acknowledgement')
    }
    const accepted = new Set(requests)
    fileQueued = fileQueued.filter(request => !accepted.has(request.request))
  }
  const flushFileRequests = () => {
    if (!fileQueueChanged || !fileQueued.length || !rootNode) return
    fileQueueChanged = false
    shell.ops.push(`p${SEP_F}${rootNode.__id}${SEP_F}__fileRequest${SEP_F}${JSON.stringify(fileQueued.length === 1 ? fileQueued[0] : fileQueued)}`)
  }
  let fileSequence = 0
  let disposed = false
  let windowQueued = []
  const flushWindowCommands = () => {
    if (!windowQueued.length || !rootNode) return
    const batch = windowQueued.splice(0, windowQueued.length)
    shell.ops.push(`p${SEP_F}${rootNode.__id}${SEP_F}__windowCommands${SEP_F}${JSON.stringify(batch)}`)
  }
  const windowCtrl = createWindowApi({
    enqueue(command) {
      if (disposed) return
      windowQueued.push(command)
    },
    onError: shell.onError,
  })
  let hostQueued = []
  const flushHostRequests = () => {
    if (!hostQueued.length || !rootNode) return
    const batch = hostQueued.splice(0, hostQueued.length)
    shell.ops.push(`p${SEP_F}${rootNode.__id}${SEP_F}__hostRequests${SEP_F}${JSON.stringify(batch)}`)
  }
  const hostApi = createHostApi({
    enqueue(request) {
      if (disposed) return
      hostQueued.push(request)
    },
    onError: shell.onError,
  })
  globalThis.crabpad = Object.freeze({
    ...(globalThis.crabpad && typeof globalThis.crabpad === 'object' ? globalThis.crabpad : {}),
    invoke: hostApi.invoke,
    window: windowCtrl.api,
    windows: hostApi.windows,
    events: hostApi.events,
    clipboard: hostApi.clipboard,
    store: hostApi.store,
    dialog: hostApi.dialog,
    shell: hostApi.shell,
    app: hostApi.app,
  })
  const requestFile = (file, mode) => {
    if (disposed || file.release) return Promise.reject(new Error('Native file is released or runtime disposed'))
    if (filePending.size >= 64) return Promise.reject(new Error('Native file request limit exceeded'))
    const request = ++fileSequence
    const pending = new Promise((resolve, reject) => filePending.set(request, { resolve, reject, mode, handle: file.handle }))
    fileQueued.push({ request, handle: file.handle, mode })
    fileQueueChanged = true
    return pending
  }
  const makeFile = value => {
    const existing = files.get(value.handle)
    if (existing) return existing.public
    const state = { handle: value.handle, release: null }
    state.public = Object.freeze({ ...value,
      text: () => requestFile(state, 'text'),
      arrayBuffer: () => requestFile(state, 'bytes'),
      release() {
        if (state.release) return state.release
        for (const [request, pending] of filePending) {
          if (pending.handle !== state.handle || pending.mode === 'release') continue
          filePending.delete(request)
          pending.reject(new Error('Native file was released'))
        }
        fileQueued = fileQueued.filter(request => request.handle !== state.handle || request.mode === 'release')
        state.release = requestFile(state, 'release')
        // Keep the same confirmation while pending or fulfilled; a refusal leaves the handle usable.
        state.release.then(() => files.delete(state.handle), () => { state.release = null })
        return state.release
      },
    })
    files.set(value.handle, state)
    return state.public
  }
  let selected = { node: null, text: '', start: 0, end: 0, backward: false }
  const selection = Object.freeze({
    get anchorNode() { return selected.node },
    get focusNode() { return selected.node },
    get anchorOffset() { return selected.backward ? selected.end : selected.start },
    get focusOffset() { return selected.backward ? selected.start : selected.end },
    get isCollapsed() { return selected.start === selected.end },
    get rangeCount() { return selected.node ? 1 : 0 },
    get type() { return selected.node ? (this.isCollapsed ? 'Caret' : 'Range') : 'None' },
    toString() { return selected.text },
    removeAllRanges() {
      if (rootNode) shell.ops.push(`p${SEP_F}${rootNode.__id}${SEP_F}__clearDocumentSelectionRequest${SEP_F}1`)
    },
    empty() { this.removeAllRanges() },
  })
  globalThis.document.getSelection = globalThis.getSelection = () => selection
  let app
  let rootNode
  globalThis.VLINE = {
    mount(_, json) {
      Object.assign(props, JSON.parse(json || '{}'))
      app = renderer.createApp({ render: () => h(Component, props) })
      app.component('Transition', Transition)
      app.component('TransitionGroup', TransitionGroup)
      app.config.errorHandler = shell.onError
      app.config.warnHandler = shell.onWarn
      rootNode = shell.makeRoot('ROOT')
      app.mount(rootNode)
      return shell.join()
    },
    take() {
      flushFileRequests()
      flushWindowCommands()
      flushHostRequests()
      for (const [id, el] of shell.byId) {
        if (!['INPUT', 'TEXTAREA'].includes(String(el.tagName).toUpperCase())) continue
        if (String(el.getAttribute('type') || '').toLowerCase() === 'file') continue
        const value = String(el.value || '')
        if (value !== el.__nativeInputValue) {
          el.__nativeInputValue = value
          shell.ops.push(`p${SEP_F}${id}${SEP_F}__inputValue${SEP_F}${value}`)
        }
      }
      return shell.take()
    },
    input(json) {
      const data = JSON.parse(json)
      const el = shell.byId.get(Number(data.id))
      const type = data.type || 'input'
      const pointerId = Number(data.pointerId)
      const endsPointer = pointerId === 1 && (!data.pointerType || data.pointerType === 'mouse')
        && (type === 'pointerup' && !data.buttons || type === 'pointercancel')
      const finishPointer = () => {
        if (endsPointer) {
          globalThis.__vlineActivePointers.delete(pointerId)
          globalThis.__vlinePendingPointerCapture.delete(pointerId)
        }
      }
      if (pointerId === 1 && (!data.pointerType || data.pointerType === 'mouse')) {
        if (type === 'pointerdown' && el && data.buttons !== 0) globalThis.__vlineActivePointers.add(pointerId)
        else if (type === 'gotpointercapture' && el) {
          globalThis.__vlinePointerCapture.set(pointerId, el)
          if (globalThis.__vlinePendingPointerCapture.get(pointerId) === el) globalThis.__vlinePendingPointerCapture.delete(pointerId)
        } else if (type === 'lostpointercapture' && (!el || globalThis.__vlinePointerCapture.get(pointerId) === el)) {
          globalThis.__vlinePointerCapture.delete(pointerId)
        }
      }
      if (type === 'documentselection') {
        const start = Number(data.selectionStart), end = Number(data.selectionEnd)
        if (!Number.isSafeInteger(start) || !Number.isSafeInteger(end) || start < 0 || end < start) return '0'
        let current = el
        const seen = new Set()
        while (current && current !== rootNode && !seen.has(current)) {
          seen.add(current)
          const parent = current.__parent
          current = parent?.__children?.includes(current) ? parent : null
        }
        const valid = el && rootNode && current === rootNode && end > start
        selected = { node: valid ? el : null, text: valid ? String(data.text || '') : '',
          start: valid ? start : 0, end: valid ? end : 0, backward: valid && data.selectionDirection === 'backward' }
        globalThis.__vlineDispatchDocument?.('selectionchange', { bubbles: false, cancelable: false })
        return '0'
      }
      if (!el) { finishPointer(); return '0' }
      if (data.text !== undefined) el.value = data.text
      if (data.composing !== undefined) el.composing = !!data.composing
      if (data.selectionStart !== undefined && data.selectionEnd !== undefined) {
        el.__setSelection(data.selectionStart, data.selectionEnd, data.selectionDirection)
      }
      if (data.type === 'selection') return '0'
      if (type === 'focus') {
        globalThis.document.activeElement = el
        if (globalThis.__vlinePendingFocus===el) globalThis.__vlinePendingFocus=null
      }
      else if (type === 'blur' && globalThis.document.activeElement === el) globalThis.document.activeElement = null
      const eventData = { ...data }
      delete eventData.nativeActivation
      if (['dragenter', 'dragover', 'dragleave', 'drop'].includes(type)) {
        eventData.dataTransfer = nativeFileTransfer(data.files || [], type === 'drop', makeFile)
        delete eventData.files
      }
      const event = { ...eventData, type, target: el, currentTarget: el,
        relatedTarget: data.relatedTargetId == null ? null : shell.byId.get(Number(data.relatedTargetId)) || null,
        bubbles: !['focus', 'blur', 'mouseenter', 'mouseleave', 'pointerenter', 'pointerleave'].includes(type),
        isComposing: !!data.composing,
        ctrlKey: !!data.ctrl, shiftKey: !!data.shift, altKey: !!data.alt, metaKey: !!data.meta,
        cancelable: !['focus', 'blur', 'focusin', 'focusout', 'input', 'change', 'compositionstart', 'compositionupdate', 'compositionend', 'mouseenter', 'mouseleave', 'pointerenter', 'pointerleave', 'pointercancel', 'gotpointercapture', 'lostpointercapture', 'dragleave', 'fileerror'].includes(type) }
      // Terminal listeners still own their current capture and must be able to
      // release it. Retire eligibility after dispatch, even when a listener fails.
      const previousActivation = nativeActivation
      nativeActivation = data.nativeActivation === true && type === 'click'
      try { dispatchDomEvent(el, event, shell.HANDLERS, errors => { shell.errs.error = errors.join('; ') }) }
      finally { nativeActivation = previousActivation; finishPointer() }
      return event.defaultPrevented ? '1' : '0'
    },
    pickerResult(json) {
      const result = JSON.parse(json)
      if (!result || !Number.isSafeInteger(result.request) || result.request <= 0
        || !['selected', 'cancel', 'error'].includes(result.status)) throw new Error('Invalid native picker result')
      const el = pickerPending.get(result.request)
      if (!el || disposed) return ''
      const selected = result.status === 'selected' ? nativeFileTransfer(result.files, true, makeFile).files : null
      pickerPending.delete(result.request)
      let current = el
      const seen = new Set()
      while (current && current !== rootNode && !seen.has(current)) {
        seen.add(current)
        const parent = current.__parent
        current = parent?.__children?.includes(current) ? parent : null
      }
      if (current !== rootNode || String(el.getAttribute('type') || '').toLowerCase() !== 'file') return ''
      if (selected) {
        el.__setNativeFiles(selected)
        for (const type of ['input', 'change']) dispatchDomEvent(el, { type, bubbles: true, cancelable: false }, shell.HANDLERS,
          errors => { shell.errs.error = errors.join('; ') })
      } else {
        dispatchDomEvent(el, { type: result.status === 'cancel' ? 'cancel' : 'fileerror', bubbles: true, cancelable: false,
          error: result.status === 'error' ? String(result.error || 'Native file picking failed') : '' }, shell.HANDLERS,
        errors => { shell.errs.error = errors.join('; ') })
      }
      return shell.join()
    },
    fileAck(json) {
      acknowledgeFiles(JSON.parse(json))
      return ''
    },
    fileResult(json) {
      const result = JSON.parse(json)
      acknowledgeFiles([result.request])
      const pending = filePending.get(result.request)
      if (!pending) return ''
      filePending.delete(result.request)
      if (!result.ok || result.mode !== pending.mode) pending.reject(new Error(result.error || 'Native file response mode mismatch'))
      else {
        try { pending.resolve(pending.mode === 'bytes' ? nativeFileBytes(result.base64) : String(result.text || '')) }
        catch (error) { pending.reject(error) }
      }
      return shell.join()
    },
    imageState: shell.imageState,
    transitionEvent: shell.transitionEvent,
    animationEvent: shell.animationEvent,
    tap: createTap(shell),
    diag: () => JSON.stringify(shell.errs),
    timerWaitMs: () => String(timers.waitMs()),
    pumpTimers: () => timers.pump(),
    setRects(json) {
      shell.setRects(JSON.parse(json))
      return shell.join()
    },
    devPatch(json) {
      const hmr = globalThis.__VUE_HMR_RUNTIME__
      if (!hmr || !globalThis.__crabpadDevComponents) throw new Error('development updates are disabled')
      const patches = JSON.parse(json)
      const changed = []
      for (const patch of patches) {
        if (!globalThis.__crabpadDevComponents.has(patch.id)) throw new Error(`unknown development component: ${patch.id}`)
        const render = new Function(`${patch.code}\nreturn render`)()
        if (typeof render !== 'function') throw new Error(`invalid render patch: ${patch.id}`)
        changed.push([patch.id, render])
      }
      // The host checks diag() after this patch and its queued Vue jobs, not the previous revision.
      shell.errs.error = ''
      for (const [id, render] of changed) hmr.rerender(id, render)
      return shell.join()
    },
    setProps(json) { Object.assign(props, JSON.parse(json)); return shell.join() },
    windowState(json) {
      windowCtrl.applyState(JSON.parse(json || '{}'))
      return shell.join()
    },
    windowEvent(json) {
      return windowCtrl.handleWindowEvent(JSON.parse(json || '{}'))
    },
    hostResult(json) {
      hostApi.handleResponses(JSON.parse(json || '[]'))
      return shell.join()
    },
    hostEvent(json) {
      hostApi.handleEvent(JSON.parse(json || '{}'))
      return shell.join()
    },
    unmount() {
      try { app.unmount() } finally {
        disposed = true
        windowQueued = []
        windowCtrl.dispose()
        hostQueued = []
        hostApi.dispose()
        for (const pending of filePending.values()) pending.reject(new Error('Native file runtime unmounted'))
        filePending.clear()
        fileQueued = []
        files.clear()
        pickerPending.clear()
        nativeActivation = false
        selected = { node: null, text: '', start: 0, end: 0, backward: false }
        timers.dispose()
        globalThis.__vlineActivePointers.clear()
        globalThis.__vlinePointerCapture.clear()
        globalThis.__vlinePendingPointerCapture.clear()
        globalThis.document.activeElement = null
        globalThis.__vlinePendingFocus = null
      }
      return shell.join()
    },
  }
}
