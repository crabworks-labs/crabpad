import test from 'node:test'
import assert from 'node:assert/strict'
import { createRequire } from 'node:module'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const require = createRequire(import.meta.url)
const esbuild = require(path.join(__dirname, '../../../../ui/node_modules/esbuild'))

async function loadHostApiModule() {
  const result = await esbuild.build({
    entryPoints: [path.join(__dirname, '../../vue-native/runtime/host-api.js')],
    bundle: true,
    write: false,
    format: 'esm',
    platform: 'neutral',
    mainFields: ['module', 'main'],
    nodePaths: [path.join(__dirname, '../../../../ui/node_modules')],
  })
  const code = result.outputFiles[0].text
  const url = `data:text/javascript;base64,${Buffer.from(code).toString('base64')}`
  return import(url)
}

test('host API resolves clipboard and store requests and rejects errors or invalid keys', async () => {
  const { createHostApi } = await loadHostApiModule()
  const queued = []
  const host = createHostApi({ enqueue: req => queued.push(req) })

  const pSet = host.store.set('theme', 'dark')
  const pGet = host.store.get('theme')
  const pClip = host.clipboard.readText()
  const pWrite = host.clipboard.writeText('copied')

  assert.deepEqual(queued, [
    { id: 1, method: 'store.set', params: { key: 'theme', value: 'dark' } },
    { id: 2, method: 'store.get', params: { key: 'theme' } },
    { id: 3, method: 'clipboard.readText', params: {} },
    { id: 4, method: 'clipboard.writeText', params: { text: 'copied' } },
  ])

  host.handleResponses([
    { id: 1, ok: true, result: null },
    { id: 2, ok: true, result: 'dark' },
    { id: 3, ok: false, error: 'clipboard empty' },
    { id: 4, ok: true, result: null },
  ])

  assert.equal(await pSet, undefined)
  assert.equal(await pGet, 'dark')
  await assert.rejects(pClip, /clipboard empty/)
  assert.equal(await pWrite, undefined)

  await assert.rejects(() => host.store.get(''), TypeError)
  await assert.rejects(() => host.store.set('bad\nkey', 1), TypeError)
  await assert.rejects(() => host.clipboard.writeText(123), TypeError)

  const pSave = host.dialog.saveFile({ title: 'Export', defaultName: 'out.md', extensions: ['md'] })
  const pFolder = host.dialog.openFolder({ title: 'Workspace' })
  const pMsg = host.dialog.message({ title: 'Confirm', message: 'Proceed?', kind: 'warning', buttons: 'yesNo' })
  const pUrl = host.shell.openExternal('https://crabpad.dev/docs')
  const pInfo = host.app.getInfo()

  assert.deepEqual(queued.slice(4), [
    { id: 5, method: 'dialog.saveFile', params: { title: 'Export', defaultName: 'out.md', extensions: ['md'] } },
    { id: 6, method: 'dialog.openFolder', params: { title: 'Workspace' } },
    { id: 7, method: 'dialog.message', params: { title: 'Confirm', message: 'Proceed?', kind: 'warning', buttons: 'yesNo' } },
    { id: 8, method: 'shell.openExternal', params: { url: 'https://crabpad.dev/docs' } },
    { id: 9, method: 'app.info', params: {} },
  ])

  host.handleResponses([
    { id: 5, ok: true, result: '/tmp/out.md' },
    { id: 6, ok: true, result: '/tmp/workspace' },
    { id: 7, ok: true, result: 'yes' },
    { id: 8, ok: true, result: null },
    { id: 9, ok: true, result: { identifier: 'com.acme.demo', name: 'Demo', version: '1.0.0', platform: 'windows', arch: 'x86_64', args: [] } },
  ])

  assert.equal(await pSave, '/tmp/out.md')
  assert.equal(await pFolder, '/tmp/workspace')
  assert.equal(await pMsg, 'yes')
  assert.equal(await pUrl, undefined)
  assert.equal((await pInfo).identifier, 'com.acme.demo')

  await assert.rejects(() => host.shell.openExternal('file:///etc/passwd'), TypeError)
  await assert.rejects(() => host.shell.openExternal('javascript:alert(1)'), TypeError)
  await assert.rejects(() => host.dialog.message({}), TypeError)

  const pInvoke = host.invoke('plugin.sum', { a: 3, b: 4 })
  const pEmit = host.events.emit('doc:saved', { id: 1 })
  const pEmitTo = host.events.emitTo('settings', 'theme:changed', { dark: true })
  const pOpenWin = host.windows.open('settings', { title: 'Settings', width: 640, height: 480, route: '/settings' })
  const pListWin = host.windows.list()
  const pFocusWin = host.windows.focus('settings')
  const pCloseWin = host.windows.close('settings')

  assert.deepEqual(queued.slice(9), [
    { id: 10, method: 'plugin.sum', params: { a: 3, b: 4 } },
    { id: 11, method: 'events.emit', params: { event: 'doc:saved', payload: { id: 1 } } },
    { id: 12, method: 'events.emit', params: { target: 'settings', event: 'theme:changed', payload: { dark: true } } },
    { id: 13, method: 'windows.open', params: { title: 'Settings', width: 640, height: 480, route: '/settings', label: 'settings' } },
    { id: 14, method: 'windows.list', params: {} },
    { id: 15, method: 'windows.focus', params: { label: 'settings' } },
    { id: 16, method: 'windows.close', params: { label: 'settings' } },
  ])

  host.handleResponses([
    { id: 10, ok: true, result: 7 },
    { id: 11, ok: true, result: null },
    { id: 12, ok: true, result: null },
    { id: 13, ok: true, result: { label: 'settings', reused: false } },
    { id: 14, ok: true, result: ['main', 'settings'] },
    { id: 15, ok: true, result: null },
    { id: 16, ok: true, result: null },
  ])

  assert.equal(await pInvoke, 7)
  assert.equal(await pEmit, undefined)
  assert.equal(await pEmitTo, undefined)
  assert.deepEqual(await pOpenWin, { label: 'settings', reused: false })
  assert.deepEqual(await pListWin, ['main', 'settings'])
  assert.equal(await pFocusWin, undefined)
  assert.equal(await pCloseWin, undefined)

  const received = []
  const unsub = host.events.listen('doc:saved', ev => received.push(ev))
  let onceCount = 0
  host.events.once('doc:saved', () => { onceCount++ })
  host.handleEvent({ event: 'doc:saved', source: 'main', payload: { id: 1 } })
  host.handleEvent({ event: 'doc:saved', source: 'settings', payload: { id: 2 } })
  unsub()
  host.handleEvent({ event: 'doc:saved', source: 'main', payload: { id: 3 } })
  assert.equal(received.length, 2)
  assert.equal(received[1].source, 'settings')
  assert.equal(onceCount, 1)

  await assert.rejects(() => host.invoke('bad..cmd'), TypeError)
  await assert.rejects(() => host.events.emit('bad event'), TypeError)
  await assert.rejects(() => host.windows.open('bad label'), TypeError)

  const pending = host.store.keys()
  host.dispose()
  await assert.rejects(pending, /unmounted/)
})
