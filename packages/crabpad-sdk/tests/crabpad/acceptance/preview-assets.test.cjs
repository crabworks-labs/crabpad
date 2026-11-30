const assert = require('node:assert/strict')
const test = require('node:test')
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync } = require('node:child_process')
const { runGpuSync } = require('../../helpers/gpu-process.cjs')

const ROOT = path.resolve(__dirname, '../../../../..')
const TARGET = path.resolve(process.env.CARGO_TARGET_DIR || path.join(ROOT, 'target'))
const { testTempRoot } = require('../../helpers/project-temp.cjs')
const TEMP = testTempRoot(ROOT)
const BUNDLES = path.resolve(process.env.CRABPAD_BUNDLE_DIR || path.join(TARGET, 'bundles'))
const EXE = path.join(TARGET, 'release/crabpad.exe')
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
const REQUIRED = ['build-id.txt', 'ui-bundle.cjs', 'fonts/NotoSansSC-Regular.ttf', 'fonts/NotoSansSC-Bold.ttf', 'fonts/OFL.txt']
const SOURCE = sha(fs.readFileSync(path.join(ROOT, 'ui/src/scaffold/LayoutFixture.vue')))
const BUILD = fs.readFileSync(path.join(BUNDLES, 'build-id.txt'), 'utf8').trim()

function fixture({ linkedFonts = false } = {}) {
  assert.ok(fs.statSync(EXE).isFile(), 'Current release executable required; do not skip missing inputs')
  const parent = fs.mkdtempSync(path.join(TEMP, 'preview-assets-'))
  const directory = path.join(parent, '资源 with spaces')
  const fonts = linkedFonts ? path.join(parent, 'fonts-original') : path.join(directory, 'fonts')
  fs.mkdirSync(directory)
  fs.mkdirSync(fonts)
  for (const name of ['build-id.txt', 'ui-bundle.cjs']) fs.copyFileSync(path.join(BUNDLES, name), path.join(directory, name))
  for (const name of ['NotoSansSC-Regular.ttf', 'NotoSansSC-Bold.ttf', 'OFL.txt']) fs.copyFileSync(path.join(ROOT, 'assets/fonts', name), path.join(fonts, name))
  const link = linkedFonts ? path.join(directory, 'fonts') : undefined
  if (link) fs.symlinkSync(fonts, link, process.platform === 'win32' ? 'junction' : 'dir')
  const manifest = {
    buildId: BUILD, generatedAt: '2026-11-08T00:00:00.000Z',
    assets: REQUIRED.map(file => {
      const bytes = fs.readFileSync(path.join(directory, file))
      return { path: file, size: bytes.length, sha256: sha(bytes) }
    }),
  }
  const save = () => fs.writeFileSync(path.join(directory, 'assets.manifest.json'), JSON.stringify(manifest))
  save()
  return { parent, directory, manifest, save, link }
}
function execute(f, label, options = {}) {
  const output = path.join(f.parent, `${label}.json`)
  const args = options.shot ? ['--shot-ui', path.join(f.parent, `${label}-shot`)] : [
    '--layout-json', output, '--layout-case', 'flex-row-center-960',
    '--layout-width', '960', '--layout-height', '640', '--dpi', '1',
    '--layout-run', label, '--layout-source', SOURCE,
  ]
  const env = { ...process.env, TEMP, TMP: TEMP,
    CRABPAD_BUNDLE_DIR: options.fallback || BUNDLES,
    CRABPAD_PREVIEW_DIR: options.previewDir ?? f.directory }
  const run = options.shot ? runGpuSync : spawnSync
  const result = run(EXE, args, {
    cwd: f.parent, env, windowsHide: true, encoding: 'utf8', timeout: 45000, maxBuffer: 8 * 1024 * 1024,
  })
  const log = `${result.stdout || ''}${result.stderr || ''}`
  fs.writeFileSync(path.join(f.parent, `${label}.log`), `${log}\nexit=${result.status}\nerror=${result.error?.message || ''}\n`)
  assert.ifError(result.error)
  return { ...result, log, output }
}
function rejected(result, reason) {
  assert.notEqual(result.status, 0, 'Missing/corrupt strict assets must not fall back to development copies')
  assert.match(result.log, /preview-assets: FAIL/)
  assert.match(result.log, reason)
  assert.doesNotMatch(result.log, /layout-json: PASS|shot-ui:.*ALL PASS/)
  assert.equal(fs.existsSync(result.output), false, 'Failed preflight must not publish geometry')
}

test('preview assets: explicit valid root is consumed instead of the legacy bundle environment', t => {
  const f = fixture()
  const fallback = path.join(f.parent, 'legacy poison')
  fs.mkdirSync(fallback)
  fs.writeFileSync(path.join(fallback, 'ui-bundle.cjs'), 'throw new Error("legacy-bundle-must-not-run");')
  const result = execute(f, 'strict-valid', { fallback })
  assert.equal(result.status, 0, result.log)
  assert.match(result.log, /preview-assets: PASS/)
  assert.match(result.log, /layout-json: PASS/)
  const output = JSON.parse(fs.readFileSync(result.output))
  assert.equal(output.nativeBundleHash, sha(fs.readFileSync(path.join(f.directory, 'ui-bundle.cjs'))))
  assert.equal(output.sourceHash, SOURCE)
  assert.ok(output.rects.length > 0)
  t.diagnostic(`Strict root, conflicting legacy bundle, real QuickJS/layout: ${f.parent}`)
})

for (const name of ['assets.manifest.json', ...REQUIRED]) {
  test(`preview assets: missing ${name} never uses visible development assets`, t => {
    const f = fixture()
    fs.unlinkSync(path.join(f.directory, name))
    const result = execute(f, 'missing-asset')
    rejected(result, new RegExp(name.replaceAll('.', '\\.')))
    t.diagnostic(`Missing ${name} evidence: ${f.parent}`)
  })
}

for (const name of ['ui-bundle.cjs', 'fonts/NotoSansSC-Regular.ttf', 'fonts/NotoSansSC-Bold.ttf', 'fonts/OFL.txt']) {
  test(`preview assets: altered ${name} is rejected by the manifest`, t => {
    const f = fixture()
    fs.appendFileSync(path.join(f.directory, name), 'changed')
    const result = execute(f, 'altered-asset')
    rejected(result, /hash|size|sha256|字节数/i)
    assert.match(result.log, new RegExp(name.replaceAll('.', '\\.')))
    t.diagnostic(`Altered ${name} evidence: ${f.parent}`)
  })
}

for (const fault of ['invalid-json', 'duplicate', 'basename-alias', 'traversal', 'absolute', 'bad-size', 'bad-hash', 'missing-entry', 'build-id']) {
  test(`preview assets: ${fault} manifest fails before execution`, t => {
    const f = fixture()
    const entry = f.manifest.assets.find(e => e.path === 'ui-bundle.cjs')
    if (fault === 'duplicate') f.manifest.assets.push({ ...entry })
    if (fault === 'basename-alias') f.manifest.assets.push({ ...entry, path: 'other/ui-bundle.cjs' })
    if (fault === 'traversal') entry.path = '../ui-bundle.cjs'
    if (fault === 'absolute') entry.path = 'C:/ui-bundle.cjs'
    if (fault === 'bad-size') entry.size = 0
    if (fault === 'bad-hash') entry.sha256 = 'not-a-hash'
    if (fault === 'missing-entry') f.manifest.assets = f.manifest.assets.filter(e => e !== entry)
    if (fault === 'build-id') f.manifest.buildId = 'mismatched-build'
    f.save()
    if (fault === 'invalid-json') fs.writeFileSync(path.join(f.directory, 'assets.manifest.json'), '{')
    rejected(execute(f, 'invalid-manifest'), /manifest|build|清单|path|路径/i)
    t.diagnostic(`Manifest ${fault} evidence: ${f.parent}`)
  })
}

for (const fault of ['empty-root', 'relative-root', 'missing-root', 'directory-bundle', 'linked-fonts']) {
  test(`preview assets: ${fault} cannot bypass strict root validation`, t => {
    const f = fixture({ linkedFonts: fault === 'linked-fonts' })
    let previewDir = f.directory
    const link = f.link
    if (fault === 'empty-root') previewDir = ''
    if (fault === 'relative-root') previewDir = '.'
    if (fault === 'missing-root') previewDir = path.join(f.parent, 'missing')
    if (fault === 'directory-bundle') {
      fs.unlinkSync(path.join(f.directory, 'ui-bundle.cjs'))
      fs.mkdirSync(path.join(f.directory, 'ui-bundle.cjs'))
    }
    if (link) {
      assert.ok(fs.lstatSync(link).isSymbolicLink(), 'fixture must contain a real directory link')
      for (const entry of f.manifest.assets) {
        assert.equal(sha(fs.readFileSync(path.join(f.directory, entry.path))), entry.sha256, 'linked fixture bytes must still match the manifest')
      }
    }
    try { rejected(execute(f, 'bad-root', { previewDir }), /root|directory|link|目录|路径|fonts|ui-bundle/i) }
    finally {
      if (link) {
        if (process.platform === 'win32') {
          const r = spawnSync('cmd.exe', ['/d', '/c', 'rmdir', link], { encoding: 'utf8' })
          assert.equal(r.status, 0, `${r.stdout}${r.stderr}`)
        } else fs.unlinkSync(link)
      }
    }
    t.diagnostic(`Root ${fault} evidence: ${f.parent}`)
  })
}

test('preview assets: matching hash does not make invalid font bytes loadable', t => {
  const f = fixture()
  const name = 'fonts/NotoSansSC-Regular.ttf'
  const bytes = Buffer.from('not a font despite a valid manifest hash')
  fs.writeFileSync(path.join(f.directory, name), bytes)
  Object.assign(f.manifest.assets.find(entry => entry.path === name), { size: bytes.length, sha256: sha(bytes) })
  f.save()
  rejected(execute(f, 'unparseable-font'), /NotoSansSC-Regular\.ttf.*字体/)
  t.diagnostic(`Font parser rejection evidence: ${f.parent}`)
})

test('preview assets: manifest writer ignores strict preview environment outside preview mode', t => {
  const f = fixture()
  const directory = path.join(f.parent, 'manifest-only')
  fs.mkdirSync(directory)
  fs.writeFileSync(path.join(directory, 'asset.txt'), 'local manifest input')
  const result = spawnSync(EXE, ['--write-manifest', directory, '--build-id', 'manifest-mode-test', '--generated-at', '2026-11-08T00:00:00.000Z'], {
    cwd: f.parent, windowsHide: true, encoding: 'utf8', timeout: 30000,
    env: { ...process.env, TEMP, TMP: TEMP, CRABPAD_PREVIEW_DIR: path.join(f.parent, 'missing-preview-root') },
  })
  const log = `${result.stdout || ''}${result.stderr || ''}`
  fs.writeFileSync(path.join(f.parent, 'manifest-mode.log'), `${log}\nexit=${result.status}\n`)
  assert.ifError(result.error)
  assert.equal(result.status, 0, log)
  assert.doesNotMatch(log, /preview-assets:/)
  assert.equal(JSON.parse(fs.readFileSync(path.join(directory, 'assets.manifest.json'))).buildId, 'manifest-mode-test')
  t.diagnostic(`Non-preview mode isolation evidence: ${f.parent}`)
})

test('preview assets: component screenshot rejects a missing font before rendering', t => {
  const f = fixture()
  fs.unlinkSync(path.join(f.directory, 'fonts/NotoSansSC-Regular.ttf'))
  const result = execute(f, 'shot-font-missing', { shot: true })
  rejected(result, /NotoSansSC-Regular.ttf/)
  assert.equal(fs.readdirSync(f.parent).some(name => name.endsWith('.png')), false)
  t.diagnostic(`Screenshot early rejection evidence: ${f.parent}`)
})
