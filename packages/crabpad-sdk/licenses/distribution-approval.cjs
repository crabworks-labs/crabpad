'use strict'
const { sha256 } = require('./cargo-source.cjs')
const APPROVAL_PATH = 'crabpad-owner-approval.json'
const isProduct = packages => packages.some(pkg => pkg?.ecosystem === 'cargo' && pkg.name === 'crabpad' && pkg.source === null)
function ownerApproval(value, packages, buildId, runtimeSha256) {
  if (!value) throw new Error('CrabPad owner approval evidence is required')
  let decision
  try { decision = JSON.parse(value.toString('utf8')) } catch { throw new Error('Invalid CrabPad owner approval JSON') }
  const expected = { schemaVersion: 1, project: 'CrabPad', rightsHolder: 'swords', license: 'Apache-2.0',
    scope: 'current-crabpad-application-owned-materials', basis: 'rights-holder-statement-in-conversation', decision: 'approved',
    conversation: 'zwork-session://32c2f790-b3de-4590-8163-356bf8588e0d' }
  const statement = '那就按当前 Apache-2.0 记录我的分发批准，继续把其余许可核验做完，能自动补齐的直接补齐。'
  if (!decision || Object.keys(decision).length !== Object.keys(expected).length + 1
      || !Object.entries(expected).every(([key, value]) => decision[key] === value)
      || decision.statement !== statement
      || packages.some(pkg => pkg.ecosystem === 'cargo' && pkg.source === null && /^crabpad(?:-|$)/.test(pkg.name)
        && (pkg.license !== expected.license || !pkg.licenseFiles.length))) {
    throw new Error('Invalid CrabPad owner approval or Apache-2.0 application license materials')
  }
  return { ...expected, buildId, runtimeSha256, evidence: { path: APPROVAL_PATH, size: value.length, sha256: sha256(value) } }
}
function expressionReview(packages) {
  // Keep Cargo's historical slash syntax verbatim and do not silently elect a license.
  return packages.filter(pkg => pkg.license && /\b(?:OR|AND|WITH)\b|\//.test(pkg.license)).map(pkg => ({
    ecosystem: pkg.ecosystem, name: pkg.name, version: pkg.version, expression: pkg.license,
    texts: pkg.licenseFiles.map(file => file.path), status: 'REVIEW_REQUIRED',
  }))
}
module.exports = { APPROVAL_PATH, isProduct, ownerApproval, expressionReview }
