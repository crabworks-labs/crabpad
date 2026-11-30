const { testTempRoot } = require('../helpers/project-temp.cjs')
const test=require('node:test')
const assert=require('node:assert/strict')
const fs=require('node:fs')
const path=require('node:path')
const {jsPackages}=require('../../licenses/audit-scaffold-licenses.cjs')
const root=path.resolve(__dirname,'../../../..')
const index = path.join(root, 'assets/licenses/sources.json')

test('license inventory preserves scoped package identity, exact versions and SPDX OR/AND expressions',t=>{
  const out=fs.mkdtempSync(path.join(testTempRoot(root), 'license-inventory-'))
  const directory=path.join(out,'node_modules/@fixture/library')
  fs.mkdirSync(directory,{recursive:true})
  fs.writeFileSync(path.join(directory,'package.json'),JSON.stringify({name:'@fixture/library',version:'1.2.3',license:'(MIT OR Apache-2.0) AND BSD-3-Clause'}))
  fs.writeFileSync(path.join(directory,'LICENSE'),'TEST-ONLY license text; not a grant for any actual package.\n')
  const metafile=path.join(out,'metafile.json')
  fs.writeFileSync(metafile,JSON.stringify({absWorkingDir:out,inputs:{'node_modules/@fixture/library/index.js':{},'node_modules/@fixture/library/other.js':{}}}))
  const packages=jsPackages(metafile)
  assert.equal(packages.length,1)
  assert.equal(packages[0].name,'@fixture/library')
  assert.equal(packages[0].version,'1.2.3')
  assert.equal(packages[0].license,'(MIT OR Apache-2.0) AND BSD-3-Clause')
  assert.equal(packages[0].licenseFiles.length,1)
  assert.match(packages[0].licenseFiles[0].sha256,/^[a-f0-9]{64}$/)
  fs.unlinkSync(path.join(directory,'LICENSE'))
  assert.deepEqual(jsPackages(metafile)[0].licenseFiles,[],'a declared license string cannot substitute for its full text')
  fs.unlinkSync(path.join(directory,'package.json'))
  assert.throws(()=>jsPackages(metafile),/ENOENT/,'missing exact package input cannot become a partial green inventory')
  t.diagnostic(`License inventory contract evidence=${out}`)
})

test('actual JavaScript input inventory consumes only exact pinned supplemental original licenses', t => {
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'license-inventory-pinned-'))
  const metafile = path.join(parent, 'metafile.json')
  fs.writeFileSync(metafile, JSON.stringify({ absWorkingDir: root, inputs: {
    'ui/node_modules/css-render/esm/index.js': {},
    'ui/node_modules/@css-render/plugin-bem/esm/index.js': {},
  } }))
  const packages = jsPackages(metafile, { index, lockfile: path.join(root, 'ui/package-lock.json') })
  assert.equal(packages.length, 2)
  for (const pkg of packages) {
    assert.equal(pkg.version, '0.15.14')
    assert.equal(pkg.license, 'MIT')
    assert.equal(pkg.licenseFiles.length, 1, `${pkg.name}: missing pinned complete original`)
    assert.equal(pkg.licenseFiles[0].sourceRevision, '9345145da71707d1d05a99c1d3a6e89315ac0574')
    assert.equal(pkg.licenseFiles[0].provenance, 'exact-version supplemental original')
  }
  t.diagnostic(`Pinned license inventory evidence=${parent}`)
})

test('author npm inventory validates its own installed package lock instead of borrowing the repository lock', t => {
  const parent = fs.mkdtempSync(path.join(testTempRoot(root), 'license-inventory-author-'))
  const directory = path.join(parent, 'node_modules/css-render')
  fs.mkdirSync(path.dirname(directory), { recursive: true })
  fs.cpSync(path.join(root, 'ui/node_modules/css-render'), directory, { recursive: true, errorOnExist: true, force: false })
  const metafile = path.join(parent, 'metafile.json')
  fs.writeFileSync(metafile, JSON.stringify({ absWorkingDir: parent, inputs: { 'node_modules/css-render/esm/index.js': {} } }))
  const lockfile = path.join(parent, 'package-lock.json')
  const lock = JSON.parse(fs.readFileSync(path.join(root, 'ui/package-lock.json')))
  fs.writeFileSync(lockfile, JSON.stringify({ lockfileVersion: 3, packages: { 'node_modules/css-render': lock.packages['node_modules/css-render'] } }))
  assert.equal(jsPackages(metafile, { index, lockfile })[0].licenseFiles.length, 1)
  lock.packages['node_modules/css-render'].integrity = 'sha512-different'
  fs.writeFileSync(lockfile, JSON.stringify(lock))
  assert.throws(() => jsPackages(metafile, { index, lockfile }), /integrity|revision/)
})

test('actual npm selected identity is independent of unrelated lock entries and retains consumed-input paths', t => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'license-inventory-selected-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const installed = path.join(directory, 'node_modules/@fixture/selected')
  fs.mkdirSync(installed, { recursive: true })
  const manifest = Buffer.from(JSON.stringify({ name: '@fixture/selected', version: '1.2.3', license: 'MIT' }))
  fs.writeFileSync(path.join(installed, 'package.json'), manifest)
  fs.writeFileSync(path.join(installed, 'index.js'), 'exports.fixture = 1;\n')
  const metafile = path.join(directory, 'metafile.json')
  fs.writeFileSync(metafile, JSON.stringify({ absWorkingDir: directory,
    inputs: { 'node_modules/@fixture/selected/index.js': {} } }))
  const lockfile = path.join(directory, 'package-lock.json')
  const lock = { lockfileVersion: 3, packages: { 'node_modules/@fixture/selected': {
    version: '1.2.3', resolved: 'https://example.invalid/fixture-1.2.3.tgz', integrity: 'sha512-Zml4dHVyZQ==' } } }
  fs.writeFileSync(lockfile, JSON.stringify(lock))
  const before = jsPackages(metafile, { lockfile })[0]
  assert.ok(before.sourceEvidence, 'actual input collector must retain selected package source evidence')
  assert.match(before.sourceEvidence.sourceIdentitySha256, /^[a-f0-9]{64}$/)
  assert.equal(before.sourceEvidence.lockKey, 'node_modules/@fixture/selected')
  assert.deepEqual(before.inputs, ['index.js'], 'only actual metafile module paths are consumed inputs')
  lock.packages['node_modules/unshipped-context'] = { version: '9.9.9', integrity: 'sha512-b3RoZXI=' }
  fs.writeFileSync(lockfile, JSON.stringify(lock))
  const unrelated = jsPackages(metafile, { lockfile })
  assert.equal(unrelated.length, 1, 'lock-only dependencies are not shipped owners')
  assert.equal(unrelated[0].sourceEvidence.sourceIdentitySha256, before.sourceEvidence.sourceIdentitySha256,
    'same selected archive identity in a smaller author lock must merge')
  assert.notEqual(unrelated[0].sourceEvidence.lockDocumentSha256, before.sourceEvidence.lockDocumentSha256)
  lock.packages['node_modules/@fixture/selected'].integrity = 'sha512-Y2hhbmdlZA=='
  fs.writeFileSync(lockfile, JSON.stringify(lock))
  assert.notEqual(jsPackages(metafile, { lockfile })[0].sourceEvidence.sourceIdentitySha256,
    before.sourceEvidence.sourceIdentitySha256, 'changed selected archive with same version must not merge')
})

test('actual npm collector selects each installed lock path rather than the first same-name entry', t => {
  const directory = fs.mkdtempSync(path.join(testTempRoot(root), 'license-inventory-nested-'))
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }))
  const names = ['node_modules/@fixture/repeated', 'node_modules/wrapper/node_modules/@fixture/repeated']
  for (const name of names) {
    fs.mkdirSync(path.join(directory, name), { recursive: true })
    fs.writeFileSync(path.join(directory, name, 'package.json'), JSON.stringify({ name: '@fixture/repeated', version: '1.2.3', license: 'MIT' }))
    fs.writeFileSync(path.join(directory, name, 'index.js'), 'exports.fixture = 1;\n')
  }
  const metafile = path.join(directory, 'metafile.json')
  fs.writeFileSync(metafile, JSON.stringify({ absWorkingDir: directory,
    inputs: Object.fromEntries(names.map(name => [name + '/index.js', {}])) }))
  const lockfile = path.join(directory, 'package-lock.json')
  fs.writeFileSync(lockfile, JSON.stringify({ lockfileVersion: 3,
    packages: Object.fromEntries(names.map((name, index) => [name, { version: '1.2.3',
      resolved: 'https://example.invalid/fixture-' + index + '.tgz', integrity: 'sha512-Zml4dHVyZQ==' }])) }))
  const packages = jsPackages(metafile, { lockfile })
  assert.equal(packages.length, 2)
  assert.ok(packages.every(pkg => pkg.sourceEvidence), 'every actual installation keeps its selected lock source')
  assert.deepEqual(packages.map(pkg => pkg.sourceEvidence.lockKey).sort(), names.sort())
  assert.equal(new Set(packages.map(pkg => pkg.sourceEvidence.sourceIdentitySha256)).size, 2,
    'conflicting same-version installations cannot lose their distinct source identities')
})
