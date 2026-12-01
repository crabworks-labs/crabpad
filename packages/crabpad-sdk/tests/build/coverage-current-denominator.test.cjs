const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { spawnSync } = require('node:child_process')

const root = path.resolve(__dirname, '../../../..')
const target = path.resolve(root, process.env.CARGO_TARGET_DIR || 'target')
const tools = path.join(target, 'release', 'crabpad-tools.exe')
const { testTempRoot } = require('../../../../packages/crabpad-sdk/tests/helpers/project-temp.cjs')

function run(name, args = []) {
  const result = spawnSync(tools, [name, ...args, '--root', root], {
    cwd: root, encoding: 'utf8', timeout: 120000, maxBuffer: 16 * 1024 * 1024,
    env: Object.fromEntries(Object.entries(process.env).filter(([key]) => key !== 'CRABPAD_OLD_BRIDGE')),
  })
  assert.ifError(result.error)
  assert.equal(result.signal, null)
  assert.equal(result.status, 0, result.stdout + result.stderr)
  return result.stdout
}

// 老架构权威面已归档：两条台账工具都会自曝降级，不得把降级态里的「全为有」当结论。
// 新架构分母的真实数字仍必须对得上当前分派（81，2026-12-01 增 licenseNotices），且不得再出现同步前的旧提示。
function assertReachReportsCurrentCount(output) {
  assert.match(output, /老架构入站命令: 不可用（bridge\.rs 已归档，未校验）/)
  assert.match(output, /新架构已分派: 81/)
  assert.doesNotMatch(output, /⚠ 新架构分母 \d+ ≠ 台账 \d+/)
}

function assertLedgerSelfExposesDegradation(output) {
  assert.match(output, /本次未做任何台账完整性校验/)
  assert.doesNotMatch(output, /75 \/ 75/)
}

test('coverage-reach reports the current dispatch count and self-exposes the archived old side', () => {
  assertReachReportsCurrentCount(run('coverage-reach'))
})

test('ledger-complete refuses to claim completeness when the old authority is archived', () => {
  assertLedgerSelfExposesDegradation(run('ledger-complete'))
})

test('both oracles reject the pre-sync output shapes', () => {
  assert.throws(() => assertReachReportsCurrentCount('新架构已分派: 81\n⚠ 新架构分母 81 ≠ 台账 75：先跑 coverage-bridge 核对，再同步台账与 EXPECT_NEW'),
    assert.AssertionError)
  assert.throws(() => assertReachReportsCurrentCount('老架构入站命令: 75   新架构已分派: 75'), assert.AssertionError)
  assert.throws(() => assertLedgerSelfExposesDegradation('台账中已提及: 75 / 75\n  ✓ 75 条命令全部在台账中逐一出现'),
    assert.AssertionError)
})

// 双侧真值：旧桥源码取自 Git 归档提交，逐条核对老 75 / 新 81。缺归档时判红而不是静默跳过。
const ARCHIVED_BRIDGE_COMMIT = 'e19fb49'
const ARCHIVED_BRIDGE_PATH = 'src/bridge.rs'

test('two-sided denominator check uses the archived old bridge source', t => {
  const archive = path.join(testTempRoot(root), 'old-bridge-archive')
  fs.mkdirSync(archive, { recursive: true })
  const file = path.join(archive, 'old-bridge-source.txt')
  const show = spawnSync('git', ['show', `${ARCHIVED_BRIDGE_COMMIT}:${ARCHIVED_BRIDGE_PATH}`], {
    cwd: root, encoding: 'buffer', timeout: 120000, maxBuffer: 32 * 1024 * 1024,
  })
  assert.ifError(show.error)
  assert.equal(show.status, 0, String(show.stderr))
  fs.writeFileSync(file, show.stdout)
  assert.match(fs.readFileSync(file, 'utf8'), /fn parse_inbound/)

  const reach = run('coverage-reach', [file])
  assert.match(reach, /老架构入站命令: 75   新架构已分派: 81/)
  assert.doesNotMatch(reach, /不可用（bridge\.rs 已归档，未校验）/)

  const ledger = run('ledger-complete', [file])
  assert.match(ledger, /台账中已提及: 75 \/ 75/)
  assert.doesNotMatch(ledger, /本次未做任何台账完整性校验/)
})
