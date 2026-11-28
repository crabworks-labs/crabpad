import test from 'node:test'
import assert from 'node:assert/strict'
import { createRenderer, h, ref, nextTick } from '@vue/runtime-core'
import { createShell, createTap, SEP_F } from '../native/components/ops-core.js'

test('replacing Vue innerHTML and unmounting releases only the discarded subtrees at batch end', async () => {
  const shell = createShell(), root = shell.makeRoot('ROOT'), value = ref('A')
  const vue = createRenderer({ ...shell.nodeOps, patchProp: shell.patchProp })
  const app = vue.createApp({ render: () => h('div', { innerHTML: `<p><strong>${value.value}</strong></p>` }) })
  app.mount(root)
  shell.take()
  const box = root.__children[0], tap = createTap(shell)
  for (let i = 0; i < 32; i++) {
    const old = box.__children[0].__children[0]
    shell.patchProp(old, 'onClick', null, () => assert.fail('retired listener was called'))
    value.value = i % 2 ? 'A' : 'B'
    await nextTick()
    shell.take()
    assert.equal(shell.byId.size, 4, `round ${i + 1}: host scans root/box/p/strong, not past previews`)
    assert.equal(shell.byId.has(old.__id), false)
    assert.equal(shell.HANDLERS.has(old.__id), false)
    assert.equal(tap(old.__id, '{"type":"click"}'), 0)
  }
  app.unmount()
  shell.take()
  assert.deepEqual([...shell.byId.keys()], [root.__id])
})

test('a subtree moved before take keeps its id, children and original handlers', () => {
  const shell = createShell(), root = shell.makeRoot('ROOT'), ops = shell.nodeOps
  const subtree = ops.createElement('div'), child = ops.createElement('b')
  ops.insert(child, subtree); ops.insert(subtree, root)
  let hits = 0
  shell.patchProp(child, 'onClick', null, () => hits++)
  shell.take()
  ops.remove(subtree); ops.insert(subtree, root)
  shell.take()
  assert.equal(shell.byId.get(child.__id), child)
  assert.equal(createTap(shell)(child.__id, '{"type":"click"}'), 1)
  assert.equal(hits, 1)
})

test('control click publishes live checked values, including peers and rollback, not new checked attributes', () => {
  const shell = createShell(), root = shell.makeRoot('ROOT')
  shell.nodeOps.insertStaticContent('<input type="radio" name="a" checked><input type="radio" name="a"><input type="checkbox">', root)
  const [first, second, box] = root.__children
  const current = new Map(), counts = []
  const frame = () => {
    for (const op of shell.take().split('\x1e')) {
      const [kind, id, key, value] = op.split(SEP_F)
      if (kind === 'p' && key === '__checked') current.set(Number(id), value)
    }
    return root.__children.map(n => current.get(n.__id))
  }
  for (const input of root.__children) input.addEventListener('change', () => counts.push(input.__id))
  const click = input => createTap(shell)(input.__id, '{"type":"click","button":0}')
  assert.equal(first.checked, true, 'bare checked in an ordinary static input sets its initial state')
  frame()
  click(second)
  assert.deepEqual(frame().slice(0, 2), ['false', 'true'])
  assert.equal(first.hasAttribute('checked'), true)
  assert.equal(second.hasAttribute('checked'), false)
  first.addEventListener('click', e => e.preventDefault(), { once: true })
  click(first)
  assert.deepEqual(frame().slice(0, 2), ['false', 'true'], 'a canceled click restores both live states')
  click(box)
  assert.equal(frame()[2], 'true')
  click(box)
  assert.equal(frame()[2], 'false')
  assert.deepEqual(counts, [second.__id, box.__id, box.__id])
})
