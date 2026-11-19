import test from 'node:test'
import assert from 'node:assert/strict'
import { createShell, createTap } from '../native/components/ops-core.js'

function fixture() {
  const shell = createShell()
  const root = shell.makeRoot('ROOT')
  const element = (tag, parent = root, props = {}) => {
    const node = shell.nodeOps.createElement(tag)
    for (const [key, value] of Object.entries(props)) shell.patchProp(node, key, null, value)
    shell.nodeOps.insert(node, parent)
    return node
  }
  const label = element('label')
  const input = element('input', label, { type: 'radio', name: 'choice', value: 'beta' })
  const caption = element('span', label)
  const alpha = element('input', root, { type: 'radio', name: 'choice', checked: true })
  const other = element('input', root, { type: 'radio', name: 'other', checked: true })
  shell.take()
  return { shell, root, element, label, input, caption, alpha, other, tap: createTap(shell) }
}

const click = { type: 'click', bubbles: true, cancelable: true, button: 0, clientX: 37, clientY: 41 }

test('checkable and range inputs have no text selection while text types retain it', () => {
  const f = fixture()
  for (const type of ['radio', 'checkbox', 'range', 'button', 'file', 'hidden']) {
    f.shell.patchProp(f.input, 'type', null, type)
    if (type === 'file') {
      assert.throws(() => { f.input.value = 'control value' }, { name: 'InvalidStateError' }, 'file values cannot be assigned a path')
      f.input.value = ''
      assert.equal(f.input.value, '')
    } else f.input.value = 'control value'
    f.shell.take()
    assert.equal(f.input.selectionStart, null, `${type} is not a text-selection input`)
    assert.equal(f.input.selectionEnd, null, `${type} is not a text-selection input`)
    f.input.setSelectionRange(1, 3)
    assert.doesNotMatch(f.shell.take(), /__selectionRequest/, `${type} must not request text selection`)
  }
  for (const type of ['text', 'search', 'password', 'tel', 'url']) {
    f.shell.patchProp(f.input, 'type', null, type)
    f.input.setSelectionRange(1, 3, 'backward')
    assert.equal(f.input.selectionStart, 1)
    assert.equal(f.input.selectionEnd, 3)
    assert.equal(f.input.selectionDirection, 'backward')
    assert.match(f.shell.take(), /__selectionRequest/, `${type} retains its selection request`)
  }
})

test('label caption click forwards one input click and change with radio-group exclusivity', () => {
  const f = fixture(), seen = []
  f.label.addEventListener('click', event => seen.push(`label:${event.target === f.input ? 'input' : 'caption'}`))
  f.input.addEventListener('click', event => {
    assert.equal(event.target, f.input)
    assert.equal(event.clientX, 37)
    assert.equal(event.clientY, 41)
    assert.equal(f.input.checked, true, 'click listeners see legacy pre-activation state')
    assert.equal(f.alpha.checked, false)
    seen.push('input-click')
  })
  for (const type of ['input', 'change']) f.input.addEventListener(type, event => {
    assert.equal(event.bubbles, true)
    assert.equal(event.cancelable, false)
    assert.equal(event.target, f.input)
    seen.push(type)
  })
  f.caption.dispatchEvent({ ...click })
  assert.deepEqual(seen, ['label:caption', 'input-click', 'label:input', 'input', 'change'])
  assert.equal(f.input.checked, true)
  assert.equal(f.alpha.checked, false)
  assert.equal(f.other.checked, true, 'a different name is not part of the group')
  seen.length = 0
  f.input.dispatchEvent({ ...click })
  assert.deepEqual(seen, ['input-click', 'label:input'], 'already checked radios do not emit a second change')
})

test('label preventDefault vetoes forwarding but stopPropagation does not', () => {
  for (const cancel of [true, false]) {
    const f = fixture()
    f.caption.addEventListener('click', event => cancel ? event.preventDefault() : event.stopPropagation())
    let changed = 0
    f.input.addEventListener('change', () => changed++)
    const event = { ...click }
    f.caption.dispatchEvent(event)
    assert.equal(changed, cancel ? 0 : 1)
    assert.equal(f.input.checked, !cancel)
    assert.equal(f.alpha.checked, cancel)
  }
})

test('canceled input click restores both radio and peer state without input or change', () => {
  const f = fixture(), seen = []
  f.input.addEventListener('click', event => { seen.push(f.input.checked); event.preventDefault() })
  f.input.addEventListener('input', () => assert.fail('canceled activation cannot emit input'))
  f.input.addEventListener('change', () => assert.fail('canceled activation cannot emit change'))
  f.caption.dispatchEvent({ ...click })
  assert.deepEqual(seen, [true])
  assert.equal(f.input.checked, false)
  assert.equal(f.alpha.checked, true)
})

test('checkbox pre-activation clears indeterminate and canceled activation restores it', () => {
  const f = fixture()
  f.shell.patchProp(f.input, 'type', 'radio', 'checkbox')
  f.input.indeterminate = true
  let changed = 0
  f.input.addEventListener('change', () => changed++)
  f.input.addEventListener('click', event => {
    assert.equal(f.input.checked, true)
    assert.equal(f.input.indeterminate, false)
    event.preventDefault()
  }, { once: true })
  f.caption.dispatchEvent({ ...click })
  assert.equal(f.input.checked, false)
  assert.equal(f.input.indeterminate, true)
  assert.equal(changed, 0)
  f.caption.dispatchEvent({ ...click })
  assert.equal(f.input.checked, true)
  assert.equal(f.input.indeterminate, false)
  assert.equal(changed, 1)
  f.caption.dispatchEvent({ ...click })
  assert.equal(f.input.checked, false)
  assert.equal(changed, 2)
})

test('label for resolves its first associated control and interactive descendants do not forward', () => {
  const f = fixture()
  const target = f.element('input', f.root, { id: 'external', type: 'checkbox' })
  f.shell.patchProp(f.label, 'for', null, 'external')
  f.caption.dispatchEvent({ ...click })
  assert.equal(target.checked, true)
  assert.equal(f.input.checked, false, 'explicit for wins over an implicit child')
  const button = f.element('button', f.label)
  const inside = f.element('span', button)
  inside.dispatchEvent({ ...click })
  assert.equal(target.checked, true, 'nested interactive content cannot activate the label control')
  f.shell.patchProp(f.label, 'for', 'external', 'missing')
  f.caption.dispatchEvent({ ...click })
  assert.equal(f.input.checked, false, 'invalid explicit for cannot fall back to an implicit control')
})

test('disabled and nonprimary clicks cannot activate checkable controls', () => {
  const f = fixture()
  f.shell.patchProp(f.input, 'disabled', null, true)
  let changed = 0
  f.input.addEventListener('change', () => changed++)
  f.caption.dispatchEvent({ ...click })
  assert.equal(f.input.checked, false)
  f.shell.patchProp(f.input, 'disabled', true, false)
  f.caption.dispatchEvent({ ...click, button: 2 })
  f.caption.dispatchEvent({ type: 'mousedown', bubbles: true, cancelable: true, button: 0 })
  assert.equal(changed, 0)
  assert.equal(f.input.checked, false)
})

test('radio group is bounded by root and form owner, not just matching name', () => {
  const f = fixture()
  const form = f.element('form', f.root, { id: 'form-one' })
  const separate = f.element('input', form, { type: 'radio', name: 'choice', checked: true })
  const external = f.element('input', f.root, { type: 'radio', name: 'choice', form: 'form-one', checked: true })
  f.caption.dispatchEvent({ ...click })
  assert.equal(f.alpha.checked, false)
  assert.equal(separate.checked, true)
  assert.equal(external.checked, true)
  separate.dispatchEvent({ ...click })
  assert.equal(external.checked, true, 'already checked radio is not a fresh activation')
  f.shell.patchProp(separate, 'checked', true, false)
  separate.dispatchEvent({ ...click })
  assert.equal(external.checked, false, 'external form attribute joins the matching form group')
  assert.equal(f.input.checked, true, 'another form owner remains untouched')
})

test('tap follows the same default activation path and direct control clicks never recurse through label', () => {
  const f = fixture(), calls = []
  f.input.addEventListener('click', () => calls.push('click'))
  f.input.addEventListener('change', () => calls.push('change'))
  f.tap(f.caption.__id, JSON.stringify({ type: 'click', x: 37, y: 41 }))
  assert.deepEqual(calls, ['click', 'change'])
  f.tap(f.input.__id, JSON.stringify({ type: 'click', x: 37, y: 41 }))
  assert.deepEqual(calls, ['click', 'change', 'click'])
})
