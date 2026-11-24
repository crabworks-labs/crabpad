const { createScaffold } = require('../backend/tools/create-scaffold.cjs')
module.exports = { createScaffold }
if (require.main === module) {
  try {
    if (process.argv.length !== 3) throw new Error('Usage: node tools/create-scaffold.cjs <new-directory>')
    console.log(`starter: created ${createScaffold(process.argv[2])}`)
  } catch (error) { console.error(`starter: FAIL ${error.message}`); process.exitCode = 1 }
}
