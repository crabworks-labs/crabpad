const licenses = require('../backend/tools/audit-scaffold-licenses.cjs')
module.exports = licenses
if (require.main === module) {
  try {
    if (process.argv.length !== 4) throw new Error('Usage: audit-scaffold-licenses.cjs <metafile.json> <new-target-report.json>')
    licenses.audit(process.argv[2], process.argv[3])
  } catch (error) { console.error(`license-inventory: FAIL ${error.stack || error}`); process.exitCode = 1 }
}
