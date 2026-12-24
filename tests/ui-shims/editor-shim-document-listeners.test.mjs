// Product-only regression: the editor shim installs the document listener table
// Naive's delegated events rely on inside the SDK preview shims. The SDK bundle
// ships no business shim, so this check lives beside the application code.
import { test, describe } from 'node:test'
import assert from 'node:assert/strict'
import { runInNewContext } from 'node:vm'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { createRequire } from 'node:module'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..')
const sdkRoot = process.env.CRABPAD_SDK_DIR ? resolve(process.env.CRABPAD_SDK_DIR) : resolve(root, '..', 'crabpad-sdk')
const requireUi = createRequire(join(root, 'ui', 'package.json'))
const { build } = requireUi('esbuild')

function fileImport(file) {
  return JSON.stringify(file.split('\\').join('/'))
}

await describe('Editor shim document listeners', async () => {
  async function fixture() {
    const result = await build({
      absWorkingDir: root,
      stdin: {
        contents: `
          import ${fileImport(join(sdkRoot, 'vue-native/runtime/host-shims.js'))}
          import './ui/src/native/editor-shim.js'
          import { createShell, createTap } from ${fileImport(join(sdkRoot, 'vue-native/runtime/ops-core.js'))}
          export const shell = createShell()
          export const root = shell.makeRoot('ROOT')
          export const child = shell.nodeOps.createElement('button')
          shell.nodeOps.insert(child, root)
          export const tap = createTap(shell)
        `,
        resolveDir: root,
      },
      bundle: true, format: 'cjs', platform: 'neutral', write: false, target: 'es2020',
      conditions: ['require', 'default'], mainFields: ['module', 'main'],
      nodePaths: [join(root, 'ui', 'node_modules'), join(sdkRoot, 'node_modules')],
      logLevel: 'silent',
    })
    const module = { exports: {} }
    const sandbox = { module, exports: module.exports }
    runInNewContext(result.outputFiles[0].text, sandbox, { timeout: 10000 })
    return { ...module.exports, sandbox }
  }

  test('product editor shim preserves document listener registration and removal', async () => {
    const { child, tap, sandbox } = await fixture()
    const calls = []
    const capture = event => calls.push(['capture', event.target === child, event.eventPhase])
    const bubble = event => calls.push(['bubble', event.target === child, event.eventPhase])
    sandbox.document.addEventListener('click', capture, { capture: true, once: true })
    sandbox.document.addEventListener('click', bubble)
    tap(child.__id, '{"type":"click"}')
    assert.deepEqual(calls, [['capture', true, 1], ['bubble', true, 3]])
    sandbox.document.removeEventListener('click', bubble)
    tap(child.__id, '{"type":"click"}')
    assert.equal(calls.length, 2, 'both once removal and explicit removal use the same table')
  })
})
