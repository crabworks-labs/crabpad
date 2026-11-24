const project = require('../../backend/tools/lib/scaffold-project.cjs')
module.exports = project
if (require.main === module) project.main(process.argv[2]).catch(error => { console.error(`native: FAIL ${error.stack || error}`); process.exitCode = 1 })
