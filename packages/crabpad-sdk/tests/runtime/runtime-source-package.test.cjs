const { testTempRoot } = require('../helpers/project-temp.cjs')
const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const crypto = require('node:crypto')
const { withResourceLockSync } = require('../../testing/resource-lock.cjs')

const ROOT = path.resolve(__dirname, '../../../..')
const CRATES = ['crabpad-assets', 'crabpad-runtime', 'crabpad-stylec']
function files(dir) {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
    const file = path.join(dir, entry.name)
    assert.equal(entry.isSymbolicLink(), false, `source package cannot use a link: ${file}`)
    return entry.isDirectory() ? files(file) : [file]
  })
}
function inside(file, root) {
  const rel = path.relative(root, file)
  return rel !== '..' && !rel.startsWith(`..${path.sep}`) && !path.isAbsolute(rel)
}

test('shared crates own every explicit Rust module, embedded asset and Cargo target', () => {
  const outside = []
  for (const name of CRATES) {
    const root = path.join(ROOT, 'backend/crates', name)
    for (const file of files(root).filter(file => /\.(rs|toml)$/.test(file))) {
      const source = fs.readFileSync(file, 'utf8')
      const pattern = file.endsWith('.rs')
        ? /#\[path\s*=\s*"([^"]+)"\]|include_(?:str|bytes)!\(\s*"([^"]+)"\s*\)/g
        : /^path\s*=\s*"([^"]+)"/gm
      for (const match of source.matchAll(pattern)) {
        const target = path.resolve(path.dirname(file), match[1] || match[2])
        if (!inside(target, root)) outside.push(`${path.relative(ROOT, file)} -> ${match[1] || match[2]}`)
        else assert.ok(fs.statSync(target).isFile(), `referenced source must exist: ${target}`)
      }
    }
  }
  assert.deepEqual(outside, [], 'a workspace wrapper is not a source-independent SDK')
})

test('detached Cargo output stays inside the selected target tmp directory', () => {
  const tmp = testTempRoot(ROOT)
  const parentTarget = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
  const target = path.join(tmp, 'source-package-target')
  assert.ok(target !== parentTarget && inside(target, parentTarget), `detached Cargo output escaped selected target: ${target}`)
  assert.ok(inside(target, tmp), `detached Cargo output escaped target/tmp: ${target}`)
})

test('runtime, assets and style compiler compile and test after copying only their source packages', { timeout: 1900000 }, t => {
  const tmp = testTempRoot(ROOT)
  fs.mkdirSync(tmp, { recursive: true })
  const out = fs.mkdtempSync(path.join(tmp, 'runtime-source-package-'))
  const work = path.join(out, 'workspace')
  fs.mkdirSync(path.join(work, 'crates'), { recursive: true })
  for (const name of CRATES) fs.cpSync(path.join(ROOT, 'backend/crates', name), path.join(work, 'crates', name), {
    recursive: true, errorOnExist: true, force: false,
  })
  fs.copyFileSync(path.join(ROOT, 'Cargo.lock'), path.join(work, 'Cargo.lock'))
  const fontDirectory = path.join(out, 'test-fonts')
  fs.mkdirSync(fontDirectory)
  const fonts = []
  for (const name of ['NotoSansSC-Regular.ttf', 'NotoSansSC-Bold.ttf', 'OFL.txt']) {
    const source = path.join(ROOT, 'assets/fonts', name)
    const destination = path.join(fontDirectory, name)
    const before = fs.readFileSync(source)
    fs.copyFileSync(source, destination, fs.constants.COPYFILE_EXCL)
    const after = fs.readFileSync(destination)
    assert.deepEqual(after, before, `detached test font byte identity: ${name}`)
    fonts.push({ path: name, size: after.length, sha256: crypto.createHash('sha256').update(after).digest('hex') })
  }
  fs.writeFileSync(path.join(out, 'test-fonts.json'), JSON.stringify(fonts, null, 2) + '\n', { flag: 'wx' })
  fs.writeFileSync(path.join(work, 'Cargo.toml'), '[workspace]\nmembers = ["crates/crabpad-assets", "crates/crabpad-runtime", "crates/crabpad-stylec"]\nresolver = "3"\n')
  assert.equal(fs.existsSync(path.join(work, 'src')), false)
  assert.equal(fs.existsSync(path.join(work, 'ui')), false)
  assert.equal(fs.existsSync(path.join(work, 'tools')), false)
  assert.equal(fs.existsSync(path.join(work, 'assets')), false, 'test fonts are explicit external inputs, not hidden repository assets')
  const parentTarget = path.resolve(ROOT, process.env.CARGO_TARGET_DIR || 'target')
  const target = path.join(tmp, 'source-package-target')
  assert.ok(target !== parentTarget && inside(target, parentTarget), 'detached compilation must use a separate child target, not overwrite current release binaries')
  assert.ok(inside(target, tmp), 'detached Cargo outputs must stay under the selected target tmp directory')
  const protectedFiles = ['crabpad.exe', 'crabpad-native.exe', 'crabpad-tools.exe', 'crabpad-stylec.exe']
    .map(name => path.join(parentTarget, 'release', name))
  const identities = () => Object.fromEntries(protectedFiles.map(file => {
    try { return [file, { sha256: crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex') }] }
    catch (error) { return [file, { error: error.message }] }
  }))
  const before = identities()
  const options = {
    cwd: work, encoding: 'utf8', timeout: 900000, maxBuffer: 32 * 1024 * 1024,
    env: { ...process.env, CARGO_TARGET_DIR: target, TEMP: tmp, TMP: tmp, CRABPAD_TEST_TMP: tmp, CRABPAD_TEST_FONT_DIR: fontDirectory },
  }
  const compiled = spawnSync('cargo', ['test', '--offline', '--release', '--workspace', '--all-targets', '--no-run'], options)
  fs.writeFileSync(path.join(out, 'compile.stdout.log'), compiled.stdout || '')
  fs.writeFileSync(path.join(out, 'compile.stderr.log'), compiled.stderr || '')
  const run = compiled.status === 0 && !compiled.error
    ? withResourceLockSync('gpu-renderer', () => spawnSync('cargo', ['test', '--offline', '--release', '--workspace', '--all-targets', '--', '--test-threads=1'], options))
    : { status: null, stdout: '', stderr: '', error: new Error('test execution blocked by failed source compilation') }
  fs.writeFileSync(path.join(out, 'stdout.log'), run.stdout || '')
  fs.writeFileSync(path.join(out, 'stderr.log'), run.stderr || '')
  const after = identities()
  fs.writeFileSync(path.join(out, 'target-identity.json'), JSON.stringify({ parentTarget, target, before, after }, null, 2) + '\n')
  t.diagnostic(`detached source packages evidence=${out}; original product/ui/tools are not copied; isolated target=${target}; explicit test fonts=${fontDirectory}`)
  const failures = []
  if (compiled.error) failures.push(`source compilation launch/error: ${compiled.error.message}`)
  if (compiled.status !== 0) failures.push(`source compilation exit=${compiled.status}\n${compiled.stdout || ''}${compiled.stderr || ''}`)
  const output = `${run.stdout || ''}${run.stderr || ''}`
  if (run.error) failures.push(`child launch/error: ${run.error.message}`)
  if (run.status !== 0) failures.push(`child exit=${run.status}\n${output}`)
  for (const file of protectedFiles) {
    if (before[file].error) failures.push(`selected input unreadable before: ${file}: ${before[file].error}`)
    if (after[file].error) failures.push(`selected input unreadable after: ${file}: ${after[file].error}`)
    if (before[file].sha256 !== after[file].sha256) {
      failures.push(`selected binary changed: ${file}: before=${before[file].sha256 || 'unreadable'} after=${after[file].sha256 || 'unreadable'}`)
    }
  }
  const summaries = [...(run.stdout || '').matchAll(/test result: ok\. (\d+) passed;/g)]
  if (summaries.length <= 5) failures.push(`target coverage incomplete: summaries=${summaries.length}; library, binary, integration and examples must all run`)
  const passed = summaries.reduce((sum, match) => sum + Number(match[1]), 0)
  if (passed < 300) failures.push(`shared test coverage incomplete: passed=${passed}, expected at least 300`)
  fs.writeFileSync(path.join(out, 'verdict.json'), JSON.stringify({ childStatus: run.status, childError: run.error?.message || null, summaries: summaries.length, passed, failures }, null, 2) + '\n')
  assert.equal(failures.length, 0, failures.join('\n\n'))
})
