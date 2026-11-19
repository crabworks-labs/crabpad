const path = require('node:path')
const ROOT = path.resolve(__dirname, '../../..')

function selectedTarget(env = process.env) {
  return path.resolve(env.CARGO_TARGET_DIR || path.join(ROOT, 'target'))
}

// Test compilation must not relink the executables selected as product inputs.
// Families share caches only when they use the same package/feature domain.
function cargoTestTarget(family, env = process.env) {
  if (!['runtime', 'product', 'starter-hmr'].includes(family)) throw new Error(`Unknown Cargo test family: ${family}`)
  return path.join(selectedTarget(env), 'tools-tests', family)
}

module.exports = { selectedTarget, cargoTestTarget }
