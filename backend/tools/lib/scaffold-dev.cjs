const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const hash = text => createHash('sha256').update(text).digest('hex')

function devIdentity(inputs, root, compiler, scopeHash, readSource = file => fs.readFileSync(file, 'utf8')) {
  const scripts = []
  const templates = []
  const patches = []
  for (const file of [...new Set(inputs)].sort()) {
    if (file.includes(`${path.sep}target${path.sep}build${path.sep}`)) continue
    const source = readSource(file)
    const name = path.relative(root, file).replace(/\\/g, '/')
    if (!file.endsWith('.vue')) { scripts.push([name, hash(source)]); continue }
    const { descriptor, errors } = compiler.parse(source, { filename: file })
    if (errors.length) throw new Error(`${file}: ${errors.join('; ')}`)
    const id = scopeHash(file)
    const script = descriptor.script || descriptor.scriptSetup ? compiler.compileScript(descriptor, { id }) : null
    scripts.push([name, hash(`${script?.content || ''}\nscoped=${descriptor.styles.some(style => style.scoped)}`)])
    templates.push([name, hash(descriptor.template?.content || '')])
    const compiled = compiler.compileTemplate({
      source: descriptor.template?.content || '', filename: file, id, scoped: descriptor.styles.some(style => style.scoped), isProd: false,
      compilerOptions: { mode: 'module', bindingMetadata: script?.bindings },
    })
    if (compiled.errors.length) throw new Error(`${file}: ${compiled.errors.join('; ')}`)
    const edits = []
    const ast = compiler.babelParse(compiled.code, { sourceType: 'module', plugins: ['typescript'] })
    for (const node of ast.program.body) {
      if (node.type === 'ImportDeclaration') {
        if (node.source.value !== 'vue' || node.specifiers.some(specifier => specifier.type !== 'ImportSpecifier')) {
          throw new Error(`${file}: development template has unsupported external imports`)
        }
        const bindings = node.specifiers.map(specifier => `${specifier.imported.name}: ${specifier.local.name}`).join(', ')
        edits.push({ start: node.start, end: node.end, text: `const {${bindings}} = globalThis.__crabpadVue;` })
      } else if (node.type === 'ExportNamedDeclaration' && node.declaration?.type === 'FunctionDeclaration' && node.declaration.id?.name === 'render') {
        edits.push({ start: node.start, end: node.declaration.start, text: '' })
      } else if (node.type.startsWith('Export')) {
        throw new Error(`${file}: development template has unsupported exports`)
      }
    }
    let code = compiled.code
    for (const edit of edits.reverse()) code = code.slice(0, edit.start) + edit.text + code.slice(edit.end)
    if (descriptor.script?.lang === 'ts' || descriptor.scriptSetup?.lang === 'ts') {
      const modules = process.env.CRABPAD_NODE_MODULES || path.join(__dirname, '../../../ui/node_modules')
      code = require(path.join(modules, 'esbuild')).transformSync(code, { loader: 'ts', target: 'es2020', sourcefile: file }).code
    }
    patches.push({ id, code })
  }
  return { scriptHash: hash(JSON.stringify(scripts)), templatesHash: hash(JSON.stringify(templates)), patches, sources: [...new Set(inputs)] }
}
function createBuildSources({ onRead = () => {} } = {}) {
  const snapshots = new Map()
  const read = file => {
    file = path.resolve(file)
    if (!snapshots.has(file)) {
      onRead(file)
      snapshots.set(file, fs.readFileSync(file))
    }
    return snapshots.get(file).toString('utf8')
  }
  const verify = inputs => {
    for (const input of inputs) {
      const file = path.resolve(input)
      const bytes = snapshots.get(file)
      if (!bytes) throw new Error(`Build input not captured: ${file}`)
      if (!bytes.equals(fs.readFileSync(file))) throw new Error(`Source changed during build; retry required: ${file}`)
    }
  }
  const plugin = {
    name: 'native-source-snapshot',
    setup(build) {
      build.onLoad({ filter: /\.(?:[cm]?js|jsx|tsx?|json)$/ }, args => {
        const ext = path.extname(args.path)
        const loader = ({ '.ts': 'ts', '.tsx': 'tsx', '.jsx': 'jsx', '.json': 'json' })[ext] || 'js'
        return { contents: read(args.path), loader, resolveDir: path.dirname(args.path) }
      })
    },
  }
  return { read, verify, plugin, files: () => [...snapshots.keys()] }
}

module.exports = { devIdentity, createBuildSources }
