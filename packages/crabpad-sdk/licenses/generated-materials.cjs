'use strict'
// DECLARED_COMPONENT_PIPELINE only: never historic/legal/all-inputs/OS clearance.
// snapshot:null is explicitly BUILD_TIME_ONLY. Raw absolute locations are data,
// never fetch targets. These APIs never spawn or execute a generator/compiler.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { TextDecoder } = require('node:util')
const COMPANION = 'generated/components.v1.json', COMPONENT = 'components.tbl'
const PIPELINE = 'extract-naive-styles/1', BINDING = 'NORMALIZED_DECLARED_CHECKPOINT'
const STATUS = 'INVENTORY_NOT_DISTRIBUTION_CLEARANCE'
const FILE = 1048576, INVENTORY = 2 * FILE, TOTAL = 32 * FILE, LIVE = 64 * FILE, EXECUTABLE = 128 * FILE
const MAX_PATHS = 4096, MAX_PACKAGES = 768, MAX_EVENTS = 65536
const ROLES = new Set(['producer', 'js-encoder', 'radio-lowering', 'import-helper', 'style-module', 'follower-original', 'native-glue', 'manifest', 'lock', 'rust-driver', 'css-parser', 'table-encoder', 'compiler-executable', 'node-executable', 'license-original', 'source-verifier'])
const STYLES = ['es/_styles/global/index.cssr.mjs',
  ...['button', 'card', 'alert', 'message', 'notification', 'checkbox', 'switch', 'tag', 'data-table'].map(n => 'es/' + n + '/src/styles/index.cssr.mjs'),
  'es/form/src/styles/form.cssr.mjs', 'es/form/src/styles/form-item.cssr.mjs', 'es/input/src/styles/input.cssr.mjs',
  'es/radio/src/styles/radio.cssr.mjs', 'es/radio/src/styles/radio-group.cssr.mjs',
  ...['divider', 'spin', 'icon', 'empty', 'pagination'].map(n => 'es/' + n + '/src/styles/index.cssr.mjs'),
  ...['close', 'loading', 'wave', 'icon', 'clear'].map(n => 'es/_internal/' + n + '/src/styles/index.cssr.mjs'),
  ...['select', 'popover', 'dropdown'].map(n => 'es/' + n + '/src/styles/index.cssr.mjs'),
  ...['selection', 'select-menu', 'scrollbar'].map(n => 'es/_internal/' + n + '/src/styles/index.cssr.mjs'),
  'es/modal/src/styles/index.cssr.mjs', 'es/slider/src/styles/index.cssr.mjs']
const O1 = '2c99595f1c2723ceb24fd513bb3ae2bbc90927f8e43039b940320eae2842c528'
const O2 = '306f57de421d7ef77f7dc145e1234f9c0ec76b710d28769b4d98ef3c4f8a64bd'
const SPECS = new Map([['naive-ui', ['2.45.3', 'direct-style-data', O1]], ['vueuc', ['0.4.66', 'adapted-glue', O2]], ['css-render', ['0.15.14', 'transform', O2]], ['@css-render/plugin-bem', ['0.15.14', 'transform', O2]]])
const primitive = v => v === null || ['string', 'number', 'boolean'].includes(typeof v)
const shown = v => primitive(v) ? v : JSON.stringify(v) ?? String(v)
function fail(code, subject, expected, actual) {
  const issue = { kind: 'generated', componentPath: COMPONENT, code: 'GENERATED_' + code, subject, expected: shown(expected), actual: shown(actual) }
  const e = new Error(issue.code + ': ' + subject + '; expected=' + issue.expected + '; actual=' + issue.actual)
  Object.assign(e, issue, { issues: [issue] }); throw e
}
function check(ok, code, subject, expected, actual) { if (!ok) fail(code, subject, expected, actual) }
const object = v => v !== null && typeof v === 'object' && !Array.isArray(v) && [Object.prototype, null].includes(Object.getPrototypeOf(v))
function shape(v, keys, subject, optional = []) {
  check(object(v), 'SCHEMA_UNSUPPORTED', subject, 'closed JSON object', typeof v)
  const actual = Object.keys(v).sort()
  check(keys.every(k => Object.hasOwn(v, k)) && actual.every(k => keys.includes(k) || optional.includes(k)), 'SCHEMA_UNSUPPORTED', subject + ' keys', [...keys].sort(), actual)
}
function array(v, max, subject) { check(Array.isArray(v), 'SCHEMA_UNSUPPORTED', subject, 'array', typeof v); check(v.length <= max, 'INPUT_TOO_LARGE', subject, max, v.length); return v }
function text(v, subject, max = 240, nonempty = true) { check(typeof v === 'string' && (!nonempty || v.length > 0) && v.length <= max && !/[\u0000-\u001f\u007f]/.test(v), 'SCHEMA_UNSUPPORTED', subject, 'control-free string <= ' + max, v); return v }
function integer(v, max, subject) { check(Number.isSafeInteger(v) && v >= 0 && !Object.is(v, -0), 'SCHEMA_UNSUPPORTED', subject, 'nonnegative safe integer', v); check(v <= max, 'INPUT_TOO_LARGE', subject, max, v); return v }
function sha(v, subject) { check(typeof v === 'string' && /^[0-9a-f]{64}$/.test(v), 'SCHEMA_UNSUPPORTED', subject, 'lowercase SHA-256', v); return v }
function id(v, subject) { text(v, subject); check(!/[\s\\]/.test(v), 'SCHEMA_UNSUPPORTED', subject, 'bounded non-whitespace ID', v); return v }
function relative(v, subject) {
  check(typeof v === 'string' && v.length > 0 && v.length <= 240, 'PATH_INVALID', subject, 'relative path <= 240 characters', v)
  check(!v.startsWith('/') && !v.includes(String.fromCharCode(92)) && !/[<>:"|?*\u0000-\u001f\u007f]/.test(v) && v === v.normalize('NFC')
    && v.split('/').every(p => p && p !== '.' && p !== '..' && !/[. ]$/.test(p) && !/^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i.test(p)), 'PATH_INVALID', subject, 'ordinary forward-slash path without absolute/dot/control/device segments', v)
  return v
}
function bytesRow(v, subject, max = FILE) { shape(v, ['size', 'sha256'], subject); integer(v.size, max, subject + ' size'); sha(v.sha256, subject + ' hash'); return v }
function fileRow(v, subject, max = FILE) { shape(v, ['path', 'size', 'sha256'], subject); relative(v.path, subject + ' path'); integer(v.size, max, subject + ' size'); sha(v.sha256, subject + ' hash'); return v }
const digest = v => ({ size: v.length, sha256: crypto.createHash('sha256').update(v).digest('hex') })
const same = (a, b) => a.size === b.size && a.sha256 === b.sha256
function equal(a, b, code, subject) { check(same(a, b), code, subject, a, b) }
function canonicalJSON(v, key = '') {
  if (Array.isArray(v)) {
    const rows = v.map(x => JSON.parse(canonicalJSON(x)))
    if (key !== 'argv' && key !== 'runs') rows.sort((a, b) => {
      const identity = x => x && typeof x === 'object' ? x.id ?? x.path ?? x.inputId ?? x.packageId ?? JSON.stringify(x) : String(x)
      const x = identity(a), y = identity(b); return x < y ? -1 : x > y ? 1 : 0
    })
    return JSON.stringify(rows)
  }
  if (v && typeof v === 'object') { const result = Object.create(null); for (const k of Object.keys(v).sort()) result[k] = JSON.parse(canonicalJSON(v[k], k)); return JSON.stringify(result) }
  return JSON.stringify(v)
}
const canonicalHash = v => digest(Buffer.from(canonicalJSON(v))).sha256
function clone(v, subject, depth = 0, budget = { nodes: 0 }) {
  check(depth <= 64 && ++budget.nodes <= 1000000, 'INPUT_TOO_LARGE', subject, 'JSON depth<=64/nodes<=1000000', depth + '/' + budget.nodes)
  if (Array.isArray(v)) return v.map(x => clone(x, subject, depth + 1, budget))
  if (object(v)) { const result = {}; for (const k of Object.keys(v)) { const d = Object.getOwnPropertyDescriptor(v, k); check(!d.get && !d.set, 'SCHEMA_UNSUPPORTED', subject, 'plain JSON data property', k); Object.defineProperty(result, k, { value: clone(d.value, subject, depth + 1, budget), enumerable: true, writable: true, configurable: true }) } return result }
  check(primitive(v) && (typeof v !== 'number' || Number.isFinite(v)), 'SCHEMA_UNSUPPORTED', subject, 'finite JSON scalar', typeof v); return v
}
// A real parser, not last-key-wins JSON.parse, enforces duplicate-key closure.
function parseJSON(buffer, subject) {
  let s; try { s = new TextDecoder('utf-8', { fatal: true }).decode(buffer) } catch (e) { fail('SCHEMA_UNSUPPORTED', subject + ' UTF-8', 'valid UTF-8', e.message) }
  let p = 0, nodes = 0
  const ws = () => { while (p < s.length && /[ \r\n\t]/.test(s[p])) p++ }
  const bad = what => fail('SCHEMA_UNSUPPORTED', subject + ' JSON', 'unique-key bounded valid JSON', what + ' at character ' + p)
  function string() { const start = p++; while (p < s.length) { const c = s[p++]; if (c === '"') { try { return JSON.parse(s.slice(start, p)) } catch (e) { bad(e.message) } } if (c.charCodeAt(0) < 32) bad('unescaped control'); if (c === String.fromCharCode(92)) p++ } bad('unterminated string') }
  function value(depth) {
    check(++nodes <= 1000000 && depth <= 64, 'INPUT_TOO_LARGE', subject + ' JSON complexity', 'nodes<=1000000/depth<=64', nodes + '/' + depth); ws(); const c = s[p]
    if (c === '"') return string()
    if (c === '{') { p++; ws(); const result = {}, keys = new Set(); if (s[p] === '}') { p++; return result } for (;;) { if (s[p] !== '"') bad('key required'); const k = string(); check(!keys.has(k), 'SCHEMA_UNSUPPORTED', subject + ' duplicate JSON key', 'each key once', k); keys.add(k); ws(); if (s[p++] !== ':') bad('colon required'); Object.defineProperty(result, k, { value: value(depth + 1), enumerable: true, writable: true, configurable: true }); ws(); const next = s[p++]; if (next === '}') return result; if (next !== ',') bad('comma required'); ws() } }
    if (c === '[') { p++; ws(); const result = []; if (s[p] === ']') { p++; return result } for (;;) { result.push(value(depth + 1)); ws(); const next = s[p++]; if (next === ']') return result; if (next !== ',') bad('comma required') } }
    for (const [literal, v] of [['true', true], ['false', false], ['null', null]]) if (s.startsWith(literal, p)) { p += literal.length; return v }
    const number = s.slice(p).match(/^-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?/)
    if (number) { p += number[0].length; const n = Number(number[0]); if (!Number.isFinite(n)) bad('nonfinite number'); return n } bad('unexpected token')
  }
  const v = value(0); ws(); if (p !== s.length) bad('trailing bytes'); return v
}
function noLinks(file, directory = false) {
  const resolved = path.resolve(file), root = path.parse(resolved).root; let current = root, stat = fs.lstatSync(root)
  check(stat.isDirectory() && !stat.isSymbolicLink(), 'PATH_INVALID', root, 'ordinary unlinked directory', 'linked/non-directory ancestor')
  const parts = resolved.slice(root.length).split(path.sep).filter(Boolean)
  for (let i = 0; i < parts.length; i++) { const actual = fs.readdirSync(current).find(n => n.toLowerCase() === parts[i].toLowerCase()); check(!actual || actual === parts[i], 'PATH_INVALID', resolved + ' case', parts[i], actual); current = path.join(current, parts[i]); stat = fs.lstatSync(current); check(!stat.isSymbolicLink(), 'PATH_INVALID', current, 'ordinary unlinked path', 'linked/junction path'); if (i < parts.length - 1 || directory) check(stat.isDirectory(), 'PATH_INVALID', current, 'directory ancestor', 'non-directory') }
  if (!directory) check(stat.isFile() && stat.nlink === 1, 'PATH_INVALID', resolved, 'ordinary single-link file', stat.isFile() ? 'hard-linked file' : 'non-file')
  return stat
}
function readIdentity(file, maximum, retain, code, subject) {
  let fd
  try {
    const before = noLinks(file); check(before.size <= maximum, 'INPUT_TOO_LARGE', subject + ' actual disk size', maximum, before.size)
    fd = fs.openSync(file, fs.constants.O_RDONLY | (fs.constants.O_NOFOLLOW || 0)); const opened = fs.fstatSync(fd)
    check(before.dev === opened.dev && before.ino === opened.ino && before.size === opened.size, code, subject + ' open race', 'same preflight file', 'changed identity')
    const hash = crypto.createHash('sha256'), block = Buffer.alloc(65536), chunks = []; let size = 0
    for (;;) { const n = fs.readSync(fd, block, 0, block.length, null); if (!n) break; size += n; check(size <= maximum, 'INPUT_TOO_LARGE', subject + ' read size', maximum, size); hash.update(block.subarray(0, n)); if (retain) chunks.push(Buffer.from(block.subarray(0, n))) }
    const after = fs.fstatSync(fd), disk = noLinks(file)
    check(size === before.size && after.size === before.size && disk.size === before.size && disk.dev === before.dev && disk.ino === before.ino
      && after.mtimeMs === before.mtimeMs && disk.mtimeMs === before.mtimeMs && after.ctimeMs === before.ctimeMs && disk.ctimeMs === before.ctimeMs, code, subject + ' read race', 'unchanged bounded file', 'changed file during read')
    return { bytes: retain ? Buffer.concat(chunks, size) : null, identity: { size, sha256: hash.digest('hex') } }
  } catch (e) { if (String(e.code).startsWith('GENERATED_')) throw e; fail(code === 'ORIGINAL_HASH_MISMATCH' && e.code === 'ENOENT' ? 'ORIGINAL_MISSING' : code, subject, 'readable ordinary bounded file', e.code || e.message) }
  finally { if (fd !== undefined) fs.closeSync(fd) }
}
function storeFor(directory) {
  const contents = new Map(), declarations = new Map(), folded = new Map(); let total = 0
  function reserveFile() { check(contents.size < MAX_PATHS, 'INPUT_TOO_LARGE', 'complete material files including companion', MAX_PATHS, contents.size + 1) }
  function add(row, code, subject) {
    fileRow(row, subject)
    check(![COMPANION, COMPONENT, 'INCOMPLETE.txt'].some(x => x.toLowerCase() === row.path.toLowerCase()), 'PATH_INVALID', subject + ' reserved path', 'ordinary non-control material reference', row.path)
    const key = row.path.toLowerCase(), old = folded.get(key)
    check(!old || old === row.path, 'PATH_INVALID', subject + ' case collision', old || row.path, row.path); folded.set(key, row.path)
    if (declarations.has(row.path)) equal(declarations.get(row.path), row, 'MATERIAL_CONFLICT', subject + ' repeated reference')
    else { declarations.set(row.path, row); check(declarations.size <= MAX_PATHS, 'INPUT_TOO_LARGE', 'material files', MAX_PATHS, declarations.size) }
    if (!contents.has(row.path)) { reserveFile(); const r = readIdentity(path.join(directory, row.path), FILE, true, code, subject); equal(row, r.identity, code, subject); total += r.identity.size; check(total <= TOTAL, 'INPUT_TOO_LARGE', 'total material bytes', TOTAL, total); contents.set(row.path, r.bytes) }
    // Every reference is bound to actual cached bytes, not only the first declaration.
    equal(row, digest(contents.get(row.path)), code, subject + ' actual cached bytes')
    return contents.get(row.path)
  }
  function companion(v) {
    check(v.length <= FILE, 'INPUT_TOO_LARGE', 'companion bytes', FILE, v.length)
    if (contents.has(COMPANION)) equal(digest(contents.get(COMPANION)), digest(v), 'MATERIAL_CONFLICT', 'repeated actual companion bytes')
    else { reserveFile(); total += v.length; check(total <= TOTAL, 'INPUT_TOO_LARGE', 'total material bytes', TOTAL, total); contents.set(COMPANION, v) }
  }
  return { contents, add, companion }
}
function stable(v, subject, nonempty = true) {
  text(v, subject, 4096, nonempty)
  check(!v.includes(String.fromCharCode(92)) && !v.startsWith('/') && !/(?:^|[\s=])(?:[A-Za-z]:\/|\/)/.test(v) && !/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/.test(v), 'PATH_INVALID', subject, 'stable relative/root-token value without raw date or absolute path', v)
  check([...v.matchAll(/\$\{([^}]+)\}/g)].every(x => ['repo', 'node', 'compiler', 'output'].includes(x[1])), 'PATH_INVALID', subject, 'known root token', v)
  if (v.startsWith('$' + '{')) { const m = v.match(/^\$\{(?:repo|node|compiler|output)\}(?:\/(.*))?$/); check(m, 'PATH_INVALID', subject, 'root token plus relative suffix', v); if (m[1] !== undefined) relative(m[1], subject + ' suffix') }
}
function execution(v, subject) {
  shape(v, ['nodeVersion', 'platform', 'architecture', 'argv', 'settings'], subject); text(v.nodeVersion, subject + ' Node', 100); text(v.platform, subject + ' platform', 100); text(v.architecture, subject + ' architecture', 100)
  check(/^v[0-9]+\.[0-9]+\.[0-9]+$/.test(v.nodeVersion), 'SCHEMA_UNSUPPORTED', subject + ' Node', 'vMAJOR.MINOR.PATCH', v.nodeVersion)
  for (const a of array(v.argv, 256, subject + ' argv')) stable(a, subject + ' argv')
  check(object(v.settings), 'SCHEMA_UNSUPPORTED', subject + ' settings', 'scalar record', typeof v.settings); check(Object.keys(v.settings).length <= 256, 'INPUT_TOO_LARGE', 'settings count', 256, Object.keys(v.settings).length)
  for (const [k, x] of Object.entries(v.settings)) { text(k, subject + ' setting key'); check(primitive(x) && (typeof x !== 'number' || Number.isFinite(x)), 'SCHEMA_UNSUPPORTED', subject + ' setting ' + k, 'finite JSON scalar', typeof x); if (typeof x === 'string') stable(x, subject + ' setting ' + k, false) }
}
function rawPath(v, subject, absolute = true) { text(v, subject, 4096); const s = v.split(String.fromCharCode(92)).join('/'); if (!absolute && !/^(?:[A-Za-z]:\/|\/)/.test(s)) return relative(s, subject); check(/^(?:[A-Za-z]:\/|\/)/.test(s) && !s.startsWith('//') && !s.split('/').some(x => x === '.' || x === '..'), 'PATH_INVALID', subject, 'ordinary absolute raw metadata path', v); return s.replace(/\/$/, '') }
function rawRelative(v, root, subject) { const p = rawPath(v, subject), r = rawPath(root, subject + ' root'); check(p.startsWith(r + '/'), 'SOURCE_VERIFICATION_PENDING', subject, 'file inside raw repo', p); return relative(p.slice(r.length + 1), subject + ' relative') }
function rawDigest(v, subject, max = EXECUTABLE) { shape(v, ['bytes', 'sha256'], subject); integer(v.bytes, max, subject + ' bytes'); sha(v.sha256, subject + ' hash'); return { size: v.bytes, sha256: v.sha256 } }
function rawFile(v, subject, max = TOTAL) { shape(v, ['path', 'bytes', 'sha256'], subject); rawPath(v.path, subject + ' metadata path', false); integer(v.bytes, max, subject + ' bytes'); sha(v.sha256, subject + ' hash'); return { size: v.bytes, sha256: v.sha256 } }
function unique(v, subject) { check(new Set(v).size === v.length, 'SCHEMA_UNSUPPORTED', subject, 'unique IDs/entries', v); return v }
function exactSet(a, b, code, subject) { check(canonicalJSON(a) === canonicalJSON(b), code, subject, [...b].sort(), [...a].sort()) }
function missingIssue(v) { shape(v, ['kind', 'componentPath', 'code', 'subject', 'expected', 'actual'], 'missing issue'); check(v.kind === 'generated' && v.componentPath === COMPONENT && typeof v.code === 'string' && v.code.startsWith('GENERATED_'), 'SCHEMA_UNSUPPORTED', 'missing issue identity', 'generated component issue', v); text(v.subject, 'issue subject', 4096); check(primitive(v.expected) && primitive(v.actual), 'SCHEMA_UNSUPPORTED', 'issue attribution', 'scalar expected/actual', v) }
function validateRecord(r, componentBytes, store, draft = false) {
  shape(r, ['schemaVersion', 'kind', 'status', 'licensesComplete', 'component', 'pipeline', 'inputs', 'packages', 'associations', 'adaptations', 'execution', 'inputsSha256', 'derivationSha256', 'reproduction', 'verification', 'scope', 'allInputsAudited', 'semanticOriginalAudited', 'missing'], 'companion')
  for (const [k, v] of Object.entries({ schemaVersion: 1, kind: 'generated-components', status: STATUS, licensesComplete: false, pipeline: PIPELINE, scope: 'DECLARED_COMPONENT_PIPELINE', allInputsAudited: false, semanticOriginalAudited: false })) check(r[k] === v, 'SCHEMA_UNSUPPORTED', 'companion ' + k, v, r[k])
  fileRow(r.component, 'component', TOTAL); check(r.component.path === COMPONENT, 'SCHEMA_UNSUPPORTED', 'component path', COMPONENT, r.component.path)
  check(Buffer.isBuffer(componentBytes) && componentBytes.length > 0, 'ASSET_HASH_MISMATCH', COMPONENT, 'nonempty actual table Buffer', Buffer.isBuffer(componentBytes) ? componentBytes.length : typeof componentBytes)
  check(componentBytes.length <= TOTAL, 'INPUT_TOO_LARGE', COMPONENT, TOTAL, componentBytes.length); equal(r.component, digest(componentBytes), 'ASSET_HASH_MISMATCH', COMPONENT)
  sha(r.inputsSha256, 'inputs digest'); sha(r.derivationSha256, 'derivation digest'); execution(r.execution, 'execution')
  for (const row of array(r.missing, MAX_PATHS, 'missing issues')) missingIssue(row)
  if (r.missing.length) { const row = r.missing[0]; fail(row.code.slice(10), row.subject, row.expected, row.actual) }
  const v = r.verification
  shape(v, ['state', 'traceSchemaVersion', 'trace', 'sourceProofs', 'verifier', 'events', 'declaredEntries', 'fileLoads', 'verifiedFiles', 'normallyClosed', 'droppedEvents', 'returnedSourceDisk'], 'verification')
  check(['UNVERIFIED', 'REPRODUCED_DECLARED_INPUTS_VERIFIED'].includes(v.state) && v.traceSchemaVersion === 2 && ['PENDING', 'VERIFIED'].includes(v.returnedSourceDisk), 'SCHEMA_UNSUPPORTED', 'verification schema/state', 'supported state/trace-v2', v.state + '/' + v.traceSchemaVersion + '/' + v.returnedSourceDisk)
  check(draft || (v.state === 'REPRODUCED_DECLARED_INPUTS_VERIFIED' && v.returnedSourceDisk === 'VERIFIED'), 'SOURCE_VERIFICATION_PENDING', 'module-v2 returned source versus disk', 'REPRODUCED_DECLARED_INPUTS_VERIFIED/VERIFIED', v.state + '/' + v.returnedSourceDisk)
  check(v.normallyClosed === true && v.droppedEvents === 0, 'SOURCE_VERIFICATION_PENDING', 'module-v2 returned source versus disk', 'normal close/zero drops', v.normallyClosed + '/' + v.droppedEvents)
  bytesRow(v.verifier, 'verifier', LIVE); for (const k of ['events', 'fileLoads', 'verifiedFiles', 'droppedEvents']) integer(v[k], MAX_EVENTS, 'verification ' + k)
  const inputs = array(r.inputs, MAX_PATHS, 'inputs'), byInput = new Map(), paths = new Map()
  for (const row of inputs) {
    shape(row, ['id', 'root', 'path', 'role', 'bytes', 'packageId', 'snapshot'], 'input'); id(row.id, 'input ID'); id(row.root, 'input root'); relative(row.path, 'input ' + row.id + ' path')
    check(ROLES.has(row.role), 'SCHEMA_UNSUPPORTED', 'input ' + row.id + ' role', [...ROLES], row.role); bytesRow(row.bytes, 'input ' + row.id, ['compiler-executable', 'node-executable'].includes(row.role) ? EXECUTABLE : LIVE)
    if (row.packageId !== null) id(row.packageId, 'input package ID'); check(!byInput.has(row.id), 'SCHEMA_UNSUPPORTED', 'input ID uniqueness', 'unique ID', row.id); byInput.set(row.id, row)
    const p = row.root + '/' + row.path, old = paths.get(p.toLowerCase()); check(!old || old.path === p, 'PATH_INVALID', 'source input case collision', old?.path || p, p); if (old) equal(old.bytes, row.bytes, 'MATERIAL_CONFLICT', 'same source input ' + p); else paths.set(p.toLowerCase(), { path: p, bytes: row.bytes })
    if (row.snapshot !== null) { fileRow(row.snapshot, 'input ' + row.id + ' snapshot'); equal(row.bytes, row.snapshot, 'SOURCE_IDENTITY_MISMATCH', 'input ' + row.id + ' snapshot identity') }
  }
  for (const role of ['producer', 'js-encoder', 'radio-lowering', 'node-executable', 'compiler-executable', 'follower-original', 'rust-driver', 'css-parser', 'table-encoder', 'source-verifier', 'manifest', 'lock', 'license-original', 'import-helper']) check(inputs.some(x => x.role === role), 'SOURCE_VERIFICATION_PENDING', 'required input ' + role, 'declared actual input', 'missing')
  const one = role => { const rows = inputs.filter(x => x.role === role); check(rows.length === 1, 'SOURCE_VERIFICATION_PENDING', 'required input ' + role, 1, rows.length); return rows[0] }
  for (const [role, p] of [['producer', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/extract-naive.mjs'], ['js-encoder', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/tbl.mjs'], ['radio-lowering', 'packages/crabpad-sdk/crabpad/tools/vue-nativec/radio-decoration.mjs']]) { const row = one(role); check(row.root === 'repo' && row.path === p, 'SOURCE_VERIFICATION_PENDING', 'required entry ' + role, 'repo/' + p, row.root + '/' + row.path) }
  const compiler = one('compiler-executable'); one('node-executable')
  for (const [role, location] of [['rust-driver', 'backend/crates/crabpad-tools/src/styles.rs'], ['css-parser', 'backend/crates/crabpad-stylec/src/css.rs'], ['table-encoder', 'backend/crates/crabpad-stylec/src/table.rs']]) {
    check(inputs.some(x => x.role === role && x.root === 'repo' && x.path === location), 'SOURCE_VERIFICATION_PENDING', 'required entry ' + role, 'repo/' + location, inputs.filter(x => x.role === role).map(x => x.root + '/' + x.path))
  }
  const packages = array(r.packages, MAX_PACKAGES, 'packages'), byPackage = new Map(), named = new Map(), manifests = new Map()
  check(packages.length === 4, 'MATERIAL_CONFLICT', 'four required npm packages', 4, packages.length)
  for (const pkg of packages) {
    shape(pkg, ['id', 'ecosystem', 'name', 'version', 'license', 'source', 'sourceIdentitySha256'], 'generated package'); id(pkg.id, 'package ID'); text(pkg.name, 'package name'); text(pkg.version, 'package version', 100); sha(pkg.sourceIdentitySha256, 'source identity')
    const spec = SPECS.get(pkg.name); check(pkg.ecosystem === 'npm' && spec && pkg.version === spec[0] && pkg.license === 'MIT', 'MATERIAL_CONFLICT', 'required npm identity ' + pkg.name, spec ? 'npm/' + pkg.name + '@' + spec[0] + '/MIT' : [...SPECS.keys()], pkg.ecosystem + '/' + pkg.name + '@' + pkg.version + '/' + pkg.license)
    check(!byPackage.has(pkg.id) && !named.has(pkg.name), 'MATERIAL_CONFLICT', 'npm identity duplication', 'four distinct IDs/names', pkg.id + '/' + pkg.name); byPackage.set(pkg.id, pkg); named.set(pkg.name, pkg)
    shape(pkg.source, ['manifest', 'lockDocument', 'lockKey', 'lockEntry', 'resolved', 'integrity', 'gitHead'], 'package ' + pkg.name + ' source'); relative(pkg.source.lockKey, 'selected lock key'); text(pkg.source.resolved, 'selected resolved', 4096); text(pkg.source.integrity, 'selected integrity', 4096)
    if (pkg.source.gitHead !== null) { text(pkg.source.gitHead, 'selected revision', 100); check(/^[0-9a-f]{40}$/.test(pkg.source.gitHead), 'MATERIAL_CONFLICT', 'selected revision', 'actual lowercase full revision', pkg.source.gitHead) }
  }
  const associations = array(r.associations, MAX_PACKAGES * 64, 'associations'), owners = new Set(); check(associations.length === 4, 'MATERIAL_CONFLICT', 'four distinct original associations', 4, associations.length)
  for (const a of associations) {
    shape(a, ['packageId', 'componentPath', 'role', 'originals'], 'original association'); const pkg = byPackage.get(a.packageId), spec = pkg && SPECS.get(pkg.name)
    check(pkg && !owners.has(a.packageId) && a.componentPath === COMPONENT && a.role === spec[1], 'MATERIAL_CONFLICT', 'original association owner/role', 'one correct distinct owner/role', a); owners.add(a.packageId)
    array(a.originals, 64, 'originals'); check(a.originals.length === 1, 'MATERIAL_CONFLICT', 'complete original ' + pkg.name, 1, a.originals.length)
    const o = a.originals[0]; fileRow(o, 'complete original ' + pkg.name); check(o.path === 'texts/' + spec[2] + '.txt' && o.size === 1065 && o.sha256 === spec[2], 'ORIGINAL_HASH_MISMATCH', 'complete original ' + pkg.name, '1065/' + spec[2], o.size + '/' + o.sha256)
    store.add(o, 'ORIGINAL_HASH_MISMATCH', 'complete original ' + pkg.name)
  }
  for (const row of inputs) { check(row.packageId === null || byPackage.has(row.packageId), 'MATERIAL_CONFLICT', 'input ' + row.id + ' owner', 'known contributor or null context', row.packageId); if (row.snapshot !== null) store.add(row.snapshot, row.role === 'license-original' ? 'ORIGINAL_HASH_MISMATCH' : 'SOURCE_IDENTITY_MISMATCH', 'input ' + row.id + ' available snapshot') }
  for (const pkg of packages) {
    const s = pkg.source, manifest = parseJSON(store.add(s.manifest, 'SOURCE_IDENTITY_MISMATCH', 'package ' + pkg.name + ' manifest'), 'full manifest ' + pkg.name)
    const lock = parseJSON(store.add(s.lockDocument, 'SOURCE_IDENTITY_MISMATCH', 'package ' + pkg.name + ' lock'), 'full lock ' + pkg.name), selected = store.add(s.lockEntry, 'SOURCE_IDENTITY_MISMATCH', 'selected lock ' + pkg.name)
    const selectedJSON = parseJSON(selected, 'selected lock ' + pkg.name)
    check(object(manifest) && manifest.name === pkg.name && manifest.version === pkg.version && manifest.license === pkg.license, 'MATERIAL_CONFLICT', 'full manifest identity ' + pkg.name, pkg.name + '@' + pkg.version + '/' + pkg.license, object(manifest) ? manifest.name + '@' + manifest.version + '/' + manifest.license : typeof manifest)
    check(object(lock) && [2, 3].includes(lock.lockfileVersion) && object(lock.packages) && Object.hasOwn(lock.packages, s.lockKey), 'MATERIAL_CONFLICT', 'full selected lock ' + pkg.name, 'actual selected key in full lock', s.lockKey)
    const entry = lock.packages[s.lockKey]; check(object(entry) && selected.equals(Buffer.from(canonicalJSON(entry))) && canonicalJSON(selectedJSON) === canonicalJSON(entry), 'MATERIAL_CONFLICT', 'canonical selected lock ' + pkg.name, canonicalJSON(entry), selected.toString('utf8'))
    check(/^sha(?:256|384|512)-[A-Za-z0-9+/]+={0,2}$/.test(s.integrity), 'MATERIAL_CONFLICT', 'selected archive integrity ' + pkg.name, 'SRI sha256/sha384/sha512 syntax', s.integrity)
    check(manifest.gitHead == null || entry.gitHead == null || manifest.gitHead === entry.gitHead, 'MATERIAL_CONFLICT', 'manifest/selected lock revision ' + pkg.name, manifest.gitHead, entry.gitHead)
    for (const revision of [manifest.gitHead, entry.gitHead]) if (revision != null) check(typeof revision === 'string' && /^[0-9a-f]{40}$/.test(revision), 'MATERIAL_CONFLICT', 'selected full revision ' + pkg.name, 'lowercase full 40-character revision', revision)
    check((entry.name === undefined || entry.name === pkg.name) && entry.version === pkg.version && (entry.license === undefined || entry.license === pkg.license) && entry.resolved === s.resolved && entry.integrity === s.integrity && (manifest.gitHead ?? entry.gitHead ?? null) === s.gitHead, 'MATERIAL_CONFLICT', 'selected lock archive/revision ' + pkg.name, { name: pkg.name, version: pkg.version, resolved: s.resolved, integrity: s.integrity, gitHead: s.gitHead }, { name: entry.name, version: entry.version, resolved: entry.resolved, integrity: entry.integrity, gitHead: manifest.gitHead ?? entry.gitHead ?? null })
    const identity = canonicalHash({ ecosystem: 'npm', name: pkg.name, version: pkg.version, manifest: { size: s.manifest.size, sha256: s.manifest.sha256 }, resolved: s.resolved, integrity: s.integrity, gitHead: s.gitHead }); check(identity === pkg.sourceIdentitySha256, 'MATERIAL_CONFLICT', 'package source identity ' + pkg.name, identity, pkg.sourceIdentitySha256)
    const rows = inputs.filter(x => x.role === 'manifest' && x.packageId === pkg.id && x.snapshot?.path === s.manifest.path); check(rows.length === 1, 'SOURCE_VERIFICATION_PENDING', 'manifest input ' + pkg.name, 1, rows.length); equal(rows[0].bytes, s.manifest, 'SOURCE_IDENTITY_MISMATCH', 'manifest input ' + pkg.name)
    const locks = inputs.filter(x => x.role === 'lock' && x.snapshot?.path === s.lockDocument.path); check(locks.length && locks.some(x => x.root === rows[0].root && path.posix.join(path.posix.dirname(x.path), s.lockKey, 'package.json') === rows[0].path), 'MATERIAL_CONFLICT', 'selected lock/live manifest association ' + pkg.name, 'manifest selected by its full lock', rows[0].path); for (const x of locks) equal(x.bytes, s.lockDocument, 'SOURCE_IDENTITY_MISMATCH', 'lock input ' + pkg.name)
    manifests.set(pkg.id, rows[0]); const original = associations.find(a => a.packageId === pkg.id).originals[0], originals = inputs.filter(x => x.role === 'license-original' && x.packageId === pkg.id && x.snapshot?.path === original.path)
    check(originals.length === 1, 'SOURCE_VERIFICATION_PENDING', 'complete original input ' + pkg.name, 1, originals.length); equal(originals[0].bytes, original, 'ORIGINAL_HASH_MISMATCH', 'complete original input ' + pkg.name)
  }
  const naive = named.get('naive-ui'), styles = inputs.filter(x => x.role === 'style-module'), base = path.posix.dirname(manifests.get(naive.id).path)
  check(styles.every(x => x.root === 'repo' && x.packageId === naive.id), 'MATERIAL_CONFLICT', 'fixed style owner', 'repo/naive-ui direct style data', styles.map(x => x.root + '/' + x.packageId)); exactSet(styles.map(x => path.posix.relative(base, x.path)), STYLES, 'SOURCE_VERIFICATION_PENDING', '33 fixed style entries')
  const declared = inputs.filter(x => ['producer', 'js-encoder', 'radio-lowering', 'style-module'].includes(x.role)).map(x => x.id); unique(array(v.declaredEntries, MAX_PATHS, 'declared entries').map(x => id(x, 'declared entry')), 'declared entries'); exactSet(v.declaredEntries, declared, 'SOURCE_VERIFICATION_PENDING', 'exact required entries')
  const adaptations = array(r.adaptations, MAX_PATHS, 'adaptations'); check(adaptations.length === 1, 'SOURCE_VERIFICATION_PENDING', 'explicit Follower/native GLUE adaptation', 1, adaptations.length)
  for (const a of adaptations) {
    shape(a, ['id', 'ownerPackageId', 'originalInputId', 'nativeInputIds', 'description'], 'Follower adaptation'); id(a.id, 'adaptation ID'); text(a.description, 'adaptation description', 4096)
    const owner = named.get('vueuc'), original = byInput.get(a.originalInputId), native = array(a.nativeInputIds, MAX_PATHS, 'native inputs'); unique(native, 'native input IDs')
    check(a.ownerPackageId === owner.id && original?.packageId === owner.id && original.role === 'follower-original' && original.snapshot !== null && original.path === path.posix.join(path.posix.dirname(manifests.get(owner.id).path), 'es/binder/src/Follower.js'), 'MATERIAL_CONFLICT', 'Follower original/native association', 'vueuc original Follower source with snapshot', a)
    // The actual GLUE is inline in the existing producer: no invented helper or
    // duplicate native-glue input is required. Genuine helper rows are optional.
    check(native.some(x => byInput.get(x)?.role === 'producer') && native.every(x => ['producer', 'native-glue'].includes(byInput.get(x)?.role)), 'MATERIAL_CONFLICT', 'Follower GLUE-bearing producer/helper', 'producer and optional native-glue identities', native)
  }
  const inputsHash = canonicalHash({ pipeline: r.pipeline, inputs: inputs.map(({ id, root, path: p, role, bytes, packageId }) => ({ id, root, path: p, role, bytes, packageId })), packages: packages.map(({ id, ecosystem, name, version, license, sourceIdentitySha256 }) => ({ id, ecosystem, name, version, license, sourceIdentitySha256 })), adaptations, execution: r.execution })
  check(r.inputsSha256 === inputsHash, 'SOURCE_IDENTITY_MISMATCH', 'canonical inputs digest', inputsHash, r.inputsSha256)
  const trace = parseJSON(store.add(v.trace, 'SOURCE_VERIFICATION_PENDING', 'module-v2 trace'), 'normalized trace'), raw = validateTrace(trace, r, byInput, store), files = [], proven = new Set()
  for (const ref of array(v.sourceProofs, MAX_PATHS, 'source proofs')) { const proof = parseJSON(store.add(ref, 'SOURCE_VERIFICATION_PENDING', 'returned-source proof'), 'normalized source proof'); validateProof(proof, trace, raw, r, byInput, store, proven); files.push(...proof.files) }
  const fileEvents = trace.events.filter(e => e.inputId !== null), observed = new Set(fileEvents.map(e => e.inputId)); exactSet([...proven], [...observed], 'SOURCE_VERIFICATION_PENDING', 'module-v2 returned source versus disk')
  check(v.events === trace.events.length, 'SOURCE_VERIFICATION_PENDING', 'trace event count', trace.events.length, v.events); check(v.fileLoads === fileEvents.length, 'SOURCE_VERIFICATION_PENDING', 'file-load count', fileEvents.length, v.fileLoads); check(v.verifiedFiles === observed.size, 'SOURCE_VERIFICATION_PENDING', 'verified files distinct source set', observed.size, v.verifiedFiles)
  shape(r.reproduction, ['runs', 'byteEqual'], 'reproduction'); const runs = array(r.reproduction.runs, 2, 'runs'); check(runs.length === 2 && r.reproduction.byteEqual === true, 'REPRODUCIBILITY_MISMATCH', 'A/B reproduction', 'two equal declared runs', runs.length + '/' + r.reproduction.byteEqual)
  for (let i = 0; i < runs.length; i++) { const run = runs[i], label = i ? 'B' : 'A'; shape(run, ['label', 'receipt', 'exitCode', 'inputsSha256', 'output'], 'run ' + label); check(run.label === label && run.exitCode === 0 && run.inputsSha256 === inputsHash, 'REPRODUCIBILITY_MISMATCH', 'run ' + label + ' ordered label/exit/inputs', label + '/0/' + inputsHash, run.label + '/' + run.exitCode + '/' + run.inputsSha256); bytesRow(run.output, 'run output', TOTAL); equal(r.component, run.output, 'REPRODUCIBILITY_MISMATCH', 'run ' + label + ' table'); validateReceipt(parseJSON(store.add(run.receipt, 'REPRODUCIBILITY_MISMATCH', 'run ' + label + ' receipt'), 'normalized receipt'), run, r, trace, raw, compiler, store) }
  const derivation = canonicalHash({ pipeline: r.pipeline, inputsSha256: inputsHash, component: r.component, associations, verification: { state: v.state, traceSchemaVersion: v.traceSchemaVersion, verifier: v.verifier, declaredEntries: v.declaredEntries, events: trace.events, sourceProofs: files, normallyClosed: v.normallyClosed, droppedEvents: v.droppedEvents, returnedSourceDisk: v.returnedSourceDisk } }); check(r.derivationSha256 === derivation, 'SOURCE_IDENTITY_MISMATCH', 'canonical derivation digest', derivation, r.derivationSha256)
  return { trace, files, byInput }
}

function validateTrace(t, r, byInput, store) {
  shape(t, ['schemaVersion', 'kind', 'pipeline', 'binding', 'raw', 'inputsSha256', 'verifier', 'nodeVersion', 'declaredEntries', 'normallyClosed', 'droppedEvents', 'events'], 'normalized trace')
  check(t.schemaVersion === 2 && t.kind === 'generated-module-trace' && t.pipeline === PIPELINE && t.binding === BINDING, 'SCHEMA_UNSUPPORTED', 'normalized trace schema', 'supported closed trace v2', t.schemaVersion + '/' + t.kind + '/' + t.pipeline + '/' + t.binding)
  check(t.inputsSha256 === r.inputsSha256 && t.nodeVersion === r.execution.nodeVersion && t.normallyClosed === true && t.droppedEvents === 0, 'SOURCE_VERIFICATION_PENDING', 'module-v2 returned source versus disk', 'matching input/Node identity, normally closed, zero drops', t.inputsSha256 + '/' + t.nodeVersion + '/' + t.normallyClosed + '/' + t.droppedEvents)
  bytesRow(t.verifier, 'trace verifier', LIVE); equal(r.verification.verifier, t.verifier, 'SOURCE_IDENTITY_MISMATCH', 'trace verifier'); unique(array(t.declaredEntries, MAX_PATHS, 'trace required entries'), 'trace entries'); exactSet(t.declaredEntries, r.verification.declaredEntries, 'SOURCE_VERIFICATION_PENDING', 'trace required entries')
  const raw = parseJSON(store.add(t.raw, 'SOURCE_VERIFICATION_PENDING', 'raw module-load trace'), 'raw module-load trace')
  shape(raw, ['schemaVersion', 'mechanism', 'node', 'execPath', 'repo', 'exitCode', 'closedNormally', 'attempted', 'eventCount', 'dropped', 'maxEvents', 'events'], 'raw trace', ['coverage'])
  check(raw.schemaVersion === 1 && raw.mechanism === 'node:module.registerHooks synchronous load around nextLoad', 'SCHEMA_UNSUPPORTED', 'raw trace schema/mechanism', 'supported registerHooks schema1', raw.schemaVersion + '/' + raw.mechanism)
  rawPath(raw.repo, 'raw repo'); rawPath(raw.execPath, 'raw Node executable')
  check(raw.node === t.nodeVersion && raw.exitCode === 0 && raw.closedNormally === true && raw.dropped === 0, 'SOURCE_VERIFICATION_PENDING', 'raw trace normal closure', t.nodeVersion + '/0/true/0', raw.node + '/' + raw.exitCode + '/' + raw.closedNormally + '/' + raw.dropped)
  const events = array(t.events, MAX_EVENTS, 'normalized events'), rawEvents = array(raw.events, MAX_EVENTS, 'raw events')
  check(events.length === rawEvents.length && raw.eventCount === rawEvents.length && raw.attempted === rawEvents.length, 'SOURCE_VERIFICATION_PENDING', 'raw/normalized trace row closure', rawEvents.length, events.length + '/' + raw.eventCount + '/' + raw.attempted)
  integer(raw.maxEvents, MAX_EVENTS, 'raw trace capacity'); check(rawEvents.length <= raw.maxEvents, 'SOURCE_VERIFICATION_PENDING', 'raw trace capacity', raw.maxEvents, rawEvents.length); unique(events.map(e => e.id), 'event IDs')
  const observed = new Map(), observedPaths = new Map()
  for (let i = 0; i < events.length; i++) {
    const e = events[i], rawEvent = rawEvents[i]; shape(e, ['id', 'inputId', 'builtin', 'format', 'returnedSource'], 'normalized event'); id(e.id, 'event ID')
    shape(rawEvent, ['url', 'path', 'sourceBytes', 'sourceSha256', 'fileSourceCovered'], 'raw event', ['format'])
    check(['module', 'commonjs', 'json', 'builtin', null].includes(e.format) && e.format === (rawEvent.format ?? null), 'SOURCE_VERIFICATION_PENDING', 'event format ' + e.id, rawEvent.format ?? null, e.format)
    if (rawEvent.path === null) {
      check(typeof rawEvent.url === 'string' && /^node:[A-Za-z0-9_./-]+$/.test(rawEvent.url) && e.inputId === null && e.builtin === rawEvent.url && e.returnedSource === null && rawEvent.sourceBytes === null && rawEvent.sourceSha256 === null && typeof rawEvent.fileSourceCovered === 'boolean', 'SOURCE_VERIFICATION_PENDING', 'builtin event ' + e.id, 'explicit node builtin without file identity', e)
    } else {
      check(e.builtin === null && e.inputId !== null && e.returnedSource !== null && rawEvent.fileSourceCovered === true, 'SOURCE_VERIFICATION_PENDING', 'module-v2 returned source versus disk', 'resolved observed file source', e)
      const input = byInput.get(e.inputId), relativePath = rawRelative(rawEvent.path, raw.repo, 'observed module ' + e.id)
      check(input && input.root === 'repo' && input.path === relativePath, 'SOURCE_VERIFICATION_PENDING', 'observed source input ' + e.id, 'repo/' + relativePath, input ? input.root + '/' + input.path : e.inputId)
      const prior = observedPaths.get(relativePath)
      check(prior === undefined || prior === input.id, 'SOURCE_VERIFICATION_PENDING', 'observed source input identity ' + relativePath, 'one canonical input ID per observed repo/path', prior + '/' + input.id); observedPaths.set(relativePath, input.id)
      let u; try { u = new URL(rawEvent.url) } catch (error) { fail('SOURCE_VERIFICATION_PENDING', 'module URL ' + e.id, 'ordinary matching file URL', rawEvent.url) }
      let urlPath; try { urlPath = decodeURIComponent(u.pathname) } catch (error) { fail('SOURCE_VERIFICATION_PENDING', 'module URL encoding', 'valid encoding', rawEvent.url) }
      if (/^\/[A-Za-z]:\//.test(urlPath)) urlPath = urlPath.slice(1)
      check(u.protocol === 'file:' && !u.hostname && !u.search && !u.hash && rawPath(urlPath, 'module URL path') === rawPath(rawEvent.path, 'raw module path'), 'SOURCE_VERIFICATION_PENDING', 'module URL/path ' + e.id, rawEvent.path, rawEvent.url)
      const returned = { size: rawEvent.sourceBytes, sha256: rawEvent.sourceSha256 }; bytesRow(returned, 'observed returned source', LIVE); bytesRow(e.returnedSource, 'normalized returned source', LIVE)
      equal(returned, e.returnedSource, 'SOURCE_IDENTITY_MISMATCH', 'returned source ' + input.id); equal(input.bytes, returned, 'SOURCE_IDENTITY_MISMATCH', 'observed source/input ' + input.id)
      if (observed.has(input.id)) equal(observed.get(input.id), returned, 'SOURCE_IDENTITY_MISMATCH', 'repeated file load ' + input.id); observed.set(input.id, returned)
    }
  }
  check(t.declaredEntries.every(x => observed.has(x)), 'SOURCE_VERIFICATION_PENDING', 'exact declared loads', 'each required producer/helper/style loaded', t.declaredEntries.filter(x => !observed.has(x)))
  return raw
}
function validateProof(p, t, rawTrace, r, byInput, store, proven) {
  shape(p, ['schemaVersion', 'kind', 'binding', 'raw', 'trace', 'inputsSha256', 'verifier', 'files'], 'normalized proof')
  check(p.schemaVersion === 2 && p.kind === 'generated-source-proof' && p.binding === BINDING, 'SCHEMA_UNSUPPORTED', 'normalized proof schema', 'supported source-proof v2', p.schemaVersion + '/' + p.kind + '/' + p.binding)
  check(p.inputsSha256 === r.inputsSha256, 'SOURCE_IDENTITY_MISMATCH', 'proof input digest', r.inputsSha256, p.inputsSha256); bytesRow(p.trace, 'proof trace'); equal(r.verification.trace, p.trace, 'SOURCE_IDENTITY_MISMATCH', 'proof trace'); bytesRow(p.verifier, 'proof verifier', LIVE); equal(r.verification.verifier, p.verifier, 'SOURCE_IDENTITY_MISMATCH', 'proof verifier')
  const raw = parseJSON(store.add(p.raw, 'SOURCE_VERIFICATION_PENDING', 'raw module disk proof'), 'raw module disk proof')
  shape(raw, ['schemaVersion', 'status', 'started', 'finished', 'input', 'traceIdentity', 'checked', 'matched', 'results'], 'raw source proof', ['fullOSAndNonmoduleReadClosureVerified'])
  check(!Object.hasOwn(raw, 'fullOSAndNonmoduleReadClosureVerified') || raw.fullOSAndNonmoduleReadClosureVerified === false, 'SCHEMA_UNSUPPORTED', 'raw proof scope', 'known optional fullOSAndNonmoduleReadClosureVerified:false', raw.fullOSAndNonmoduleReadClosureVerified)
  check(raw.schemaVersion === 1, 'SCHEMA_UNSUPPORTED', 'raw proof schema', 1, raw.schemaVersion); text(raw.status, 'raw proof diagnostic status', 4096); text(raw.started, 'raw proof start', 100); text(raw.finished, 'raw proof finish', 100)
  shape(raw.input, ['path', 'sha256'], 'raw proof input'); rawPath(raw.input.path, 'raw proof input metadata', false); sha(raw.input.sha256, 'raw proof input digest')
  shape(raw.traceIdentity, ['sha256', 'bytes', 'eventCount'], 'raw proof trace identity'); const traceDigest = { size: raw.traceIdentity.bytes, sha256: raw.traceIdentity.sha256 }; bytesRow(traceDigest, 'raw proof trace digest'); equal(t.raw, traceDigest, 'SOURCE_IDENTITY_MISMATCH', 'raw proof trace'); check(raw.traceIdentity.eventCount === rawTrace.events.length, 'SOURCE_VERIFICATION_PENDING', 'raw proof event count', rawTrace.events.length, raw.traceIdentity.eventCount)
  const files = array(p.files, MAX_PATHS, 'proof files'), results = array(raw.results, MAX_PATHS, 'raw proof results')
  check(raw.checked === results.length && raw.matched === results.length && files.length === results.length, 'SOURCE_VERIFICATION_PENDING', 'raw/normalized proof row closure', results.length, files.length + '/' + raw.checked + '/' + raw.matched)
  const rawByPath = new Map()
  for (const row of results) {
    shape(row, ['path', 'expected', 'observed', 'match'], 'raw proof result'); const rel = /^(?:[A-Za-z]:[\/]|\/)/.test(row.path) ? rawRelative(row.path, rawTrace.repo, 'raw proof file') : relative(row.path, 'raw proof file')
    shape(row.expected, ['bytes', 'sha256'], 'raw expected'); shape(row.observed, ['bytes', 'sha256', 'exists'], 'raw observed')
    const expected = rawDigest(row.expected, 'raw expected', LIVE), actual = { size: row.observed.bytes, sha256: row.observed.sha256 }; bytesRow(actual, 'raw observed disk', LIVE)
    check(!rawByPath.has(rel), 'SOURCE_VERIFICATION_PENDING', 'raw proof path duplication', 'each file once', rel); rawByPath.set(rel, { expected, actual })
    check(row.observed.exists === true && row.match === true, 'SOURCE_VERIFICATION_PENDING', 'raw disk proof ' + rel, 'present and matched', row.observed.exists + '/' + row.match); equal(expected, actual, 'SOURCE_IDENTITY_MISMATCH', 'raw source/disk ' + rel)
  }
  const observed = new Map(t.events.filter(e => e.inputId !== null).map(e => [e.inputId, e.returnedSource])), consumed = new Set()
  for (const row of files) {
    shape(row, ['inputId', 'returnedSource', 'disk'], 'proof file'); id(row.inputId, 'proof input ID'); bytesRow(row.returnedSource, 'proof returned source', LIVE); bytesRow(row.disk, 'proof disk', LIVE)
    const input = byInput.get(row.inputId), rawRow = input && rawByPath.get(input.path)
    check(input && observed.has(input.id) && !proven.has(input.id) && rawRow && !consumed.has(input.path), 'SOURCE_VERIFICATION_PENDING', 'module-v2 returned source versus disk', 'one raw-matched proof per observed input/path', row.inputId)
    consumed.add(input.path)
    proven.add(input.id); equal(observed.get(input.id), row.returnedSource, 'SOURCE_IDENTITY_MISMATCH', 'proof returned source ' + input.id); equal(row.returnedSource, row.disk, 'SOURCE_IDENTITY_MISMATCH', 'proof source/disk ' + input.id); equal(input.bytes, row.disk, 'SOURCE_IDENTITY_MISMATCH', 'proof input/disk ' + input.id); equal(rawRow.expected, row.returnedSource, 'SOURCE_IDENTITY_MISMATCH', 'raw/normalized source ' + input.id); equal(rawRow.actual, row.disk, 'SOURCE_IDENTITY_MISMATCH', 'raw/normalized disk ' + input.id)
  }
  exactSet([...consumed], [...rawByPath.keys()], 'SOURCE_VERIFICATION_PENDING', 'raw proof path consumption')
}
function normalizedArg(v, roots) {
  const normalized = v.split(String.fromCharCode(92)).join('/')
  if (!/^(?:[A-Za-z]:\/|\/)/.test(normalized)) return v
  const s = rawPath(v, 'raw effective argument')
  for (const [name, root] of Object.entries(roots).sort((a, b) => b[1].length - a[1].length)) if (s === root || s.startsWith(root + '/')) return '$' + '{' + name + '}' + s.slice(root.length)
  fail('REPRODUCIBILITY_MISMATCH', 'raw effective argument', 'argument inside stable declared roots', v)
}
function validateReceipt(n, run, r, t, rawTrace, compiler, store) {
  shape(n, ['schemaVersion', 'kind', 'pipeline', 'binding', 'raw', 'label', 'exitCode', 'signal', 'error', 'inputsSha256', 'output', 'trace', 'verifier', 'execution'], 'normalized receipt')
  check(n.schemaVersion === 1 && n.kind === 'generated-run-receipt' && n.pipeline === PIPELINE && n.binding === BINDING, 'SCHEMA_UNSUPPORTED', 'receipt schema', 'supported normalized receipt v1', n.schemaVersion + '/' + n.kind + '/' + n.pipeline + '/' + n.binding)
  check(n.label === run.label && n.exitCode === 0 && n.signal === null && n.error === null && n.inputsSha256 === r.inputsSha256, 'REPRODUCIBILITY_MISMATCH', 'run ' + run.label + ' receipt label/exit/inputs', run.label + '/0/null/null/' + r.inputsSha256, n.label + '/' + n.exitCode + '/' + n.signal + '/' + n.error + '/' + n.inputsSha256)
  bytesRow(n.output, 'receipt output', TOTAL); equal(r.component, n.output, 'REPRODUCIBILITY_MISMATCH', 'receipt output'); bytesRow(n.trace, 'receipt trace'); equal(r.verification.trace, n.trace, 'REPRODUCIBILITY_MISMATCH', 'receipt trace'); bytesRow(n.verifier, 'receipt verifier', LIVE); equal(r.verification.verifier, n.verifier, 'REPRODUCIBILITY_MISMATCH', 'receipt verifier'); execution(n.execution, 'receipt execution'); check(canonicalJSON(n.execution) === canonicalJSON(r.execution), 'REPRODUCIBILITY_MISMATCH', 'receipt effective execution', r.execution, n.execution)
  const raw = parseJSON(store.add(n.raw, 'REPRODUCIBILITY_MISMATCH', 'raw run ' + run.label + ' receipt'), 'raw receipt')
  shape(raw, ['status', 'attempt', 'run', 'exe', 'args', 'cwd', 'TEMP', 'TMP', 'explicitRoots', 'trace', 'started', 'noRetry', 'finished', 'generatorInvocations', 'exitCode', 'signal', 'error', 'stdout', 'stderr', 'artifact', 'diagnostic', 'compilerBefore', 'compilerAfter', 'inputChanges', 'artifactMatchesInherited', 'legalOrHistoricGenerationClearanceClaimed', 'noInheritedTableOverwrite'], 'raw receipt')
  text(raw.status, 'raw receipt diagnostic status', 4096); text(raw.started, 'raw receipt start', 100); text(raw.finished, 'raw receipt finish', 100)
  check(raw.run === run.label.toLowerCase() && raw.exitCode === 0 && raw.signal === null && raw.error === null && raw.attempt === 1 && raw.generatorInvocations === 1 && raw.noRetry === true && raw.noInheritedTableOverwrite === true && raw.legalOrHistoricGenerationClearanceClaimed === false && raw.artifactMatchesInherited === true, 'REPRODUCIBILITY_MISMATCH', 'raw run ' + run.label + ' receipt process outcome', 'single successful no-retry run, no clearance/overwrite', raw.run + '/' + raw.exitCode + '/' + raw.signal + '/' + raw.error + '/' + raw.attempt + '/' + raw.generatorInvocations)
  check(Array.isArray(raw.inputChanges) && !raw.inputChanges.length, 'REPRODUCIBILITY_MISMATCH', 'raw changed inputs', 'no changed declared inputs', raw.inputChanges)
  equal(r.component, rawFile(raw.artifact, 'raw table artifact'), 'REPRODUCIBILITY_MISMATCH', 'raw receipt artifact'); rawFile(raw.stdout, 'raw stdout metadata'); rawFile(raw.stderr, 'raw stderr metadata'); rawFile(raw.diagnostic, 'raw diagnostic metadata')
  equal(compiler.bytes, rawDigest(raw.compilerBefore, 'compiler before'), 'REPRODUCIBILITY_MISMATCH', 'raw compiler before'); equal(compiler.bytes, rawDigest(raw.compilerAfter, 'compiler after'), 'REPRODUCIBILITY_MISMATCH', 'raw compiler after')
  shape(raw.trace, ['path', 'bytes', 'sha256', 'node', 'eventCount', 'closedNormally', 'dropped', 'expectedEntryCount', 'missingExpectedModuleEntries', 'uncoveredFileLoads', 'error', 'traceShapeHealthy', 'returnedSourceVsDiskVerification', 'allOSAndNonmoduleReadClosureVerified'], 'raw receipt trace')
  rawPath(raw.trace.path, 'raw receipt trace metadata', false); equal(t.raw, { size: raw.trace.bytes, sha256: raw.trace.sha256 }, 'REPRODUCIBILITY_MISMATCH', 'raw receipt trace digest')
  check(raw.trace.node === r.execution.nodeVersion && raw.trace.eventCount === t.events.length && raw.trace.closedNormally === true && raw.trace.dropped === 0 && raw.trace.expectedEntryCount === t.declaredEntries.length
    && Array.isArray(raw.trace.missingExpectedModuleEntries) && !raw.trace.missingExpectedModuleEntries.length && Array.isArray(raw.trace.uncoveredFileLoads) && !raw.trace.uncoveredFileLoads.length
    && raw.trace.error === null && raw.trace.traceShapeHealthy === true && raw.trace.allOSAndNonmoduleReadClosureVerified === false, 'REPRODUCIBILITY_MISMATCH', 'raw receipt trace closure', 'matching parsed normal trace, required set, zero drops; allOS false', raw.trace)
  // Immutable raw pending/stale text is diagnostic, never proof/promotion.
  text(raw.trace.returnedSourceVsDiskVerification, 'raw stale diagnostic', 4096)
  shape(raw.explicitRoots, ['uiRoot', 'naiveRoot', 'outRoot'], 'raw explicit roots')
  const cwd = rawPath(raw.cwd, 'raw cwd'), exe = rawPath(raw.exe, 'raw Node executable')
  check(cwd === rawPath(rawTrace.repo, 'trace repo') && exe === rawPath(rawTrace.execPath, 'trace Node'), 'REPRODUCIBILITY_MISMATCH', 'receipt/trace source roots', rawTrace.repo + '/' + rawTrace.execPath, raw.cwd + '/' + raw.exe)
  const args = array(raw.args, 256, 'raw argv'); for (const a of args) text(a, 'raw argv', 4096); const i = args.indexOf('--tools'); check(i >= 0 && i + 1 < args.length, 'REPRODUCIBILITY_MISMATCH', 'raw compiler argv', 'explicit --tools executable', args); check(args.lastIndexOf('--tools') === i, 'SOURCE_VERIFICATION_PENDING', 'executed compiler argument', 'one explicit --tools executable', args)
  const compilerPath = rawPath(args[i + 1], 'raw compiler path'), roots = { repo: cwd, output: rawPath(raw.explicitRoots.outRoot, 'raw output root'), node: exe.slice(0, exe.lastIndexOf('/')), compiler: compilerPath.slice(0, compilerPath.lastIndexOf('/')) }
  const ordered = args.map(a => normalizedArg(a, roots)); check(canonicalJSON(ordered, 'argv') === canonicalJSON(r.execution.argv, 'argv'), 'REPRODUCIBILITY_MISMATCH', 'raw ordered effective argv', r.execution.argv, ordered)
  const location = input => '$' + '{' + input.root + '}/' + input.path
  for (const [role, executed] of [['node-executable', exe], ['compiler-executable', compilerPath]]) {
    const input = r.inputs.find(x => x.role === role), expected = normalizedArg(executed, roots)
    check(location(input) === expected, 'SOURCE_VERIFICATION_PENDING', 'executed input location ' + role, expected, location(input))
  }
  const preload = args.indexOf('--require')
  check(preload >= 0 && preload + 1 < args.length && args.lastIndexOf('--require') === preload, 'SOURCE_VERIFICATION_PENDING', 'executed source-verifier argument', 'one explicit --require path', args)
  const hook = normalizedArg(args[preload + 1], roots)
  check(r.inputs.some(x => x.role === 'source-verifier' && location(x) === hook), 'SOURCE_VERIFICATION_PENDING', 'executed source-verifier location', hook, r.inputs.filter(x => x.role === 'source-verifier').map(location))
  const expectedSettings = {}
  for (const [key, value] of [['CRABPAD_UI_ROOT', raw.explicitRoots.uiRoot], ['CRABPAD_NAIVE_ROOT', raw.explicitRoots.naiveRoot], ['CRABPAD_OUT_ROOT', raw.explicitRoots.outRoot], ['TEMP', raw.TEMP], ['TMP', raw.TMP]]) {
    expectedSettings[key] = normalizedArg(rawPath(value, 'raw effective setting ' + key), roots)
  }
  for (const [key, expected] of Object.entries(expectedSettings)) {
    check(Object.hasOwn(r.execution.settings, key) && r.execution.settings[key] === expected, 'REPRODUCIBILITY_MISMATCH', 'raw effective setting ' + key, expected, r.execution.settings[key])
  }
}
function walk(directory, expected, pending) {
  check(expected.size <= MAX_PATHS, 'INPUT_TOO_LARGE', 'complete material file set', MAX_PATHS, expected.size)
  noLinks(directory, true); const actual = new Set(), parents = new Set(['']); let count = 0
  for (const name of expected) { const p = name.split('/'); for (let i = 1; i < p.length; i++) parents.add(p.slice(0, i).join('/')) }
  function visit(prefix) {
    const entries = fs.readdirSync(path.join(directory, prefix)), cases = new Set()
    for (const name of entries) {
      const file = prefix ? prefix + '/' + name : name; relative(file, 'material filesystem path'); check(!cases.has(name.toLowerCase()), 'PATH_INVALID', 'filesystem case collision', 'unique case spelling', file); cases.add(name.toLowerCase()); check(++count <= MAX_PATHS * 2, 'INPUT_TOO_LARGE', 'filesystem entries', MAX_PATHS * 2, count)
      const stat = fs.lstatSync(path.join(directory, file)); check(!stat.isSymbolicLink(), 'PATH_INVALID', file, 'ordinary unlinked material', 'linked/junction material')
      if (stat.isDirectory()) { check(parents.has(file), 'FILE_SET_MISMATCH', 'material directory closure', 'only parents of declared files', file); visit(file) }
      else { check(stat.isFile() && stat.nlink === 1, 'PATH_INVALID', file, 'ordinary single-link material', 'linked/non-file'); if (file === 'INCOMPLETE.txt' && pending) continue; actual.add(file) }
    }
  }
  visit(''); const missing = [...expected].filter(x => !actual.has(x)), extra = [...actual].filter(x => !expected.has(x)); check(!missing.length && !extra.length, 'FILE_SET_MISMATCH', 'material file closure', 'exact declared files', { missing, extra })
}
function validateOuter(directory, r, generatedContents) {
  const file = readIdentity(path.join(directory, 'inventory.json'), INVENTORY, true, 'SCHEMA_UNSUPPORTED', 'outer inventory'), outer = parseJSON(file.bytes, 'outer inventory')
  shape(outer, ['schemaVersion', 'kind', 'status', 'licensesComplete', 'buildId', 'runtimeSha256', 'packages', 'files', 'missing', 'caveats', 'generatedComponents'], 'outer inventory')
  check(outer.schemaVersion === 2 && outer.kind === 'distribution' && outer.status === STATUS && outer.licensesComplete === false, 'SCHEMA_UNSUPPORTED', 'outer version/kind/status', 'distribution-v2/false-clearance', outer.schemaVersion + '/' + outer.kind + '/' + outer.status + '/' + outer.licensesComplete)
  text(outer.buildId, 'outer build identity', 4096); sha(outer.runtimeSha256, 'outer runtime identity'); array(outer.packages, MAX_PACKAGES, 'outer packages'); array(outer.missing, MAX_PATHS, 'outer missing'); array(outer.caveats, MAX_PATHS, 'outer caveats')
  const g = outer.generatedComponents; shape(g, ['componentPath', 'companion', 'derivationSha256'], 'outer generatedComponents'); fileRow(g.companion, 'outer companion')
  check(g.componentPath === COMPONENT && g.companion.path === COMPANION && g.derivationSha256 === r.derivationSha256, 'SCHEMA_UNSUPPORTED', 'outer generated binding', COMPONENT + '/' + COMPANION + '/' + r.derivationSha256, g); equal(g.companion, digest(generatedContents.get(COMPANION)), 'COPY_HASH_MISMATCH', 'outer companion actual digest')
  const rows = array(outer.files, MAX_PATHS, 'outer file rows'), seen = new Map(), folded = new Map(); let total = file.identity.size
  for (const row of rows) {
    fileRow(row, 'outer material row'); check(!['inventory.json', COMPONENT, 'INCOMPLETE.txt'].includes(row.path), 'SCHEMA_UNSUPPORTED', 'outer reserved path', 'non-self ordinary material path', row.path); check(!seen.has(row.path), 'SCHEMA_UNSUPPORTED', 'outer duplicate file entry', 'one entry per path', row.path); check(!folded.has(row.path.toLowerCase()), 'PATH_INVALID', 'outer case collision', folded.get(row.path.toLowerCase()) || row.path, row.path); folded.set(row.path.toLowerCase(), row.path)
    const actual = readIdentity(path.join(directory, row.path), FILE, true, 'COPY_HASH_MISMATCH', 'outer material ' + row.path); equal(row, actual.identity, 'COPY_HASH_MISMATCH', 'outer actual material ' + row.path); total += actual.identity.size; check(total <= TOTAL, 'INPUT_TOO_LARGE', 'outer total material bytes', TOTAL, total); seen.set(row.path, row)
    if (generatedContents.has(row.path)) check(generatedContents.get(row.path).equals(actual.bytes), 'COPY_HASH_MISMATCH', 'outer generated copy ' + row.path, digest(generatedContents.get(row.path)), actual.identity)
  }
  for (const [name, bytes] of generatedContents) { check(seen.has(name), 'FILE_SET_MISMATCH', 'outer required generated material', name, 'missing inventory entry'); equal(seen.get(name), digest(bytes), 'COPY_HASH_MISMATCH', 'outer generated reference ' + name) }
  check(seen.has('NOTICES.md'), 'FILE_SET_MISMATCH', 'outer required notices', 'NOTICES.md', 'missing'); walk(directory, new Set(['inventory.json', ...seen.keys()]), false)
}
function readSnapshot(directory, componentBytes, pending = false) {
  const root = path.resolve(text(directory, 'material directory', 4096)), store = storeFor(root), bytes = readIdentity(path.join(root, COMPANION), FILE, true, 'PROVENANCE_MISSING', 'generated companion').bytes
  if (!pending) {
    // The marker is the exact spelling only: a case-alias "marker" on a
    // case-insensitive filesystem is a reserved-name violation (PATH_INVALID
    // at the declared row below), not a pending capture.
    let marked = false
    try {
      fs.lstatSync(path.join(root, 'INCOMPLETE.txt'))
      marked = fs.readdirSync(root).some(entry => entry === 'INCOMPLETE.txt')
    } catch (e) { if (e.code !== 'ENOENT') throw e }
    check(!marked, 'SOURCE_VERIFICATION_PENDING', 'incomplete capture marker', 'absent INCOMPLETE.txt on public reads', 'INCOMPLETE.txt present')
  }
  store.companion(bytes); const record = parseJSON(bytes, 'generated companion'); validateRecord(record, componentBytes, store)
  const contents = new Map([...store.contents].sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0)); let outer = false
  try { fs.lstatSync(path.join(root, 'inventory.json')); outer = true } catch (e) { if (e.code !== 'ENOENT') throw e }
  if (outer) validateOuter(root, record, contents); else walk(root, new Set(contents.keys()), pending)
  return { companion: record, contents }
}
function guarded(action) { try { return action() } catch (e) { if (String(e.code).startsWith('GENERATED_') && Array.isArray(e.issues)) throw e; fail('SOURCE_IDENTITY_MISMATCH', 'generated-material I/O or JSON boundary', 'successful bounded validation', e.code || e.message) } }
function readGeneratedMaterials(directory, componentBytes) { return guarded(() => readSnapshot(directory, componentBytes)) }
function inspectGeneratedMaterials(directory, componentBytes) { try { return { snapshot: readGeneratedMaterials(directory, componentBytes), issues: [] } } catch (e) { return { snapshot: null, issues: e.issues } } }
function liveInputs(r, roots, code) {
  check(object(roots), 'SCHEMA_UNSUPPORTED', 'actual source roots', 'explicit root-directory record', typeof roots); const actual = new Map(), paths = new Map()
  for (const input of r.inputs) {
    check(Object.hasOwn(roots, input.root) && typeof roots[input.root] === 'string' && path.isAbsolute(roots[input.root]), 'SOURCE_IDENTITY_MISMATCH', 'actual input root ' + input.id, 'explicit available absolute root ' + input.root, roots[input.root] ?? null)
    const root = path.resolve(roots[input.root]), file = path.join(root, input.path); check(file.startsWith(root + path.sep), 'PATH_INVALID', 'actual input ' + input.id, 'root-contained input', file)
    const key = input.root + '/' + input.path; let value = paths.get(key); if (!value) { value = readIdentity(file, ['node-executable', 'compiler-executable'].includes(input.role) ? EXECUTABLE : LIVE, false, code, 'actual input ' + input.id).identity; paths.set(key, value) }
    equal(input.bytes, value, code, 'actual disk input ' + input.id); actual.set(input.id, value)
  }
  return actual
}
function derivationHash(r, trace, files) { const v = r.verification; return canonicalHash({ pipeline: r.pipeline, inputsSha256: r.inputsSha256, component: r.component, associations: r.associations, verification: { state: v.state, traceSchemaVersion: v.traceSchemaVersion, verifier: v.verifier, declaredEntries: v.declaredEntries, events: trace.events, sourceProofs: files, normallyClosed: v.normallyClosed, droppedEvents: v.droppedEvents, returnedSourceDisk: v.returnedSourceDisk } }) }
function captureGeneratedMaterials(args) {
  return guarded(() => {
    shape(args, ['outDir', 'evidenceDirectory', 'componentBytes', 'runBytes', 'runEvidence', 'roots'], 'capture arguments')
    const descriptor = Object.getOwnPropertyDescriptor(args, 'roots')
    check(descriptor && Object.hasOwn(descriptor, 'value'), 'SCHEMA_UNSUPPORTED', 'actual source roots', 'plain data property', 'accessor property')
    const roots = clone(descriptor.value, 'actual source roots')
    check(object(roots), 'SCHEMA_UNSUPPORTED', 'actual source roots', 'explicit root-directory record', typeof roots)
    check(Object.keys(roots).length <= MAX_PATHS, 'INPUT_TOO_LARGE', 'actual root count', MAX_PATHS, Object.keys(roots).length)
    for (const [name, value] of Object.entries(roots)) { id(name, 'actual source root key'); text(value, 'actual source root ' + name, 4096); check(path.isAbsolute(value), 'SOURCE_IDENTITY_MISMATCH', 'actual source root ' + name, 'explicit absolute directory', value); roots[name] = path.resolve(value) }
    Object.freeze(roots)
    const out = path.resolve(text(args.outDir, 'capture output', 4096)), evidence = path.resolve(text(args.evidenceDirectory, 'capture evidence', 4096))
    check(out !== evidence && !evidence.startsWith(out + path.sep), 'PATH_INVALID', 'capture source/output', 'distinct evidence and new exclusive output', out)
    try { fs.lstatSync(out); fail('OUTPUT_EXISTS', 'exclusive capture output', 'absent directory', out) } catch (e) { if (e.code !== 'ENOENT') throw e }
    shape(args.runBytes, ['A', 'B'], 'actual run buffers'); const record = clone(args.runEvidence, 'capture companion'), store = storeFor(evidence)
    const verified = validateRecord(record, args.componentBytes, store, true)
    function runs(code) { for (const label of ['A', 'B']) { const bytes = args.runBytes[label]; check(Buffer.isBuffer(bytes), code, 'actual run ' + label, 'actual Buffer', typeof bytes); check(bytes.length <= TOTAL, 'INPUT_TOO_LARGE', 'actual run ' + label + ' bytes', TOTAL, bytes.length); equal(record.component, digest(bytes), code, 'actual run ' + label + ' output'); check(bytes.equals(args.componentBytes), code, 'actual run ' + label + ' byte comparison', 'byte-equal to actual table', 'different bytes') } }
    runs('REPRODUCIBILITY_MISMATCH'); equal(record.verification.verifier, readIdentity(__filename, LIVE, false, 'SOURCE_IDENTITY_MISMATCH', 'current verifier implementation').identity, 'SOURCE_IDENTITY_MISMATCH', 'current verifier implementation')
    const actual = liveInputs(record, roots, 'SOURCE_IDENTITY_MISMATCH'); for (const row of verified.files) equal(row.disk, actual.get(row.inputId), 'SOURCE_IDENTITY_MISMATCH', 'independent returned-source/disk ' + row.inputId)
    // Sole authorized promotion: detached output record after real live proof.
    // Inputs and all raw/normalized receipt/proof bytes remain unchanged.
    record.verification.state = 'REPRODUCED_DECLARED_INPUTS_VERIFIED'; record.verification.returnedSourceDisk = 'VERIFIED'; record.derivationSha256 = derivationHash(record, verified.trace, verified.files)
    store.companion(Buffer.from(JSON.stringify(record, null, 2) + '\n'))
    noLinks(path.dirname(out), true); fs.mkdirSync(out); const marker = path.join(out, 'INCOMPLETE.txt'); fs.writeFileSync(marker, 'GENERATED_CAPTURE_PENDING\n', { flag: 'wx' })
    try {
      for (const [name, value] of [...store.contents].sort((a, b) => a[0] === COMPANION ? 1 : b[0] === COMPANION ? -1 : a[0] < b[0] ? -1 : 1)) { const destination = path.join(out, name); fs.mkdirSync(path.dirname(destination), { recursive: true }); fs.writeFileSync(destination, value, { flag: 'wx' }) }
      const snapshot = readSnapshot(out, args.componentBytes, true)
      liveInputs(record, roots, 'COPY_HASH_MISMATCH'); runs('COPY_HASH_MISMATCH')
      for (const [name, value] of store.contents) if (name !== COMPANION) equal(digest(value), readIdentity(path.join(evidence, name), FILE, false, 'COPY_HASH_MISMATCH', 'post-copy source material ' + name).identity, 'COPY_HASH_MISMATCH', 'post-copy source material ' + name)
      equal(record.verification.verifier, readIdentity(__filename, LIVE, false, 'COPY_HASH_MISMATCH', 'current verifier post-copy').identity, 'COPY_HASH_MISMATCH', 'current verifier post-copy')
      // Last fallible operation. Return already checked map with no later I/O.
      fs.unlinkSync(marker); return snapshot
    } catch (e) { if (e.code === 'GENERATED_COPY_HASH_MISMATCH') throw e; const issue = e.issues?.[0]; fail('COPY_HASH_MISMATCH', issue?.subject || 'pending copied-material verification', issue?.expected ?? 'verified exact copy', issue?.actual ?? (e.code || e.message)) }
  })
}
module.exports = { captureGeneratedMaterials, readGeneratedMaterials, inspectGeneratedMaterials }
