'use strict'
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { captureCargo, writeDistribution, readDistribution } = require('../../licenses/license-materials.cjs')
const { BUNDLES } = require('../../licenses/bundle-license-inputs.cjs')
const { testTempRoot } = require('../helpers/project-temp.cjs')
const root = require('../helpers/repository-root.cjs')
const digest = bytes => createHash('sha256').update(bytes).digest('hex')

test('product inventory records owner approval for this runtime and rejects stripped or rewritten evidence', t => {
  const base = fs.mkdtempSync(path.join(testTempRoot(root), 'owner-approval-'))
  t.after(() => fs.rmSync(base, { recursive: true, force: true }))
  const source = path.join(base, 'product'), cargoDirectory = path.join(base, 'cargo')
  fs.mkdirSync(source)
  const runtime = path.join(source, 'crabpad.exe')
  const runtimeBytes = Buffer.from('MZ fixture')
  fs.writeFileSync(runtime, runtimeBytes)
  const manifest = path.join(root, 'backend/Cargo.toml'), license = path.join(root, 'backend/LICENSE')
  const text = fs.readFileSync(license)
  const registrySource = 'registry+https://example.invalid/cargo'
  const archive = path.join(base, 'registry-fixture.crate'), lockDocument = path.join(base, 'Cargo.lock')
  const archiveRoot = path.join(base, 'registry-fixture-0.0.0')
  fs.mkdirSync(archiveRoot)
  fs.copyFileSync(manifest, path.join(archiveRoot, 'Cargo.toml'))
  fs.copyFileSync(license, path.join(archiveRoot, 'LICENSE'))
  const packed = require('node:child_process').spawnSync(process.platform === 'win32' ? 'tar.exe' : 'tar',
    ['-czf', path.basename(archive), path.basename(archiveRoot)], { cwd: base })
  assert.equal(packed.status, 0, packed.stderr?.toString())
  const checksum = digest(fs.readFileSync(archive))
  fs.writeFileSync(lockDocument, `version = 4\n\n[[package]]\nname = "registry-fixture"\nversion = "0.0.0"\nsource = "${registrySource}"\nchecksum = "${checksum}"\n`)
  const approval = path.join(root, 'assets/licenses/crabpad-distribution-approval.json')
  const licenseFiles = [{ path: license, bytes: text.length, sha256: digest(text) }]
  const registryLicenseFiles = [{ path: path.join(archiveRoot, 'LICENSE'), bytes: text.length, sha256: digest(text) }]
  captureCargo({ packages: [{ name: 'crabpad', version: '0.0.0', license: 'Apache-2.0', manifest, licenseFiles },
    { name: 'registry-fixture', version: '0.0.0', license: 'Apache-2.0 OR MIT', manifest: path.join(archiveRoot, 'Cargo.toml'), licenseFiles: registryLicenseFiles, source: registrySource,
      sourceEvidence: { lockDocument, lockDocumentSha256: digest(fs.readFileSync(lockDocument)), archive, checksum } }],
    runtime, directory: cargoDirectory })
  const buildId = 'approval-fixture'
  const assetLicenseIndex = path.join(base, 'asset-sources.json')
  const weights = Buffer.from('fixture weights'), licenseText = Buffer.from('fixture original')
  fs.mkdirSync(path.join(source, 'asr'))
  fs.writeFileSync(path.join(source, 'asr/test.model'), weights)
  fs.writeFileSync(path.join(base, 'test-license.txt'), licenseText)
  fs.writeFileSync(assetLicenseIndex, JSON.stringify({ schemaVersion: 1, groups: [{ id: 'fixture-model', license: 'MIT', evidence: 'fixture only',
    files: [{ path: 'asr/test.model', size: weights.length, sha256: digest(weights) }], materials: [{ path: 'test-license.txt',
      size: licenseText.length, sha256: digest(licenseText), origin: 'original', source: 'https://example.invalid/license' }] }] }))
  const bundleSha256 = Object.fromEntries(BUNDLES.map(name => {
    fs.writeFileSync(path.join(source, name), name)
    return [name, digest(name)]
  }))
  const bundleMetadata = { buildId, bundleSha256, inputs: { 'crabpad.js': {} } }
  const input = { source, buildId, runtime, cargoDirectory, javascript: [], assetLicenseIndex, bundleMetadata }
  assert.throws(() => writeDistribution(input), /owner approval/i)
  const wrong = path.join(base, 'wrong.json')
  fs.writeFileSync(wrong, JSON.stringify({ ...JSON.parse(fs.readFileSync(approval)), license: 'MIT' }))
  assert.throws(() => writeDistribution({ ...input, approval: wrong }), /owner approval/i)
  fs.writeFileSync(wrong, JSON.stringify({ ...JSON.parse(fs.readFileSync(approval)), statement: '替换后的批准原话' }))
  assert.throws(() => writeDistribution({ ...input, approval: wrong }), /owner approval/i)
  assert.throws(() => writeDistribution({ ...input, approval, assetLicenseIndex: undefined }), /asset.*evidence is required/i)
  fs.writeFileSync(path.join(base, 'test-license.txt'), Buffer.alloc(licenseText.length, 1))
  assert.throws(() => writeDistribution({ ...input, approval }), /test-license.txt.*SHA-256 mismatch/i)
  fs.writeFileSync(path.join(base, 'test-license.txt'), licenseText)
  const unregistered = path.join(source, 'asr/new.onnx')
  fs.writeFileSync(unregistered, 'new model')
  assert.throws(() => writeDistribution({ ...input, approval }), /Unregistered redistribution asset: asr\/new.onnx/)
  fs.unlinkSync(unregistered)
  const value = writeDistribution({ ...input, approval })
  assert.ok(readDistribution(source, runtimeBytes, buildId).has('third-party/asset-license-sources.json'))
  fs.writeFileSync(path.join(source, 'asr/test.model'), Buffer.alloc(weights.length, 1))
  assert.throws(() => readDistribution(source, runtimeBytes, buildId), /asr\/test.model.*SHA-256 mismatch/i)
  fs.writeFileSync(path.join(source, 'asr/test.model'), weights)
  fs.writeFileSync(path.join(source, BUNDLES[0]), 'different')
  assert.throws(() => readDistribution(source, runtimeBytes, buildId), /esbuild evidence mismatch: app-bundle.cjs/i)
  fs.writeFileSync(path.join(source, BUNDLES[0]), BUNDLES[0])
  assert.equal(value.ownerApproval.rightsHolder, 'swords')
  assert.equal(value.ownerApproval.license, 'Apache-2.0')
  assert.equal(value.ownerApproval.buildId, buildId)
  assert.equal(value.ownerApproval.runtimeSha256, digest(runtimeBytes))
  assert.equal(value.licensesComplete, false)
  assert.ok(!value.caveats.some(line => line.includes('rights-holder decision')))
  const file = path.join(source, 'third-party/inventory.json')
  const registry = value.packages.find(pkg => pkg.name === 'registry-fixture')
  assert.equal(registry.sourceEvidence.checksum, checksum)
  assert.equal(registry.sourceEvidence.observedArchiveSha256, checksum)
  const editedChecksum = '1'.repeat(64)
  const packages = value.packages.map(pkg => pkg === registry ? { ...registry, sourceEvidence: { ...registry.sourceEvidence,
    checksum: editedChecksum, observedArchiveSha256: editedChecksum } } : pkg)
  fs.writeFileSync(file, JSON.stringify({ ...value, packages }))
  assert.throws(() => readDistribution(source, runtimeBytes, buildId), /portable registry checksum/i)
  for (const ownerApproval of [undefined, { ...value.ownerApproval, buildId: 'different' }, { ...value.ownerApproval, rightsHolder: 'other' }]) {
    fs.writeFileSync(file, JSON.stringify({ ...value, ownerApproval }))
    assert.throws(() => readDistribution(source, runtimeBytes, buildId), /owner approval/i)
  }
})
