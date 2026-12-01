'use strict'
// Companion to generated-material-fixture.cjs (which stays data-only and is not
// modified here). A file may capture one fixture `G` in `before()` and share its
// snapshot read-only; tests that have to write into the fixture's *repo inputs*
// (append bytes, replace lock/manifest files, run a tiny tool with the repo as its
// root) call writeInputs(G, newRoot) to receive a private root that holds every
// declared input byte, mirroring the fixture's own root layout. Only `args.roots` is
// rebased: the snapshot/evidence still belong to G and are never copied or rewritten.
const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')

function writeInputs(G, newRoot) {
  const root = path.resolve(newRoot)
  if (!fs.existsSync(root)) throw new Error('Generated input root must be a fresh existing directory: ' + root)
  if (fs.readdirSync(root).length) throw new Error('Generated input root must be empty: ' + root)
  const roots = {}
  for (const [id, directory] of Object.entries(G.args.roots)) {
    const relative = path.relative(G.root, directory)
    if (!relative || path.isAbsolute(relative) || relative.split(path.sep).includes('..')) {
      throw new Error('Fixture root is not inside the fixture directory: ' + directory)
    }
    roots[id] = path.join(root, relative)
  }
  const written = []
  for (const row of G.inputs) {
    if (!Object.hasOwn(roots, row.root)) throw new Error('Fixture input declares an unknown root: ' + row.id)
    const from = path.join(G.args.roots[row.root], row.path), to = path.join(roots[row.root], row.path)
    const value = fs.readFileSync(from)
    if (value.length !== row.bytes.size || crypto.createHash('sha256').update(value).digest('hex') !== row.bytes.sha256) {
      // Fail closed: a private root must carry exactly the bytes the shared fixture declared.
      throw new Error('Shared fixture input drifted from its declared identity: ' + row.id + ' (' + row.path + ')')
    }
    fs.mkdirSync(path.dirname(to), { recursive: true })
    // The fixture declares one license original under several input IDs (css-render and
    // css-render-bem reuse vueuc's text); a repeated path must repeat the same bytes.
    if (fs.existsSync(to)) {
      if (!fs.readFileSync(to).equals(value)) throw new Error('Conflicting duplicate fixture input: ' + row.id + ' (' + row.path + ')')
    } else fs.writeFileSync(to, value, { flag: 'wx' })
    written.push(to)
  }
  return { root, roots, written }
}

module.exports = { writeInputs }
