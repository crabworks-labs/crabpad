// Same-source empty-box CSS matrix. Browser is a development oracle only.
// Every manifest case/DPI/element/axis is mandatory; missing inputs are FAIL.
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { main: build } = require('./build-layoutref.cjs')
const { assertManifest, compareLayout } = require('./lib/layout-parity.cjs')
const manifest = require('./webref/layout-cases.cjs')
const ROOT = path.resolve(__dirname, '..')
const TARGET = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
const TMP = path.resolve(ROOT, '..', '..', '.tmp', 'te')
const sha = (bytes) => createHash('sha256').update(bytes).digest('hex')
const BROWSER_HASHES = ['browserSourceHash', 'browserJsHash', 'browserCssHash']

// Read actual collector envelopes only. Missing pairs stay absent for the matrix
// comparator to FAIL; importing never substitutes expected rectangles or DPRs.
function readBrowserResults(file) {
  let bytes, index
  try { bytes = fs.readFileSync(file) }
  catch (error) { throw new Error(`Browser results read failed: ${file}: ${error.message}`) }
  try { index = JSON.parse(bytes.toString('utf8')) }
  catch (error) { throw new Error(`Browser results JSON invalid: ${file}: ${error.message}`) }
  const object = (v) => v !== null && typeof v === 'object' && !Array.isArray(v)
  const runtimeErrors = (value, label) => {
    if (value.error || (value.errors !== undefined && (!Array.isArray(value.errors) || value.errors.length))) {
      throw new Error(`${label}: runtime error ${JSON.stringify(value.error || value.errors)}`)
    }
  }
  if (!object(index) || index.schemaVersion !== 1) throw new Error('Browser results: invalid schemaVersion')
  if (typeof index.runId !== 'string' || !index.runId.trim()) throw new Error('Browser results: invalid runId')
  if (typeof index.sourceHash !== 'string' || !/^[a-f0-9]{64}$/.test(index.sourceHash)) throw new Error('Browser results: invalid sourceHash')
  for (const key of BROWSER_HASHES) {
    if (typeof index[key] !== 'string' || !/^[a-f0-9]{64}$/.test(index[key])) throw new Error(`Browser results: invalid ${key}`)
  }
  runtimeErrors(index, 'Browser results')
  if (!Array.isArray(index.results)) throw new Error('Browser results: results must be an array')
  const cases = new Set(manifest.cases.map((c) => c.id))
  const seen = new Set()
  for (const result of index.results) {
    const label = `Browser result ${result?.caseId} dpi=${result?.dpi}`
    if (!object(result)) throw new Error(`${label}: missing envelope`)
    for (const [key, expected] of Object.entries({ schemaVersion: 1, runId: index.runId, sourceHash: index.sourceHash, ...Object.fromEntries(BROWSER_HASHES.map((key) => [key, index[key]])) })) {
      if (result[key] !== expected) throw new Error(`${label}: ${key} actual=${JSON.stringify(result[key])} expected=${JSON.stringify(expected)}`)
    }
    runtimeErrors(result, label)
    if (!cases.has(result.caseId)) throw new Error(`${label}: unexpected caseId`)
    if (!manifest.dpis.includes(result.dpi)) throw new Error(`${label}: invalid DPI; expected ${manifest.dpis.join('/')}`)
    const key = `${result.caseId}:${result.dpi}`
    if (seen.has(key)) throw new Error(`${label}: duplicate caseId/DPI`)
    seen.add(key)
    if (!object(result.viewport) || ![result.viewport.width, result.viewport.height].every((v) => Number.isFinite(v) && v > 0)) throw new Error(`${label}: invalid viewport`)
    if (!Array.isArray(result.rects)) throw new Error(`${label}: rects must be an array`)
  }
  return { ...index, fileHash: sha(bytes) }
}

async function main(argv = [], { log = console.log } = {}) {
  let outDir
  try {
    const options = {}
    for (let i = 0; i < argv.length; i += 2) {
      if (!['--exe', '--edge', '--out', '--browser-results'].includes(argv[i]) || !argv[i + 1]) throw new Error(`Invalid option ${argv[i]}`)
      options[argv[i]] = path.resolve(argv[i + 1])
    }
    const exe = options['--exe'] || path.join(TARGET, 'release/crabpad.exe')
    if (!fs.statSync(exe, { throwIfNoEntry: false })?.isFile()) throw new Error(`Native binary missing: ${exe}`)
    assertManifest(manifest)
    const browserResultsFile = options['--browser-results'] || process.env.CRABPAD_LAYOUT_BROWSER_RESULTS
    if (!browserResultsFile) throw new Error('Missing --browser-results: collect actual envelopes with official Browser Use; shell browser collection is disabled')
    const imported = readBrowserResults(path.resolve(browserResultsFile))
    const runId = imported.runId
    outDir = options['--out']
    if (!outDir) {
      const directory = path.join(TARGET, 'verify', 'layout')
      fs.mkdirSync(directory, { recursive: true })
      outDir = fs.mkdtempSync(path.join(directory, 'run-'))
    }
    const relative = path.relative(TARGET, outDir)
    if (!relative || relative.startsWith('..') || path.isAbsolute(relative)) throw new Error('Layout evidence must be below target')
    if (fs.existsSync(outDir) && fs.readdirSync(outDir).length) throw new Error(`Evidence directory is not empty: ${outDir}`)
    fs.mkdirSync(outDir, { recursive: true })
    fs.writeFileSync(path.join(outDir, 'run.claim'), runId, { flag: 'wx' })
    const reference = await build({ outDir: path.join(outDir, 'browser') })
    const sourceHash = reference.seal.sourceHash
    if (imported && imported.sourceHash !== sourceHash) throw new Error(`Browser results sourceHash: actual=${imported.sourceHash} expected=${sourceHash}`)
    const browserSeals = { browserSourceHash: reference.seal.browserSourceHash, browserJsHash: reference.seal.jsHash, browserCssHash: reference.seal.cssHash }
    if (imported) for (const [key, expected] of Object.entries(browserSeals)) {
      if (imported[key] !== expected) throw new Error(`Browser results ${key}: actual=${imported[key]} expected=${expected}`)
    }
    const authorStylesHash = sha(fs.readFileSync(path.join(ROOT, 'backend/crates/crabpad-runtime/src/vline/native-styles.tbl')))
    const nativeBundleHash = sha(fs.readFileSync(path.join(TARGET, 'bundles/ui-bundle.cjs')))
    const summary = {
      schemaVersion: 1, runId, sourceHash, authorStylesHash, nativeBundleHash,
      nativeExeHash: sha(fs.readFileSync(exe)),
      ...(imported ? { browserResultsHash: imported.fileHash, ...browserSeals } : {}),
      expectedPairs: manifest.cases.length * manifest.dpis.length,
      unsupported: manifest.unsupported, pairs: [], failures: [],
    }
    const env = { ...process.env, TEMP: TMP, TMP, CRABPAD_BUNDLE_DIR: path.join(TARGET, 'bundles') }
    fs.mkdirSync(env.TEMP, { recursive: true })
    const execute = (file, args, name) => {
      const result = spawnSync(file, args, { cwd: ROOT, env, encoding: 'utf8', timeout: 90000, maxBuffer: 32 * 1024 * 1024 })
      const stdout = result.stdout || '', stderr = result.stderr || ''
      fs.writeFileSync(path.join(outDir, `${name}.stdout.txt`), stdout)
      fs.writeFileSync(path.join(outDir, `${name}.stderr.txt`), stderr)
      if (result.error || result.status !== 0) throw new Error(`${name}: exit=${result.status} error=${result.error?.message || 'none'} stderr=${stderr.slice(-2000)}`)
      return stdout
    }
    for (const width of [...new Set(manifest.cases.map((c) => c.width))]) {
      const cases = manifest.cases.filter((c) => c.width === width)
      for (const dpi of manifest.dpis) {
        const browserResults = imported.results.filter((r) => r.dpi === dpi && cases.some((c) => c.id === r.caseId))
        for (const caseSpec of cases) {
          const name = `${caseSpec.id}-dpi${dpi}`
          try {
            const output = path.join(outDir, `native-${name}.json`)
            const stdout = execute(exe, [
              '--layout-json', output, '--layout-case', caseSpec.id,
              '--layout-width', String(caseSpec.width), '--layout-height', String(caseSpec.height),
              '--dpi', String(dpi), '--layout-run', runId, '--layout-source', sourceHash,
            ], `native-${name}`)
            if (!/^layout-json: PASS /m.test(stdout) || /layout-json: FAIL/m.test(stdout)) throw new Error('Missing or conflicting native verdict')
            const native = JSON.parse(fs.readFileSync(output, 'utf8'))
            const browser = browserResults.find((r) => r.caseId === caseSpec.id)
            if (browser) fs.writeFileSync(path.join(outDir, `browser-${name}.json`), JSON.stringify(browser, null, 2) + '\n')
            const verdict = compareLayout({ caseSpec, native, browser, runId, sourceHash, dpi, authorStylesHash, nativeBundleHash })
            summary.pairs.push({ caseId: caseSpec.id, dpi, ok: verdict.ok, checks: verdict.checks })
            summary.failures.push(...verdict.failures)
            log(`layout: ${verdict.ok ? 'PASS' : 'FAIL'} case=${caseSpec.id} dpi=${dpi} checks=${verdict.checks} failures=${verdict.failures.length}`)
          } catch (error) {
            summary.pairs.push({ caseId: caseSpec.id, dpi, ok: false, checks: 0 })
            summary.failures.push({ caseId: caseSpec.id, dpi, message: String(error.message || error) })
            log(`layout: FAIL case=${caseSpec.id} dpi=${dpi} ${error.message || error}`)
          }
        }
      }
    }
    const ok = summary.pairs.length === summary.expectedPairs && summary.failures.length === 0
    summary.ok = ok
    fs.writeFileSync(path.join(outDir, 'verdict.json'), JSON.stringify(summary, null, 2) + '\n')
    for (const failure of summary.failures) log(`layout: FAIL ${JSON.stringify(failure)}`)
    log(`layout: boundary=${manifest.unsupported.map((v) => v.id).join(',')} (not certified)`)
    log(`layout: verdict: ${ok ? 'PASS' : 'FAIL'} pairs=${summary.pairs.length}/${summary.expectedPairs} failures=${summary.failures.length} output=${outDir}`)
    return ok ? 0 : 1
  } catch (error) {
    log(`layout: FAIL ${error.stack || error}`)
    return 1
  }
}

module.exports = { main, readBrowserResults }
if (require.main === module) main(process.argv.slice(2)).then((code) => { process.exitCode = code })
