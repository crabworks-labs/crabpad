const assert = require('node:assert/strict')
const test = require('node:test')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { createHash } = require('node:crypto')
const esbuild = require(path.join(__dirname, '../../../../../ui/node_modules/esbuild'))
const { NATIVE_VUE, CSSR_NATIVE, naiveEsmPlugin, nativeVuePlugin, createVueSfcPlugin } =
  require('../../helpers/native-ui-compiler.cjs')

const ROOT = path.resolve(__dirname, '../../../../..')
const CONTEXT = path.join(require('../../helpers/cargo-target.cjs').selectedTarget(), 'tmp/batch30-context')
const ORIGINAL = path.join(ROOT, 'ui/src/scaffold/LayoutFixture.vue')
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')

function scratch() {
  fs.mkdirSync(CONTEXT, { recursive: true })
  return fs.mkdtempSync(path.join(CONTEXT, 'layout-source-seal-'))
}

// Real native entry + real Vue SFC compiler. No shared target/bundles output, no browser.
async function bundleUi(fixture, { sealed = true, mutateAfterLoad } = {}) {
  const sfc = createVueSfcPlugin(sealed ? { sourceSeal: fixture } : {})
  const plugins = [naiveEsmPlugin, nativeVuePlugin, {
    name: 'isolated-layout-fixture',
    setup(build) {
      build.onResolve({ filter: /LayoutFixture\.vue$/ }, (args) => {
        if (path.resolve(args.resolveDir, args.path) === ORIGINAL) return { path: fixture }
      })
    },
  }, sfc]
  if (mutateAfterLoad) {
    plugins.push({
      name: 'mutate-after-fixture-load',
      setup(build) {
        // The real SFC top-level loader has returned its snapshot. Mutate before
        // either of that fixture's virtual modules can be loaded or compiled.
        build.onResolve({ filter: /\.vue\?vue&type=(script|template)$/ }, (args) => {
          if (path.resolve(args.resolveDir, args.path.split('?')[0]) === fixture) mutateAfterLoad()
        })
      },
    })
    // Put the mutation before SFC handlers: undefined continues to the real loader.
    plugins.splice(plugins.indexOf(sfc), 1)
    plugins.push(sfc)
  }
  const result = await esbuild.build({
    absWorkingDir: ROOT,
    entryPoints: [path.join(ROOT, 'ui/native/entries/ui.js')],
    outfile: path.join(path.dirname(fixture), 'ui-bundle.cjs'),
    bundle: true, write: false, format: 'cjs', platform: 'neutral', minify: true,
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE },
    nodePaths: [path.join(ROOT, 'ui/node_modules')],
    define: {
      'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true',
      __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
    },
    plugins, logLevel: 'silent',
  })
  const code = result.outputFiles.find((f) => f.path.endsWith('.cjs')).text
  const module = { exports: {} }
  const sandbox = { module, exports: module.exports }
  vm.runInNewContext(code, sandbox, { timeout: 10000 })
  const vline = sandbox.VLINE
  assert.equal(typeof vline.__layoutSourceHash, 'function', 'actual native VLINE must expose its private compiled-fixture seal')
  return { vline, code }
}

function mount(vline) {
  vline.mount('LayoutFixture', JSON.stringify({ caseId: 'flex-row-center-960' }))
  const diag = JSON.parse(vline.diag())
  assert.equal(diag.error, '')
  assert.equal(diag.warn, '')
  return vline.take()
}

test('actual native bundle A keeps A seal after source becomes B; only rebuilt B may report B', async (t) => {
  const dir = scratch()
  const fixture = path.join(dir, 'LayoutFixture.vue')
  const a = fs.readFileSync(ORIGINAL)
  const b = Buffer.from(a.toString('utf8').replace('layout-fixture-root"', 'layout-fixture-root seal-version-b"'))
  assert.notEqual(sha(a), sha(b), 'A/B mutation must actually change source bytes')
  fs.writeFileSync(fixture, a)
  const old = await bundleUi(fixture)
  fs.writeFileSync(path.join(dir, 'ui-bundle-a.cjs'), old.code)
  fs.writeFileSync(path.join(dir, 'LayoutFixture-a.vue'), a)
  fs.writeFileSync(fixture, b)
  const oldOps = mount(old.vline)
  assert.equal(old.vline.__layoutSourceHash(), sha(a), 'seal comes from executing A, never current B on disk')
  assert.notEqual(old.vline.__layoutSourceHash(), sha(b), 'A bundle cannot claim a B request/compiled fixture')
  assert.doesNotMatch(oldOps, /seal-version-b/)
  old.vline.unmount()
  const fresh = await bundleUi(fixture)
  fs.writeFileSync(path.join(dir, 'ui-bundle-b.cjs'), fresh.code)
  const freshOps = mount(fresh.vline)
  assert.equal(fresh.vline.__layoutSourceHash(), sha(b))
  assert.match(freshOps, /seal-version-b/, 'new seal must accompany new executed fixture, not just metadata')
  fresh.vline.unmount()
  t.diagnostic(`A source=${sha(a)} B source=${sha(b)} A bundle=${sha(old.code)} B bundle=${sha(fresh.code)} artifacts=${dir}`)
})

test('actual native entry refuses a missing source seal instead of manufacturing one at runtime', async (t) => {
  const fixture = path.join(scratch(), 'LayoutFixture.vue')
  fs.copyFileSync(ORIGINAL, fixture)
  const unsealed = await bundleUi(fixture, { sealed: false })
  fs.writeFileSync(path.join(path.dirname(fixture), 'ui-bundle-unsealed.cjs'), unsealed.code)
  mount(unsealed.vline)
  assert.throws(() => unsealed.vline.__layoutSourceHash(), /source seal missing or invalid/i)
  unsealed.vline.unmount()
  t.diagnostic('unsealed real bundle: private source-seal readback FAIL as required')
})

test('seal and script/template compile the same captured bytes even if source changes between virtual loads', async () => {
  const fixture = path.join(scratch(), 'LayoutFixture.vue')
  const a = fs.readFileSync(ORIGINAL)
  const b = Buffer.from(a.toString('utf8').replace('layout-fixture-root"', 'layout-fixture-root seal-version-b"'))
  fs.writeFileSync(fixture, a)
  let mutations = 0
  const built = await bundleUi(fixture, { mutateAfterLoad() {
    fs.writeFileSync(fixture, b)
    mutations++
  } })
  assert.ok(mutations > 0, 'must exercise a real onLoad race, not merely sequential builds')
  assert.equal(sha(fs.readFileSync(fixture)), sha(b))
  const ops = mount(built.vline)
  assert.equal(built.vline.__layoutSourceHash(), sha(a))
  assert.doesNotMatch(ops, /seal-version-b/, 'template must use the same A snapshot as its seal')
  built.vline.unmount()
})

test('ordinary native and opt-in browser SFC glue do not acquire layout-private seals', () => {
  const { loadSfcModule } = require('../../helpers/native-ui-compiler.cjs')
  const source = '<script setup>const n=1</script><template><div /></template><style>.a{padding:3px}</style>'
  for (const options of [{}, { browserStyles: true }]) {
    const module = loadSfcModule(path.join(CONTEXT, 'Ordinary.vue'), source, options)
    assert.equal(module.errors, undefined)
    assert.doesNotMatch(module.contents, /__crabpadLayoutSourceHash/)
  }
})
