// No rendering side effects. Every declared element and axis is mandatory.
const AXES = ['x', 'y', 'w', 'h']
const EPSILON = 0.0001
const isObject = (v) => v !== null && typeof v === 'object' && !Array.isArray(v)
const validRect = (r) => Array.isArray(r) && r.length === 4 && r.every((n) => typeof n === 'number' && Number.isFinite(n)) && r[2] >= 0 && r[3] >= 0
const sameKeys = (a, b) => a.length === b.length && [...a].sort().every((v, i) => v === [...b].sort()[i])

function assertCase(c) {
  if (!isObject(c) || typeof c.id !== 'string' || !/^[a-z][a-z0-9-]*$/.test(c.id)) throw new Error('Invalid layout case id')
  if (![c.width, c.height].every((n) => Number.isInteger(n) && n > 0)) throw new Error(`${c.id}: invalid viewport`)
  if (!isObject(c.expected) || Object.keys(c.expected).length < 1) throw new Error(`${c.id}: empty expected element set`)
  if (!validRect(c.expected.root) || c.expected.root.some((v, i) => v !== [0, 0, c.width, c.height][i])) throw new Error(`${c.id}: invalid root rectangle`)
  for (const [id, rect] of Object.entries(c.expected)) {
    if (!/^[a-z][a-z0-9-]*$/.test(id) || !validRect(rect)) throw new Error(`${c.id}: invalid expected rectangle ${id}`)
  }
  const wanted = Object.keys(c.expected)
  if (!isObject(c.expectedParents) || !sameKeys(Object.keys(c.expectedParents), wanted)) throw new Error(`${c.id}: expectedParents must name exactly the expected element set`)
  for (const [id, parent] of Object.entries(c.expectedParents)) {
    if ((id === 'root' && parent !== null) || (id !== 'root' && (typeof parent !== 'string' || parent === id || !wanted.includes(parent)))) throw new Error(`${c.id}: invalid expected parent ${JSON.stringify(parent)} for ${id}`)
    const ancestors = new Set([id])
    let ancestor = parent
    while (ancestor !== null) {
      if (ancestors.has(ancestor)) throw new Error(`${c.id}: expected parent cycle at ${id}`)
      ancestors.add(ancestor)
      ancestor = c.expectedParents[ancestor]
      if (ancestor === undefined) throw new Error(`${c.id}: missing expected parent for ${[...ancestors].pop()}`)
    }
  }
  return c
}

function assertManifest(manifest) {
  if (!isObject(manifest) || manifest.schemaVersion !== 1) throw new Error('Invalid manifest schemaVersion')
  if (!Array.isArray(manifest.dpis) || manifest.dpis.length !== 3 || manifest.dpis.some((v, i) => v !== [1, 1.5, 2][i])) throw new Error('Manifest requires DPI 1/1.5/2 in order')
  if (!Array.isArray(manifest.cases) || manifest.cases.length === 0) throw new Error('Empty layout case matrix')
  const ids = new Set()
  for (const c of manifest.cases) {
    assertCase(c)
    if (ids.has(c.id)) throw new Error(`Duplicate layout case ${c.id}`)
    ids.add(c.id)
  }
  if (!Array.isArray(manifest.unsupported)) throw new Error('Missing explicit unsupported boundary')
  for (const item of manifest.unsupported) {
    if (!isObject(item) || typeof item.id !== 'string' || !item.reason || ids.has(item.id)) throw new Error('Invalid unsupported declaration')
  }
  return manifest
}

function compareLayout({ caseSpec, native, browser, runId, sourceHash, dpi, tolerancePhysical = 1, authorStylesHash, nativeBundleHash }) {
  assertCase(caseSpec)
  if (!Number.isFinite(tolerancePhysical) || tolerancePhysical < 0 || tolerancePhysical > 1) throw new Error('Physical tolerance must be between 0 and 1 pixel')
  if (typeof runId !== 'string' || !runId || !/^[a-f0-9]{64}$/.test(sourceHash || '') || ![1, 1.5, 2].includes(dpi)) throw new Error('Invalid comparison identity/DPI')
  const failures = []
  let checks = 0
  const fail = (side, kind, message, more = {}) => failures.push({ side, kind, caseId: caseSpec.id, dpi, viewport: { width: caseSpec.width, height: caseSpec.height }, message, ...more })
  const wanted = Object.keys(caseSpec.expected)
  function validate(side, e) {
    const rects = new Map()
    if (!isObject(e)) { fail(side, 'schema', 'Missing envelope'); return rects }
    for (const [key, want] of Object.entries({ schemaVersion: 1, runId, caseId: caseSpec.id, sourceHash, dpi })) {
      if (e[key] !== want) fail(side, 'identity', `${key}: actual=${JSON.stringify(e[key])} expected=${JSON.stringify(want)}`)
    }
    if (!isObject(e.viewport) || e.viewport.width !== caseSpec.width || e.viewport.height !== caseSpec.height) fail(side, 'viewport', `actual=${JSON.stringify(e.viewport)} expected=${caseSpec.width}x${caseSpec.height} CSS px`)
    if (e.error || (Array.isArray(e.errors) && e.errors.length)) fail(side, 'runtime', `Runtime error: ${JSON.stringify(e.error || e.errors)}`)
    if (side === 'native') for (const [key, want] of Object.entries({ authorStylesHash, nativeBundleHash })) {
      if (want !== undefined && e[key] !== want) fail(side, 'provenance', `${key}: actual=${JSON.stringify(e[key])} expected=${want}`)
    }
    if (!Array.isArray(e.rects)) { fail(side, 'schema', 'rects must be an array'); return rects }
    const seen = new Set()
    for (const r of e.rects) {
      if (!isObject(r) || typeof r.id !== 'string') { fail(side, 'schema', 'Rectangle has no string id'); continue }
      if (seen.has(r.id)) { fail(side, 'elements', `Duplicate element ${r.id}`, { id: r.id }); continue }
      seen.add(r.id)
      if (!wanted.includes(r.id)) fail(side, 'elements', `Unexpected element ${r.id}`, { id: r.id })
      if (!validRect(r.css) || !validRect(r.physical)) { fail(side, 'schema', `Nonfinite or malformed rectangle ${r.id}: css=${JSON.stringify(r.css)} physical=${JSON.stringify(r.physical)}`, { id: r.id }); continue }
      if ((r.id === 'root' && r.parent !== null) || (r.id !== 'root' && (typeof r.parent !== 'string' || r.parent === r.id || !wanted.includes(r.parent)))) fail(side, 'parent', `Invalid parent ${JSON.stringify(r.parent)} for ${r.id}`, { id: r.id })
      if (wanted.includes(r.id) && r.parent !== caseSpec.expectedParents[r.id]) fail(side, 'parent', `${r.id}: actual=${JSON.stringify(r.parent)} expected=${JSON.stringify(caseSpec.expectedParents[r.id])}`, { id: r.id })
      for (let axis = 0; axis < 4; axis++) {
        if (Math.abs(r.physical[axis] - r.css[axis] * dpi) > EPSILON) fail(side, 'units', `${r.id}.${AXES[axis]} physical=${r.physical[axis]} css=${r.css[axis]} dpi=${dpi}: expected physical=css*dpi`, { id: r.id, axis: AXES[axis] })
      }
      rects.set(r.id, r)
    }
    if (!sameKeys([...seen], wanted)) fail(side, 'elements', `Element set actual=${JSON.stringify([...seen].sort())} expected=${JSON.stringify([...wanted].sort())}`)
    for (const r of rects.values()) {
      const ancestors = new Set([r.id])
      let parent = r.parent
      while (parent !== null && rects.has(parent)) {
        if (ancestors.has(parent)) { fail(side, 'parent', `Parent cycle at ${r.id}`, { id: r.id }); break }
        ancestors.add(parent)
        parent = rects.get(parent).parent
      }
    }
    return rects
  }
  const maps = { native: validate('native', native), browser: validate('browser', browser) }
  for (const id of wanted) {
    const expected = caseSpec.expected[id]
    const a = maps.native.get(id), b = maps.browser.get(id)
    for (const side of ['native', 'browser']) {
      const r = maps[side].get(id)
      if (!r) continue
      for (let axis = 0; axis < 4; axis++) {
        checks++
        const delta = Math.abs(r.physical[axis] - expected[axis] * dpi)
        if (delta > tolerancePhysical + EPSILON) fail(side, 'expected', `${id}.${AXES[axis]} actualPhysical=${r.physical[axis]} actualCss=${r.css[axis]} expectedCss=${expected[axis]} deltaPhysical=${delta} tolerancePhysical=${tolerancePhysical}`, { id, axis: AXES[axis], actual: r.physical[axis], expected: expected[axis] * dpi, delta, tolerance: tolerancePhysical, parent: r.parent })
      }
    }
    if (!a || !b) continue
    if (a.parent !== b.parent) fail('parity', 'parent', `${id}: native parent=${a.parent} browser parent=${b.parent}`, { id })
    for (let axis = 0; axis < 4; axis++) {
      checks++
      const delta = Math.abs(a.physical[axis] - b.physical[axis])
      if (delta > tolerancePhysical + EPSILON) fail('parity', 'axis', `${id}.${AXES[axis]} nativePhysical=${a.physical[axis]} browserPhysical=${b.physical[axis]} nativeCss=${a.css[axis]} browserCss=${b.css[axis]} deltaPhysical=${delta} tolerancePhysical=${tolerancePhysical}`, { id, axis: AXES[axis], delta, tolerance: tolerancePhysical })
    }
  }
  return { ok: failures.length === 0, checks, failures }
}

function parseBrowserDump(html) {
  if (typeof html !== 'string') throw new Error('Missing browser result DOM')
  const matches = [...html.matchAll(/<script\b(?=[^>]*\bid=["']layout-result["'])(?=[^>]*\btype=["']application\/json["'])[^>]*>([\s\S]*?)<\/script\s*>/gi)]
  if (matches.length !== 1) throw new Error(`Browser result count=${matches.length}; expected exactly one`)
  const result = JSON.parse(matches[0][1])
  if (!isObject(result) || result.error || (Array.isArray(result.errors) && result.errors.length)) throw new Error(`Browser result error: ${JSON.stringify(result)}`)
  if (!Array.isArray(result.rects)) throw new Error('Browser result has no rects')
  return result
}

module.exports = { AXES, assertCase, assertManifest, compareLayout, parseBrowserDump }
