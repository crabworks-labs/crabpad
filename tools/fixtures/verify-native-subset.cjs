const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')
const root = path.resolve(__dirname, '../..')
const verify = require(path.join(root, 'tools/verify.cjs'))
const out = path.join(root, 'target/verify/starter-input-release/native')
fs.mkdirSync(out, { recursive: true })
const results = []
for (const [index, step] of verify.steps.entries()) {
  if (index >= 16) { results.push({ name: step.name, status: 'NOT_RUN', reason: 'Official browser acquisition required' }); continue }
  const raw = spawnSync(step.file, step.args, { cwd: root, encoding: 'utf8', timeout: 600000, maxBuffer: 64 * 1024 * 1024,
    env: { ...process.env, TEMP: path.join(root, 'target/tmp'), TMP: path.join(root, 'target/tmp') } })
  const output = `${raw.stdout || ''}${raw.stderr || ''}`
  const gate = step.gate(output, { status: raw.status, error: raw.error, out: output })
  fs.writeFileSync(path.join(out, `${index + 1}.log`), output, { flag: 'wx' })
  results.push({ name: step.name, exitCode: raw.status, ...gate })
  console.log(`${gate.ok ? 'PASS' : 'FAIL'} ${step.name}: ${gate.detail}`)
}
fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify(results, null, 2))
process.exitCode = results.some(result => result.ok === false) ? 1 : 0
