// Preparation only; no desktop input, GUI launch, download or release approval.
// Both pages use the caller-provided baseline SFC. Live comparison remains a distinct gate.
// The historical baseline was cleared in the 2026-11-19 docs cleanup;
// pass an explicit baseline snapshot directory via argument or CRABPAD_BASELINE.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { createScaffold } = require('../create-scaffold.cjs')
const { jsPackages } = require('../audit-scaffold-licenses.cjs')
const { writeDistribution } = require('../lib/license-materials.cjs')
const { packageStandalone } = require('../lib/scaffold-package.cjs')
const root = path.resolve(__dirname, '../..')
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')

function directoryBytes(directory) {
  let total = 0
  const walk = current => {
    for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
      const item = path.join(current, entry.name)
      if (entry.isDirectory()) walk(item)
      else if (entry.isFile()) total += fs.statSync(item).size
    }
  }
  walk(directory)
  return total
}

async function prepare({ baseline } = {}) {
  const requested = baseline || process.env.CRABPAD_BASELINE
  if (!requested || !String(requested).trim()) {
    throw new Error('same-page preparation: baseline snapshot directory is required — '
      + 'pass { baseline } or set CRABPAD_BASELINE (must contain ui/src/scaffold/App.vue). '
      + 'The historical baseline was cleared on 2026-11-19.')
  }
  const baselineDir = path.resolve(String(requested).trim())
  const source = path.join(baselineDir, 'ui/src/scaffold/App.vue')
  if (!fs.existsSync(source)) {
    throw new Error(`same-page preparation: baseline snapshot is missing ui/src/scaffold/App.vue: ${baselineDir}`)
  }
  const sourceBytes = fs.readFileSync(source)
  const parent = fs.mkdtempSync(path.join(root, 'target/tmp/same-page-comparison-'))
  const project = path.join(parent, 'same author page')
  createScaffold(project)
  const author = path.join(project, 'src/App.vue')
  fs.writeFileSync(author, sourceBytes)
  const configFile = path.join(project, 'native.config.json')
  const config = JSON.parse(fs.readFileSync(configFile))
  config.title = 'Native same-page comparison'
  config.width = 1000
  config.height = 700
  fs.writeFileSync(configFile, JSON.stringify(config, null, 2) + '\n')
  const beforeModules = process.env.CRABPAD_NODE_MODULES
  process.env.CRABPAD_NODE_MODULES = path.join(root, 'ui/node_modules')
  try {
    const cli = require(path.join(project, 'native/cli.cjs'))
    const generation = await cli.build(true)
    const sourceMeta = path.join(generation, 'metafile.json')
    const javascript = jsPackages(sourceMeta)
    const production = await cli.build(false)
    writeDistribution({ source: production, buildId: path.basename(production), runtime: path.join(project, 'native/crabpad-native.exe'),
      cargoDirectory: path.join(project, 'native/cargo-licenses'), javascript: jsPackages(path.join(production, 'metafile.json')) })
    const candidate = packageStandalone({ projectRoot: project, source: production, runtime: path.join(project, 'native/crabpad-native.exe') })
    const nativePng = path.join(parent, 'standalone.png')
    const run = spawnSync(path.join(candidate.directory, 'crabpad-native.exe'), ['--root', candidate.directory, '--shot', nativePng], {
      cwd: parent, encoding: 'utf8', timeout: 120000, windowsHide: true,
    })
    fs.writeFileSync(path.join(parent, 'native-shot.log'), `${run.stdout || ''}${run.stderr || ''}`, { flag: 'wx' })
    if (run.error || run.status !== 0) throw new Error(run.error?.message || run.stderr || run.stdout)
    if (!fs.readFileSync(author).equals(sourceBytes)) throw new Error('Baseline author source changed during preparation')
    const prior = path.join(baselineDir, 'target/dist-scaffold-strict-20261108/crabpad-scaffold')
    const inventory = JSON.parse(fs.readFileSync(path.join(production, 'third-party/inventory.json')))
    const priorExists = fs.existsSync(prior)
    const report = { schemaVersion: 1, status: 'PREPARED_NOT_LIVE_COMPARISON', project, generation, production,
      sourceSha256: digest(sourceBytes), identicalAuthor: true, image: nativePng,
      baseline: { directory: prior, exe: path.join(prior, 'crabpad.exe'), args: ['--vline-ui', 'scaffold'],
        physicalWindow: [1000, 700], payloadBytes: priorExists ? directoryBytes(prior) : null },
      candidate: { directory: candidate.directory, exe: path.join(candidate.directory, 'crabpad-native.exe'),
        args: ['--root', candidate.directory], payloadBytes: candidate.payloadBytes },
      npm: javascript.length, cargo: inventory.packages.filter(pkg => pkg.ecosystem === 'cargo').length,
      missing: inventory.missing, caveats: [
        'The baseline live window requests physical 1000x700; the starter requests logical 1000x700. Actual DPI must be recorded before live comparison.',
        'Both use exactly the same author SFC. Screenshot availability and same viewport do not certify live pixel parity.',
        'Directory bytes include original license materials. CANDIDATE_ONLY remains mandatory.',
        ...(priorExists ? [] : ['Baseline prior package directory is absent; payloadBytes is null — supply a snapshot that contains target/dist-scaffold-strict-20261108/crabpad-scaffold for a size leaf.']),
      ] }
    fs.writeFileSync(path.join(parent, 'comparison.json'), JSON.stringify(report, null, 2) + '\n', { flag: 'wx' })
    console.log(`same-page preparation: ${parent}`)
    return report
  } finally {
    if (beforeModules === undefined) delete process.env.CRABPAD_NODE_MODULES
    else process.env.CRABPAD_NODE_MODULES = beforeModules
  }
}
module.exports = { prepare }
if (require.main === module) {
  prepare({ baseline: process.argv[2] }).catch(error => { console.error(`same-page preparation: FAIL ${error.stack || error}`); process.exitCode = 1 })
}
