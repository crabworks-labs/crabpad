// Rebuild the author fixture only. Native GUI actions stay in official Computer Use.
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { createScaffold } = require('./create-scaffold.cjs')
const root = path.resolve(__dirname, '..')
function identity(file) {
  const bytes = fs.readFileSync(file)
  return { path: file, size: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') }
}
async function prepare(directory, options = {}) {
  if (!options || typeof options !== 'object' || Array.isArray(options)
      || Object.keys(options).some(key => key !== 'mode')) throw new Error('Invalid live preparation options')
  const mode = options.mode === undefined ? 'interactive' : options.mode
  if (!['interactive', 'motion', 'motion-slow'].includes(mode)) throw new Error('Invalid live preparation mode')
  directory = createScaffold(directory)
  const author = path.join(root, 'backend/tools/fixtures/native-live-acceptance.vue')
  const entry = path.join(directory, 'src/App.vue')
  if (mode === 'interactive') fs.copyFileSync(author, entry)
  else fs.writeFileSync(entry, motionSource(fs.readFileSync(author, 'utf8'), mode === 'motion-slow'))
  const title = mode === 'interactive' ? 'Native live acceptance'
    : mode === 'motion-slow' ? 'Native motion slow control' : 'Native motion timing'
  fs.writeFileSync(path.join(directory, 'native.config.json'), JSON.stringify({
    entry: 'src/App.vue', title, width: 960, height: 760,
    colorScheme: 'dark', reducedMotion: 'no-preference',
  }, null, 2) + '\n')
  const cli = require(path.join(directory, 'native/cli.cjs'))
  const generation = await cli.build(true)
  const buildId = JSON.parse(fs.readFileSync(path.join(generation, 'assets.manifest.json'), 'utf8')).buildId
  const result = { schemaVersion: 1, status: 'PREPARED_NOT_LIVE_ACCEPTED', fixture: mode, project: directory,
    directory: generation, buildId, runtime: identity(path.join(directory, 'native/crabpad-native.exe')),
    author: identity(path.join(directory, 'src/App.vue')),
    boundaries: ['No GUI automation or live verdict is performed by this generator.',
      mode === 'motion-slow'
        ? 'The authored 300ms transition is overridden to 3000ms only as a slow negative control, not normal-timing evidence.'
        : 'The demonstrated transition lasts 300ms; fixed-clock tests, not a slow UI setting, verify midpoints.',
      'Released counts only acknowledged file.release promises.',
      'Source, binary identity, native logs, screenshots and independent observations remain required.'],
  }
  fs.writeFileSync(path.join(directory, 'live-preparation.json'), JSON.stringify(result, null, 2) + '\n', { flag: 'wx' })
  return result
}
function motionSource(source, slow = false) {
  if (typeof source !== 'string' || !source.trim()) throw new Error('Invalid motion author source')
  if (typeof slow !== 'boolean') throw new Error('Invalid motion slow-control flag')
  const { parse } = require(path.join(root, 'ui/node_modules/@vue/compiler-sfc'))
  const { descriptor, errors } = parse(source)
  const styles = [...source.matchAll(/<style\b([^>]*)>([\s\S]*?)<\/style>/gi)]
  if (errors.length || !descriptor.template || descriptor.styles.length !== 1 || styles.length !== 1) {
    throw new Error('Motion author transition source must have one valid template and one style')
  }
  if (!descriptor.styles[0].scoped) throw new Error('Motion author transition style must be scoped')
  const styleContent = styles[0][2]
  const activeBlocks = [...styleContent.matchAll(/\.motion-enter-active\s*,\s*\.motion-leave-active\s*\{([\s\S]*?)\}/gi)]
  if (activeBlocks.length !== 1) throw new Error('Motion author transition is missing or duplicated')
  const declarations = [...activeBlocks[0][1].matchAll(/(?:^|;)\s*transition\s*:\s*([^;}]+)/gi)]
  const transition = declarations.length === 1 ? declarations[0][1] : ''
  if (declarations.length !== 1 || !/\bopacity\s+300ms\b/i.test(transition)
      || !/\btransform\s+300ms\b/i.test(transition)) {
    throw new Error('Motion author transition must declare opacity and transform at 300ms')
  }
  let authorStyle = styles[0][0]
  if (slow) {
    authorStyle = authorStyle.replace(/<\/style>\s*$/i,
      '\n.motion-enter-active,.motion-leave-active { transition-duration:3000ms !important; }\n</style>')
  }
  const script = [
    '<script setup>',
    "import { onBeforeUnmount, ref } from 'vue'",
    '',
    'const shown = ref(true)',
    'let changes = 0',
    'const timer = setInterval(() => {',
    '  shown.value = !shown.value',
    '  if (++changes === 6) clearInterval(timer)',
    '}, 1000)',
    'onBeforeUnmount(() => clearInterval(timer))',
    '</script>',
  ].join('\n')
  const motionNodes = []
  const visit = node => {
    if (node.type === 1 && node.props.some(prop => prop.type === 6 && prop.name === 'class'
      && prop.value?.content.split(/\s+/).includes('motion-box'))) motionNodes.push(node)
    for (const child of node.children || []) visit(child)
  }
  visit(descriptor.template.ast)
  if (motionNodes.length !== 1 || motionNodes[0].tagType !== 0) {
    throw new Error('Motion author transition must have exactly one native motion root node')
  }
  const node = motionNodes[0]
  const bindings = node.props.filter(prop => prop.type === 7 && ['if', 'else-if', 'else', 'show', 'for', 'once'].includes(prop.name))
  if (bindings.length > 1 || bindings.some(prop => prop.name !== 'if' || prop.exp?.content.trim() !== 'shown')) {
    throw new Error('Motion author root conditional binding must be v-if="shown"')
  }
  // Extract only the authored motion element, not unrelated provider/slot/script bindings.
  let body = node.loc.source
  if (!bindings.length) body = body.replace(/^<([^\s/>]+)/, '<$1 v-if="shown"')
  // v-pre is consumed by the first parser; confirm the injected directive is still active.
  const isolated = parse('<template>' + body + '</template>')
  const isolatedNode = isolated.descriptor.template?.ast?.children.find(child => child.type === 1)
  if (isolated.errors.length || !isolatedNode?.props.some(prop => prop.type === 7 && prop.name === 'if'
      && prop.exp?.content.trim() === 'shown')) {
    throw new Error('Motion author root conditional binding must remain active; v-pre is not supported')
  }
  return script + '\n\n<template>\n  <Transition name="motion">\n'
    + body + '\n  </Transition>\n</template>\n\n' + authorStyle + '\n'
}

module.exports = { prepare, motionSource }
if (require.main === module) {
  const flag = process.argv[3]
  const mode = flag === undefined ? 'interactive' : flag === '--motion' ? 'motion' : flag === '--motion-slow' ? 'motion-slow' : null
  if (![3, 4].includes(process.argv.length) || !mode) {
    console.error('Usage: node tools/prepare-native-live.cjs <new-project> [--motion|--motion-slow]'); process.exitCode = 1
  } else prepare(process.argv[2], { mode }).then(result => console.log(JSON.stringify(result)), error => {
    console.error(`live preparation: FAIL ${error.stack || error}`); process.exitCode = 1
  })
}
