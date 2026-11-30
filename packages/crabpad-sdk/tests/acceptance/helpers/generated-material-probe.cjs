'use strict'
const fs = require('node:fs')
const material = require(process.argv[2])
const q = JSON.parse(fs.readFileSync(process.argv[3], 'utf8'))
const a = q.args
const bytes = Buffer.from(a.componentBytes, 'base64')
a.componentBytes = bytes
a.runBytes = { A: Buffer.from(a.runBytes.A, 'base64'), B: Buffer.from(a.runBytes.B, 'base64') }
try {
  const result = q.mode === 'capture' ? material.captureGeneratedMaterials(a) : material.readGeneratedMaterials(q.directory, bytes)
  const r = result.companion
  console.log(JSON.stringify({ ok: true, files: result.contents.size, names: [...result.contents.keys()], state: r.verification.state,
    licensesComplete: r.licensesComplete, allInputsAudited: r.allInputsAudited, semanticOriginalAudited: r.semanticOriginalAudited }))
  process.exitCode = 0
} catch (e) {
  console.log(JSON.stringify({ code: e.code, issues: e.issues, message: e.message }))
  process.exitCode = 1
}
