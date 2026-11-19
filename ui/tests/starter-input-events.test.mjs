import test from 'node:test'
import assert from 'node:assert/strict'
import { build } from 'esbuild'
import { createRequire } from 'node:module'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { runInNewContext } from 'node:vm'

const require = createRequire(import.meta.url)
const plugins = require('../../tools/lib/ui-build-plugins.cjs')
const uiRoot = join(dirname(fileURLToPath(import.meta.url)), '..')
const built = await build({
  stdin: { contents: `
    import { h } from 'vue'
    import { mountNative } from './native/components/starter-runtime.js'
    globalThis.seen = []
    const record = e => { seen.push({ type:e.type, composing:e.isComposing, cancelable:e.cancelable, active:document.activeElement===e.target, key:e.key, code:e.code, meta:e.metaKey, repeat:e.repeat }); e.preventDefault() }
    mountNative({ render:() => h('section', { onFocusin: record, onFocusout: record }, [
      h('input', { ref:el=>{globalThis.input=el}, onKeydown:record, onKeyup:record, onInput:record, onFocus:record, onBlur:record, onCompositionstart:record, onCompositionend:record }),
      h('button', { ref:el=>{globalThis.button=el} }, 'Next'),
    ]) })
    VLINE.mount(null, '{}')
  `, resolveDir: uiRoot },
  bundle: true, write: false, format: 'cjs', platform: 'neutral', target: 'es2020',
  conditions: ['require', 'default'], mainFields: ['module', 'main'],
  define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false' },
  alias: { vue: plugins.NATIVE_VUE }, nodePaths: [join(uiRoot, 'node_modules')], plugins: [plugins.nativeVuePlugin], logLevel: 'silent',
})
function fixture() {
  const module = { exports: {} }, sandbox = { module, exports: module.exports }
  runInNewContext(built.outputFiles[0].text, sandbox, { timeout: 10000 })
  sandbox.VLINE.take()
  return sandbox
}

test('starter forwards DOM composition and keyboard metadata on both phases', () => {
  const f = fixture()
  for (const type of ['keydown', 'keyup']) f.VLINE.input(JSON.stringify({ id: f.input.__id, type, key: 'F2', code: 'F2', composing: true, meta: true, repeat: type === 'keydown' }))
  assert.deepEqual(Array.from(f.seen, e => ({ ...e })), [
    { type:'keydown', composing:true, cancelable:true, active:false, key:'F2', code:'F2', meta:true, repeat:true },
    { type:'keyup', composing:true, cancelable:true, active:false, key:'F2', code:'F2', meta:true, repeat:false },
  ])
})

test('input and composition notifications cannot be canceled after the host already applied the edit', () => {
  const f = fixture()
  for (const type of ['input', 'compositionstart', 'compositionend']) {
    assert.equal(f.VLINE.input(JSON.stringify({ id:f.input.__id, type, text:'a', composing:type==='compositionstart' })), '0', type)
  }
  assert.ok(f.seen.every(e => e.cancelable === false))
})

test('host-confirmed focus updates activeElement before focus handlers and clears it before blur', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'focus' }))
  assert.equal(f.document.activeElement, f.input)
  assert.equal(f.seen[0].active, true)
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'blur' }))
  assert.equal(f.document.activeElement, null)
  assert.equal(f.seen[1].active, false)
})

test('blur requests and related targets stay on the host-confirmed focus channel', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'focus' }))
  f.input.blur()
  assert.match(f.VLINE.take(), new RegExp(`p\\x1f${f.input.__id}\\x1f__blurRequest\\x1f1(?:\\x1e|$)`))
  assert.equal(f.document.activeElement === f.input, true, 'blur is not confirmed until the host replies')
  let related
  f.input.addEventListener('focusout', event => { related = event.relatedTarget })
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'blur', relatedTargetId:f.button.__id }))
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'focusout', relatedTargetId:f.button.__id }))
  assert.equal(related === f.button, true, 'relatedTarget must be the actual native node, not its number')
})

test('native selection API keeps UTF16 offsets and requests host normalization', () => {
  const f = fixture()
  f.input.value = 'A😀e\u0301Z'
  f.input.setSelectionRange(1, 3, 'backward')
  assert.equal(f.input.selectionStart, 1)
  assert.equal(f.input.selectionEnd, 3)
  assert.equal(f.input.selectionDirection, 'backward')
  const ops = f.VLINE.take()
  assert.match(ops, /__selectionRequest/)
  assert.match(ops, /"start":1,"end":3,"direction":"backward"/)
  f.input.select()
  assert.equal(f.input.selectionStart, 0)
  assert.equal(f.input.selectionEnd, 6, 'DOM selection offsets count UTF16 code units, not bytes')
  f.input.selectionStart = 2
  assert.equal(f.input.selectionStart, 2)
  f.input.selectionEnd = 1
  assert.equal(f.input.selectionStart, 1)
  assert.equal(f.input.selectionEnd, 1)
})

test('host selection echoes update readable offsets before listeners without issuing another request', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'input', text:'A😀Z', selectionStart:1, selectionEnd:3, selectionDirection:'backward' }))
  assert.equal(f.input.selectionStart, 1)
  assert.equal(f.input.selectionEnd, 3)
  assert.equal(f.input.selectionDirection, 'backward')
  assert.doesNotMatch(f.VLINE.take(), /__selectionRequest/, 'host echo must not become a JS request loop')
})

test('pointer capture requests require an active pointer and are confirmed by host events', () => {
  const f = fixture()
  assert.equal(typeof f.input.setPointerCapture, 'function')
  assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
  f.input.setPointerCapture(1)
  assert.match(f.VLINE.take(), /__pointerCaptureRequest/)
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1 }))
  assert.equal(f.input.hasPointerCapture(1), true)
  f.input.releasePointerCapture(1)
  assert.match(f.VLINE.take(), /"capture":false/)
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1 }))
  assert.equal(f.input.hasPointerCapture(1), false)
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerup', pointerId:1, pointerType:'mouse', buttons:0 }))
  assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
})

test('pointer boundaries carry real targets, metadata and non-bubbling non-cancelable enter/leave', () => {
  const f = fixture(), seen = []
  for (const type of ['pointerenter', 'pointerleave', 'mouseenter', 'mouseleave']) {
    f.input.addEventListener(type, event => {
      seen.push({ type:event.type, target:event.target, current:event.currentTarget, related:event.relatedTarget,
        x:event.clientX, y:event.clientY, buttons:event.buttons, shift:event.shiftKey, cancelable:event.cancelable })
      event.preventDefault()
    })
    f.input.parentNode.addEventListener(type, () => assert.fail(`${type} must not bubble`))
    assert.equal(f.VLINE.input(JSON.stringify({ id:f.input.__id, type, relatedTargetId:f.button.__id,
      pointerId:1, pointerType:'mouse', clientX:12.5, clientY:8, buttons:0, shift:true })), '0')
  }
  assert.equal(seen.length, 4)
  for (const event of seen) {
    assert.equal(event.target, f.input)
    assert.equal(event.current, f.input)
    assert.equal(event.related, f.button)
    assert.equal(event.cancelable, false)
    assert.equal(event.x, 12.5)
    assert.equal(event.y, 8)
    assert.equal(event.shift, true)
  }
})

test('pending set then release capture requests cancel before a host confirmation', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
  f.input.setPointerCapture(1)
  f.input.releasePointerCapture(1)
  const requests = f.VLINE.take().split('\x1e').filter(op => op.includes('__pointerCaptureRequest'))
    .map(op => JSON.parse(op.split('\x1f')[3]))
  assert.deepEqual(requests.map(request => request.capture), [true, false])
  assert.ok(requests[1].sequence > requests[0].sequence, 'private requests retain cross-node ordering')
  assert.equal(f.input.hasPointerCapture(1), false, 'requests are not host confirmation')
})

test('capture requests reject detached nodes and unsupported device scope', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:2, pointerType:'touch', buttons:1 }))
  assert.throws(() => f.input.setPointerCapture(2), error => error.name === 'NotFoundError')
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
  f.input.parentNode.__children.splice(f.input.parentNode.__children.indexOf(f.input), 1)
  assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'InvalidStateError')
})

test('capture transfer confirmations cannot clear a newer owner through a stale lost event', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, buttons:1 }))
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1 }))
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1 }))
  f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'gotpointercapture', pointerId:1 }))
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1 }))
  assert.equal(f.input.hasPointerCapture(1), false)
  assert.equal(f.button.hasPointerCapture(1), true)
})

test('missing-target cancellation still clears the active mouse pointer', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, buttons:1 }))
  f.VLINE.input(JSON.stringify({ id:999999, type:'pointercancel', pointerId:1, buttons:0 }))
  assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
})

test('capture state is updated before got/lost listeners and cleared by unmount', () => {
  const f = fixture(), seen = []
  for (const type of ['gotpointercapture', 'lostpointercapture']) f.input.addEventListener(type, e => {
    seen.push([type, e.target.hasPointerCapture(e.pointerId), e.cancelable, e.target === e.currentTarget])
    e.preventDefault()
  })
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
  assert.equal(f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1 })), '0')
  assert.equal(f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1 })), '0')
  assert.deepEqual(seen, [['gotpointercapture',true,false,true], ['lostpointercapture',false,false,true]])
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1 }))
  f.input.setPointerCapture(1)
  const input = f.input
  f.VLINE.unmount()
  assert.equal(input.hasPointerCapture(1), false)
  assert.equal(f.__vlineActivePointers.size, 0)
  assert.equal(f.__vlinePendingPointerCapture.size, 0)
})

test('releasePointerCapture rejects unknown pointers just like setPointerCapture', () => {
  const f = fixture()
  assert.throws(() => f.input.releasePointerCapture(1), error => error.name === 'NotFoundError')
  assert.throws(() => f.input.releasePointerCapture(2), error => error.name === 'NotFoundError')
})

test('pointerup with another mouse button held retains capture eligibility until final release', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:3 }))
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerup', pointerId:1, pointerType:'mouse', buttons:2 }))
  assert.doesNotThrow(() => f.input.setPointerCapture(1))
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerup', pointerId:1, pointerType:'mouse', buttons:0 }))
  assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
})

test('pointer review: captured pointerup can release before handler cleanup without a fatal diagnostic', () => {
  const f = fixture(), phases = []
  let reachedCleanup = false
  f.input.addEventListener('pointerdown', event => f.input.setPointerCapture(event.pointerId))
  f.input.addEventListener('pointerup', event => {
    phases.push([event.type, f.input.hasPointerCapture(event.pointerId)])
    if (f.input.hasPointerCapture(event.pointerId)) f.input.releasePointerCapture(event.pointerId)
    reachedCleanup = true
  })
  f.input.addEventListener('lostpointercapture', event => phases.push([event.type, f.input.hasPointerCapture(event.pointerId)]))
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
  f.VLINE.take()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1, pointerType:'mouse', buttons:1 }))
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerup', pointerId:1, pointerType:'mouse', buttons:0 }))
  assert.equal(reachedCleanup, true, `pointerup cleanup was interrupted: ${f.VLINE.diag()}`)
  assert.equal(JSON.parse(f.VLINE.diag()).error, '')
  assert.match(f.VLINE.take(), /__pointerCaptureRequest\x1f\{"pointerId":1,"capture":false,/)
  assert.equal(f.input.hasPointerCapture(1), true, 'release remains host-confirmed until lostpointercapture')
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1, pointerType:'mouse', buttons:0 }))
  assert.deepEqual(phases, [['pointerup',true], ['lostpointercapture',false]])
  assert.equal(f.__vlineActivePointers.size, 0)
  assert.equal(f.__vlinePendingPointerCapture.size, 0)
  assert.throws(() => f.input.setPointerCapture(1), error => error.name === 'NotFoundError')
})

test('pointer review: pending transfer cancellation requests a null override despite another confirmed owner', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
  f.input.setPointerCapture(1)
  f.VLINE.take()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1, buttons:1 }))
  f.button.addEventListener('pointermove', event => {
    f.button.setPointerCapture(event.pointerId)
    f.button.releasePointerCapture(event.pointerId)
  })
  f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'pointermove', pointerId:1, buttons:1 }))
  const requests = f.VLINE.take().split('\x1e').filter(op => op.includes('__pointerCaptureRequest'))
    .map(op => ({ id:Number(op.split('\x1f')[1]), ...JSON.parse(op.split('\x1f')[3]) }))
  assert.deepEqual(requests.map(request => [request.id, request.capture]), [[f.button.__id,true],[f.button.__id,false]])
  assert.ok(requests[1].sequence > requests[0].sequence)
  assert.equal(f.__vlinePendingPointerCapture.get(1), null, 'null is the desired override, not release of the old node id')
  assert.equal(f.input.hasPointerCapture(1), true, 'old owner remains readable until host lost confirmation')
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'lostpointercapture', pointerId:1, buttons:1 }))
  assert.equal(f.input.hasPointerCapture(1), false)
})

test('pointer review: old confirmed owner cannot cancel a newer pending capture owner', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'pointerdown', pointerId:1, pointerType:'mouse', buttons:1 }))
  f.input.setPointerCapture(1)
  f.VLINE.take()
  f.VLINE.input(JSON.stringify({ id:f.input.__id, type:'gotpointercapture', pointerId:1, buttons:1 }))
  f.button.setPointerCapture(1)
  f.input.releasePointerCapture(1)
  const requests = f.VLINE.take().split('\x1e').filter(op => op.includes('__pointerCaptureRequest'))
    .map(op => ({ id:Number(op.split('\x1f')[1]), ...JSON.parse(op.split('\x1f')[3]) }))
  assert.deepEqual(requests.map(request => [request.id, request.capture]), [[f.button.__id,true]],
    'release checks the effective pending owner, not the stale confirmed owner')
  assert.equal(f.__vlinePendingPointerCapture.get(1), f.button)
})

test('programmatic focus accepts button and tabindex targets but waits for Rust confirmation', () => {
  const f = fixture()
  f.button.focus()
  assert.match(f.VLINE.take(), new RegExp(`q\\x1f${f.button.__id}(?:\\x1e|$)`))
  assert.equal(f.document.activeElement, null, 'JS must not take focus ownership before the host accepts it')
})

test('static selection echo exposes read-only text and UTF16 offsets without editing the element value', () => {
  const f = fixture(), notifications = []
  f.document.addEventListener('selectionchange', event => notifications.push([event.cancelable, String(f.document.getSelection())]))
  const previous = f.button.value
  f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'documentselection', text:'😀', selectionStart:1, selectionEnd:3, selectionDirection:'backward' }))
  const selection = f.document.getSelection()
  assert.equal(String(selection), '😀')
  assert.equal(selection.anchorNode, f.button)
  assert.equal(selection.focusNode, f.button)
  assert.equal(selection.anchorOffset, 3)
  assert.equal(selection.focusOffset, 1)
  assert.equal(selection.isCollapsed, false)
  assert.equal(selection.rangeCount, 1)
  assert.equal(f.button.value, previous, 'static selection is not a form input echo')
  assert.deepEqual(notifications, [[false,'😀']])
  assert.doesNotMatch(f.VLINE.take(), /__selectionRequest|__inputValue/, 'readback does not become an edit request')
  selection.removeAllRanges()
  assert.match(f.VLINE.take(), /__clearDocumentSelectionRequest/)
  assert.equal(String(f.document.getSelection()), '😀', 'clearing also requires host confirmation')
  f.VLINE.input(JSON.stringify({ id:1, type:'documentselection', text:'', selectionStart:0, selectionEnd:0, selectionDirection:'none' }))
  assert.equal(String(f.document.getSelection()), '')
  assert.equal(f.document.getSelection().rangeCount, 0)
})

test('static selection is cleared on unmount and missing targets cannot leave a stale selection', () => {
  const f = fixture()
  f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'documentselection', text:'Next', selectionStart:0, selectionEnd:4, selectionDirection:'forward' }))
  f.VLINE.input(JSON.stringify({ id:999999, type:'documentselection', text:'stale', selectionStart:0, selectionEnd:5, selectionDirection:'forward' }))
  assert.equal(String(f.document.getSelection()), '')
  f.VLINE.input(JSON.stringify({ id:f.button.__id, type:'documentselection', text:'Next', selectionStart:0, selectionEnd:4, selectionDirection:'forward' }))
  f.VLINE.unmount()
  assert.equal(String(f.document.getSelection()), '')
})
