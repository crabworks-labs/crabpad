const path = require('node:path')
const fs = require('node:fs')
const { selectedTarget: resolveSelectedTarget, testTempRoot } = require('./project-temp.cjs')
const ROOT = path.resolve(__dirname, '../../../..')

function selectedTarget(env = process.env) {
  return resolveSelectedTarget(ROOT, env)
}

// Test compilation must not relink the executables selected as product inputs.
// Families share caches only when they use the same package/feature domain.
function cargoTestTarget(family, env = process.env) {
  if (!['runtime', 'product', 'starter-hmr'].includes(family)) throw new Error(`Unknown Cargo test family: ${family}`)
  return path.join(selectedTarget(env), 'tools-tests', family)
}

// Disposable fixtures belong to the selected target/tmp root. Never follow a
// replaced fixture during cleanup.
function ownedScratch(t, prefix) {
  if (!/^[a-z0-9-]+-$/.test(prefix)) throw Error(`Invalid fixture prefix: ${prefix}`)
  const tmp = testTempRoot(ROOT)
  const base = fs.realpathSync(tmp), dir = fs.mkdtempSync(path.join(base, prefix))
  t.after(() => {
    const current = fs.realpathSync(dir)
    if (current !== dir || path.dirname(current) !== base || !path.basename(current).startsWith(prefix)) throw Error(`Fixture moved: ${dir}`)
    fs.rmSync(current, { recursive: true, force: true })
  })
  return dir
}

module.exports = { selectedTarget, cargoTestTarget, ownedScratch }
