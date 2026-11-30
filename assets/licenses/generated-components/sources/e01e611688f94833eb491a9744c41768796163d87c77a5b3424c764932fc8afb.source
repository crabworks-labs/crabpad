'use strict'
// PREPARE only. This module never executes extraction/Cargo or calls live capture.
// UNVERIFIED data is not a delivery credential. Raw records stay byte-for-byte intact.
// Current physical executable/code identities are not historical or OS-image attestations.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { TextDecoder } = require('node:util')
const COMPONENT = 'components.tbl', PIPELINE = 'extract-naive-styles/1'
const BINDING = 'NORMALIZED_DECLARED_CHECKPOINT', STATUS = 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE'
const FILE = 1048576, TOTAL = 32 * FILE, LIVE = 64 * FILE, EXE = 128 * FILE
const MAX = 4096, EVENTS = 65536, CHECKOUT = path.resolve(__dirname, '../../../../../')
const TARGET = path.resolve(CHECKOUT, process.env.CARGO_TARGET_DIR || 'target')
const VERIFIER = path.join(CHECKOUT, 'packages/crabpad-sdk/licenses/generated-materials.cjs')
const O1 = '2c99595f1c2723ceb24fd513bb3ae2bbc90927f8e43039b940320eae2842c528'
const O2 = '306f57de421d7ef77f7dc145e1234f9c0ec76b710d28769b4d98ef3c4f8a64bd'
const SPECS = new Map([['naive-ui', ['naive-ui', '2.45.3', 'direct-style-data', O1]], ['vueuc', ['vueuc', '0.4.66', 'adapted-glue', O2]], ['css-render', ['css-render', '0.15.14', 'transform', O2]], ['@css-render/plugin-bem', ['css-render-bem', '0.15.14', 'transform', O2]]])
const ROLES = new Set(['producer', 'js-encoder', 'radio-lowering', 'import-helper', 'style-module', 'follower-original', 'native-glue', 'manifest', 'lock', 'rust-driver', 'css-parser', 'table-encoder', 'compiler-executable', 'node-executable', 'license-original', 'source-verifier'])
const STYLES = ['es/_styles/global/index.cssr.mjs',
  ...['button', 'card', 'alert', 'message', 'notification', 'checkbox', 'switch', 'tag', 'data-table'].map(n => 'es/' + n + '/src/styles/index.cssr.mjs'),
  'es/form/src/styles/form.cssr.mjs', 'es/form/src/styles/form-item.cssr.mjs', 'es/input/src/styles/input.cssr.mjs', 'es/radio/src/styles/radio.cssr.mjs', 'es/radio/src/styles/radio-group.cssr.mjs',
  ...['divider', 'spin', 'icon', 'empty', 'pagination'].map(n => 'es/' + n + '/src/styles/index.cssr.mjs'),
  ...['close', 'loading', 'wave', 'icon', 'clear'].map(n => 'es/_internal/' + n + '/src/styles/index.cssr.mjs'),
  ...['select', 'popover', 'dropdown'].map(n => 'es/' + n + '/src/styles/index.cssr.mjs'),
  ...['selection', 'select-menu', 'scrollbar'].map(n => 'es/_internal/' + n + '/src/styles/index.cssr.mjs'), 'es/modal/src/styles/index.cssr.mjs', 'es/slider/src/styles/index.cssr.mjs']
const ENTRIES = [['producer', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs'], ['js-encoder', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/tbl.mjs'], ['radio-lowering', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/radio-decoration.mjs']]
const REFERENCES = [['Cargo.toml', 'manifest'], ['Cargo.lock', 'lock'], ['backend/Cargo.toml', 'manifest'], ['backend/build.rs', 'rust-driver'], ['.cargo/config.toml', 'manifest'], ['backend/crates/crabpad-tools/Cargo.toml', 'manifest'], ['backend/crates/crabpad-tools/src/styles.rs', 'rust-driver'], ['backend/crates/crabpad-tools/src/lib.rs', 'rust-driver'], ['backend/src/bin/crabpad-tools.rs', 'rust-driver'], ['backend/crates/crabpad-stylec/Cargo.toml', 'manifest'], ['backend/crates/crabpad-stylec/src/lib.rs', 'css-parser'], ['backend/crates/crabpad-stylec/src/css.rs', 'css-parser'], ['backend/crates/crabpad-stylec/src/table.rs', 'table-encoder'], ['backend/crates/crabpad-stylec/src/media.rs', 'css-parser'], ['backend/crates/crabpad-runtime/src/vline/style.rs', 'import-helper'], ['backend/crates/crabpad-runtime/src/vline/animation.rs', 'import-helper'], ['backend/crates/crabpad-runtime/src/vline/native-naive.tbl', 'import-helper'], ...ENTRIES.map(([r, p]) => [p, r]), ['packages/crabpad-sdk/licenses/generated-materials.cjs', 'import-helper'], ['packages/crabpad-sdk/crabpad/tools/materials/capture-generated-components.cjs', 'import-helper'], ['packages/crabpad-sdk/crabpad/tools/materials/trace-generated-modules.cjs', 'source-verifier'], ['packages/crabpad-sdk/crabpad/tools/materials/check-generated-modules.cjs', 'import-helper'], ['packages/crabpad-sdk/crabpad/tools/materials/collect-generated-components.cjs', 'import-helper'], ['ui/package-lock.json', 'lock'], ...[...SPECS].map(([n]) => ['ui/node_modules/' + n + '/package.json', 'manifest']), ['ui/node_modules/vueuc/es/binder/src/Follower.js', 'follower-original'], ['ui/node_modules/naive-ui/LICENSE', 'license-original'], ['ui/node_modules/vueuc/LICENSE', 'license-original'], ['assets/licenses/css-render-0.15.14-LICENSE.txt', 'license-original']]
const plain = x => x !== null && typeof x === 'object' && !Array.isArray(x) && [Object.prototype, null].includes(Object.getPrototypeOf(x))
function fail(code, subject, expected, actual) {
  const shown = v => v === null || ['string', 'number', 'boolean'].includes(typeof v) ? v : JSON.stringify(v) ?? String(v)
  const issue = { kind: 'generated', componentPath: COMPONENT, code: 'GENERATED_' + code, subject, expected: shown(expected), actual: shown(actual) }
  const e = new Error(issue.code + ': ' + subject + '; expected=' + issue.expected + '; actual=' + issue.actual)
  Object.assign(e, issue, { issues: [issue] }); throw e
}
function check(ok, code, subject, expected, actual) { if (!ok) fail(code, subject, expected, actual) }
function shape(x, keys, subject, optional = []) { check(plain(x) && keys.every(k => Object.hasOwn(x, k)) && Object.keys(x).every(k => keys.includes(k) || optional.includes(k)), 'SCHEMA_UNSUPPORTED', subject, 'closed keys ' + keys.join(','), plain(x) ? Object.keys(x) : typeof x) }
function text(x, subject, max = 240) { check(typeof x === 'string' && x.length > 0 && x.length <= max && !/\p{Cc}/u.test(x), 'SCHEMA_UNSUPPORTED', subject, 'bounded control-free string', x); return x }
function id(x, subject) { text(x, subject); check(!/[\s\\]/.test(x), 'SCHEMA_UNSUPPORTED', subject, 'bounded ID', x); return x }
function array(x, max, subject) { check(Array.isArray(x), 'SCHEMA_UNSUPPORTED', subject, 'array', typeof x); check(x.length <= max, 'INPUT_TOO_LARGE', subject, max, x.length); return x }
function integer(x, max, subject) { check(Number.isSafeInteger(x) && x >= 0 && !Object.is(x, -0), 'SCHEMA_UNSUPPORTED', subject, 'nonnegative safe integer', x); check(x <= max, 'INPUT_TOO_LARGE', subject, max, x); return x }
function relative(x, subject) {
  check(typeof x === 'string' && x.length > 0 && x.length <= 240 && x === x.normalize('NFC') && !x.startsWith('/') && !/[\\<>:"|?*\u0000-\u001f\u007f]/.test(x) && x.split('/').every(p => p && p !== '.' && p !== '..' && !/[. ]$/.test(p) && !/^(con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i.test(p)), 'PATH_INVALID', subject, 'ordinary bounded relative forward-slash path', x)
  return x
}
const digest = b => ({ size: b.length, sha256: crypto.createHash('sha256').update(b).digest('hex') })
function digestRow(x, subject, max = FILE) { shape(x, ['size', 'sha256'], subject); integer(x.size, max, subject + ' size'); check(typeof x.sha256 === 'string' && /^[0-9a-f]{64}$/.test(x.sha256), 'SCHEMA_UNSUPPORTED', subject + ' sha256', '64 lowercase hex', x.sha256); return x }
function fileRow(x, subject) { shape(x, ['path', 'size', 'sha256'], subject); relative(x.path, subject + ' path'); digestRow({ size: x.size, sha256: x.sha256 }, subject); return x }
function equal(a, b, code, subject) { check(a.size === b.size && a.sha256 === b.sha256, code, subject, a, b) }
function buffer(b, max, subject) { check(Buffer.isBuffer(b), 'SCHEMA_UNSUPPORTED', subject, 'actual Buffer', typeof b); check(b.length <= max, 'INPUT_TOO_LARGE', subject, max, b.length); return b }
function clone(x, depth = 0, budget = { n: 0 }) {
  check(depth <= 64 && ++budget.n <= 1000000, 'INPUT_TOO_LARGE', 'declaration complexity', 'depth64/nodes1000000', depth + '/' + budget.n)
  if (Array.isArray(x)) return x.map(v => clone(v, depth + 1, budget))
  if (plain(x)) { const o = Object.create(null); for (const k of Object.keys(x)) { const p = Object.getOwnPropertyDescriptor(x, k); check(!p.get && !p.set, 'SCHEMA_UNSUPPORTED', 'declaration property', 'plain data', k); Object.defineProperty(o, k, { value: clone(p.value, depth + 1, budget), enumerable: true, writable: true }); } return o }
  check(x === null || ['string', 'boolean'].includes(typeof x) || typeof x === 'number' && Number.isFinite(x), 'SCHEMA_UNSUPPORTED', 'declaration scalar', 'finite JSON data', typeof x); return x
}
function canonicalJSON(x, key = '') {
  if (Array.isArray(x)) { const rows = x.map(v => JSON.parse(canonicalJSON(v))); if (key !== 'argv' && key !== 'runs') rows.sort((a, b) => { const identity = v => v && typeof v === 'object' ? v.id ?? v.path ?? v.inputId ?? v.packageId ?? JSON.stringify(v) : String(v); const l = identity(a), r = identity(b); return l < r ? -1 : l > r ? 1 : 0 }); return JSON.stringify(rows) }
  if (x && typeof x === 'object') { const o = Object.create(null); for (const k of Object.keys(x).sort()) o[k] = JSON.parse(canonicalJSON(x[k], k)); return JSON.stringify(o) } return JSON.stringify(x)
}
const canonicalHash = x => digest(Buffer.from(canonicalJSON(x))).sha256
// A duplicate-key-aware bounded parser: no last-key-wins raw record promotion.
function parseJSON(b, subject) {
  buffer(b, FILE, subject); let s; try { s = new TextDecoder('utf-8', { fatal: true }).decode(b) } catch (e) { fail('SCHEMA_UNSUPPORTED', subject, 'valid UTF-8', e.message) }
  let p = 0, nodes = 0; const ws = () => { while (/[ \n\r\t]/.test(s[p] ?? '') && p < s.length) p++ }
  const bad = msg => fail('SCHEMA_UNSUPPORTED', subject, 'bounded unique-key valid JSON', msg + ' at ' + p)
  function str() { const start = p++; while (p < s.length) { const c = s[p++]; if (c === '"') { try { return JSON.parse(s.slice(start, p)) } catch (e) { bad(e.message) } } if (c.charCodeAt(0) < 32) bad('unescaped control'); if (c === '\\') p++ } bad('unterminated string') }
  function value(depth) {
    check(depth <= 64 && ++nodes <= 1000000, 'INPUT_TOO_LARGE', subject + ' complexity', 'depth64/nodes1000000', depth + '/' + nodes); ws(); const c = s[p]
    if (c === '"') return str()
    if (c === '{') { p++; ws(); const o = Object.create(null), keys = new Set(); if (s[p] === '}') { p++; return o } for (;;) { if (s[p] !== '"') bad('key required'); const k = str(); check(!keys.has(k), 'SCHEMA_UNSUPPORTED', subject + ' duplicate key', 'unique key', k); keys.add(k); ws(); if (s[p++] !== ':') bad('colon required'); o[k] = value(depth + 1); ws(); const next = s[p++]; if (next === '}') return o; if (next !== ',') bad('comma required'); ws() } }
    if (c === '[') { p++; ws(); const a = []; if (s[p] === ']') { p++; return a } for (;;) { a.push(value(depth + 1)); ws(); const next = s[p++]; if (next === ']') return a; if (next !== ',') bad('comma required') } }
    for (const [lit, v] of [['true', true], ['false', false], ['null', null]]) if (s.startsWith(lit, p)) { p += lit.length; return v }
    const m = s.slice(p).match(/^-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?/); if (m) { p += m[0].length; const n = Number(m[0]); if (!Number.isFinite(n)) bad('nonfinite number'); return n } bad('unexpected token')
  }
  const x = value(0); ws(); if (p !== s.length) bad('trailing data'); return x
}
function rawPath(x, subject, absolute = true) {
  text(x, subject, 4096); const s = x.replaceAll('\\', '/').replace(/\/$/, '')
  const isAbsolute = /^(?:[A-Za-z]:\/|\/)/.test(s)
  check(!absolute || isAbsolute, 'PATH_INVALID', subject, 'explicit absolute metadata path', x)
  const parts = s.replace(/^[A-Za-z]:\//, '').replace(/^\//, '').split('/')
  check(parts.every(v => v && v !== '.' && v !== '..' && !/[. ]$/.test(v)), 'PATH_INVALID', subject, 'non-traversing metadata path', x); return s
}
function rawRelative(x, root, subject) { const p = rawPath(x, subject), r = rawPath(root, subject + ' root'); check(p.startsWith(r + '/'), 'PATH_INVALID', subject, 'file below recorded repo root', x); return relative(p.slice(r.length + 1), subject) }
function rawDigest(x, subject, max = FILE) { shape(x, ['bytes', 'sha256'], subject); return digestRow({ size: x.bytes, sha256: x.sha256 }, subject, max) }
function metadataFile(x, subject) { shape(x, ['path', 'bytes', 'sha256'], subject); rawPath(x.path, subject + ' metadata path', false); return digestRow({ size: x.bytes, sha256: x.sha256 }, subject, TOTAL) }
function normalizedArg(x, roots) {
  text(x, 'effective argument', 4096); const s = x.replaceAll('\\', '/')
  if (!/^(?:[A-Za-z]:\/|\/)/.test(s)) return x
  const p = rawPath(x, 'effective argument')
  for (const [name, root] of Object.entries(roots).sort((a, b) => b[1].length - a[1].length)) if (p === root || p.startsWith(root + '/')) return '$' + '{' + name + '}' + p.slice(root.length)
  fail('REPRODUCIBILITY_MISMATCH', 'effective argument', 'explicit recorded root token', x)
}
function receiptRoots(r) {
  const cwd = rawPath(r.cwd, 'receipt cwd'), exe = rawPath(r.exe, 'receipt Node'), i = r.args.indexOf('--tools')
  check(i >= 0 && i + 1 < r.args.length, 'REPRODUCIBILITY_MISMATCH', 'compiler argv', 'explicit --tools', r.args)
  const compiler = rawPath(r.args[i + 1], 'recorded compiler')
  return { repo: cwd, output: rawPath(r.explicitRoots.outRoot, 'recorded output'), node: exe.slice(0, exe.lastIndexOf('/')), compiler: compiler.slice(0, compiler.lastIndexOf('/')) }
}
function stableValue(v, subject) {
  text(v, subject, 4096)
  check(!v.includes(String.fromCharCode(92)) && !v.startsWith('/') && !/(?:^|[\s=])(?:[A-Za-z]:\/|\/)/.test(v) && !/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/.test(v), 'PATH_INVALID', subject, 'stable relative/root-token value without raw date or absolute path', v)
  check([...v.matchAll(/\$\{([^}]+)\}/g)].every(x => ['repo', 'node', 'compiler', 'output'].includes(x[1])), 'PATH_INVALID', subject, 'known root token', v)
  if (v.startsWith('$' + '{')) { const m = v.match(/^\$\{(?:repo|node|compiler|output)\}(?:\/(.*))?$/); check(m, 'PATH_INVALID', subject, 'root token plus relative suffix', v); if (m[1] !== undefined) relative(m[1], subject + ' suffix') }
}
function execution(x) {
  shape(x, ['nodeVersion', 'platform', 'architecture', 'argv', 'settings'], 'execution'); for (const k of ['nodeVersion', 'platform', 'architecture']) text(x[k], 'execution ' + k, 100)
  for (const a of array(x.argv, 256, 'ordered argv')) stableValue(a, 'ordered argument')
  check(plain(x.settings), 'SCHEMA_UNSUPPORTED', 'execution settings', 'scalar Record', typeof x.settings)
  for (const [k, v] of Object.entries(x.settings)) { text(k, 'setting key', 240); check(v === null || ['string', 'boolean'].includes(typeof v) || typeof v === 'number' && Number.isFinite(v), 'SCHEMA_UNSUPPORTED', 'setting ' + k, 'finite scalar', typeof v); if (typeof v === 'string') stableValue(v, 'setting ' + k) }
}
function inputHash(d) { return canonicalHash({ pipeline: PIPELINE, inputs: d.inputs.map(({ id, root, path, role, bytes, packageId }) => ({ id, root, path, role, bytes, packageId })), packages: d.packages.map(({ id, ecosystem, name, version, license, sourceIdentitySha256 }) => ({ id, ecosystem, name, version, license, sourceIdentitySha256 })), adaptations: d.adaptations, execution: d.execution }) }

/** Pure data/Buffer normalization. The returned map is preparation material, NOT a captured snapshot. */
function normalizeGeneratedComponentEvidence(p) {
  shape(p, ['declaration', 'materialBytes', 'sourceBytes', 'rawTrace', 'rawProofs', 'rawReceipts', 'componentBytes', 'runBytes', 'verifierBytes'], 'normalization arguments')
  check(p.materialBytes instanceof Map && p.sourceBytes instanceof Map, 'SCHEMA_UNSUPPORTED', 'actual byte maps', 'Map instances', 'missing Map')
  const d = clone(p.declaration); shape(d, ['inputs', 'packages', 'associations', 'adaptations', 'execution'], 'declaration'); execution(d.execution)
  const component = digest(buffer(p.componentBytes, TOTAL, 'component')); check(component.size > 0, 'REPRODUCIBILITY_MISMATCH', 'table bytes', 'nonempty actual table', component.size)
  shape(p.runBytes, ['A', 'B'], 'run Buffers'); for (const label of ['A', 'B']) { buffer(p.runBytes[label], TOTAL, 'run ' + label); check(p.componentBytes.equals(p.runBytes[label]), 'REPRODUCIBILITY_MISMATCH', 'actual run ' + label + ' bytes', component, digest(p.runBytes[label])) }
  const verifier = digest(buffer(p.verifierBytes, LIVE, 'current verifier bytes')), contents = new Map(), cases = new Map(); let total = 0
  function store(name, b, expected, code = 'SOURCE_IDENTITY_MISMATCH') {
    relative(name, 'material path'); check(!['generated/components.v1.json', 'components.tbl', 'INCOMPLETE.txt'].some(x => x.toLowerCase() === name.toLowerCase()), 'PATH_INVALID', 'material reserved path', 'ordinary non-control material name', name); buffer(b, FILE, 'material ' + name); const actual = digest(b); if (expected) equal(expected, actual, code, 'material ' + name)
    const old = cases.get(name.toLowerCase()); check(!old || old === name, 'PATH_INVALID', 'material case collision', old || name, name); cases.set(name.toLowerCase(), name)
    if (contents.has(name)) equal(digest(contents.get(name)), actual, 'MATERIAL_CONFLICT', 'same material ' + name)
    else { check(contents.size < MAX && total + b.length <= TOTAL, 'INPUT_TOO_LARGE', 'transported material set', 'files4096/bytes33554432', (contents.size + 1) + '/' + (total + b.length)); contents.set(name, Buffer.from(b)); total += b.length }
    return { path: name, ...actual }
  }
  const fromRef = (ref, code = 'SOURCE_IDENTITY_MISMATCH') => { fileRow(ref, 'source material'); const b = p.materialBytes.get(ref.path); check(Buffer.isBuffer(b), code, 'available material ' + ref.path, 'actual transported source bytes', 'missing'); store(ref.path, b, ref, code); return b }
  const byId = new Map(), byPath = new Map()
  for (const x of array(d.inputs, MAX, 'inputs')) {
    shape(x, ['id', 'root', 'path', 'role', 'bytes', 'packageId', 'snapshot'], 'input'); id(x.id, 'input ID'); id(x.root, 'input root'); relative(x.path, 'input path'); check(ROLES.has(x.role), 'SCHEMA_UNSUPPORTED', 'input role', [...ROLES], x.role)
    const limit = ['node-executable', 'compiler-executable'].includes(x.role) ? EXE : LIVE
    digestRow(x.bytes, 'input ' + x.id, limit); check(!byId.has(x.id), 'SCHEMA_UNSUPPORTED', 'input ID duplication', 'distinct IDs', x.id); byId.set(x.id, x)
    const key = x.root + '/' + x.path, old = byPath.get(key.toLowerCase()); check(!old || old.key === key, 'PATH_INVALID', 'source case collision', old?.key || key, key); if (old) equal(old.input.bytes, x.bytes, 'MATERIAL_CONFLICT', 'same source path'); else byPath.set(key.toLowerCase(), { key, input: x })
    const b = p.sourceBytes.get(x.id); check(Buffer.isBuffer(b), 'SOURCE_VERIFICATION_PENDING', 'actual supplied source ' + x.id, 'actual Buffer', 'missing'); buffer(b, limit, 'source ' + x.id); equal(x.bytes, digest(b), 'SOURCE_IDENTITY_MISMATCH', 'actual source ' + x.id)
    if (x.packageId !== null) id(x.packageId, 'input contributor')
    if (x.snapshot !== null) { equal(x.bytes, x.snapshot, 'SOURCE_IDENTITY_MISMATCH', 'snapshot ' + x.id); fromRef(x.snapshot, x.role === 'license-original' ? 'ORIGINAL_HASH_MISMATCH' : 'SOURCE_IDENTITY_MISMATCH') }
  }
  const one = role => { const rows = d.inputs.filter(x => x.role === role); check(rows.length === 1, 'SOURCE_VERIFICATION_PENDING', role, 'exactly one actual input', rows.length); return rows[0] }
  for (const role of ['producer', 'js-encoder', 'radio-lowering', 'node-executable', 'compiler-executable', 'follower-original', 'rust-driver', 'css-parser', 'table-encoder', 'source-verifier', 'manifest', 'lock', 'license-original', 'import-helper']) check(d.inputs.some(x => x.role === role), 'SOURCE_VERIFICATION_PENDING', 'required role ' + role, 'actual declared input', 'missing')
  for (const [role, name] of ENTRIES) { const x = one(role); check(x.root === 'repo' && x.path === name, 'SOURCE_VERIFICATION_PENDING', 'required entry ' + role, name, x.path) }
  for (const [role, location] of [['rust-driver', 'backend/crates/crabpad-tools/src/styles.rs'], ['css-parser', 'backend/crates/crabpad-stylec/src/css.rs'], ['table-encoder', 'backend/crates/crabpad-stylec/src/table.rs']]) check(d.inputs.some(x => x.role === role && x.root === 'repo' && x.path === location), 'SOURCE_VERIFICATION_PENDING', 'required entry ' + role, 'repo/' + location, d.inputs.filter(x => x.role === role).map(x => x.root + '/' + x.path))
  one('node-executable'); const compiler = one('compiler-executable'), named = new Map(), owners = new Map()
  check(array(d.packages, 768, 'packages').length === 4, 'MATERIAL_CONFLICT', 'contributors', 'exactly four', d.packages.length)
  for (const pkg of d.packages) {
    shape(pkg, ['id', 'ecosystem', 'name', 'version', 'license', 'source', 'sourceIdentitySha256'], 'package'); id(pkg.id, 'package ID'); const spec = SPECS.get(pkg.name)
    check(spec && pkg.ecosystem === 'npm' && pkg.version === spec[1] && pkg.license === 'MIT' && !named.has(pkg.name) && !owners.has(pkg.id), 'MATERIAL_CONFLICT', 'four contributor identities', [...SPECS.keys()], pkg.name + '@' + pkg.version); named.set(pkg.name, pkg); owners.set(pkg.id, pkg)
    const s = pkg.source; shape(s, ['manifest', 'lockDocument', 'lockKey', 'lockEntry', 'resolved', 'integrity', 'gitHead'], 'package source'); relative(s.lockKey, 'selected lock key'); text(s.resolved, 'selected resolved', 4096); text(s.integrity, 'selected integrity', 4096); check(s.gitHead === null || typeof s.gitHead === 'string' && /^[0-9a-f]{40}$/.test(s.gitHead), 'MATERIAL_CONFLICT', 'selected gitHead', 'actual full revision or null', s.gitHead)
    const manifest = parseJSON(fromRef(s.manifest), 'full manifest'), lock = parseJSON(fromRef(s.lockDocument), 'full UI lock'), selected = fromRef(s.lockEntry)
    check(plain(manifest) && manifest.name === pkg.name && manifest.version === pkg.version && manifest.license === pkg.license, 'MATERIAL_CONFLICT', 'parsed manifest identity', pkg.name + '@' + pkg.version + '/MIT', manifest)
    check(plain(lock) && [2, 3].includes(lock.lockfileVersion) && plain(lock.packages) && Object.hasOwn(lock.packages, s.lockKey), 'MATERIAL_CONFLICT', 'selected full lock', s.lockKey, 'missing/malformed key')
    const entry = lock.packages[s.lockKey]; check(plain(entry), 'MATERIAL_CONFLICT', 'actual selected archive entry', 'selected object', entry)
    check(/^sha(?:256|384|512)-[A-Za-z0-9+/]+={0,2}$/.test(s.integrity), 'MATERIAL_CONFLICT', 'selected archive integrity', 'SRI sha256/sha384/sha512 syntax', s.integrity)
    check(manifest.gitHead == null || entry.gitHead == null || manifest.gitHead === entry.gitHead, 'MATERIAL_CONFLICT', 'manifest/selected lock revision', manifest.gitHead, entry.gitHead)
    for (const revision of [manifest.gitHead, entry.gitHead]) if (revision != null) check(typeof revision === 'string' && /^[0-9a-f]{40}$/.test(revision), 'MATERIAL_CONFLICT', 'selected full revision', 'lowercase full 40-character revision', revision)
    check(selected.equals(Buffer.from(canonicalJSON(entry))) && (entry.name === undefined || entry.name === pkg.name) && entry.version === pkg.version && (entry.license === undefined || entry.license === pkg.license) && entry.resolved === s.resolved && entry.integrity === s.integrity && (manifest.gitHead ?? entry.gitHead ?? null) === s.gitHead, 'MATERIAL_CONFLICT', 'actual selected archive identity', s, entry)
    const computed = canonicalHash({ ecosystem: 'npm', name: pkg.name, version: pkg.version, manifest: digest(fromRef(s.manifest)), resolved: s.resolved, integrity: s.integrity, gitHead: s.gitHead }); check(computed === pkg.sourceIdentitySha256, 'MATERIAL_CONFLICT', 'npm source identity', computed, pkg.sourceIdentitySha256)
    const manifests = d.inputs.filter(x => x.role === 'manifest' && x.packageId === pkg.id && x.snapshot?.path === s.manifest.path), locks = d.inputs.filter(x => x.role === 'lock' && x.snapshot?.path === s.lockDocument.path)
    check(manifests.length === 1 && locks.some(x => x.root === manifests[0].root && path.posix.join(path.posix.dirname(x.path), s.lockKey, 'package.json') === manifests[0].path), 'MATERIAL_CONFLICT', 'manifest/lock live input association', 'selected current manifest in full lock', pkg.name)
  }
  for (const x of d.inputs) check(x.packageId === null || owners.has(x.packageId), 'MATERIAL_CONFLICT', 'input owner ' + x.id, 'one of four contributors or null context', x.packageId)
  check(array(d.associations, 64, 'associations').length === 4, 'MATERIAL_CONFLICT', 'original associations', 4, d.associations.length); const associated = new Set()
  for (const a of d.associations) {
    shape(a, ['packageId', 'componentPath', 'role', 'originals'], 'association'); const pkg = owners.get(a.packageId), spec = pkg && SPECS.get(pkg.name)
    check(pkg && !associated.has(a.packageId) && a.componentPath === COMPONENT && a.role === spec[2] && Array.isArray(a.originals) && a.originals.length === 1, 'MATERIAL_CONFLICT', 'distinct original association', 'one exact association per contributor', a); associated.add(a.packageId)
    const o = a.originals[0]; check(o.path === 'texts/' + spec[3] + '.txt' && o.size === 1065 && o.sha256 === spec[3], 'ORIGINAL_HASH_MISMATCH', 'full original association', '1065/' + spec[3], o); fromRef(o, 'ORIGINAL_HASH_MISMATCH')
    const inputs = d.inputs.filter(x => x.role === 'license-original' && x.packageId === pkg.id && x.snapshot?.path === o.path); check(inputs.length === 1, 'SOURCE_VERIFICATION_PENDING', 'full original live input', 'one per contributor', pkg.name); equal(inputs[0].bytes, o, 'ORIGINAL_HASH_MISMATCH', 'full original input')
  }
  const naive = named.get('naive-ui'), manifestInput = d.inputs.find(x => x.role === 'manifest' && x.packageId === naive.id), base = path.posix.dirname(manifestInput.path), styleRows = d.inputs.filter(x => x.role === 'style-module')
  check(styleRows.length === 33 && styleRows.every(x => x.root === 'repo' && x.packageId === naive.id) && canonicalJSON(styleRows.map(x => path.posix.relative(base, x.path))) === canonicalJSON(STYLES), 'SOURCE_VERIFICATION_PENDING', 'fixed style set', '33 exact naive entries', styleRows.map(x => x.path))
  const declaredEntries = d.inputs.filter(x => ['producer', 'js-encoder', 'radio-lowering', 'style-module'].includes(x.role)).map(x => x.id)
  check(array(d.adaptations, MAX, 'adaptations').length === 1, 'MATERIAL_CONFLICT', 'Follower adaptation', 'one explicit inline GLUE adaptation', d.adaptations.length)
  const a = d.adaptations[0]; shape(a, ['id', 'ownerPackageId', 'originalInputId', 'nativeInputIds', 'description'], 'adaptation'); id(a.id, 'adaptation ID'); text(a.description, 'adaptation description', 4096)
  const follower = byId.get(a.originalInputId), native = array(a.nativeInputIds, MAX, 'native IDs'), vueuc = named.get('vueuc'), vueucManifest = d.inputs.find(x => x.role === 'manifest' && x.packageId === vueuc.id)
  check(a.ownerPackageId === vueuc.id && follower?.role === 'follower-original' && follower.packageId === vueuc.id && follower.snapshot !== null && follower.path === path.posix.join(path.posix.dirname(vueucManifest.path), 'es/binder/src/Follower.js') && new Set(native).size === native.length && native.some(x => byId.get(x)?.role === 'producer') && native.every(x => ['producer', 'native-glue'].includes(byId.get(x)?.role)), 'MATERIAL_CONFLICT', 'inline Follower association', 'actual Follower.js comparison and existing GLUE-bearing producer', a)
  const inputsSha256 = inputHash(d), rawDoc = p.rawTrace; shape(rawDoc, ['path', 'data'], 'raw trace reference'); const rawTraceRef = store(rawDoc.path, rawDoc.data), raw = parseJSON(rawDoc.data, 'raw module trace')
  shape(raw, ['schemaVersion', 'mechanism', 'node', 'execPath', 'repo', 'exitCode', 'closedNormally', 'attempted', 'eventCount', 'dropped', 'maxEvents', 'events'], 'raw trace', ['coverage'])
  check(raw.schemaVersion === 1 && raw.mechanism === 'node:module.registerHooks synchronous load around nextLoad', 'SCHEMA_UNSUPPORTED', 'raw trace schema', 'registerHooks schema1', raw.schemaVersion + '/' + raw.mechanism)
  rawPath(raw.repo, 'recorded repo'); rawPath(raw.execPath, 'recorded Node'); check(raw.node === d.execution.nodeVersion && raw.exitCode === 0 && raw.closedNormally === true && raw.dropped === 0, 'SOURCE_VERIFICATION_PENDING', 'raw trace normal close', 'same Node/exit0/closed/zero drops', raw.node + '/' + raw.exitCode + '/' + raw.closedNormally + '/' + raw.dropped)
  const rawEvents = array(raw.events, EVENTS, 'raw events'); integer(raw.maxEvents, EVENTS, 'raw trace maximum'); check(raw.eventCount === rawEvents.length && raw.attempted === rawEvents.length && rawEvents.length <= raw.maxEvents, 'SOURCE_VERIFICATION_PENDING', 'actual trace row count', rawEvents.length, raw.eventCount + '/' + raw.attempted)
  const observed = new Map(), events = rawEvents.map((e, i) => {
    shape(e, ['url', 'path', 'sourceBytes', 'sourceSha256', 'fileSourceCovered'], 'raw event', ['format']); const eventId = 'event-' + String(i).padStart(6, '0'), format = e.format ?? null
    check(['module', 'commonjs', 'json', 'builtin', null].includes(format), 'SOURCE_VERIFICATION_PENDING', 'raw event format', 'supported format or null', format)
    if (e.path === null) { check(typeof e.url === 'string' && /^node:[A-Za-z0-9_./-]+$/.test(e.url) && e.sourceBytes === null && e.sourceSha256 === null && typeof e.fileSourceCovered === 'boolean', 'SOURCE_VERIFICATION_PENDING', 'builtin source identity', 'node builtin with null source', e); return { id: eventId, inputId: null, builtin: e.url, format, returnedSource: null } }
    const rel = rawRelative(e.path, raw.repo, 'observed file'), x = byPath.get(('repo/' + rel).toLowerCase())?.input
    check(x && x.root === 'repo' && x.path === rel && e.fileSourceCovered === true, 'SOURCE_VERIFICATION_PENDING', 'observed module source', 'declared exact resolved repo file', rel)
    let url; try { url = new URL(e.url) } catch (error) { fail('SOURCE_VERIFICATION_PENDING', 'module URL', 'matching ordinary file URL', e.url) }
    let pathname; try { pathname = decodeURIComponent(url.pathname) } catch (error) { fail('SOURCE_VERIFICATION_PENDING', 'module URL encoding', 'valid encoding', e.url) }
    if (/^\/[A-Za-z]:\//.test(pathname)) pathname = pathname.slice(1)
    check(url.protocol === 'file:' && !url.hostname && !url.search && !url.hash && rawPath(pathname, 'module URL path') === rawPath(e.path, 'module path'), 'SOURCE_VERIFICATION_PENDING', 'module URL/path', e.path, e.url)
    const returnedSource = digestRow({ size: e.sourceBytes, sha256: e.sourceSha256 }, 'raw returned source', LIVE); equal(x.bytes, returnedSource, 'SOURCE_IDENTITY_MISMATCH', 'observed source ' + x.id)
    if (observed.has(x.id)) equal(observed.get(x.id), returnedSource, 'SOURCE_IDENTITY_MISMATCH', 'repeated source'); observed.set(x.id, returnedSource)
    return { id: eventId, inputId: x.id, builtin: null, format, returnedSource }
  })
  check(declaredEntries.every(x => observed.has(x)), 'SOURCE_VERIFICATION_PENDING', 'required actual module loads', declaredEntries, declaredEntries.filter(x => !observed.has(x)))
  const trace = { schemaVersion: 2, kind: 'generated-module-trace', pipeline: PIPELINE, binding: BINDING, raw: rawTraceRef, inputsSha256, verifier, nodeVersion: raw.node, declaredEntries, normallyClosed: true, droppedEvents: 0, events }
  const traceRef = store('evidence/module-trace.v2.json', Buffer.from(canonicalJSON(trace))), proofRefs = [], proofFiles = [], proven = new Set()
  for (const [i, doc] of array(p.rawProofs, MAX, 'raw proofs').entries()) {
    shape(doc, ['path', 'data'], 'raw proof reference'); const rawRef = store(doc.path, doc.data), proof = parseJSON(doc.data, 'raw module disk proof')
    shape(proof, ['schemaVersion', 'status', 'started', 'finished', 'input', 'traceIdentity', 'checked', 'matched', 'results'], 'raw source proof', ['fullOSAndNonmoduleReadClosureVerified'])
    check(proof.schemaVersion === 1 && (!Object.hasOwn(proof, 'fullOSAndNonmoduleReadClosureVerified') || proof.fullOSAndNonmoduleReadClosureVerified === false), 'SCHEMA_UNSUPPORTED', 'raw proof scope/schema', 'schema1/known optional scopefalse', proof.schemaVersion + '/' + proof.fullOSAndNonmoduleReadClosureVerified)
    text(proof.status, 'raw proof diagnostic status', 4096); text(proof.started, 'raw proof start', 100); text(proof.finished, 'raw proof finish', 100); shape(proof.input, ['path', 'sha256'], 'raw proof input'); rawPath(proof.input.path, 'proof input metadata', false); digestRow({ size: 0, sha256: proof.input.sha256 }, 'proof input metadata hash')
    shape(proof.traceIdentity, ['bytes', 'sha256', 'eventCount'], 'proof trace identity'); equal(rawTraceRef, { size: proof.traceIdentity.bytes, sha256: proof.traceIdentity.sha256 }, 'SOURCE_VERIFICATION_PENDING', 'raw proof trace bytes'); check(proof.traceIdentity.eventCount === events.length, 'SOURCE_VERIFICATION_PENDING', 'proof trace event count', events.length, proof.traceIdentity.eventCount)
    const results = array(proof.results, MAX, 'raw proof results'); check(proof.checked === results.length && proof.matched === results.length, 'SOURCE_VERIFICATION_PENDING', 'raw proof row count', results.length, proof.checked + '/' + proof.matched)
    const files = results.map(row => {
      shape(row, ['path', 'expected', 'observed', 'match'], 'raw proof file'); const rel = /^(?:[A-Za-z]:[\\/]|\/)/.test(row.path) ? rawRelative(row.path, raw.repo, 'raw proof path') : relative(row.path, 'raw proof path'), x = byPath.get(('repo/' + rel).toLowerCase())?.input
      shape(row.observed, ['bytes', 'sha256', 'exists'], 'raw observed file'); const returnedSource = rawDigest(row.expected, 'raw expected source', LIVE), disk = digestRow({ size: row.observed.bytes, sha256: row.observed.sha256 }, 'raw observed source', LIVE)
      check(x && x.path === rel && observed.has(x.id) && !proven.has(x.id) && row.match === true && row.observed.exists === true, 'SOURCE_VERIFICATION_PENDING', 'one real proof per observed file', 'present matched unique observed source', rel)
      equal(returnedSource, disk, 'SOURCE_IDENTITY_MISMATCH', 'raw source/disk'); equal(observed.get(x.id), returnedSource, 'SOURCE_IDENTITY_MISMATCH', 'raw trace/proof'); equal(x.bytes, disk, 'SOURCE_IDENTITY_MISMATCH', 'current supplied file/proof'); proven.add(x.id)
      return { inputId: x.id, returnedSource, disk }
    })
    proofFiles.push(...files); const normalized = { schemaVersion: 2, kind: 'generated-source-proof', binding: BINDING, raw: rawRef, trace: digest(contents.get(traceRef.path)), inputsSha256, verifier, files }
    proofRefs.push(store('evidence/source-proof-' + String(i + 1).padStart(2, '0') + '.v2.json', Buffer.from(canonicalJSON(normalized))))
  }
  check(proven.size === observed.size && [...observed.keys()].every(x => proven.has(x)), 'SOURCE_VERIFICATION_PENDING', 'exact observed-file proof union', [...observed.keys()], [...proven])
  shape(p.rawReceipts, ['A', 'B'], 'raw A/B receipts'); const runs = []
  for (const label of ['A', 'B']) {
    const doc = p.rawReceipts[label]; shape(doc, ['path', 'data'], 'raw receipt reference'); const ref = store(doc.path, doc.data), r = parseJSON(doc.data, 'raw receipt ' + label)
    shape(r, ['status', 'attempt', 'run', 'exe', 'args', 'cwd', 'TEMP', 'TMP', 'explicitRoots', 'trace', 'started', 'noRetry', 'finished', 'generatorInvocations', 'exitCode', 'signal', 'error', 'stdout', 'stderr', 'artifact', 'diagnostic', 'compilerBefore', 'compilerAfter', 'inputChanges', 'artifactMatchesInherited', 'legalOrHistoricGenerationClearanceClaimed', 'noInheritedTableOverwrite'], 'raw receipt')
    text(r.status, 'receipt diagnostic status', 4096); text(r.started, 'receipt start', 100); text(r.finished, 'receipt finish', 100)
    check(r.run === label.toLowerCase() && r.exitCode === 0 && r.signal === null && r.error === null && r.attempt === 1 && r.noRetry === true && r.generatorInvocations === 1 && r.noInheritedTableOverwrite === true && r.legalOrHistoricGenerationClearanceClaimed === false && r.artifactMatchesInherited === true && Array.isArray(r.inputChanges) && r.inputChanges.length === 0, 'REPRODUCIBILITY_MISMATCH', 'raw ' + label + ' outcome', 'single successful no-retry/no-change/no-clearance run', r.run + '/' + r.exitCode)
    equal(component, metadataFile(r.artifact, 'raw artifact'), 'REPRODUCIBILITY_MISMATCH', 'actual output artifact'); metadataFile(r.stdout, 'raw stdout'); metadataFile(r.stderr, 'raw stderr'); metadataFile(r.diagnostic, 'raw diagnostic'); equal(compiler.bytes, rawDigest(r.compilerBefore, 'compiler before', EXE), 'REPRODUCIBILITY_MISMATCH', 'compiler before'); equal(compiler.bytes, rawDigest(r.compilerAfter, 'compiler after', EXE), 'REPRODUCIBILITY_MISMATCH', 'compiler after')
    shape(r.trace, ['path', 'bytes', 'sha256', 'node', 'eventCount', 'closedNormally', 'dropped', 'expectedEntryCount', 'missingExpectedModuleEntries', 'uncoveredFileLoads', 'error', 'traceShapeHealthy', 'returnedSourceVsDiskVerification', 'allOSAndNonmoduleReadClosureVerified'], 'raw receipt trace'); rawPath(r.trace.path, 'trace metadata path', false); equal(rawTraceRef, { size: r.trace.bytes, sha256: r.trace.sha256 }, 'REPRODUCIBILITY_MISMATCH', 'same actual A/B raw trace')
    check(r.trace.node === raw.node && r.trace.eventCount === events.length && r.trace.closedNormally === true && r.trace.dropped === 0 && r.trace.expectedEntryCount === declaredEntries.length && Array.isArray(r.trace.missingExpectedModuleEntries) && !r.trace.missingExpectedModuleEntries.length && Array.isArray(r.trace.uncoveredFileLoads) && !r.trace.uncoveredFileLoads.length && r.trace.error === null && r.trace.traceShapeHealthy === true && r.trace.allOSAndNonmoduleReadClosureVerified === false, 'REPRODUCIBILITY_MISMATCH', 'raw receipt parsed trace closure', 'same parsed exact trace/required entries/scopefalse', r.trace)
    text(r.trace.returnedSourceVsDiskVerification, 'immutable pending diagnostic', 4096); shape(r.explicitRoots, ['uiRoot', 'naiveRoot', 'outRoot'], 'explicit roots'); for (const v of array(r.args, 256, 'raw ordered args')) text(v, 'raw arg', 4096)
    check(rawPath(r.cwd, 'receipt repo') === rawPath(raw.repo, 'trace repo') && rawPath(r.exe, 'receipt Node') === rawPath(raw.execPath, 'trace Node'), 'REPRODUCIBILITY_MISMATCH', 'raw receipt/trace roots', raw.repo + '/' + raw.execPath, r.cwd + '/' + r.exe)
    const roots = receiptRoots(r), location = input => '$' + '{' + input.root + '}/' + input.path
    const ordered = r.args.map(x => normalizedArg(x, roots)); check(canonicalJSON(ordered, 'argv') === canonicalJSON(d.execution.argv, 'argv'), 'REPRODUCIBILITY_MISMATCH', 'ordered effective argv', d.execution.argv, ordered)
    check(r.args.indexOf('--tools') >= 0 && r.args.lastIndexOf('--tools') === r.args.indexOf('--tools'), 'SOURCE_VERIFICATION_PENDING', 'executed compiler argument', 'one explicit --tools path', r.args)
    for (const [role, executed] of [['node-executable', r.exe], ['compiler-executable', r.args[r.args.indexOf('--tools') + 1]]]) { const input = one(role), expected = normalizedArg(executed, roots); check(location(input) === expected, 'SOURCE_VERIFICATION_PENDING', 'executed input location ' + role, expected, location(input)) }
    const preload = r.args.indexOf('--require')
    check(preload >= 0 && preload + 1 < r.args.length && r.args.lastIndexOf('--require') === preload, 'SOURCE_VERIFICATION_PENDING', 'executed source-verifier argument', 'one explicit --require path', r.args)
    const hook = normalizedArg(r.args[preload + 1], roots)
    check(d.inputs.some(x => x.role === 'source-verifier' && location(x) === hook), 'SOURCE_VERIFICATION_PENDING', 'executed source-verifier location', hook, d.inputs.filter(x => x.role === 'source-verifier').map(location))
    const expectedSettings = {}
    for (const [key, value] of [['CRABPAD_UI_ROOT', r.explicitRoots.uiRoot], ['CRABPAD_NAIVE_ROOT', r.explicitRoots.naiveRoot], ['CRABPAD_OUT_ROOT', r.explicitRoots.outRoot], ['TEMP', r.TEMP], ['TMP', r.TMP]]) {
      expectedSettings[key] = normalizedArg(rawPath(value, 'raw effective setting ' + key), roots)
    }
    for (const [key, expected] of Object.entries(expectedSettings)) {
      check(Object.hasOwn(d.execution.settings, key) && d.execution.settings[key] === expected, 'REPRODUCIBILITY_MISMATCH', 'effective setting ' + key, expected, d.execution.settings[key])
    }
    const receipt = { schemaVersion: 1, kind: 'generated-run-receipt', pipeline: PIPELINE, binding: BINDING, raw: ref, label, exitCode: 0, signal: null, error: null, inputsSha256, output: component, trace: digest(contents.get(traceRef.path)), verifier, execution: d.execution }
    const receiptRef = store('evidence/run-' + label.toLowerCase() + '.v1.json', Buffer.from(canonicalJSON(receipt))); runs.push({ label, receipt: receiptRef, exitCode: 0, inputsSha256, output: component })
  }
  const verification = { state: 'UNVERIFIED', traceSchemaVersion: 2, trace: traceRef, sourceProofs: proofRefs, verifier, events: events.length, declaredEntries, fileLoads: events.filter(x => x.inputId !== null).length, verifiedFiles: proven.size, normallyClosed: true, droppedEvents: 0, returnedSourceDisk: 'VERIFIED' }
  const runEvidence = { schemaVersion: 1, kind: 'generated-components', status: STATUS, licensesComplete: false, component: { path: COMPONENT, ...component }, pipeline: PIPELINE, ...d, inputsSha256, derivationSha256: canonicalHash({ pipeline: PIPELINE, inputsSha256, component: { path: COMPONENT, ...component }, associations: d.associations, verification: { state: verification.state, traceSchemaVersion: 2, verifier, declaredEntries, events, sourceProofs: proofFiles, normallyClosed: true, droppedEvents: 0, returnedSourceDisk: 'VERIFIED' } }), reproduction: { runs, byteEqual: true }, verification, scope: 'DECLARED_COMPONENT_PIPELINE', allInputsAudited: false, semanticOriginalAudited: false, missing: [] }
  check(Buffer.byteLength(canonicalJSON(runEvidence)) <= FILE, 'INPUT_TOO_LARGE', 'draft companion bytes', FILE, Buffer.byteLength(canonicalJSON(runEvidence)))
  return { runEvidence, contents }
}

function noLinks(file, directory = false) {
  const absolute = path.resolve(file), root = path.parse(absolute).root, parts = absolute.slice(root.length).split(path.sep).filter(Boolean); let at = root
  for (const name of parts) { at = path.join(at, name); let s; try { s = fs.lstatSync(at) } catch (e) { fail('INPUT_NOT_FOUND', 'explicit input ' + at, 'existing ordinary path', e.code) } check(!s.isSymbolicLink(), 'PATH_INVALID', 'linked input ' + at, 'ordinary nonlinked path', 'link/junction'); if (at !== absolute) check(s.isDirectory(), 'PATH_INVALID', 'input ancestor ' + at, 'ordinary directory', 'non-directory') }
  const s = fs.lstatSync(absolute); check(directory ? s.isDirectory() : s.isFile() && s.nlink === 1, 'PATH_INVALID', absolute, directory ? 'ordinary directory' : 'ordinary single-link file', 'nonordinary path'); return s
}
function readPlain(file, max = LIVE) {
  noLinks(file); let fd
  try { fd = fs.openSync(file, fs.constants.O_RDONLY | (fs.constants.O_NOFOLLOW || 0)); const before = fs.fstatSync(fd); check(before.isFile() && before.nlink === 1 && before.size <= max, before.size > max ? 'INPUT_TOO_LARGE' : 'PATH_INVALID', file, 'single ordinary file <= ' + max, before.size); const b = fs.readFileSync(fd), after = fs.fstatSync(fd); check(before.size === after.size && before.mtimeMs === after.mtimeMs && b.length === before.size, 'SOURCE_IDENTITY_MISMATCH', 'input changed during read ' + file, before.size + '/' + before.mtimeMs, after.size + '/' + after.mtimeMs); noLinks(file); return b } catch (e) { if (e.issues) throw e; fail('INPUT_NOT_FOUND', file, 'readable ordinary file', e.code || e.message) } finally { if (fd !== undefined) fs.closeSync(fd) }
}
function verifyAggregate(doc, traceDoc, proofDocs) {
  const a = parseJSON(doc.data, 'completed proof aggregate'), t = parseJSON(traceDoc.data, 'aggregate raw trace')
  shape(a, ['schemaVersion', 'status', 'traceIdentity', 'runs', 'sameRawTraceBytes', 'eventCountPerRun', 'observedFileLoadsPerRun', 'uniqueFileSources', 'checked', 'matched', 'builtinLoadsPerRun', 'independentProofs', 'allOSAndNonmoduleReadClosureVerified', 'historicGenerationAuthenticated', 'legalClearanceClaimed'], 'completed proof aggregate')
  const count = t.events.filter(x => x.path !== null).length, unique = new Set(t.events.filter(x => x.path !== null).map(x => x.path)).size
  check(a.schemaVersion === 1 && a.sameRawTraceBytes === true && canonicalJSON(a.runs, 'runs') === '["a","b"]' && a.allOSAndNonmoduleReadClosureVerified === false && a.historicGenerationAuthenticated === false && a.legalClearanceClaimed === false && a.eventCountPerRun === t.events.length && a.observedFileLoadsPerRun === count && a.uniqueFileSources === unique && a.checked === unique && a.matched === unique && a.builtinLoadsPerRun === t.events.length - count, 'SOURCE_VERIFICATION_PENDING', 'aggregate row/scope closure', 'same actual files with false broader claims', a)
  equal({ size: a.traceIdentity.bytes, sha256: a.traceIdentity.sha256 }, digest(traceDoc.data), 'SOURCE_IDENTITY_MISMATCH', 'aggregate raw trace')
  check(array(a.independentProofs, 7, 'aggregate proof references').length === proofDocs.length, 'SOURCE_VERIFICATION_PENDING', 'aggregate proof set', proofDocs.length, a.independentProofs.length)
  const names = new Set()
  for (const row of a.independentProofs) { shape(row, ['path', 'expectedSha256', 'observedSha256', 'bytes', 'checked', 'matched', 'unchanged'], 'aggregate proof'); rawPath(row.path, 'aggregate proof metadata', false); const name = row.path.replaceAll('\\', '/').split('/').at(-1), proof = proofDocs.find(x => x.originalName === name); check(proof && !names.has(name), 'SOURCE_VERIFICATION_PENDING', 'aggregate unique proof', 'each fixed actual proof once', name); names.add(name); const d = digest(proof.data), body = parseJSON(proof.data, 'aggregate source proof'); check(row.expectedSha256 === d.sha256 && row.observedSha256 === d.sha256 && row.bytes === d.size && row.checked === body.results.length && row.matched === body.results.length && row.unchanged === true, 'SOURCE_IDENTITY_MISMATCH', 'aggregate actual proof binding ' + name, d, row) }
}

/** Read declared current roots and prepare fresh TARGET-only data for a later parent live capture. */
function prepareGeneratedComponentCapture(options) {
  shape(options, ['repositoryRoot', 'checkpointDirectory', 'nodeFile', 'nodeIdentity', 'compilerFile', 'outputDirectory'], 'preparation arguments')
  const repositoryRoot = path.resolve(text(options.repositoryRoot, 'repository root', 4096)), checkpoint = path.resolve(text(options.checkpointDirectory, 'checkpoint directory', 4096)), nodeFile = path.resolve(text(options.nodeFile, 'explicit physical Node', 4096)), compilerFile = path.resolve(text(options.compilerFile, 'explicit physical compiler', 4096)), output = path.resolve(text(options.outputDirectory, 'fresh target output', 4096)), target = TARGET
  const targetRelative = path.relative(target, output); check(targetRelative && !targetRelative.startsWith('..') && !path.isAbsolute(targetRelative), 'PATH_INVALID', 'output confinement', 'fresh directory below checkout target', output)
  noLinks(path.dirname(output), true); check(!fs.existsSync(output), 'COPY_FAILED', 'exclusive preparation output', 'absent directory', output); noLinks(repositoryRoot, true); noLinks(checkpoint, true)
  digestRow(options.nodeIdentity, 'current observed Node identity', EXE)
  const nodeBytes = readPlain(nodeFile, EXE), compilerBytes = readPlain(compilerFile, EXE); equal(options.nodeIdentity, digest(nodeBytes), 'SOURCE_IDENTITY_MISMATCH', 'current physical Node identity')
  const roots = { repo: repositoryRoot, node: path.dirname(nodeFile), compiler: path.dirname(compilerFile) }, rawReceipts = {}, rawProofs = [], raw = (name, destination) => ({ path: destination, data: readPlain(path.join(checkpoint, ...name.split('/')), FILE) })
  rawReceipts.A = raw('run-a/receipt.json', 'raw/run-a.receipt.json'); rawReceipts.B = raw('run-b/receipt.json', 'raw/run-b.receipt.json')
  const rawTrace = raw('run-a/module-loads-v2.json', 'raw/module-loads-v2.json'), otherTrace = readPlain(path.join(checkpoint, 'run-b/module-loads-v2.json'), FILE)
  check(rawTrace.data.equals(otherTrace), 'REPRODUCIBILITY_MISMATCH', 'actual A/B raw trace bytes', digest(rawTrace.data), digest(otherTrace))
  for (let i = 1; i <= 7; i++) { const name = 'resumed-module-disk-proof-' + String(i).padStart(2, '0') + '.json', doc = raw(name, 'raw/' + name); rawProofs.push({ ...doc, originalName: name }) }
  const aggregate = raw('resumed-module-disk-verification.json', 'preparation-aggregate.json'); verifyAggregate(aggregate, rawTrace, rawProofs)
  const pins = parseJSON(readPlain(path.join(checkpoint, 'resumed-input-pins-final.json'), FILE), 'selected completed reference pins'), pinRows = array(pins.checks, MAX, 'selected pin rows'), expected = new Map()
  for (const row of pinRows) if (REFERENCES.some(([p]) => p === row.path)) { relative(row.path, 'selected pin path'); check(!expected.has(row.path), 'SCHEMA_UNSUPPORTED', 'selected pin uniqueness', 'one reference', row.path); expected.set(row.path, { size: row.expected.bytes, sha256: row.expected.sha256 }) }
  const trace = parseJSON(rawTrace.data, 'raw observed trace'), a = parseJSON(rawReceipts.A.data, 'raw A'), recordedRoots = receiptRoots(a), materialBytes = new Map(), sourceBytes = new Map(), inputs = [], inputByPath = new Map(), live = new Map()
  function add(relativePath, role, packageId = null, snapshotName = null, requiredDigest = null, root = 'repo', explicit = null) {
    relative(relativePath, 'selected source path'); const key = root + '/' + relativePath, existing = inputByPath.get(key)
    if (existing) { if (requiredDigest) equal(existing.bytes, requiredDigest, 'SOURCE_IDENTITY_MISMATCH', 'reference ' + relativePath); return existing }
    const file = explicit || path.join(roots[root], ...relativePath.split('/')), limit = ['node-executable', 'compiler-executable'].includes(role) ? EXE : LIVE, b = explicit === nodeFile ? nodeBytes : explicit === compilerFile ? compilerBytes : readPlain(file, limit), bytes = digest(b)
    if (requiredDigest) equal(requiredDigest, bytes, 'SOURCE_IDENTITY_MISMATCH', 'selected current file ' + relativePath)
    let inputId = ENTRIES.find(([, p]) => p === relativePath)?.[0] || (STYLES.includes(relativePath.replace(/^ui\/node_modules\/naive-ui\//, '')) ? 'style-' + String(STYLES.indexOf(relativePath.replace(/^ui\/node_modules\/naive-ui\//, ''))).padStart(2, '0') : role + '-' + digest(Buffer.from(key)).sha256.slice(0, 24))
    const snapshot = snapshotName ? { path: snapshotName, ...bytes } : null, row = { id: inputId, root, path: relativePath, role, bytes, packageId, snapshot }
    inputs.push(row); inputByPath.set(key, row); sourceBytes.set(inputId, b); live.set(file, { bytes, limit }); if (snapshot) materialBytes.set(snapshot.path, b); return row
  }
  const owner = p => { for (const [name, spec] of SPECS) if (p.startsWith('ui/node_modules/' + name + '/')) return spec[0]; return null }
  for (const e of trace.events) if (e.path !== null) { const p = rawRelative(e.path, trace.repo, 'observed input'), role = ENTRIES.find(([, name]) => name === p)?.[0] || (STYLES.includes(p.replace(/^ui\/node_modules\/naive-ui\//, '')) ? 'style-module' : 'import-helper'); add(p, role, owner(p), ['producer', 'js-encoder', 'radio-lowering', 'style-module'].includes(role) ? 'sources/' + digest(Buffer.from(p)).sha256 + '.source' : null, { size: e.sourceBytes, sha256: e.sourceSha256 }) }
  for (const [p, role] of REFERENCES) { check(expected.has(p), 'SOURCE_VERIFICATION_PENDING', 'completed selected pin ' + p, 'actual captured reference pin', 'missing'); if (p.endsWith('/package.json') || p === 'ui/package-lock.json' || /\/(?:LICENSE|[^/]*-LICENSE\.txt)$/.test(p) || p.endsWith('/Follower.js')) continue; add(p, role, null, p.endsWith('native-naive.tbl') ? null : 'sources/' + digest(Buffer.from(p)).sha256 + '.source', expected.get(p)) }
  const preloadPath = rawRelative(a.args[a.args.indexOf('--require') + 1], trace.repo, 'historical preload path'); add(preloadPath, 'source-verifier', null, 'sources/historical-preload.cjs')
  const lockPath = 'ui/package-lock.json', lockInput = add(lockPath, 'lock', null, 'sources/ui-package-lock.json', expected.get(lockPath)), lock = parseJSON(sourceBytes.get(lockInput.id), 'actual complete UI lock'), packages = [], associations = []
  for (const [name, spec] of SPECS) {
    const manifestPath = 'ui/node_modules/' + name + '/package.json', manifestInput = add(manifestPath, 'manifest', spec[0], 'sources/manifest-' + spec[0] + '.json', expected.get(manifestPath)), manifestBytes = sourceBytes.get(manifestInput.id), manifest = parseJSON(manifestBytes, 'actual manifest ' + name), lockKey = 'node_modules/' + name
    check(plain(lock.packages) && Object.hasOwn(lock.packages, lockKey), 'MATERIAL_CONFLICT', 'actual selected lock ' + name, lockKey, 'missing'); const selected = lock.packages[lockKey], selectedBytes = Buffer.from(canonicalJSON(selected)), selectedRef = { path: 'sources/lock-entry-' + spec[0] + '.json', ...digest(selectedBytes) }; materialBytes.set(selectedRef.path, selectedBytes)
    const s = { manifest: manifestInput.snapshot, lockDocument: lockInput.snapshot, lockKey, lockEntry: selectedRef, resolved: selected.resolved, integrity: selected.integrity, gitHead: manifest.gitHead ?? selected.gitHead ?? null }, pkg = { id: spec[0], ecosystem: 'npm', name, version: spec[1], license: 'MIT', source: s, sourceIdentitySha256: canonicalHash({ ecosystem: 'npm', name, version: spec[1], manifest: digest(manifestBytes), resolved: s.resolved, integrity: s.integrity, gitHead: s.gitHead }) }
    packages.push(pkg); const originalPath = name === 'naive-ui' ? 'assets/licenses/naive-ui-2.45.3-LICENSE.txt' : name === 'vueuc' ? 'assets/licenses/vueuc-0.4.66-LICENSE.txt' : 'assets/licenses/css-render-0.15.14-LICENSE.txt', originalBytes = readPlain(path.join(repositoryRoot, ...originalPath.split('/')), FILE), original = { path: 'texts/' + spec[3] + '.txt', ...digest(originalBytes) }
    equal({ size: 1065, sha256: spec[3] }, original, 'ORIGINAL_HASH_MISMATCH', 'staged original ' + name)
    // Distinct owner associations can share one real source/text byte stream.
    const row = { id: 'original-' + spec[0], root: 'repo', path: originalPath, role: 'license-original', bytes: digest(originalBytes), packageId: spec[0], snapshot: original }; inputs.push(row); sourceBytes.set(row.id, originalBytes); materialBytes.set(original.path, originalBytes); live.set(path.join(repositoryRoot, ...originalPath.split('/')), { bytes: row.bytes, limit: FILE }); associations.push({ packageId: spec[0], componentPath: COMPONENT, role: spec[2], originals: [original] })
  }
  const followerPath = 'ui/node_modules/vueuc/es/binder/src/Follower.js', follower = add(followerPath, 'follower-original', 'vueuc', 'sources/Follower.js', expected.get(followerPath))
  for (const [p] of REFERENCES) if (expected.has(p) && !inputByPath.has('repo/' + p)) { const bytes = readPlain(path.join(repositoryRoot, ...p.split('/')), LIVE); equal(expected.get(p), digest(bytes), 'SOURCE_IDENTITY_MISMATCH', 'completed reference ' + p); live.set(path.join(repositoryRoot, ...p.split('/')), { bytes: digest(bytes), limit: LIVE }) }
  const compiler = add(path.basename(compilerFile), 'compiler-executable', null, null, rawDigest(a.compilerBefore, 'recorded CSS driver', EXE), 'compiler', compilerFile); equal(compiler.bytes, rawDigest(a.compilerAfter, 'recorded CSS driver after', EXE), 'REPRODUCIBILITY_MISMATCH', 'preserved compiler bytes')
  add(path.basename(nodeFile), 'node-executable', null, null, options.nodeIdentity, 'node', nodeFile)
  const settings = Object.fromEntries([['TEMP', a.TEMP], ['TMP', a.TMP], ['CRABPAD_UI_ROOT', a.explicitRoots.uiRoot], ['CRABPAD_NAIVE_ROOT', a.explicitRoots.naiveRoot], ['CRABPAD_OUT_ROOT', a.explicitRoots.outRoot]].map(([k, v]) => [k, normalizedArg(v, recordedRoots)]))
  const declaration = { inputs, packages, associations, adaptations: [{ id: 'vueuc-follower-inline-native-glue', ownerPackageId: 'vueuc', originalInputId: follower.id, nativeInputIds: [inputs.find(x => x.role === 'producer').id], description: 'Three hardcoded producer GLUE rules adapt vueuc Follower. The third adds the follower-container ancestor and changes specificity1000 to2000; pointer-events:all stays unchanged. Follower is comparison-only, not an observed loaded module. This is not full-input, Rust/OS, historical or legal clearance.' }], execution: { nodeVersion: trace.node, platform: process.platform, architecture: process.arch, argv: a.args.map(x => normalizedArg(x, recordedRoots)), settings } }
  const componentFile = path.join(repositoryRoot, 'backend/crates/crabpad-runtime/src/vline/native-naive.tbl'), componentBytes = readPlain(componentFile, TOTAL), runFiles = Object.fromEntries(['A', 'B'].map(label => [label, path.join(checkpoint, 'run-' + label.toLowerCase() + '/crates/crabpad-runtime/src/vline/native-naive.tbl')])), runBytes = { A: readPlain(runFiles.A, TOTAL), B: readPlain(runFiles.B, TOTAL) }, verifierBytes = readPlain(VERIFIER, LIVE)
  const packet = { declaration, materialBytes, sourceBytes, rawTrace, rawProofs: rawProofs.map(({ path, data }) => ({ path, data })), rawReceipts, componentBytes, runBytes, verifierBytes }, prepared = normalizeGeneratedComponentEvidence(packet)
  function stable() { for (const [file, row] of live) equal(row.bytes, digest(readPlain(file, row.limit)), 'SOURCE_IDENTITY_MISMATCH', 'preparation source changed ' + file); equal(digest(verifierBytes), digest(readPlain(VERIFIER, LIVE)), 'SOURCE_IDENTITY_MISMATCH', 'current verifier changed'); equal(digest(componentBytes), digest(readPlain(componentFile, TOTAL)), 'SOURCE_IDENTITY_MISMATCH', 'current table changed'); for (const label of ['A', 'B']) equal(digest(runBytes[label]), digest(readPlain(runFiles[label], TOTAL)), 'REPRODUCIBILITY_MISMATCH', 'run table changed ' + label) }
  stable(); fs.mkdirSync(output); const marker = path.join(output, 'PREPARATION_INCOMPLETE.txt'), evidenceDirectory = path.join(output, 'evidence'), outDir = path.join(output, 'snapshot'); fs.writeFileSync(marker, 'UNVERIFIED preparation; not a captured companion.\n', { flag: 'wx' }); fs.mkdirSync(evidenceDirectory)
  for (const [name, b] of prepared.contents) { const file = path.join(evidenceDirectory, ...name.split('/')); fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, b, { flag: 'wx' }); equal(digest(b), digest(readPlain(file, FILE)), 'COPY_FAILED', 'prepared material ' + name) }
  const runEvidenceFile = path.join(output, 'candidate.json'); fs.writeFileSync(runEvidenceFile, JSON.stringify(prepared.runEvidence, null, 2) + '\n', { flag: 'wx' }); fs.writeFileSync(path.join(output, 'preparation-aggregate.json'), aggregate.data, { flag: 'wx' })
  fs.writeFileSync(path.join(output, 'preparation.json'), JSON.stringify({ schemaVersion: 1, kind: 'generated-component-preparation', status: 'UNVERIFIED', outDir, evidenceDirectory, componentFile, runFiles, runEvidenceFile, roots, currentNode: digest(nodeBytes), currentCompiler: digest(compilerBytes), currentVerifier: digest(verifierBytes), recordedNodePath: trace.execPath, recordedCompilerPath: a.args[a.args.indexOf('--tools') + 1], aggregate: { originalPath: path.join(checkpoint, 'resumed-module-disk-verification.json'), copiedPath: 'preparation-aggregate.json', ...digest(aggregate.data) }, note: 'Same-byte physical root mappings are current declared file identities only. Raw metadata remains unchanged. Aggregate is external preparation provenance, not canonical/portable material. No live capture, generator or clearance is claimed.' }, null, 2) + '\n', { flag: 'wx' })
  stable(); fs.unlinkSync(marker) // Last fallible operation; still UNVERIFIED, never a delivery snapshot.
  return { outDir, evidenceDirectory, componentBytes, runBytes, runEvidence: prepared.runEvidence, roots }
}

function main(argv) {
  const names = new Set(['--repo-root', '--checkpoint', '--node-file', '--node-size', '--node-sha256', '--compiler-file', '--output']), args = Object.create(null)
  for (let i = 0; i < argv.length; i += 2) { check(names.has(argv[i]) && i + 1 < argv.length && !Object.hasOwn(args, argv[i]), 'SCHEMA_UNSUPPORTED', 'PREPARE CLI', 'unique explicit option/value pairs', argv[i]); args[argv[i]] = argv[i + 1] }
  check(args['--output'], 'OUTPUT_REQUIRED', 'PREPARE output', 'explicit fresh TARGET --output', 'missing')
  for (const key of ['--checkpoint', '--node-file', '--node-size', '--node-sha256', '--compiler-file']) check(args[key], 'SCHEMA_UNSUPPORTED', 'PREPARE ' + key, 'explicit value', 'missing')
  const r = prepareGeneratedComponentCapture({ repositoryRoot: args['--repo-root'] || CHECKOUT, checkpointDirectory: args['--checkpoint'], nodeFile: args['--node-file'], nodeIdentity: { size: Number(args['--node-size']), sha256: args['--node-sha256'] }, compilerFile: args['--compiler-file'], outputDirectory: args['--output'] })
  process.stdout.write(JSON.stringify({ status: 'UNVERIFIED_PREPARATION_ONLY', outDir: r.outDir, evidenceDirectory: r.evidenceDirectory, inputsSha256: r.runEvidence.inputsSha256, derivationSha256: r.runEvidence.derivationSha256, note: 'Parent reviewed live capture still required; no generator/compiler/capture was called.' }) + '\n')
}
function captureInputPaths() {
  return {
    references: REFERENCES.map(([file]) => file),
    modules: [...ENTRIES.map(([, file]) => file), ...STYLES.map(file => 'ui/node_modules/naive-ui/' + file)],
  }
}
module.exports = { normalizeGeneratedComponentEvidence, prepareGeneratedComponentCapture, captureInputPaths, parseCaptureJSON: parseJSON, main }
if (require.main === module) { try { main(process.argv.slice(2)) } catch (e) { process.stderr.write((e.message || String(e)) + '\n'); process.exitCode = 1 } }
