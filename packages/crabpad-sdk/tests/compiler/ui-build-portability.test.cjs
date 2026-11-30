const assert = require('node:assert/strict')
const test = require('node:test')
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const { spawnSync } = require('node:child_process')
const esbuild = require(path.join(__dirname, '../../../../ui/node_modules/esbuild'))
const plugins = require('../helpers/native-ui-compiler.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const DEFINE = {
  'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true',
  __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
}

function fixture(prefix) {
  return fs.mkdtempSync(path.join(testTempRoot(ROOT), prefix))
}

function copySource(from, to) {
  const stat = fs.lstatSync(from)
  assert.equal(stat.isSymbolicLink(), false, `author fixture must not retain source links: ${from}`)
  if (stat.isDirectory()) {
    fs.mkdirSync(to, { recursive: true })
    for (const name of fs.readdirSync(from)) copySource(path.join(from, name), path.join(to, name))
  } else {
    fs.mkdirSync(path.dirname(to), { recursive: true })
    fs.copyFileSync(from, to, fs.constants.COPYFILE_EXCL)
    assert.ok(fs.readFileSync(from).equals(fs.readFileSync(to)), `copied source bytes differ: ${from}`)
  }
}

function nativeHarness(component) {
  return `
import ${JSON.stringify(path.join(ROOT, 'packages/crabpad-sdk/vue-native/runtime/host-shims.js'))}
import { createRenderer } from 'vue'
import { createShell } from ${JSON.stringify(path.join(ROOT, 'packages/crabpad-sdk/vue-native/runtime/ops-core.js'))}
import Component from ${JSON.stringify(component)}
const shell = createShell()
const root = shell.makeRoot('body')
const app = createRenderer({ patchProp: shell.patchProp, ...shell.nodeOps }).createApp(Component)
app.config.errorHandler = shell.onError
app.config.warnHandler = shell.onWarn
app.mount(root)
const text = n => (n.nodeType === 3 ? n.__text : n.textContent || '') + (n.__children || []).map(text).join('')
export const rendered = text(root)
export const errors = shell.errs
app.unmount()
`
}

for (const mode of ['native', 'product-ts', 'browser']) {
  test(`template-only SFC compiles through ${mode} with its real render contract`, async (t) => {
    const dir = fixture(`template-only-${mode}-`)
    const component = path.join(dir, 'OnlyTemplate.vue')
    fs.writeFileSync(component, '<template><section class="template-only"><span>组件无需脚本</span></section></template><style>.template-only{padding:7px}</style>')
    const browser = mode === 'browser'
    const result = await esbuild.build({
      absWorkingDir: ROOT,
      stdin: { contents: browser ? `export { default as Component } from ${JSON.stringify(component)}` : nativeHarness(component), resolveDir: ROOT },
      outfile: path.join(dir, 'entry.cjs'), bundle: true, write: false, minify: true,
      format: 'cjs', platform: browser ? 'browser' : 'neutral', target: 'es2020',
      conditions: ['require', 'default'], mainFields: ['module', 'main'], define: DEFINE,
      alias: browser ? {} : { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
      nodePaths: [path.join(ROOT, 'ui/node_modules')], metafile: true,
      plugins: [
        ...(!browser ? [plugins.nativeVuePlugin] : []),
        ...(mode === 'product-ts' ? [plugins.templateTsPlugin] : []),
        plugins.createVueSfcPlugin({ browserStyles: browser }),
      ],
      logLevel: 'silent',
    })
    const js = result.outputFiles.find((f) => f.path.endsWith('.cjs'))
    assert.ok(js)
    const module = { exports: {} }
    vm.runInNewContext(js.text, { module, exports: module.exports }, { timeout: 10000 })
    if (browser) {
      assert.equal(typeof module.exports.Component.render, 'function')
      const css = result.outputFiles.find((f) => f.path.endsWith('.css'))
      assert.ok(css)
      assert.match(css.text, /padding:7px/)
    } else {
      assert.equal(module.exports.rendered, '组件无需脚本')
      assert.equal(module.exports.errors.error, '')
      assert.equal(module.exports.errors.warn, '')
      assert.equal(Object.keys(result.metafile.inputs).some((file) => file.includes('@vue/runtime-dom')), false)
      assert.equal(result.outputFiles.some((f) => f.path.endsWith('.css')), false)
    }
    t.diagnostic(`Real ${mode} SFC build; fixture=${dir}`)
  })
}

test('script setup still binds an imported template-only child', async () => {
  const dir = fixture('template-child-')
  fs.writeFileSync(path.join(dir, 'Child.vue'), '<template><b>child-content</b></template>')
  const component = path.join(dir, 'Parent.vue')
  fs.writeFileSync(component, '<script setup>import Child from "./Child.vue"; const label="parent-content"</script><template><div>{{ label }}<Child /></div></template>')
  const result = await esbuild.build({
    absWorkingDir: ROOT, stdin: { contents: nativeHarness(component), resolveDir: ROOT },
    outfile: path.join(dir, 'entry.cjs'), bundle: true, write: false, minify: true,
    format: 'cjs', platform: 'neutral', conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: DEFINE, alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE },
    nodePaths: [path.join(ROOT, 'ui/node_modules')],
    plugins: [plugins.nativeVuePlugin, plugins.createVueSfcPlugin()], logLevel: 'silent',
  })
  const module = { exports: {} }
  vm.runInNewContext(result.outputFiles[0].text, { module, exports: module.exports }, { timeout: 10000 })
  assert.equal(module.exports.rendered, 'parent-contentchild-content')
  assert.equal(module.exports.errors.error, '')
  assert.equal(module.exports.errors.warn, '')
})

// The child process still runs real esbuild. The guard rejects application/build
// input from the original checkout; only installed packages are deliberately shared.
const RELOCATION_GUARD = String.raw`
const fs = require('node:fs')
const path = require('node:path')
const Module = require('node:module')
const root = path.resolve(process.env.CRABPAD_PORTABILITY_ROOT)
const sourceRoot = path.resolve(process.env.CRABPAD_PORTABILITY_SOURCE)
const originalLoad = Module._load
const inside = (file, base) => {
  const rel = path.relative(base, file)
  return rel === '' || (!rel.startsWith('..' + path.sep) && rel !== '..' && !path.isAbsolute(rel))
}
let loaded = false
function inputFile(input, cwd) {
  const unwrapped = input.replace(/^vue-(?:script|template|style):/, '').split('?')[0]
  if (unwrapped === '<stdin>') return null
  return path.resolve(cwd, unwrapped)
}
Module._load = function(request, parent, isMain) {
  if (path.isAbsolute(request) && parent && inside(parent.filename, root) && !inside(request, root)) {
    throw new Error('Build dependency escaped relocated tree: ' + request)
  }
  const result = originalLoad.call(this, request, parent, isMain)
  if (String(request).replace(/\\/g, '/').endsWith('/node_modules/esbuild')) {
    loaded = true
    return new Proxy(result, { get(target, key) {
      if (key !== 'build') return target[key]
      return async (options) => {
        const output = await target.build(options)
        if (!output.metafile) throw new Error('Actual esbuild metafile required')
        const cwd = options.absWorkingDir || process.cwd()
        for (const input of Object.keys(output.metafile.inputs)) {
          const file = inputFile(input, cwd)
          if (!file || inside(file, root) || inside(file, path.join(sourceRoot, 'ui/node_modules'))) continue
          throw new Error('Author source escaped relocated tree: ' + input)
        }
        const record = { entry: options.entryPoints, inputs: Object.keys(output.metafile.inputs).length }
        fs.appendFileSync(process.env.CRABPAD_PORTABILITY_LOG, JSON.stringify(record) + '\n')
        return output
      }
    } })
  }
  return result
}
process.on('exit', () => { if (!loaded && process.exitCode === undefined) process.exitCode = 2 })
`

test('relocated build uses copied author sources and writes all five bundles from a foreign cwd', (t) => {
  const dir = fixture('scaffold relocation 中文-')
  const root = path.join(dir, 'copied project')
  fs.mkdirSync(root)
  const copied = [
    'packages/crabpad-sdk', 'crabpad.config.cjs', 'ui/src', 'ui/native',
    'ui/package.json', 'ui/tsconfig.json', 'crabpad.js',
  ]
  for (const relative of copied) copySource(path.join(ROOT, relative), path.join(root, relative))
  const deps = path.join(root, 'ui/node_modules')
  const guard = path.join(dir, 'guard.cjs')
  const log = path.join(dir, 'actual-inputs.jsonl')
  fs.writeFileSync(guard, RELOCATION_GUARD)
  const marker = 'relocated-author-marker-verified'
  const app = path.join(root, 'ui/src/scaffold/App.vue')
  fs.writeFileSync(app, fs.readFileSync(app, 'utf8').replace('Component scaffold', marker))
  // A caller's absolute build target belongs to the caller, not to this copy.
  const env = { ...process.env, CARGO_TARGET_DIR: path.join(root, 'target'),
    CRABPAD_PORTABILITY_ROOT: root, CRABPAD_PORTABILITY_SOURCE: ROOT, CRABPAD_PORTABILITY_LOG: log }
  try {
    fs.symlinkSync(path.join(ROOT, 'ui/node_modules'), deps, process.platform === 'win32' ? 'junction' : 'dir')
    const loaded = spawnSync(process.execPath, ['-e', 'const {NativeUiCompiler}=require(process.argv[1]);const p=new NativeUiCompiler(process.argv[2]);process.stdout.write(JSON.stringify({vue:p.NATIVE_VUE,naive:p.NAIVE_ES_DIR}))', path.join(root, 'packages/crabpad-sdk/build/ui-build-plugins.cjs'), deps], {
      cwd: dir, env, encoding: 'utf8', timeout: 30000,
    })
    assert.equal(loaded.status, 0, loaded.stderr)
    const roots = JSON.parse(loaded.stdout)
    assert.equal(roots.vue, path.join(root, 'packages/crabpad-sdk/vue-native/vue-native.js'))
    assert.equal(roots.naive, path.join(deps, 'naive-ui/es'), 'dependency root must follow the copied script, not the original checkout')
    for (const file of ['packages/crabpad-sdk/crabpad/build/build-ui.cjs', 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs', 'packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs']) {
      const result = spawnSync(process.execPath, ['--require', guard, path.join(root, file)], {
        cwd: dir, env, encoding: 'utf8', timeout: 180000, maxBuffer: 32 * 1024 * 1024,
      })
      fs.writeFileSync(path.join(dir, path.basename(file) + '.log'), (result.stdout || '') + (result.stderr || ''))
      assert.ifError(result.error)
      assert.equal(result.status, 0, `${file}: ${result.stdout || ''}${result.stderr || ''}`)
    }
    const names = ['app-bundle.cjs', 'app-full-bundle.cjs', 'chrome-bundle.cjs', 'ui-bundle.cjs', 'vue-bundle.cjs']
    const bundles = path.join(root, 'target/bundles')
    assert.deepEqual(fs.readdirSync(bundles).filter((name) => name.endsWith('.cjs')).sort(), names)
    const ui = fs.readFileSync(path.join(bundles, 'ui-bundle.cjs'), 'utf8')
    assert.ok(ui.includes(marker), 'edited copied author component must enter the actual bundle')
    assert.equal(fs.readFileSync(path.join(ROOT, 'ui/src/scaffold/App.vue'), 'utf8').includes(marker), false)
    const records = fs.readFileSync(log, 'utf8').trim().split('\n').map(JSON.parse)
    assert.equal(records.length, 11, 'five native + five webref + one layout build, all guarded real esbuild calls')
    assert.ok(records.every((record) => record.inputs > 0))

    // Prove the provenance gate can fail: poison only this copied entry so a
    // successful esbuild would silently import the original author's page.
    const entry = path.join(root, 'ui/native/entries/ui.js')
    const entrySource = fs.readFileSync(entry, 'utf8')
    assert.ok(entrySource.includes("'../../src/scaffold/App.vue'"))
    fs.writeFileSync(entry, entrySource.replace(
      "'../../src/scaffold/App.vue'",
      JSON.stringify(path.join(ROOT, 'ui/src/scaffold/App.vue').replace(/\\/g, '/')),
    ))
    try {
      const rejected = spawnSync(process.execPath, ['--require', guard, path.join(root, 'packages/crabpad-sdk/crabpad/build/build-ui.cjs')], {
        cwd: dir, env, encoding: 'utf8', timeout: 180000, maxBuffer: 32 * 1024 * 1024,
      })
      const output = (rejected.stdout || '') + (rejected.stderr || '')
      fs.writeFileSync(path.join(dir, 'outside-author-rejected.log'), output)
      assert.ifError(rejected.error)
      assert.notEqual(rejected.status, 0, 'reintroducing an original-source import must fail')
      assert.match(output, /Author source escaped relocated tree:/)
    } finally {
      fs.writeFileSync(entry, entrySource)
    }
    t.diagnostic(`Relocated sources PASS; installed node_modules reused via junction only; builds=${records.length}; original-source red probe rejected; evidence=${dir}`)
  } finally {
    // Never recursively remove a dependency junction: it points at the real packages.
    if (fs.lstatSync(deps, { throwIfNoEntry: false })) {
      if (process.platform === 'win32') fs.rmdirSync(deps)
      else fs.unlinkSync(deps)
    }
  }
})
