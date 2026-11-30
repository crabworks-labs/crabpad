'use strict'
const fs = require('node:fs')

function tailLines(out, n = 12) {
  return out
    .split(/\r?\n/)
    .map((l) => l.trimEnd())
    .filter((l) => l !== '')
    .slice(-n)
}

function checkNodeTap(stdout, summary) {
  const text = stdout.replace(/\r\n/g, '\n').trimEnd()
  const footer = text.split('\n').slice(-9)
  const pattern = /^1\.\.(\d+)\n# tests (\d+)\n# suites (\d+)\n# pass (\d+)\n# fail (\d+)\n# cancelled (\d+)\n# skipped (\d+)\n# todo (\d+)\n# duration_ms \d+(?:\.\d+)?$/
  const m = pattern.exec(footer.join('\n'))
  if (!text.startsWith('TAP version 13\n') || (text.match(/^1\.\.\d+$/gm) || []).length !== 1 || !m) throw Error('stdout 缺少唯一完整 TAP 13 终态')
  for (const [i, k] of ['topLevel', 'tests', 'suites', 'passed', 'failed', 'cancelled', 'skipped', 'todo'].entries()) {
    if (Number(m[i + 1]) !== summary.counts?.[k]) throw Error(`TAP ${k}=${m[i + 1]}，Node 终态=${summary.counts?.[k]}`)
  }
}

function gateNodeTests(out, res, journal) {
  const bad = [], pending = new Set(res.expected), active = new Set()
  const sums = { tests: 0, passed: 0, failed: 0, cancelled: 0, skipped: 0, todo: 0 }
  let completed = 0, terminal, run
  try {
    if (res.discoveryError) throw res.discoveryError
    const lines = fs.readFileSync(journal, 'utf8').split('\n')
    const fragment = lines.pop()
    for (let i = 0; i < lines.length; i++) {
      let r
      try { r = JSON.parse(lines[i]) } catch { throw Error(`回执第 ${i + 1} 行 JSON 损坏`) }
      if (i === 0) {
        if (r.kind !== 'run-begin' || !Number.isInteger(res.testPid) || res.testPid <= 0 || r.pid !== res.testPid || typeof r.run !== 'string' || !r.run) {
          throw Error(`回执进程不符：observed=${r.pid} expected=${res.testPid}`)
        }
        run = r.run
      }
      if (r.version !== 1 || r.run !== run) throw Error(`回执第 ${i + 1} 行版本错误或混轮`)
      if (i === 0) continue
      if (terminal) throw Error(`终态之后还有回执：第 ${i + 1} 行`)
      if (r.kind === 'runner-summary') {
        terminal = r
        continue
      }
      const f = r.file
      if (!pending.has(f)) throw Error(`非本轮或重复的文件回执：${f ?? r.kind}`)
      if (r.kind === 'file-begin') {
        if (active.has(f)) throw Error(`重复文件开始回执：${f}`)
        active.add(f)
        continue
      }
      if (r.kind !== 'file-end' || !active.delete(f)) throw Error(`并行文件回执顺序无效：${f} ${r.kind}`)
      pending.delete(f)
      completed++
      if (r.status !== 'PASS' || !(r.counts?.tests > 0) || r.counts.failed !== 0 || r.counts.cancelled !== 0) {
        bad.push(`文件未通过：${f} status=${r.status} counts=${JSON.stringify(r.counts)}`)
      }
      if (r.counts == null) continue
      for (const k of Object.keys(sums)) {
        if (!Number.isSafeInteger(r.counts[k]) || r.counts[k] < 0) throw Error(`文件计数无效：${f} ${k}=${r.counts[k]}`)
        sums[k] += r.counts[k]
      }
      const c = r.counts
      if (c.tests !== c.passed + c.failed + c.cancelled + c.skipped + c.todo) throw Error(`文件结果数不配平：${f} ${JSON.stringify(c)}`)
      if (c.skipped !== 0 || c.todo !== 0) bad.push(`文件有未完成用例：${f} skipped=${c.skipped} todo=${c.todo}`)
    }
    if (fragment) throw Error(`回执第 ${lines.length + 1} 行不完整`)
    if (pending.size) bad.push(`缺文件终态：${[...pending].join(', ')}`)
    if (terminal && (!Array.isArray(terminal.openFiles) || [...active].sort().join('\n') !== [...terminal.openFiles].sort().join('\n'))) {
      bad.push(`运行终态 openFiles 与活动文件不符：active=${[...active].join(',')} terminal=${JSON.stringify(terminal.openFiles)}`)
    }
    if (terminal?.success !== true || !Array.isArray(terminal.openFiles) || terminal.openFiles.length) bad.push('缺少完整绿色 Node 终态')
    if (terminal) {
      checkNodeTap(res.stdout, terminal)
      if (terminal.success === true) for (const [k, total] of Object.entries(sums)) {
        if (terminal.counts[k] !== total) throw Error(`Node 计数不符：${k} 文件合计=${total} 终态=${terminal.counts[k]}`)
      }
    }
  } catch (e) { bad.push(`逐文件回执：${e.message}`) }
  const ok = res.status === 0 && !res.error && bad.length === 0
  if (res.status !== 0 || res.error) bad.push(...tailLines(out))
  return { ok, detail: `exit=${res.status} 文件=${completed}/${res.expected.length} 用例=${sums.tests}`, badLines: bad }
}
module.exports = { tailLines, gateNodeTests }
