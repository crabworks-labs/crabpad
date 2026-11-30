// Development oracle only; no browser code or dependencies enter the product.
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { pathToFileURL } = require('node:url')
const ROOT = path.resolve(__dirname, '../../../..')
const UI_ROOT = path.join(ROOT, 'ui')
const { NativeUiCompiler } = require('../../build/ui-build-plugins.cjs')
const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')

async function main({ outDir = path.join(TARGET, 'layoutref') } = {}) {
  outDir = path.resolve(outDir)
  const relative = path.relative(TARGET, outDir)
  if (!relative || relative.startsWith('..') || path.isAbsolute(relative)) {
    throw new Error('Layout oracle output must be a subdirectory of target')
  }
  fs.mkdirSync(outDir, { recursive: true })
  const js = path.join(outDir, 'index.js')
  const css = path.join(outDir, 'index.css')
  const html = path.join(outDir, 'index.html')
  const { createVueSfcPlugin } = new NativeUiCompiler(path.join(UI_ROOT, 'node_modules'))
  const esbuild = require(path.join(UI_ROOT, 'node_modules/esbuild'))
  const sourcePaths = [
    'ui/src/scaffold/LayoutFixture.vue', 'ui/src/styles.css',
    'packages/crabpad-sdk/crabpad/reference/webref/layout-cases.cjs', 'packages/crabpad-sdk/crabpad/reference/webref/entries/layout.js',
    'packages/crabpad-sdk/build/ui-build-plugins.cjs', 'packages/crabpad-sdk/crabpad/reference/build-layoutref.cjs',
  ]
  const sources = sourcePaths.map((p) => ({ path: p, sha256: sha(fs.readFileSync(path.join(ROOT, p))) }))
  const result = await esbuild.build({
    absWorkingDir: ROOT,
    entryPoints: [path.join(__dirname, 'webref/entries/layout.js')],
    outfile: js, bundle: true, format: 'iife', platform: 'browser',
    conditions: ['require', 'default'], mainFields: ['module', 'main'],
    define: {
      'process.env.NODE_ENV': '"production"', __VUE_OPTIONS_API__: 'true',
      __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false',
    },
    target: 'es2020', minify: true, metafile: true,
    nodePaths: [path.join(UI_ROOT, 'node_modules')],
    plugins: [createVueSfcPlugin({ browserStyles: true })], logLevel: 'silent',
  })
  const inputs = Object.keys(result.metafile.inputs).map((p) => p.replace(/\\/g, '/'))
  if (!inputs.some((p) => p.includes('@vue/runtime-dom/'))
    || inputs.some((p) => /(?:^|\/)(?:vue-native|cssr-native|host-shims)\.js$/.test(p))) {
    throw new Error('Layout oracle must use real browser DOM runtime')
  }
  if (!fs.existsSync(css)) throw new Error('Missing browser CSS output')
  const actualInputs = [...new Set(inputs.map((p) => p
    .replace(/^[^:]+:(?=[^/])/, '').split('?')[0]))]
    .filter((p) => fs.statSync(path.resolve(ROOT, p), { throwIfNoEntry: false })?.isFile())
    .map((p) => ({ path: p, sha256: sha(fs.readFileSync(path.resolve(ROOT, p))) }))
    .sort((a, b) => a.path < b.path ? -1 : a.path > b.path ? 1 : 0)
  for (const source of sources) {
    if (sha(fs.readFileSync(path.join(ROOT, source.path))) !== source.sha256) {
      throw new Error(`Browser source changed during build: ${source.path}`)
    }
  }
  const sourceEntries = new Map([...actualInputs, ...sources].map((s) => [s.path, s.sha256]))
  const sourceList = [...sourceEntries].sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)
    .map(([file, hash]) => ({ path: file, sha256: hash }))
  const jsBytes = fs.readFileSync(js), cssBytes = fs.readFileSync(css)
  const seal = {
    schemaVersion: 1,
    sourceHash: sources.find((s) => s.path.endsWith('LayoutFixture.vue')).sha256,
    browserSourceHash: sha(JSON.stringify(sourceList)),
    cssHash: sha(cssBytes), jsHash: sha(jsBytes), sources, inputs: actualInputs,
  }
  const runtimeSeal = {
    browserSourceHash: seal.browserSourceHash,
    browserJsHash: seal.jsHash, browserCssHash: seal.cssHash,
  }
  const integrity = (bytes) => 'sha256-' + createHash('sha256').update(bytes).digest('base64')
  fs.writeFileSync(html, `<!doctype html>
<meta charset="utf-8"><title>CSS layout oracle</title>
<link rel="stylesheet" href="./index.css?v=${seal.cssHash}" integrity="${integrity(cssBytes)}">
<script>
window.__layoutBuild=Object.freeze(${JSON.stringify(runtimeSeal)});
window.__layoutErrors=[];
window.addEventListener('error',e=>window.__layoutErrors.push(String(e.message||e.error||'Resource load failed')),true);
window.addEventListener('unhandledrejection',e=>window.__layoutErrors.push(String(e.reason)));
</script>
<div id="app"></div><script src="./index.js?v=${seal.jsHash}" integrity="${integrity(jsBytes)}"></script>
`)
  fs.writeFileSync(path.join(outDir, 'sources.json'), JSON.stringify(seal, null, 2) + '\n')
  return { html, css, js, url: pathToFileURL(html).href, seal }
}

module.exports = { main }
if (require.main === module) main().then((result) => {
  console.log(`layoutref: PASS source=${result.seal.sourceHash} output=${result.html}`)
}).catch((error) => { console.error(`layoutref: FAIL ${error.stack || error}`); process.exitCode = 1 })
