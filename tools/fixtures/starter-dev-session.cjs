// Live native pipe contract. Starts only the supplied generated project's native runtime.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawn } = require('node:child_process')

async function verify(project) {
  project = path.resolve(project)
  const cli = require(path.join(project, 'native/cli.cjs'))
  const first = await cli.build(true)
  const second = await cli.build(true)
  const firstId = path.basename(first)
  const secondId = path.basename(second)
  const child = spawn(path.join(project, 'native/crabpad-native.exe'), ['--root', first, '--dev-pipe'], {
    cwd: project, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: false,
  })
  let log = ''
  const pending = new Set()
  const append = data => {
    const text = data.toString()
    log += text
    process.stdout.write(text)
    for (const resolve of pending) resolve()
  }
  child.stdout.on('data', append)
  child.stderr.on('data', append)
  const wait = pattern => new Promise((resolve, reject) => {
    const check = () => {
      if (!pattern.test(log)) return
      clearTimeout(timer); pending.delete(check); resolve()
    }
    const timer = setTimeout(() => { pending.delete(check); reject(new Error(`Missing ${pattern}: ${log}`)) }, 30000)
    pending.add(check); check()
  })
  const exit = new Promise((resolve, reject) => { child.once('error', reject); child.once('exit', (code, signal) => resolve({ code, signal })) })
  let failure
  try {
    child.stdin.write(JSON.stringify({ op: 'update', root: second }) + '\n')
    await wait(new RegExp(`dev: APPLY build=${secondId} revision=2 kind=patch`))
    child.stdin.write(JSON.stringify({ op: 'update', root: first }) + '\n')
    await wait(/dev: REJECT stale development generation: revision=1 accepted=2/)
    assert.ok(!log.includes(`dev: APPLY build=${firstId}`), 'old generation must never be accepted again')
  } catch (error) { failure = error }
  finally {
    child.stdin.end(JSON.stringify({ op: 'close' }) + '\n')
    let timer
    const result = await Promise.race([exit, new Promise((_, reject) => { timer = setTimeout(() => reject(new Error('native close timed out')), 30000) })])
    clearTimeout(timer)
    fs.writeFileSync(path.join(project, 'target/dev-pipe-evidence.log'), log, { flag: 'wx' })
    assert.equal(result.code, 0, `native exit=${result.code} signal=${result.signal}`)
  }
  if (failure) throw failure
  console.log(`dev-pipe: PASS apply-new/reject-replay/normal-close ${project}`)
}
verify(process.argv[2]).catch(error => { console.error(error); process.exitCode = 1 })
