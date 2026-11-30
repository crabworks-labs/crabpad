'use strict'
// Observe the actual sources returned by Node, not a filesystem-read substitute.
// Bootstrap/builtins, Rust inputs and OS/nonmodule reads remain outside this trace.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { registerHooks } = require('node:module')
const { fileURLToPath } = require('node:url')

const repo = path.resolve(__dirname, '../../../../../')
const target = path.resolve(repo, process.env.CARGO_TARGET_DIR || 'target')
const sink = process.env.CRABPAD_LOAD_V2_SINK
if (typeof registerHooks !== 'function') throw new Error('node:module.registerHooks unavailable')
if (!sink || !path.isAbsolute(sink)) throw new Error('Missing absolute module trace sink')
const relative = path.relative(target, sink)
if (!relative || relative.startsWith('..') || path.isAbsolute(relative) || fs.existsSync(sink)) {
  throw new Error('Module trace sink must be new below target')
}
let parent = path.dirname(sink)
while (parent !== path.parse(parent).root) {
  const stat = fs.lstatSync(parent)
  if (!stat.isDirectory() || stat.isSymbolicLink()) throw new Error('Linked module trace sink')
  parent = path.dirname(parent)
}

const events = []
const maximum = 65536
let attempted = 0
let dropped = 0
const digest = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
registerHooks({
  load(url, context, nextLoad) {
    const result = nextLoad(url, context)
    attempted++
    if (events.length >= maximum) {
      dropped++
      return result
    }
    const file = url.startsWith('file:') ? fileURLToPath(url) : null
    const source = file === null || result.source == null ? null
      : typeof result.source === 'string' ? Buffer.from(result.source, 'utf8') : Buffer.from(result.source)
    events.push({ url, path: file, format: result.format,
      sourceBytes: source?.length ?? null, sourceSha256: source === null ? null : digest(source),
      fileSourceCovered: file === null || source !== null })
    return result
  },
})
process.on('exit', exitCode => {
  fs.writeFileSync(sink, JSON.stringify({ schemaVersion: 1,
    mechanism: 'node:module.registerHooks synchronous load around nextLoad',
    node: process.version, execPath: process.execPath, repo: process.cwd(), exitCode,
    closedNormally: true, attempted, eventCount: events.length, dropped, maxEvents: maximum, events,
    coverage: { moduleLoadsOnly: true, fsObservers: false, sourceReturnedByNextLoad: true,
      bootstrapInputsExcluded: ['this preload and builtin fs/path/crypto/module/url before registration'],
      OSAndNonmoduleReads: 'unverified', ambientCargoConfig: 'unverified' },
  }, null, 2) + '\n', { flag: 'wx' })
})
