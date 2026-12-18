const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const plugins = require('../../../../packages/crabpad-sdk/tests/helpers/native-ui-compiler.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const SCRIPT = path.join(ROOT, 'packages/crabpad-sdk/crabpad/build/build-ui.cjs')
const SOURCE = fs.readFileSync(SCRIPT, 'utf8')
const NAMES = ['ui-bundle.cjs', 'app-bundle.cjs', 'chrome-bundle.cjs', 'app-full-bundle.cjs', 'vue-bundle.cjs']
const ENTRIES = ['ui/native/entries/ui.js', 'ui/native/entries/app.js', 'ui/native/entries/chrome.js', 'crabpad.js', 'ui/native/entries/vline.js']

// Execute the actual builder. Only external compile/fs/process/git boundaries
// are observed or replaced; even default-target writes stay entirely in memory.
async function runBuilder(source, target, configuredEntry = 'crabpad.js') {
  const trace = { builds: [], mkdirs: [], reads: [], writes: [], stats: [], git: [], seals: [], exits: [], errors: [], files: new Map(), bodies: new Map() }
  const compile = {
    ...plugins,
    createVueSfcPlugin(options) {
      trace.seals.push(options)
      return plugins.createVueSfcPlugin(options)
    },
  }
  const esbuild = { async build(options) {
    trace.builds.push(options)
    const body = 'module.exports = ' + JSON.stringify(path.basename(options.outfile)) + ';\n'
    trace.files.set(options.outfile, body)
    trace.bodies.set(options.outfile, body)
    return { metafile: { inputs: {
      [options.entryPoints[0]]: {},
      'ui/node_modules/naive-ui/es/index.mjs': {},
      [path.relative(options.absWorkingDir || process.cwd(), options.alias['@css-render/vue3-ssr'])]: {},
    } } }
  } }
  const fileSystem = {
    mkdirSync(file, options) { trace.mkdirs.push({ file, options }) },
    readFileSync(file, encoding) {
      trace.reads.push({ file, encoding })
      assert.ok(trace.files.has(file), 'builder can read only its just-compiled in-memory output')
      return trace.files.get(file)
    },
    writeFileSync(file, body) { trace.writes.push({ file, body }); trace.files.set(file, body) },
    statSync(file) { trace.stats.push(file); return { size: Buffer.byteLength(trace.files.get(file)) } },
  }
  const sandbox = {
    __dirname: path.dirname(SCRIPT), __filename: SCRIPT,
    console: { log() {}, error(...args) { trace.errors.push(args) } },
    process: {
      env: target === undefined ? {} : { CARGO_TARGET_DIR: target },
      cwd: () => process.cwd(),
      exit(code) { trace.exits.push(code); throw new Error('unexpected builder process.exit: ' + code) },
    },
    require(request) {
      if (request === 'path') return path
      if (request === 'fs') return fileSystem
      if (request === 'crypto') return require('node:crypto')
      if (request === '../../project/project-config.cjs') return {
        loadProjectConfig(root) { return { entryFile: path.resolve(root, configuredEntry) } },
      }
      if (request === path.join(ROOT, 'ui/node_modules/esbuild')) return esbuild
      if (request === '../../build/ui-build-plugins.cjs') return { NativeUiCompiler: function () { return compile } }
      if (request === '../../licenses/bundle-license-inputs.cjs') return require(request)
      if (request === 'child_process') return { execSync(command, options) {
        trace.git.push({ command, options })
        return Buffer.from('1234abc\n')
      } }
      throw new Error('unexpected builder dependency: ' + request)
    },
  }
  // The real path module consults the worker cwd. Restore it even on failure;
  // using only a fake process.cwd would miss path.resolve(target) regressions.
  const previous = process.cwd()
  try {
    process.chdir(path.dirname(SCRIPT))
    const completion = vm.runInNewContext(source, sandbox, { filename: SCRIPT })
    assert.equal(typeof completion?.then, 'function', 'await the actual complete five-build chain')
    await completion
  } finally {
    process.chdir(previous)
  }
  return trace
}

function verifyRun(trace, directory, configuredEntry = 'crabpad.js') {
  const outputs = NAMES.map(name => path.join(directory, name))
  const entries = ENTRIES.map((file, index) => index === 3 ? configuredEntry : file)
  assert.equal(trace.builds.length, 5, 'exactly five actual build calls')
  assert.deepEqual(trace.builds.map(build => Array.from(build.entryPoints)), entries.map(file => [path.join(ROOT, file)]), 'source entries come from project config')
  assert.deepEqual(trace.builds.map(build => build.outfile), outputs, 'all five outfiles follow the selected target')
  assert.deepEqual(JSON.parse(JSON.stringify(trace.mkdirs)), [{ file: directory, options: { recursive: true } }])
  assert.deepEqual(trace.reads.map(read => read.file), outputs)
  assert.ok(trace.reads.every(read => read.encoding === 'utf8'))
  assert.deepEqual(trace.stats, outputs)
  assert.deepEqual(trace.writes.map(write => write.file), [...outputs, path.join(directory, 'build-id.txt'), path.join(path.dirname(directory), 'ui-metafile.json')], 'five banner writes, build-id and the packaged-bundle metafile stay together')
  assert.equal(trace.files.size, 7, 'no extra bundle destination or file beyond the license metafile')
  assert.deepEqual(trace.errors, [])
  assert.deepEqual(trace.exits, [])
  assert.deepEqual(JSON.parse(JSON.stringify(trace.git)), [{ command: 'git rev-parse --short HEAD', options: { cwd: ROOT, stdio: ['ignore', 'pipe', 'ignore'] } }])
  assert.deepEqual(JSON.parse(JSON.stringify(trace.seals)), [{ sourceSeal: path.join(ROOT, 'ui/src/scaffold/LayoutFixture.vue') }], 'existing private source-seal input is unchanged')

  const buildId = trace.files.get(path.join(directory, 'build-id.txt')).trim()
  assert.match(buildId, /^1234abc\+\d{4}-\d{2}-\d{2}T\d{2}-\d{2}-\d{2}-\d{3}Z$/)
  assert.equal(trace.writes[5].body, buildId + '\n')
  // The license inventory metafile covers exactly the three bundles that ship in the application package.
  const metafile = JSON.parse(trace.writes[6].body)
  assert.equal(metafile.absWorkingDir, ROOT)
  assert.equal(metafile.buildId, buildId)
  assert.deepEqual(metafile.bundleSha256, Object.fromEntries(outputs.slice(1, 4).map(file => [path.basename(file),
    require('node:crypto').createHash('sha256').update(trace.files.get(file)).digest('hex')])))
  const metaInputs = Object.keys(metafile.inputs)
  for (const entry of ['app.js', 'chrome.js']) assert.ok(metaInputs.includes(path.join(ROOT, 'ui/native/entries', entry)), entry)
  assert.ok(metaInputs.includes(path.join(ROOT, configuredEntry)), 'the application entry')
  assert.ok(!metaInputs.includes(path.join(ROOT, 'ui/native/entries/ui.js')) && !metaInputs.includes(path.join(ROOT, 'ui/native/entries/vline.js')), 'development-only bundles stay out')
  assert.ok(metaInputs.includes('ui/node_modules/naive-ui/es/index.mjs'), 'real npm inputs are what the license inventory consumes')
  for (const [index, build] of trace.builds.entries()) {
    assert.equal(trace.files.get(outputs[index]), '/*! crabpad-build-id: ' + buildId + ' */\n' + trace.bodies.get(outputs[index]), 'actual builder prepends the common banner without replacing compiled bytes')
    assert.equal(build.plugins[0], plugins.naiveEsmPlugin)
    assert.equal(build.plugins[1], plugins.nativeVuePlugin)
    if (index === 0) assert.notEqual(build.plugins.at(-1), plugins.vueSfcPlugin)
    else assert.equal(build.plugins.at(-1), plugins.vueSfcPlugin)
    const pluginNames = ['naive-esm', 'native-vue-guard', ...(index === 3 ? ['vue-template-ts'] : []), 'vue-sfc']
    assert.deepEqual(JSON.parse(JSON.stringify(build)), {
      absWorkingDir: ROOT, entryPoints: [path.join(ROOT, entries[index])], bundle: true, outfile: outputs[index],
      format: 'cjs', platform: 'neutral', conditions: ['require', 'default'], mainFields: ['module', 'main'],
      define: { 'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
      target: 'es2020', minify: true, metafile: true,
      alias: {
        vue: path.join(ROOT, 'packages/crabpad-sdk/vue-native/vue-native.js'),
        '@css-render/vue3-ssr': path.join(ROOT, 'packages/crabpad-sdk/vue-native/cssr-native.js'),
        'crabpad-ui': path.join(ROOT, 'ui/src/components/native/index.ts'),
        'crabpad-sdk/window': path.join(ROOT, 'packages/crabpad-sdk/vue-native/runtime/window-api.js'),
        'crabpad-sdk/shell': path.join(ROOT, 'packages/crabpad-sdk/vue-native/components/index.js'),
        'crabpad-sdk/host': path.join(ROOT, 'packages/crabpad-sdk/vue-native/runtime/host-api.js'),
      },
      nodePaths: [path.join(ROOT, 'ui/node_modules')], plugins: pluginNames.map(name => ({ name })), logLevel: 'info',
    }, 'selector repair preserves every production option and plugin order')
  }
}

test('build-ui uses the application entry resolved from the project config', async () => {
  const entry = 'src/crabpad.js'
  verifyRun(await runBuilder(SOURCE, undefined, entry), defaultDirectory, entry)
})

const defaultDirectory = path.join(ROOT, 'target/bundles')
const relativeEvidence = path.join(path.relative(ROOT, testTempRoot(ROOT)), 'build-ui-target')
const absoluteTarget = path.join(testTempRoot(ROOT), 'build-ui-target', 'absolute target 中文')
const relativeTarget = path.join(relativeEvidence, 'relative target')
const cases = [
  { name: 'unset CARGO_TARGET_DIR preserves default repository bundles', target: undefined, directory: defaultDirectory },
  { name: 'empty CARGO_TARGET_DIR preserves default repository bundles', target: '', directory: defaultDirectory },
  { name: 'absolute CARGO_TARGET_DIR owns all five bundles and build-id', target: absoluteTarget, directory: path.join(absoluteTarget, 'bundles') },
  { name: 'relative CARGO_TARGET_DIR is ROOT-relative, never caller-cwd-relative', target: relativeTarget, directory: path.join(ROOT, relativeTarget, 'bundles') },
]
for (const scenario of cases) {
  test('build-ui target: ' + scenario.name, async t => {
    const trace = await runBuilder(SOURCE, scenario.target)
    t.diagnostic(JSON.stringify({ expected: scenario.directory, builds: trace.builds.map(build => ({ entry: build.entryPoints[0], outfile: build.outfile })), mkdirs: trace.mkdirs, writes: trace.writes.map(write => write.file), sourceSeals: trace.seals }))
    verifyRun(trace, scenario.directory)
  })
}

test('build-ui target: old-selector VM counterfactual is rejected by the same behavioral oracle', async t => {
  // The mutation is VM-only. Selecting a declaration is not the proof: the
  // resulting real builder must complete and its observed destinations must fail.
  const oldSelector = SOURCE.replace(/^const BUNDLE_DIR = .*$/m, "const BUNDLE_DIR = path.join(ROOT, 'target', 'bundles')")
  verifyRun(await runBuilder(oldSelector, undefined), defaultDirectory)
  for (const scenario of cases.slice(2)) {
    const trace = await runBuilder(oldSelector, scenario.target)
    let rejection
    assert.throws(() => verifyRun(trace, scenario.directory), error => {
      rejection = error
      return error.code === 'ERR_ASSERTION' && error.message.includes('all five outfiles follow the selected target')
    }, 'old selector must be rejected after a complete successful build chain')
    t.diagnostic('counterfactual rejection: ' + scenario.name + ' ' + rejection.code + ': ' + rejection.message)
  }
})
