const fs = require('node:fs')
const path = require('node:path')
const crypto = require('node:crypto')
const { spawnSync, spawn } = require('node:child_process')
const hash = bytes => crypto.createHash('sha256').update(bytes).digest('hex')
function generatedProblem(code, subject, expected, actual) {
  const issue = { kind: 'generated', componentPath: 'components.tbl', code, subject, expected, actual }
  return Object.assign(new Error(code + ': ' + subject + '; expected=' + JSON.stringify(expected) + '; actual=' + JSON.stringify(actual)), issue, { issues: [issue] })
}
function starterProblem(code, subject, expected, actual) {
  const issue = { kind: 'starter', code, subject, expected, actual }
  return Object.assign(new Error(code + ': ' + subject + '; expected=' + JSON.stringify(expected) + '; actual=' + JSON.stringify(actual)), issue, { issues: [issue] })
}

// The shipped components.tbl is compiled from these npm packages (extract-naive.mjs); they are
// declared inputs of the candidate even when the author bundle does not import them.
const COMPONENT_INPUTS = Object.freeze(['naive-ui', 'vueuc', 'css-render', '@css-render/plugin-bem'])
function files(directory, prefix = '') {
  return fs.readdirSync(path.join(directory, prefix), { withFileTypes: true }).flatMap(entry => {
    const name = prefix ? `${prefix}/${entry.name}` : entry.name
    if (entry.isSymbolicLink()) throw new Error(`Linked project resource: ${name}`)
    return entry.isDirectory() ? files(directory, name) : [name]
  })
}
function writeManifest(output, generation, names) {
  const manifest = { buildId: generation, runtimeAbi: 1, styleAbi: 2, assets: names.map(file => {
    const bytes = fs.readFileSync(path.join(output, file))
    return { path: file, size: bytes.length, sha256: hash(bytes) }
  }) }
  fs.writeFileSync(path.join(output, 'assets.manifest.json'), JSON.stringify(manifest, null, 2), { flag: 'wx' })
}

class NativeProject {
  constructor(root, nodeModules = process.env.CRABPAD_NODE_MODULES || path.join(root, 'node_modules')) {
    this.root = path.resolve(root)
    this.native = path.join(this.root, 'native')
    this.nodeModules = path.resolve(nodeModules)
    this.devSession = crypto.randomUUID()
    this.devRevision = 0
  }

  command(exe, args) {
    const { root } = this
    const result = spawnSync(exe, args, { cwd: root, encoding: 'utf8', windowsHide: true, timeout: 120000 })
    if (result.error || result.status !== 0) throw new Error(`${exe}: ${result.error?.message || result.stderr || result.stdout}`)
    return result.stdout
  }
  auditCss(output, declarations) {
    const { root, native } = this
    const field = value => String(value).replace(/[\t\r\n]+/g, ' ')
    const table = declarations.map(row => `#source\t${field(row.file)}\t${row.line}\t${row.column}\t${field(row.selector)}\n0\t,,,,,,\t${row.important ? '!' : ''}${field(row.property)}\t${field(row.value)}\n`).join('')
    const input = path.join(output, 'author-diagnostics.tbl')
    fs.writeFileSync(input, table, { flag: 'wx' })
    const result = spawnSync(path.join(native, 'crabpad-native.exe'), ['--audit-css', input], {
      cwd: root, encoding: 'utf8', windowsHide: true, timeout: 120000, maxBuffer: 16 * 1024 * 1024,
    })
    fs.writeFileSync(path.join(output, 'css-audit.stdout.log'), result.stdout || '', { flag: 'wx' })
    fs.writeFileSync(path.join(output, 'css-audit.stderr.log'), result.stderr || '', { flag: 'wx' })
    if (result.error) throw new Error(`CSS audit could not run: ${result.error.message}`)
    let report
    try { report = JSON.parse(result.stdout) }
    catch { throw new Error(`CSS audit returned no valid report: ${result.stderr || result.stdout}`) }
    if (!Array.isArray(report.declarations) || report.declarations.length !== declarations.length) {
      throw new Error(`CSS audit coverage mismatch: expected=${declarations.length} actual=${report.declarations?.length}`)
    }
    const failures = report.declarations.filter(row => row.status === 'unsupported' || row.status === 'invalid')
    if (report.failures !== failures.length) throw new Error('CSS audit failure count mismatch')
    fs.writeFileSync(path.join(output, 'css-diagnostics.json'), JSON.stringify(report, null, 2) + '\n', { flag: 'wx' })
    if (result.status !== 0 || failures.length) {
      throw new Error(failures.map(row => `${row.file}:${row.line}:${row.column} CSS ${row.status} ${row.selector} ${row.property}: ${row.value} (${row.reason})`).join('\n')
        || `CSS audit failed: exit=${result.status} ${result.stderr || ''}`)
    }
    return report
  }

  current() {
    const { root } = this
    const generation = fs.readFileSync(path.join(root, 'target/current.txt'), 'utf8').trim()
    if (!/^[a-f0-9-]+$/.test(generation)) throw new Error('Invalid current generation')
    return path.join(root, 'target/build', generation)
  }
  diagnosticGeneration() {
    const { root, native } = this
    const generation = crypto.randomUUID()
    const output = path.join(root, 'target/build', generation)
    console.error('dev: DIAGNOSTIC_ONLY NON_PACKAGEABLE generation=' + generation + '; no generated provenance or clearance is substituted')
    fs.mkdirSync(output, { recursive: true })
    const source = `let ops="c\\x1f1\\x1fROOT";globalThis.VLINE={mount(){return ""},take(){const value=ops;ops="";return value},diag(){return '{"error":"","warn":""}'},pumpTimers(){},timerWaitMs(){return "-1"},unmount(){return ""}};`
    fs.writeFileSync(path.join(output, 'app.cjs'), `/*! crabpad-build-id: ${generation} */\n${source}`)
    fs.writeFileSync(path.join(output, 'author.tbl'), '')
    fs.writeFileSync(path.join(output, 'components.tbl'), '')
    fs.writeFileSync(path.join(output, 'build-id.txt'), `${generation}\n`)
    fs.writeFileSync(path.join(output, 'dev.json'), JSON.stringify({ sessionId: this.devSession, revision: ++this.devRevision,
      scriptHash: hash('native-diagnostic-bootstrap'), patches: [], sources: [] }))
    require('../build/copy-assets.cjs').copyAssetTree(path.join(native, 'fonts'), path.join(output, 'fonts'), { verified: true })
    writeManifest(output, generation, files(output))
    return output
  }

  assertComplete() {
    const { root } = this
    if (fs.existsSync(path.join(root, 'INCOMPLETE.txt'))) {
      throw starterProblem('STARTER_INCOMPLETE', 'INCOMPLETE.txt', 'starter generation complete', 'incomplete starter generation marker present')
    }
  }

  async build(dev = false, { onInput = () => {}, onBuilt = () => {} } = {}) {
    const { root, native } = this
    this.assertComplete()
    const sources = require('./scaffold-dev.cjs').createBuildSources({ onRead: onInput })
    const { config, configFile, entryFile, iconFile } = require('./project-config.cjs').loadProjectConfig(root, { read: sources.read })
    const componentFile = path.join(native, 'components.tbl')
    if (!fs.existsSync(componentFile)) throw generatedProblem('GENERATED_PROVENANCE_MISSING', 'components.tbl', 'compiled component table shipped with the starter', null)
    onInput(componentFile)
    const componentBytes = fs.readFileSync(componentFile)
    // The compiled component table and the license tool are the build's pinned inputs; both are
    // re-checked after the build so a change underneath the generation fails loudly.
    const licenseTool = require.resolve('../licenses/license-materials.cjs')
    const generatedSources = new Map([[componentFile, componentBytes], [licenseTool, fs.readFileSync(licenseTool)]])
    const checkGeneratedSources = () => {
      for (const [file, expected] of generatedSources) {
        let value
        try {
          const stat = fs.lstatSync(file)
          if (!stat.isFile() || stat.isSymbolicLink()) throw new Error('not a plain input')
          value = fs.readFileSync(file)
        } catch (error) { throw generatedProblem('GENERATED_COPY_HASH_MISMATCH', path.relative(native, file).split(path.sep).join('/'), hash(expected), null) }
        if (!value.equals(expected)) throw generatedProblem('GENERATED_COPY_HASH_MISMATCH', path.relative(native, file).split(path.sep).join('/'), hash(expected), hash(value))
      }
    }
    for (const file of generatedSources.keys()) sources.read(file) // Register actual raw snapshots and watches, not trusted manifest hashes.
    checkGeneratedSources()
    const modules = this.nodeModules
    const esbuild = require(path.join(modules, 'esbuild'))
    const compiler = require(path.join(modules, '@vue/compiler-sfc'))
    const { NativeUiCompiler } = require('../build/ui-build-plugins.cjs')
    const plugins = new NativeUiCompiler(modules)
    const generation = crypto.randomUUID()
    const output = path.join(root, 'target/build', generation)
    fs.mkdirSync(output, { recursive: true })
    const entry = path.join(output, 'entry.js')
    fs.writeFileSync(entry, `import {mountNative} from ${JSON.stringify(path.join(native, 'vue-native/runtime/starter-runtime.js'))};\nimport Component from ${JSON.stringify(entryFile)};\nmountNative(Component);\n`)
    const built = await esbuild.build({
      entryPoints: [entry], outfile: path.join(output, 'app.cjs'), absWorkingDir: root,
      bundle: true, format: 'cjs', platform: 'neutral', conditions: ['require', 'default'], mainFields: ['module', 'main'],
      define: { 'process.env.NODE_ENV': JSON.stringify(dev ? 'development' : 'production'), __VUE_OPTIONS_API__: 'true', __VUE_PROD_DEVTOOLS__: 'false', __VUE_PROD_HYDRATION_MISMATCH_DETAILS__: 'false' },
      minify: true, metafile: true, target: 'es2020', logLevel: 'silent',
      alias: { vue: plugins.NATIVE_VUE, '@css-render/vue3-ssr': plugins.CSSR_NATIVE,
        'crabpad-ui': path.join(native, 'ui/src/components/native/index.ts'),
        'crabpad-sdk/window': path.join(native, 'vue-native/runtime/window-api.js'),
        'crabpad-sdk/shell': path.join(native, 'vue-native/components/index.js'),
        'crabpad-sdk/host': path.join(native, 'vue-native/runtime/host-api.js') },
      nodePaths: [modules], plugins: [plugins.createNativeVuePlugin({ readSource: sources.read }), plugins.naiveEsmPlugin,
        plugins.createVueSfcPlugin({ nativeDev: dev, readSource: sources.read }), sources.plugin],
    })
    const inputs = Object.keys(built.metafile.inputs).filter(file => !file.includes('?')).map(file => path.resolve(root, file))
    sources.verify(inputs)
    fs.writeFileSync(path.join(output,'metafile.json'),JSON.stringify({absWorkingDir:root,...built.metafile},null,2)+'\n',{flag:'wx'})
    if (inputs.some(file => /@vue[\\/]runtime-dom|stores[\\/]documents|editor-shim/.test(file))) throw new Error('Product/browser runtime leaked into author bundle')
    let css = ''
    const declarations = []
    for (const file of inputs.filter(file => file.endsWith('.vue'))) {
      const source = sources.read(file)
      const { descriptor, errors } = compiler.parse(source, { filename: file })
      if (errors.length) throw new Error(`${file}: ${errors.join('; ')}`)
      for (const [index] of descriptor.styles.entries()) {
        const result = plugins.loadSfcStyle(file, source, index)
        if (result.errors) throw new Error(result.errors.map(error => error.text).join('; '))
        if (!Array.isArray(result.locations)) throw new Error(`${file}: CSS source locations missing`)
        declarations.push(...result.locations)
        css += `\n/* ${path.basename(file)} */\n${result.contents}\n`
      }
    }
    const cssFile = path.join(output, 'author.css')
    fs.writeFileSync(cssFile, css)
    this.auditCss(output, declarations)
    this.command(path.join(native, 'crabpad-stylec.exe'), [cssFile, path.join(output, 'author.tbl')])
    checkGeneratedSources()
    fs.copyFileSync(componentFile, path.join(output, 'components.tbl'))
    const checkGeneratedCopies = () => {
      checkGeneratedSources()
      const table = fs.readFileSync(path.join(output, 'components.tbl'))
      if (!table.equals(componentBytes)) throw generatedProblem('GENERATED_COPY_HASH_MISMATCH', 'components.tbl', hash(componentBytes), hash(table))
    }
    checkGeneratedCopies()

    require('../build/copy-assets.cjs').copyAssetTree(path.join(native, 'fonts'), path.join(output, 'fonts'), { verified: true })
    fs.writeFileSync(path.join(output, 'build-id.txt'), `${generation}\n`)
    const bundle = path.join(output, 'app.cjs')
    fs.writeFileSync(bundle, `/*! crabpad-build-id: ${generation} */\n${fs.readFileSync(bundle, 'utf8')}`)
    const runtimeConfig = iconFile
      ? { ...config, window: { ...(config.window || {}), icon: 'window-icon.png' } }
      : config
    fs.writeFileSync(path.join(output, 'native.config.json'), JSON.stringify(runtimeConfig))
    const names = ['app.cjs', 'author.tbl', 'components.tbl', 'build-id.txt', 'native.config.json', ...files(output).filter(file => file.startsWith('fonts/'))]
    if (iconFile) {
      onInput(iconFile)
      const iconBytes = fs.readFileSync(iconFile)
      fs.writeFileSync(path.join(output, 'window-icon.png'), iconBytes, { flag: 'wx' })
      names.push('window-icon.png')
    }
    if (dev) {
      const identity = require('./scaffold-dev.cjs').devIdentity(inputs, root, compiler, plugins.hash, sources.read, esbuild.transformSync)
      Object.assign(identity, { sessionId: this.devSession, revision: ++this.devRevision })
      fs.writeFileSync(path.join(output, 'dev.json'), JSON.stringify(identity))
      names.push('dev.json')
    }
    writeManifest(output, generation, names)
    this.command(path.join(native, 'crabpad-native.exe'), ['--root', output, '--check'])
    checkGeneratedCopies()
    sources.verify([...inputs, configFile, ...generatedSources.keys()])
    const pointer = path.join(root, 'target/current.txt')
    const temp = `${pointer}.${generation}`
    fs.writeFileSync(temp, `${generation}\n`)
    checkGeneratedCopies()
    sources.verify([...inputs, configFile, ...generatedSources.keys()])
    fs.renameSync(temp, pointer)
    onBuilt([...inputs.filter(file => file !== entry), configFile, ...(iconFile ? [iconFile] : []), __filename, require.resolve('./project-config.cjs'), require.resolve('./scaffold-dev.cjs'),
      require.resolve('../build/ui-build-plugins.cjs'), path.join(root, 'package.json'),
      ...files(path.join(native, 'fonts')).map(file => path.join(native, 'fonts', file)), ...generatedSources.keys()])
    console.log(`build: PASS generation=${generation} inputs=${inputs.length}`)
    return output
  }
  run(directory = this.current(), dev = false) {
    const { root, native } = this
    const child = spawn(path.join(native, 'crabpad-native.exe'), ['--root', directory, ...(dev ? ['--dev-pipe'] : [])], {
      cwd: root, stdio: [dev ? 'pipe' : 'inherit', 'inherit', 'inherit'], windowsHide: false,
    })
    if (dev) child.stdin.on('error', error => { console.error(`dev: pipe error: ${error.message}`); process.exitCode = 1 })
    child.on('error', error => { console.error(error.message); process.exitCode = 1 })
    return child
  }
  packageBuild(source) {
    const { root, native } = this
    const lockfile = path.join(this.nodeModules, '../package-lock.json')
    const index = path.join(native, 'assets/licenses/sources.json')
    const audit = require('../licenses/audit-scaffold-licenses.cjs')
    // Bundle inputs plus the component library the shipped components.tbl is compiled from.
    const javascript = [...audit.jsPackages(path.join(source, 'metafile.json'), { index, lockfile }),
      ...audit.declaredPackages(COMPONENT_INPUTS, { root: this.nodeModules, index, lockfile,
        resolveFrom: name => require.resolve(name, { paths: [path.join(this.nodeModules, 'naive-ui')] }) })]
    require('../licenses/license-materials.cjs').writeDistribution({ source,
      buildId: fs.readFileSync(path.join(source, 'build-id.txt'), 'utf8').trim(),
      runtime: path.join(native, 'crabpad-native.exe'), cargoDirectory: path.join(native, 'cargo-licenses'), javascript })
    const result = require('./scaffold-package.cjs').packageStandalone({
      projectRoot: root, source, runtime: path.join(native, 'crabpad-native.exe'),
    })
    console.log(`package: CANDIDATE_ONLY ${result.directory} files=${result.files.length + 1} bytes=${result.payloadBytes}`)
    return result
  }
  bundleBuild(candidateDir, { compileInstaller = false } = {}) {
    const result = require('./scaffold-bundle.cjs').createDistributionBundles({
      projectRoot: this.root,
      candidateDir,
      compileInstaller,
    })
    const targets = Object.keys(result.manifest.targets).join(',')
    console.log(`bundle: CANDIDATE_ONLY ${result.directory} targets=${targets}`)
    return result
  }
  async main(mode, { dev = false } = {}) {
    const { root } = this
    this.assertComplete()
    const testProject = async () => {
      const code = await require('../testing/test-runner.cjs').runProjectTests(root)
      if (code === 0) return true
      process.exitCode = code
      return false
    }
    if (mode === 'test') {
      await testProject()
      return
    }
    if (mode === 'build') return this.build(dev)
    if (mode === 'run') {
      const child = this.run()
      // 'error' reports a launch failure; 'close' also covers a started runtime
      // rejecting its snapshot. Do not truncate inherited output with process.exit().
      const [code, signal] = await new Promise(resolve => child.once('close', (c, s) => resolve([c, s])))
      process.exitCode = !signal && Number.isInteger(code) && code >= 0 ? code : 1
      return
    }
    if (mode === 'package') {
      const { runBuildPipeline } = require('../build/build-pipeline.cjs')
      let source
      await runBuildPipeline([
        testProject,
        async () => { source = await this.build() },
        () => this.packageBuild(source),
      ])
      return
    }
    if (mode === 'bundle') {
      const { runBuildPipeline } = require('../build/build-pipeline.cjs')
      let source
      let packaged
      await runBuildPipeline([
        testProject,
        async () => { source = await this.build() },
        () => { packaged = this.packageBuild(source) },
        () => this.bundleBuild(packaged.directory),
      ])
      return
    }
    if (mode !== 'dev') throw new Error('usage: native/cli.cjs dev|test|build|run|package|bundle')
    let child, watcher, busy = false, again = false, timer, stopping = false
    const stop = (closeChild = true) => {
      if (stopping) return
      stopping = true
      clearTimeout(timer)
      watcher?.close()
      process.off('SIGINT', interrupt)
      process.off('SIGTERM', interrupt)
      if (closeChild && child && child.exitCode === null && child.stdin.writable) child.stdin.end(JSON.stringify({ op: 'close' }) + '\n')
    }
    const interrupt = () => stop()
    const launch = output => {
      const launched = this.run(output, true)
      launched.once('error', () => stop(false))
      launched.once('exit', code => {
        if (code !== 0) process.exitCode = 1
        stop(false)
      })
      return launched
    }
    const rebuild = async () => {
      if (stopping) return
      if (busy) { again = true; return }
      busy = true
      try {
        const output = await this.build(true, {
          onInput: file => { if (!stopping) watcher.add(file) },
          onBuilt: inputs => { if (!stopping) { watcher.replace(inputs); watcher.setFallback(false) } },
        })
        if (stopping) return
        if (child && child.exitCode === null && !child.killed) child.stdin.write(JSON.stringify({ op: 'update', root: output }) + '\n')
        else child = launch(output)
      } catch (error) {
        if (stopping) return
        console.error(`dev: BUILD FAILED: ${error.stack || error}`)
        watcher.setFallback(true)
        if (!child || child.exitCode !== null || child.killed) child = launch(this.diagnosticGeneration())
        child.stdin.write(JSON.stringify({ op: 'error', message: String(error.stack || error) }) + '\n')
      } finally {
        busy = false
        if (again && !stopping) { again = false; schedule() }
      }
    }
    const schedule = () => {
      if (stopping) return
      if (busy) { again = true; return }
      clearTimeout(timer)
      timer = setTimeout(() => { rebuild().catch(error => { console.error(error); process.exitCode = 1; stop() }) }, 120)
    }
    watcher = require('./scaffold-watch.cjs').createSourceWatcher({ root, onChange: schedule,
      onError: error => { console.error(`dev: watcher unavailable: ${error.message}`); process.exitCode = 1; stop() },
    })
    process.on('SIGINT', interrupt)
    process.on('SIGTERM', interrupt)
    await rebuild()
  }
}

module.exports = { NativeProject }
