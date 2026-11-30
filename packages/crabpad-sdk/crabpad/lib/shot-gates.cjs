'use strict'

function tailLines(output, limit = 4) {
  return output.split(/\r?\n/).map(line => line.trimEnd()).filter(Boolean).slice(-limit)
}

function gateShotUi(output, result) {
  const required = ['mbox', 'banner', 'fileicon', 'about', 'naiveselect', 'scaffold']
  const lines = output.split(/\r?\n/)
  const terminals = lines.filter(line => /^\s*shot-ui:/.test(line))
  const terminal = terminals.length === 1
    ? /^shot-ui: scenes=\[([^\]]*)\] failed=\[([^\]]*)\] (ALL PASS|FAIL)$/.exec(terminals[0])
    : null
  const scenes = terminal ? terminal[1].split(',') : []
  const missing = required.filter(scene => !scenes.includes(scene))
  const duplicates = scenes.filter((scene, index) => scenes.indexOf(scene) !== index)
  const unexpected = scenes.filter(scene => !required.includes(scene))
  const failures = lines.filter(line => /^\s*shot-[\w-]+:/.test(line) && /\bFAIL\b/.test(line))
  if (terminals.length !== 1) failures.push(`terminal rows=${terminals.length}; expected exactly one`)
  else if (!terminal) failures.push(`invalid shot-ui terminal: ${terminals[0]}`)
  else {
    if (missing.length || duplicates.length || unexpected.length) {
      failures.push(`scenes=[${terminal[1]}] missing=${JSON.stringify(missing)} duplicates=${JSON.stringify(duplicates)} unexpected=${JSON.stringify(unexpected)}`)
    }
    if (terminal[2] !== '' || terminal[3] !== 'ALL PASS') failures.push(`failed=[${terminal[2]}] verdict=${terminal[3]}; expected failed=[] ALL PASS`)
  }
  const allPassed = Boolean(terminal) && failures.length === 0
  return {
    ok: !result.error && result.status === 0 && allPassed,
    detail: `exit=${result.status} terminal=${terminals.length}/1 scenes=${scenes.length}/${required.length} ${allPassed ? 'ALL PASS' : 'FAIL'}`,
    badLines: failures.length ? failures : (allPassed ? [] : tailLines(output)),
  }
}

module.exports = { gateShotUi }
