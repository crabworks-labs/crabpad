'use strict'
// Release deliverable names have one source: the product version in backend/Cargo.toml.
// package-app.cjs, build-installer-vline.cjs, publish-release.cjs, build-paths.cjs and the
// release CLI all derive their names from here so the unpacked folder, the portable zip and the
// Setup exe always share one version:
//   crabpad-app-v<version>/   unpacked tree (= zip content = installer payload source)
//   crabpad-app-v<version>.zip   portable (unzip and run)
//   crabpad-app-v<version>.exe   installer (whole payload embedded)
const fs = require('node:fs')

function productVersion(manifest) {
  const source = fs.readFileSync(manifest, 'utf8')
  const match = /^version\s*=\s*"([^"]+)"/m.exec(source)
  if (!match) throw new Error(`Version is missing from ${manifest}`)
  const version = match[1]
  // The version becomes part of file names; anything path-like is refused rather than sanitized.
  if (!/^[0-9A-Za-z][0-9A-Za-z.+-]*$/.test(version)) throw new Error(`Version is not a plain release token: ${manifest} (${JSON.stringify(version)})`)
  return version
}

const packageName = version => `crabpad-app-v${version}`
const portableArchiveName = version => `${packageName(version)}.zip`
const installerFileName = version => `${packageName(version)}.exe`

module.exports = { productVersion, packageName, portableArchiveName, installerFileName }
