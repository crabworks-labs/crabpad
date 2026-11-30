// Official-browser capture ingestion. Hashes reject stale/mixed inputs; they are
// not a signature or proof that the caller actually used a browser.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const zlib = require('node:zlib')
const { execFileSync } = require('node:child_process')

const ROOT = path.resolve(__dirname, '../../../..')
const SCENES = ['mbox', 'banner', 'about', 'fileicon', 'select']
const FRAMES = [['mbox', 1], ['banner', 0], ['about', 2], ['fileicon', 0], ['fileicon', 1], ['select', 0]]
const VIEWPORT = { width: 960, height: 560 }
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
const same = (left, right) => JSON.stringify(left) === JSON.stringify(right)
const fail = message => { throw new Error(message) }
function relative(value) {
  if (typeof value !== 'string' || !value || value.includes('\\') || value.includes(':') || value.startsWith('/') || value.split('/').some(part => !part || part === '.' || part === '..')) fail(`Invalid relative path: ${value}`)
  return value
}
function inside(file, root) {
  const rel = path.relative(root, file)
  return rel && rel !== '..' && !rel.startsWith(`..${path.sep}`) && !path.isAbsolute(rel)
}
function plain(file, directory = false) {
  file = path.resolve(file)
  const parent = path.dirname(file)
  if (parent !== file) {
    const stat = fs.lstatSync(parent)
    if (stat.isSymbolicLink() || !stat.isDirectory()) fail(`Linked or non-directory path: ${parent}`)
    plainParent(parent)
  }
  const stat = fs.lstatSync(file)
  if (stat.isSymbolicLink() || (!directory && stat.nlink > 1)) fail(`Linked resource: ${file}`)
  if (directory ? !stat.isDirectory() : !stat.isFile()) fail(`Required ${directory ? 'directory' : 'file'}: ${file}`)
  return stat
}
function plainParent(file) {
  const parent = path.dirname(file)
  if (parent === file) return
  const stat = fs.lstatSync(parent)
  if (stat.isSymbolicLink() || !stat.isDirectory()) fail(`Linked or non-directory path: ${parent}`)
  plainParent(parent)
}
function outputDirectory(file) {
  file = path.resolve(file)
  const parent = path.dirname(file)
  if (parent !== file) outputDirectory(parent)
  let stat
  try { stat = fs.lstatSync(file) } catch (error) { if (error.code === 'ENOENT') return; throw error }
  if (stat.isSymbolicLink() || !stat.isDirectory()) fail(`Linked or non-directory output path: ${file}`)
}
function readBytes(file, max = 64 * 1024 * 1024) {
  let stat
  try { stat = plain(file) } catch (error) { throw new Error(`Cannot read file ${file}: ${error.message}`) }
  if (stat.size > max) fail(`Resource size exceeds limit: ${file}`)
  const data = fs.readFileSync(file)
  if (data.length !== stat.size) fail(`Resource changed during read: ${file}`)
  return data
}
function readJson(file) {
  const bytes = readBytes(file, 8 * 1024 * 1024)
  try { return { value: JSON.parse(bytes.toString('utf8')), bytes } }
  catch (error) { throw new Error(`Invalid JSON ${file}: ${error.message}`) }
}
function write(file, bytes) {
  outputDirectory(path.dirname(file))
  fs.mkdirSync(path.dirname(file), { recursive: true })
  fs.writeFileSync(file, bytes, { flag: 'wx' })
}
function walk(root, relativeRoot) {
  const directory = path.join(root, relativeRoot)
  if (!fs.existsSync(directory)) return []
  plain(directory, true)
  return fs.readdirSync(directory).sort().flatMap(name => {
    const rel = `${relativeRoot}/${name}`, file = path.join(root, rel), stat = fs.lstatSync(file)
    if (stat.isSymbolicLink()) fail(`Linked source: ${file}`)
    return stat.isDirectory() ? walk(root, rel) : [rel]
  })
}
function rows(root, names) {
  return [...new Set(names)].sort().map(name => {
    const bytes = readBytes(path.join(root, relative(name)))
    return { path: name, size: bytes.length, sha256: sha(bytes) }
  })
}
function browserCompilerOptions(root) {
  for (const name of ['CRABPAD_NODE_MODULES', 'NODE_PATH', 'NODE_OPTIONS', 'ESBUILD_BINARY_PATH']) {
    if (process.env[name]) fail(`Unsupported capture build environment override: ${name}`)
  }
  const { value } = readJson(path.join(root, 'ui/tsconfig.json'))
  if (!value || typeof value !== 'object' || Array.isArray(value) || value.extends !== undefined || value.references !== undefined) {
    fail('Capture tsconfig must be a standalone JSON object without extends/references')
  }
  if (['baseUrl', 'paths', 'rootDirs'].some(name => value.compilerOptions?.[name] !== undefined)) fail('Capture tsconfig resolution overrides are not supported')
  return value
}
function sourceSeal(root) {
  browserCompilerOptions(root)
  const sdkAdapters = 'packages/crabpad-sdk/vue-native'
  const directories = ['ui/src', 'ui/native', sdkAdapters, 'packages/crabpad-sdk/crabpad/reference/webref']
  const files = ['ui/package.json', 'ui/package-lock.json', 'ui/tsconfig.json', 'tsconfig.json', 'package.json',
    'packages/crabpad-sdk/package.json', 'packages/crabpad-sdk/tsconfig.json',
    'packages/crabpad-sdk/crabpad/reference/build-webref.cjs', 'packages/crabpad-sdk/crabpad/reference/check-webref.cjs', 'packages/crabpad-sdk/crabpad/check/verify.cjs',
    'packages/crabpad-sdk/build/ui-build-plugins.cjs', 'packages/crabpad-sdk/crabpad/lib/webref-browser-results.cjs']
  const sources = rows(root, [...directories.flatMap(name => walk(root, name)), ...files.filter(name => fs.existsSync(path.join(root, name)))])
  for (const directory of [path.join(root, 'packages/crabpad-sdk/crabpad'), path.join(root, sdkAdapters)]) {
    for (let parent = directory; ; parent = path.dirname(parent)) {
      if (fs.existsSync(path.join(parent, 'node_modules'))) fail(`Unsealed ancestor installation: ${parent}`)
      if (path.dirname(parent) === parent) break
    }
  }
  const inputs = rows(root, walk(root, 'ui/node_modules'))
  if (!sources.length || !inputs.length) fail('Missing source or installed input seal')
  return { sources, inputs, sourceHash: sha(JSON.stringify(sources)), browserSourceHash: sha(JSON.stringify({ sources, inputs })) }
}
function artifactSeal(webrefDir) {
  const names = SCENES.flatMap(scene => ['html', 'js', 'css'].map(ext => `${scene}/index.${ext}`))
  const buildFiles = rows(webrefDir, names)
  return { buildFiles, browserBuildHash: sha(JSON.stringify(buildFiles)) }
}
function baseAddress(value) {
  let url
  try { url = new URL(value) } catch { fail('Invalid capture base URL') }
  if (url.protocol !== 'http:' || !['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname) || url.username || url.password || url.search || url.hash) fail('Capture base URL must be local HTTP without credentials/query')
  if (!url.pathname.endsWith('/')) url.pathname += '/'
  return url.href
}
function frameContract(baseUrl, runId) {
  return FRAMES.map(([scene, frame]) => ({ scene, frame, image: `images/${scene}-${frame}.png`,
    url: `${baseUrl}pages/${scene}/index.html?frame=${frame}&run=${encodeURIComponent(runId)}` }))
}
function pageSnapshot(webrefDir, scene, identity) {
  const js = readBytes(path.join(webrefDir, scene, 'index.js'))
  const css = readBytes(path.join(webrefDir, scene, 'index.css'))
  let html = readBytes(path.join(webrefDir, scene, 'index.html')).toString('utf8')
  const browserJsHash = sha(js), browserCssHash = sha(css)
  const sri = bytes => crypto.createHash('sha256').update(bytes).digest('base64')
  const link = /href=(?:["']\.\/index\.css["']|\.\/index\.css)(?=\s|>)/
  const script = /src=(?:["']\.\/index\.js["']|\.\/index\.js)(?=\s|>)/
  if (!link.test(html) || !script.test(html)) fail(`Build page has no expected CSS/JS imports: ${scene}`)
  html = html.replace(link, `href="./index.css?v=${browserCssHash}" integrity="sha256-${sri(css)}"`)
    .replace(script, `src="./index.js?v=${browserJsHash}" integrity="sha256-${sri(js)}"`)
  const metadata = JSON.stringify({ ...identity, scene, browserJsHash, browserCssHash }).replace(/</g, '\\u003c')
  html += `\n<script id="webref-build" type="application/json">${metadata}</script>\n`
  return { scene, html: `pages/${scene}/index.html`, browserHtmlHash: sha(html), browserJsHash, browserCssHash, htmlBytes: html, js, css }
}
function pageRecord(page) {
  const { scene, html, browserHtmlHash, browserJsHash, browserCssHash } = page
  return { scene, html, browserHtmlHash, browserJsHash, browserCssHash }
}
function prepareBrowserCapture({ root = ROOT, captureRoot, webrefDir, runId = crypto.randomUUID(), baseUrl = 'http://127.0.0.1:8765/' } = {}) {
  root = path.resolve(root)
  const childWebrefDir = path.join(path.resolve(root, process.env.CARGO_TARGET_DIR || 'target'), 'webref')
  webrefDir = path.resolve(webrefDir || childWebrefDir)
  captureRoot = path.resolve(captureRoot || path.join(root, 'target', `webref-capture-${runId}`))
  if (!inside(captureRoot, path.join(root, 'target')) || !inside(webrefDir, path.join(root, 'target'))) fail('Capture/build roots must be inside project target')
  if (path.relative(childWebrefDir, webrefDir)) fail(`Capture build root mismatch: expected ${childWebrefDir}; actual ${webrefDir}`)
  if (typeof runId !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9._+-]{0,199}$/.test(runId)) fail('Invalid runId')
  baseUrl = baseAddress(baseUrl)
  if (captureRoot === webrefDir || inside(captureRoot, webrefDir) || inside(webrefDir, captureRoot)) fail('Capture/build roots must not overlap')
  outputDirectory(captureRoot)
  outputDirectory(webrefDir)
  const priorFiles = []
  for (const scene of SCENES) {
    outputDirectory(path.join(webrefDir, scene))
    for (const ext of ['html', 'js', 'css']) {
      const file = path.join(webrefDir, scene, `index.${ext}`)
      try { fs.lstatSync(file) } catch (error) { if (error.code === 'ENOENT') continue; throw error }
      plain(file)
      priorFiles.push({ file, scene, ext })
    }
  }
  if (fs.existsSync(captureRoot) && fs.readdirSync(captureRoot).length) fail('Capture root must be new or empty')
  const before = sourceSeal(root)
  fs.mkdirSync(captureRoot, { recursive: true })
  plain(captureRoot, true)
  // Validate every output ancestor before the first write or old-artifact move.
  for (const { file, scene, ext } of priorFiles) {
    const saved = path.join(captureRoot, 'prior-build', scene, `index.${ext}`)
    outputDirectory(path.dirname(saved))
    fs.mkdirSync(path.dirname(saved), { recursive: true })
    fs.renameSync(file, saved)
  }
  execFileSync(process.execPath, [path.join(root, 'packages/crabpad-sdk/crabpad/reference/build-webref.cjs')], { cwd: root, encoding: 'utf8', timeout: 120000, maxBuffer: 16 * 1024 * 1024 })
  const after = sourceSeal(root)
  if (!same(before, after)) fail('Source changed during build; capture preparation refused')
  let build
  try { build = artifactSeal(webrefDir) } catch (error) { throw new Error(`Fresh build did not recreate every artifact: ${error.message}`) }
  const identity = { runId, sourceHash: after.sourceHash, browserSourceHash: after.browserSourceHash, browserBuildHash: build.browserBuildHash }
  const pages = SCENES.map(scene => pageSnapshot(webrefDir, scene, identity))
  for (const page of pages) {
    write(path.join(captureRoot, page.html), page.htmlBytes)
    write(path.join(captureRoot, 'pages', page.scene, 'index.js'), page.js)
    write(path.join(captureRoot, 'pages', page.scene, 'index.css'), page.css)
  }
  const manifest = { schemaVersion: 1, kind: 'webref-browser-capture', captureRoot, ...identity, baseUrl,
    preparedAt: new Date().toISOString(), viewport: VIEWPORT, dpi: 1, sources: after.sources, inputs: after.inputs,
    buildFiles: build.buildFiles, pages: pages.map(pageRecord), frames: frameContract(baseUrl, runId) }
  const manifestBytes = JSON.stringify(manifest, null, 2) + '\n'
  write(path.join(captureRoot, 'capture-manifest.json'), manifestBytes)
  const template = { schemaVersion: 1, kind: 'webref-browser-results', manifest: 'capture-manifest.json', manifestHash: sha(manifestBytes), ...identity,
    provenance: { collector: 'official-browser-use', browser: null, capturedAt: null }, results: manifest.frames.map(frame => {
      const page = manifest.pages.find(page => page.scene === frame.scene)
      return { schemaVersion: 1, ...identity, scene: frame.scene, frame: frame.frame, image: frame.image,
        browserHtmlHash: page.browserHtmlHash, browserJsHash: page.browserJsHash, browserCssHash: page.browserCssHash,
        viewport: null, dpi: null, pageUrl: null, title: null, capturedAt: null, errors: null, imageHash: null }
    }) }
  write(path.join(captureRoot, 'browser-results.template.json'), JSON.stringify(template, null, 2) + '\n')
  return manifest
}

function crc(bytes) {
  let n = 0xffffffff
  for (const b of bytes) {
    n ^= b
    for (let i = 0; i < 8; i++) n = (n >>> 1) ^ ((n & 1) ? 0xedb88320 : 0)
  }
  return (n ^ 0xffffffff) >>> 0
}
function decodePng(file, bytes) {
  const data = bytes || readBytes(file, 16 * 1024 * 1024)
  if (data.length < 33 || !data.subarray(0, 8).equals(Buffer.from('89504e470d0a1a0a', 'hex'))) fail(`Invalid PNG signature: ${file}`)
  let offset = 8, width, height, channels, ended = false, haveIdat = false, afterIdat = false, havePhys = false
  const idat = []
  while (offset < data.length) {
    if (offset + 12 > data.length) fail(`Truncated PNG chunk: ${file}`)
    const size = data.readUInt32BE(offset), end = offset + size + 12
    if (end > data.length) fail(`Truncated PNG data: ${file}`)
    const tag = data.subarray(offset + 4, offset + 8)
    if (!tag.every(byte => (byte >= 65 && byte <= 90) || (byte >= 97 && byte <= 122)) || (tag[2] & 32)) fail(`Invalid PNG chunk type: ${file}`)
    const type = tag.toString('latin1'), chunk = data.subarray(offset + 8, end - 4)
    if (data.readUInt32BE(end - 4) !== crc(data.subarray(offset + 4, end - 4))) fail(`PNG CRC mismatch: ${file}`)
    if (offset === 8 && type !== 'IHDR') fail(`PNG first chunk is not IHDR: ${file}`)
    if (type === 'IHDR') {
      if (width !== undefined || size !== 13) fail(`Invalid PNG IHDR: ${file}`)
      width = chunk.readUInt32BE(0); height = chunk.readUInt32BE(4)
      if (!width || !height || width > 8192 || height > 8192 || width * height > 16 * 1024 * 1024) fail(`PNG dimensions exceed limit: ${file}`)
      if (chunk[8] !== 8 || ![2, 6].includes(chunk[9]) || chunk[10] || chunk[11] || chunk[12]) fail(`Unsupported PNG format: ${file}`)
      channels = chunk[9] === 6 ? 4 : 3
    } else if (type === 'IDAT') {
      if (afterIdat) fail(`Non-contiguous PNG IDAT: ${file}`)
      haveIdat = true; idat.push(chunk)
    } else if (type === 'IEND') {
      if (size || !haveIdat || end !== data.length) fail(`PNG missing data or trailing bytes: ${file}`)
      ended = true; break
    } else if (type === 'pHYs') {
      if (havePhys || haveIdat || size !== 9 || chunk[8] > 1) fail(`Invalid PNG pHYs metadata: ${file}`)
      havePhys = true
    } else {
      // This screenshot subset has no color/visibility/animation metadata. pHYs
      // alone is neutral to physical pixel comparisons and is validated above.
      if (haveIdat) afterIdat = true
      fail(`Unsupported PNG chunk: ${type}`)
    }
    offset = end
  }
  if (!ended) fail(`PNG missing IEND: ${file}`)
  const stride = width * channels, expected = (stride + 1) * height, compressed = Buffer.concat(idat)
  let inflated
  try { inflated = zlib.inflateSync(compressed, { maxOutputLength: expected + 1, info: true }) }
  catch (error) { throw new Error(`PNG zlib inflate: ${error.message}`) }
  if (inflated.engine.bytesWritten !== compressed.length) fail(`PNG compressed trailing bytes: ${file}`)
  const raw = inflated.buffer
  if (raw.length !== expected) fail(`PNG row length mismatch: ${file}`)
  const pixels = Buffer.alloc(width * height * channels)
  let p = 0
  for (let y = 0; y < height; y++) {
    const filter = raw[p++]
    if (filter > 4) fail(`Invalid PNG filter: ${filter}`)
    for (let x = 0; x < stride; x++) {
      const at = y * stride + x, a = x >= channels ? pixels[at - channels] : 0, b = y ? pixels[at - stride] : 0, c = y && x >= channels ? pixels[at - stride - channels] : 0
      const pa = Math.abs(b - c), pb = Math.abs(a - c), pc = Math.abs(a + b - 2 * c)
      const predicted = [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][filter]
      pixels[at] = (raw[p++] + predicted) & 255
    }
  }
  return { w: width, h: height, ch: channels, px: pixels }
}
function requireOpaque(image, label) {
  if (image.ch === 4) for (let i = 3; i < image.px.length; i += 4) {
    if (image.px[i] !== 255) fail(`PNG viewport must be opaque: ${label} pixel=${(i - 3) / 4} alpha=${image.px[i]}`)
  }
  return image
}
function timestamp(value, minimum, field) {
  const time = typeof value === 'string' ? Date.parse(value) : NaN
  if (!Number.isFinite(time) || time < minimum || time > Date.now() + 2000) fail(`Invalid, stale or future ${field}`)
  return time
}
function errors(value, required) {
  if (value === undefined && !required) return
  if (!Array.isArray(value)) fail('Invalid errors array')
  if (value.length) fail(`Capture errors: ${value.join('; ')}`)
}
function readBrowserResults(file, { root = ROOT, webrefDir } = {}) {
  root = path.resolve(root); file = path.resolve(file)
  webrefDir = path.resolve(webrefDir || path.join(root, 'target/webref'))
  const captureRoot = path.dirname(file)
  const { value: index, bytes: indexBytes } = readJson(file)
  if (!index || index.kind !== 'webref-browser-results') fail('Invalid browser results kind/manifest envelope')
  if (index.schemaVersion !== 1) fail('Invalid results schemaVersion')
  if (index.manifest !== 'capture-manifest.json') fail('Invalid manifest path')
  const { value: manifest, bytes: manifestBytes } = readJson(path.join(captureRoot, index.manifest))
  if (index.manifestHash !== sha(manifestBytes)) fail('manifestHash mismatch')
  if (manifest.schemaVersion !== 1 || manifest.kind !== 'webref-browser-capture') fail('Invalid capture manifest')
  if (manifest.captureRoot !== captureRoot || !inside(captureRoot, path.join(root, 'target'))) fail('Capture root mismatch')
  if (!same(manifest.viewport, VIEWPORT) || manifest.dpi !== 1) fail('Manifest viewport/DPR mismatch')
  const source = sourceSeal(root), build = artifactSeal(webrefDir)
  for (const field of ['sources', 'inputs', 'sourceHash', 'browserSourceHash']) if (!same(manifest[field], source[field])) fail(`Current source/input seal mismatch: ${field}`)
  for (const field of ['buildFiles', 'browserBuildHash']) if (!same(manifest[field], build[field])) fail(`Current build artifact seal mismatch: ${field}`)
  const identity = { runId: manifest.runId, sourceHash: source.sourceHash, browserSourceHash: source.browserSourceHash, browserBuildHash: build.browserBuildHash }
  for (const field of Object.keys(identity)) if (index[field] !== identity[field]) fail(`${field} mismatch`)
  const baseUrl = baseAddress(manifest.baseUrl), frames = frameContract(baseUrl, manifest.runId)
  if (!same(manifest.frames, frames)) fail('Manifest frame/image coverage mismatch')
  const pages = SCENES.map(scene => pageSnapshot(webrefDir, scene, identity))
  if (!same(manifest.pages, pages.map(pageRecord))) fail('Manifest page artifact seal mismatch')
  for (const page of pages) {
    for (const [ext, bytes] of [['html', page.htmlBytes], ['js', page.js], ['css', page.css]]) {
      const actual = readBytes(path.join(captureRoot, 'pages', page.scene, `index.${ext}`))
      if (sha(actual) !== sha(bytes)) fail(`Sealed page build artifact mismatch: ${page.scene}/${ext}`)
    }
  }
  const prepared = timestamp(manifest.preparedAt, 0, 'manifest preparedAt')
  const provenance = index.provenance
  if (!provenance || provenance.collector !== 'official-browser-use') fail('Missing provenance or unsupported collector')
  if (typeof provenance.browser !== 'string' || !provenance.browser.trim()) fail('Missing provenance browser')
  timestamp(provenance.capturedAt, prepared, 'provenance capturedAt')
  if (index.error) fail(`Capture error: ${index.error}`)
  errors(index.errors, false)
  if (!Array.isArray(index.results)) fail('Missing results frame coverage')
  const images = new Map()
  for (const record of index.results) {
    if (!record || record.schemaVersion !== 1) fail('Invalid frame schemaVersion/envelope')
    const key = `${record.scene}#${record.frame}`
    if (images.has(key)) fail(`Duplicate frame: ${key}`)
    const frame = frames.find(frame => frame.scene === record.scene && frame.frame === record.frame)
    if (!frame) fail(`Unknown frame: ${key}`)
    for (const field of Object.keys(identity)) if (record[field] !== identity[field]) fail(`Frame ${field} mismatch: ${key}`)
    const page = pages.find(page => page.scene === record.scene)
    for (const field of ['browserHtmlHash', 'browserJsHash', 'browserCssHash']) if (record[field] !== page[field]) fail(`Frame ${field} mismatch: ${key}`)
    if (!same(record.viewport, VIEWPORT) || record.dpi !== 1) fail(`Frame viewport/DPR mismatch: ${key}`)
    if (record.pageUrl !== frame.url) fail(`Frame pageUrl mismatch: ${key}`)
    if (record.title !== `webref ${frame.scene}#${frame.frame}`) fail(`Frame ready title mismatch: ${key}`)
    timestamp(record.capturedAt, prepared, 'frame capturedAt')
    errors(record.errors, true)
    if (record.image !== frame.image) fail(`Frame image path mismatch: ${key}`)
    const imageFile = path.join(captureRoot, relative(record.image)), bytes = readBytes(imageFile, 16 * 1024 * 1024)
    if (sha(bytes) !== record.imageHash) fail(`Frame imageHash mismatch: ${key}`)
    const image = requireOpaque(decodePng(imageFile, bytes), key)
    if (image.w !== 960 || image.h !== 560) fail(`PNG dimensions must be 960x560: ${key}`)
    images.set(key, image)
  }
  if (images.size !== frames.length) fail('Missing frame coverage')
  return { ...identity, manifestHash: index.manifestHash, fileHash: sha(indexBytes), provenance, results: index.results, images }
}

module.exports = { prepareBrowserCapture, readBrowserResults, decodePng, requireOpaque, browserCompilerOptions }
