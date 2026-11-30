const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const { runGpuSync } = require('../helpers/gpu-process.cjs')
const { cargoTestTarget } = require('../helpers/cargo-target.cjs')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const { nativeVuePlugin, naiveEsmPlugin, NATIVE_VUE, CSSR_NATIVE } = require('../helpers/native-ui-compiler.cjs')
const esbuild = require(path.join(__dirname, '../../../../ui/node_modules/esbuild'))

const root = path.resolve(__dirname, '../../../..')
const compileTarget = cargoTestTarget('runtime', process.env)
const manifest = path.join(root, 'backend/crates/crabpad-runtime/Cargo.toml')

function requireRuntime() {
  assert.ok(fs.existsSync(manifest), 'independent crabpad-runtime crate is required')
}

test('runtime dependency graph cannot reach product editor or meeting services', () => {
  requireRuntime()
  const result = spawnSync('cargo', [
    'metadata', '--offline', '--locked', '--format-version', '1',
    '--filter-platform', 'x86_64-pc-windows-msvc', '--manifest-path', manifest,
  ], { cwd: root, encoding: 'utf8', timeout: 120000 })
  assert.ifError(result.error)
  assert.equal(result.status, 0, result.stderr)
  const data = JSON.parse(result.stdout)
  const runtime = data.packages.find(package => package.name === 'crabpad-runtime')
  assert.ok(runtime, 'runtime must be a real workspace package')
  const packages = new Map(data.packages.map(package => [package.id, package]))
  const nodes = new Map(data.resolve.nodes.map(node => [node.id, node]))
  const seen = new Set()
  const pending = [runtime.id]
  while (pending.length) {
    const id = pending.pop()
    if (seen.has(id)) continue
    seen.add(id)
    for (const dependency of nodes.get(id).deps) {
      if (dependency.dep_kinds.some(kind => kind.kind !== 'dev')) pending.push(dependency.pkg)
    }
  }
  const names = [...seen].map(id => packages.get(id).name)
  for (const product of ['crabpad', 'ropey', 'imara-diff', 'similar', 'fancy-regex']) {
    assert.equal(names.includes(product), false, `runtime must not depend on product-only ${product}`)
  }
})

test('standalone component tree isolates styles and image resources', t => {
  requireRuntime()
  assert.ok(fs.existsSync(path.join(root, 'backend/crates/crabpad-runtime/tests/component-tree.rs')), 'independent component tree integration contract is required')
  const run = spawnSync('cargo', [
    'test', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--test', 'component-tree', '--', '--nocapture',
  ], { cwd: root, encoding: 'utf8', timeout: 600000,
    env: { ...process.env, CARGO_TARGET_DIR: compileTarget, TEMP: testTempRoot(root), TMP: testTempRoot(root) } })
  t.diagnostic(`${run.stdout || ''}${run.stderr || ''}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, `${run.stdout || ''}${run.stderr || ''}`)
  assert.match(run.stdout, /test result: ok/)
})

test('standalone renderer draws through the shared GPU pipeline without product roots', t => {
  requireRuntime()
  assert.ok(fs.existsSync(path.join(root, 'backend/crates/crabpad-runtime/src/render/mod.rs')), 'shared renderer implementation must belong to runtime')
  const out = fs.mkdtempSync(path.join(testTempRoot(root), 'runtime-render-'))
  const cargoArgs = ['test', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--test', 'render-pipeline']
  const options = { cwd: root, encoding: 'utf8', timeout: 600000,
    env: { ...process.env, CARGO_TARGET_DIR: compileTarget, TEMP: testTempRoot(root), TMP: testTempRoot(root) } }
  const compile = spawnSync('cargo', [...cargoArgs, '--no-run'], options)
  assert.ifError(compile.error)
  assert.equal(compile.status, 0, compile.stderr || compile.stdout)
  const run = runGpuSync('cargo', [...cargoArgs, '--', '--nocapture'], options)
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  t.diagnostic(`Independent renderer evidence=${out}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, `${run.stdout || ''}${run.stderr || ''}`)
  assert.match(run.stdout, /runtime-render: PASS independent\/GPU\/all-pixels\/no-inferred-product-roots/)
})

test('standalone QuickJS host mounts real Vue without product globals and isolates runtimes', async (t) => {
  requireRuntime()
  const tmp = testTempRoot(root)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'runtime-isolation-'))
  const bundle = path.join(out, 'runtime.cjs')
  const built = await esbuild.build({
    entryPoints: [path.join(root, 'packages/crabpad-sdk/tests/fixtures/runtime-isolation.js')],
    absWorkingDir: root, outfile: bundle, bundle: true, format: 'cjs',
    platform: 'neutral', conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
    target: 'es2020', minify: true, metafile: true,
    alias: { vue: NATIVE_VUE, '@css-render/vue3-ssr': CSSR_NATIVE },
    nodePaths: [path.join(root, 'ui/node_modules')],
    plugins: [naiveEsmPlugin, nativeVuePlugin], logLevel: 'silent',
  })
  const inputs = Object.keys(built.metafile.inputs).map(file => file.replace(/\\/g, '/'))
  assert.equal(inputs.some(file => /@vue\/runtime-dom|ui\/src\/stores|editor-shim|meeting/.test(file)), false)
  const exe = path.join(compileTarget, 'release/examples', process.platform === 'win32' ? 'runtime-isolation.exe' : 'runtime-isolation')
  const env = { ...process.env, CARGO_TARGET_DIR: compileTarget, TEMP: tmp, TMP: tmp }
  const compiled = spawnSync('cargo', [
    'build', '--offline', '--locked', '--release', '-p', 'crabpad-runtime', '--example', 'runtime-isolation',
  ], { cwd: root, encoding: 'utf8', timeout: 120000, env })
  fs.writeFileSync(path.join(out, 'compile.log'), `${compiled.stdout || ''}${compiled.stderr || ''}`)
  assert.ifError(compiled.error)
  assert.equal(compiled.status, 0, `${compiled.stdout || ''}${compiled.stderr || ''}`)
  const run = spawnSync(exe, [bundle], { cwd: root, encoding: 'utf8', timeout: 120000, env })
  fs.writeFileSync(path.join(out, 'run.log'), `${run.stdout || ''}${run.stderr || ''}`)
  t.diagnostic(`runtime isolation evidence=${out}`)
  assert.ifError(run.error)
  assert.equal(run.status, 0, `${run.stdout || ''}${run.stderr || ''}`)
  assert.match(run.stdout, /runtime-isolation: PASS Vue\/no-product-services\/state\/timers\/unmount/)
})
