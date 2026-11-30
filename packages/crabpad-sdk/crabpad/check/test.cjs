'use strict'
const path = require('node:path')
const { resolveBuildPaths } = require('../lib/build-paths.cjs')
const { discoverTests, runTests, safeJournal } = require('../../testing/test-runner.cjs')

const root = path.resolve(__dirname, '../../../..')
const sdkTests = 'packages/crabpad-sdk/tests'
const productTests = `${sdkTests}/crabpad`

function discoverRepositoryTests(scope = 'all') {
  if (scope === 'app') return discoverTests(root, ['ui/tests', productTests])
  if (scope === 'sdk') return discoverTests(root, [sdkTests]).filter(file => !file.startsWith(`${productTests}/`))
  if (scope === 'all') return discoverTests(root, ['ui/tests', sdkTests])
  throw new Error(`Unknown test scope: ${scope}`)
}

async function main() {
  const args = process.argv.slice(2)
  if (args.length > 1) throw new Error('Usage: test.cjs [all|app|sdk]')
  const scope = args[0] || 'all'
  const { target } = resolveBuildPaths(root, '', {
    ...process.env, CARGO_TARGET_DIR: process.env.CARGO_TARGET_DIR || (scope === 'app' ? 'target/app' : 'target/sdk'),
  })
  const journal = safeJournal(target, process.env.CRABPAD_NODE_TEST_JOURNAL)
  process.exitCode = await runTests({ root, target, files: discoverRepositoryTests(scope), journal,
    checkReceipts: scope === 'sdk', unlimited: scope === 'sdk' })
}

module.exports = { discoverRepositoryTests }
if (require.main === module) {
  main().catch(error => {
    console.error(`test: ${error.stack || error}`)
    process.exitCode = 1
  })
}
