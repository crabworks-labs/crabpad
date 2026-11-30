'use strict'
// Declared-data fixtures execute the real collector/proof bodies with only process
// launches replaced. They never run extraction, Cargo or companion promotion.
const fs = require('node:fs')
const path = require('node:path')
const vm = require('node:vm')
const crypto = require('node:crypto')
const { parseCaptureJSON } = require('../../../crabpad/tools/materials/capture-generated-components.cjs')
const { testTempRoot } = require('../../helpers/project-temp.cjs')

const REPO = require('../../helpers/repository-root.cjs')
const TABLE = 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl'
const identity = bytes => ({ bytes: bytes.length, sha256: crypto.createHash('sha256').update(bytes).digest('hex') })
const encoded = value => Buffer.from(JSON.stringify(value, null, 2) + '\n')
function put(file, bytes) {
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, bytes, { flag: 'wx' })
}
function actualModule(name, root, bindings, processOverrides = {}) {
  const module = { exports: {} }
  const lookup = name => Object.hasOwn(bindings, name) ? bindings[name] : require(name)
  vm.runInNewContext(fs.readFileSync(path.join(REPO, 'packages/crabpad-sdk/crabpad/tools/materials', name), 'utf8'), {
    require: lookup, module, exports: module.exports, Buffer,
    __dirname: path.join(root, 'packages/crabpad-sdk/crabpad/tools/materials'),
    process: { env: {}, execPath: path.join(root, 'fixture-node.exe'), ...processOverrides },
  }, { filename: name })
  return module.exports
}
function create(t, { externalTarget = false } = {}) {
  const directory = fs.mkdtempSync(path.join(testTempRoot(REPO), 'generated-checkpoint-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const root = path.join(directory, 'repo')
  const target = externalTarget ? path.join(directory, 'selected-target') : path.join(root, 'target')
  fs.mkdirSync(target, { recursive: true })
  const modules = Array.from({ length: 14 }, (_, index) => 'inputs/module-' + String(index).padStart(2, '0') + '.cjs')
  for (const file of modules) put(path.join(root, file), Buffer.from('// fixture returned source ' + file + '\n'))
  put(path.join(root, 'Cargo.toml'), '[workspace]\n')
  put(path.join(root, 'inputs/pinned.txt'), 'fixture non-module input\n')
  const tableBytes = Buffer.from('fixture declared component table\n')
  put(path.join(root, TABLE), tableBytes)
  put(path.join(root, 'fixture-node.exe'), 'fixture executable bytes, not an executable\n')
  put(path.join(target, 'release/crabpad-tools.exe'), 'fixture compiler bytes, not a compiler\n')
  const references = ['Cargo.toml', 'inputs/pinned.txt', TABLE]
  const captureInputPaths = () => ({ references: [...references], modules: [...modules] })
  const processOverrides = { env: { CARGO_TARGET_DIR: target } }
  const proof = actualModule('check-generated-modules.cjs', root, { './capture-generated-components.cjs': { captureInputPaths, parseCaptureJSON } }, processOverrides)
  const trace = () => ({ schemaVersion: 1,
    mechanism: 'node:module.registerHooks synchronous load around nextLoad',
    node: 'fixture-version', execPath: path.join(root, 'fixture-node.exe'), repo: root,
    exitCode: 0, closedNormally: true, attempted: modules.length + 1, eventCount: modules.length + 1,
    dropped: 0, maxEvents: 65536,
    events: [...modules.map(file => ({ url: require('node:url').pathToFileURL(path.join(root, file)).href,
      path: path.join(root, file), format: 'commonjs',
      sourceBytes: identity(fs.readFileSync(path.join(root, file))).bytes,
      sourceSha256: identity(fs.readFileSync(path.join(root, file))).sha256, fileSourceCovered: true })),
    { url: 'node:fs', path: null, format: 'builtin', sourceBytes: null, sourceSha256: null, fileSourceCovered: true }],
    coverage: { moduleLoadsOnly: true, fsObservers: false, sourceReturnedByNextLoad: true,
      bootstrapInputsExcluded: ['fixture bootstrap'], OSAndNonmoduleReads: 'unverified', ambientCargoConfig: 'unverified' },
  })
  const checkpoint = name => {
    const file = path.join(target, name)
    fs.mkdirSync(file)
    const bytes = encoded(trace())
    for (const label of ['a', 'b']) put(path.join(file, 'run-' + label, 'module-loads-v2.json'), bytes)
    return file
  }
  const calls = []
  function collector(settings = {}) {
    const sourceTrace = trace()
    const launch = (exe, args, options) => {
      const required = args[0] === '--require'
      calls.push({ exe, args, options, kind: required ? 'generator' : 'proof' })
      if (!required) {
        const group = Number(args.at(-1))
        if (settings.proofFailure === group) return { status: 1, stdout: 'fixture false PASS stdout\n', stderr: 'fixture proof failure\n' }
        try {
          const result = proof.proveModuleGroup(args[2], group)
          if (settings.proofMutation) {
            const value = JSON.parse(fs.readFileSync(result.output, 'utf8'))
            settings.proofMutation(value, group)
            fs.writeFileSync(result.output, encoded(value))
          }
          if (settings.finalSourceDrift === group) fs.appendFileSync(path.join(root, 'inputs/pinned.txt'), 'changed after proofs\n')
          return { status: 0, signal: settings.proofSignal === group ? 'SIGTERM' : null,
            stdout: JSON.stringify(result) + '\n', stderr: '' }
        } catch (error) { return { status: 1, stdout: '', stderr: error.message + '\n' } }
      }
      const out = args[args.indexOf('--out-root') + 1]
      const label = path.basename(out).slice(-1)
      const observed = structuredClone(sourceTrace)
      if (settings.traceMutation) settings.traceMutation(observed, label)
      if (!settings.missingTrace) put(options.env.CRABPAD_LOAD_V2_SINK, encoded(observed))
      if (!settings.missingArtifact) put(path.join(out, 'crates/crabpad-runtime/src/vline/native-naive.tbl'),
        settings.tableMismatch ? Buffer.concat([tableBytes, Buffer.from('changed')]) : tableBytes)
      if (!settings.missingDiagnostic) put(path.join(out, 'target/native-naive.json'), encoded({ fixture: 'declared-data only' }))
      if (settings.sourceDrift) fs.appendFileSync(path.join(root, 'inputs/pinned.txt'), 'changed after generator\n')
      if (settings.moduleDrift) fs.appendFileSync(path.join(root, modules[0]), 'changed after returned-source observation\n')
      if (settings.compilerDrift) fs.appendFileSync(args.at(-1), 'changed compiler\n')
      return { status: settings.generatorFailure ? 7 : 0, signal: settings.signal || null,
        error: settings.launchError ? new Error('fixture generator launch error') : null,
        stdout: Buffer.from('fixture generation only\n'), stderr: Buffer.from('') }
    }
    return actualModule('collect-generated-components.cjs', root, {
      './check-generated-modules.cjs': proof, './capture-generated-components.cjs': { captureInputPaths, parseCaptureJSON },
      'node:child_process': { spawnSync: launch },
    }, processOverrides)
  }
  return { directory, root, target, modules, tableBytes, trace, proof, checkpoint, collector, calls,
    captureInputPaths, table: path.join(root, TABLE) }
}
module.exports = { REPO, identity, encoded, put, actualModule, create }
