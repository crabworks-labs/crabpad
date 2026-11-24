const capture = require('../backend/tools/capture-generated-components.cjs')
module.exports = capture
if (require.main === module) {
  try { capture.main(process.argv.slice(2)) }
  catch (error) { process.stderr.write((error.message || String(error)) + '\n'); process.exitCode = 1 }
}
