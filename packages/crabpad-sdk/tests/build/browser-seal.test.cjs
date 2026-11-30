const assert = require('node:assert/strict')
const test = require('node:test')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { createHash } = require('node:crypto')
const { main: build } = require('../../../../packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs')
const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')

function collector() {
  const source = fs.readFileSync(path.join(ROOT, 'packages/crabpad-sdk/crabpad/reference/webref/entries/layout.js'), 'utf8')
    .replace(/^import .*$/gm, '')
    .replace(/export /g, '')
    .replace(/if \(typeof window !== 'undefined'[\s\S]*$/, '')
  const sandbox = {}
  vm.runInNewContext(source + '\nthis.collect = collectLayout', sandbox)
  return sandbox.collect
}

const metadata = {
  browserSourceHash: 'b'.repeat(64),
  browserJsHash: 'c'.repeat(64),
  browserCssHash: 'd'.repeat(64),
}
function collect(view) {
  return collector()({
    document: { querySelectorAll: () => [] }, view,
    caseSpec: { id: 'example-960' }, runId: 'seal-test', sourceHash: 'a'.repeat(64),
  })
}

test('browser collector binds every envelope to the loaded page source and artifact seal', () => {
  const view = { innerWidth: 960, innerHeight: 360, devicePixelRatio: 1.5, __layoutBuild: metadata }
  const result = collect(view)
  for (const [key, expected] of Object.entries(metadata)) assert.equal(result[key], expected, key)
  assert.equal(result.dpi, 1.5, 'seal must not replace actual devicePixelRatio')
})

test('browser collector rejects absent, partial and malformed loaded-page seals', () => {
  for (const seal of [undefined, null, {}, { ...metadata, browserSourceHash: 'old' }, { ...metadata, browserJsHash: '' }, { ...metadata, browserCssHash: null }]) {
    assert.throws(() => collect({ innerWidth: 960, innerHeight: 360, devicePixelRatio: 1, __layoutBuild: seal }), /browser.*seal/i)
  }
})

test('browser build publishes deterministic input identity and SRI-bound runtime artifact hashes', async () => {
  const dir = fs.mkdtempSync(path.join(testTempRoot(ROOT), 'browser-seal-test-'))
  try {
    assert.equal(path.dirname(dir), testTempRoot(ROOT))
    const first = await build({ outDir: path.join(dir, 'a') })
    const second = await build({ outDir: path.join(dir, 'b') })
    assert.match(first.seal.browserSourceHash || '', /^[a-f0-9]{64}$/)
    assert.deepEqual(first.seal, second.seal, 'output location must not change source/artifact identity')
    assert.ok(first.seal.sources.some((s) => s.path === 'ui/src/styles.css'))
    assert.ok(first.seal.sources.some((s) => s.path === 'packages/crabpad-sdk/crabpad/reference/webref/entries/layout.js'))
    assert.ok(first.seal.inputs.some((s) => s.path.includes('@vue/runtime-dom/')), 'seal includes actual browser dependencies')
    const entries = new Map([...first.seal.inputs, ...first.seal.sources].map((s) => [s.path, s.sha256]))
    const inputList = [...entries].sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0).map(([file, hash]) => ({ path: file, sha256: hash }))
    assert.equal(first.seal.browserSourceHash, sha(JSON.stringify(inputList)))
    const html = fs.readFileSync(first.html, 'utf8')
    const raw = /window\.__layoutBuild=Object\.freeze\((\{[^\n]+\})\);/.exec(html)
    assert.ok(raw, 'runtime build identity must be present before the browser entry executes')
    assert.deepEqual(JSON.parse(raw[1]), {
      browserSourceHash: first.seal.browserSourceHash,
      browserJsHash: sha(fs.readFileSync(first.js)),
      browserCssHash: sha(fs.readFileSync(first.css)),
    })
    for (const [file, tag] of [[first.js, 'script'], [first.css, 'link']]) {
      assert.ok(html.includes(`./${path.basename(file)}?v=${sha(fs.readFileSync(file))}`), `${tag}: artifact identity must defeat stale browser caches`)
      const integrity = 'sha256-' + createHash('sha256').update(fs.readFileSync(file)).digest('base64')
      assert.ok(html.includes(`integrity="${integrity}"`), `${tag}: actual bytes must match runtime metadata`)
    }
  } finally { fs.rmSync(dir, { recursive: true, force: true }) }
})
