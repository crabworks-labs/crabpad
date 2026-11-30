const fs = require('node:fs')
const path = require('node:path')

const key = file => process.platform === 'win32' ? file.toLowerCase() : file
const within = (file, directory) => {
  const relative = path.relative(directory, file)
  return relative === '' || (!path.isAbsolute(relative) && relative !== '..' && !relative.startsWith(`..${path.sep}`))
}
const missing = error => error.code === 'ENOENT' || error.code === 'ENOTDIR'
const identity = stat => `${stat.dev}:${stat.ino}:${stat.birthtimeNs}`
const stamp = stat => stat && `${identity(stat)}:${stat.size}:${stat.mtimeNs}:${stat.ctimeNs}:${stat.mode}`

// Watch directories, never file inodes: atomic saves replace the inode. Existing ancestors
// also stay armed so a deleted dependency directory can be recreated. All rescans are driven
// by fs.watch events or explicit API calls, not timers/polling. Call add BEFORE reading a source,
// then replace with the successful build's complete input set and setFallback(false).
// onChange receives (absoluteFile, eventType); delivery is coalesced by observed file metadata.
// Fallback does not traverse directory symlinks; real/resolved external inputs belong in add/replace.
function createSourceWatcher({ root, onChange, onError }) {
  if (typeof onError !== 'function') throw new TypeError('Source watcher requires onError')
  const watches = new Map()
  let inputs = new Map(), observed = new Map(), dormantAuthors = new Map(), fallback = true, closed = false

  function dispose() {
    closed = true
    const handles = [...watches.values()]
    watches.clear()
    let failure
    for (const { watcher } of handles) {
      try { watcher.close() } catch (error) { failure ||= error }
    }
    return failure
  }
  function fail(error) {
    dispose()
    onError(error)
    return error
  }
  function perform(action) {
    try {
      if (closed) throw new Error('Source watcher is closed')
      return action()
    } catch (error) { throw fail(error) }
  }
  function stat(file) {
    try { return fs.statSync(file, { bigint: true }) }
    catch (error) { if (missing(error)) return null; throw error }
  }
  function excluded(file, names) {
    return within(file, root) && path.relative(root, file).split(path.sep).some(part => names.includes(key(part)))
  }
  const output = file => excluded(file, ['target'])
  const author = file => within(file, root) && !excluded(file, ['target', 'node_modules', '.git'])
  function input(file) {
    if (typeof file !== 'string' || !path.isAbsolute(file)) throw new TypeError(`Watch input must be an absolute file path: ${file}`)
    return path.resolve(file)
  }
  function selected(file) { return inputs.has(key(file)) || (fallback && author(file)) }
  function relevant(file, type) {
    if (selected(file)) return true
    if (type !== 'rename') return false
    if (fallback && within(root, file)) return true
    for (const source of inputs.values()) if (within(source, file)) return true
    return false
  }

  function watch(directory, wanted) {
    const id = key(directory)
    if (wanted?.has(id)) return true
    const info = stat(directory)
    if (!info?.isDirectory()) return false
    wanted?.add(id)
    const previous = watches.get(id)
    if (previous?.identity === identity(info)) return true
    if (previous) { watches.delete(id); previous.watcher.close() }
    let watcher
    try { watcher = fs.watch(directory) }
    catch (error) {
      // Removal between stat and watch is an ordinary source change; the parent is armed.
      if (missing(error) || (error.code === 'EPERM' && !stat(directory))) { wanted?.delete(id); return false }
      throw new Error(`Source watch failed for ${directory}: ${error.message}`, { cause: error })
    }
    const record = { directory, watcher, identity: identity(info) }
    watches.set(id, record)
    watcher.on('change', (event, name) => {
      if (closed || watches.get(id) !== record) return
      const file = name == null ? null : path.resolve(directory, String(name))
      if (file && !relevant(file, event)) return
      try {
        if (!file && !fallback && ![...inputs.values()].some(source => key(path.dirname(source)) === id)) {
          // Ancestors are armed only to detect replaced dependency directories.
          // An unnamed sibling event cannot justify reading every source file.
          const changed = [...watches.values()].filter(record => within(record.directory, directory)).some(record => {
            const current = stat(record.directory)
            return !current?.isDirectory() || identity(current) !== record.identity
          }) || [...inputs.values()].some(source => {
            if (!within(source, directory)) return false
            for (let parent = path.dirname(source); within(parent, directory); parent = path.dirname(parent)) {
              if (!watches.has(key(parent)) && stat(parent)?.isDirectory()) return true
              if (parent === directory) break
            }
            return false
          })
          if (!changed) return
        }
        if (file && event === 'change') refreshFile(file, event)
        else refresh(true, event)
      } catch (error) { fail(error) }
    })
    watcher.on('error', error => {
      if (closed || watches.get(id) !== record) return
      try {
        // Windows may deliver an old handle's EPERM after the directory is already rebuilt.
        // A missing/replaced identity is recoverable; EPERM on the same identity is not.
        if (missing(error) || error.code === 'EPERM') {
          const current = stat(directory)
          if (!current || identity(current) !== record.identity) {
            refresh(true, 'rename')
            return
          }
        }
      } catch (failure) { fail(failure); return }
      fail(new Error(`Source watch failed for ${directory}: ${error.message}`, { cause: error }))
    })
    return true
  }
  function ancestors(directory, wanted) {
    const chain = []
    for (;;) {
      chain.push(directory)
      const parent = path.dirname(directory)
      if (parent === directory) break
      directory = parent
    }
    let available = false
    // Arm parents before children, including before the initial recursive directory scan.
    for (const entry of chain.reverse()) if (watch(entry, wanted)) available = true
    if (!available) throw new Error(`No existing directory to watch for ${chain[chain.length - 1]}`)
  }
  function capture(file, target, allowMissing = false) {
    const info = stat(file)
    if (info && !info.isFile()) {
      if (allowMissing) throw new Error(`Watch input is not a file: ${file}`)
      return
    }
    if (info || allowMissing) target.set(key(file), { file, stamp: stamp(info) })
  }

  // Ordinary named file changes do not alter the directory topology. Stat just that input;
  // directory changes, rename and unnamed events retain full reconciliation/re-arming.
  function refreshFile(file, type) {
    const id = key(file), previous = observed.get(id), info = stat(file)
    if (!info?.isFile()) { refresh(true, type); return }
    const source = inputs.get(id) || previous?.file || file
    const next = { file: source, stamp: stamp(info) }
    observed.set(id, next)
    if (next.stamp !== previous?.stamp) onChange(source, type)
  }

  function refresh(notify, type = 'change', keepAuthors = false) {
    const wanted = new Set(), next = new Map()
    function walk(directory) {
      if (!watch(directory, wanted)) return
      let entries
      try { entries = fs.readdirSync(directory, { withFileTypes: true }) }
      catch (error) { if (missing(error)) return; throw error }
      for (const entry of entries) {
        const file = path.join(directory, entry.name)
        if (!author(file)) continue
        if (entry.isDirectory()) walk(file)
        else capture(file, next)
      }
    }
    if (fallback) { ancestors(root, wanted); walk(root) }
    for (const file of inputs.values()) { ancestors(path.dirname(file), wanted); capture(file, next, true) }
    for (const [id, { watcher }] of watches) {
      if (!wanted.has(id)) { watches.delete(id); watcher.close() }
    }
    if (!notify) {
      // replace can run while an earlier filesystem event is still queued. Keep the old
      // baseline (including absent/new fallback files), or the edit is silently consumed.
      for (const [id, state] of next) {
        if (observed.has(id)) next.set(id, { ...state, stamp: observed.get(id).stamp })
        else if (keepAuthors && author(state.file)) next.delete(id)
      }
      for (const [id, state] of observed) if (!next.has(id) && selected(state.file)) next.set(id, state)
      observed = next
      return
    }
    const changes = []
    for (const [id, state] of next) {
      if (state.stamp !== (observed.get(id)?.stamp ?? null)) changes.push(state.file)
    }
    for (const [id, state] of observed) if (!next.has(id) && state.stamp !== null) changes.push(state.file)
    observed = next
    for (const file of changes) {
      if (closed) break
      if (selected(file)) onChange(file, type)
    }
  }

  perform(() => {
    if (typeof onChange !== 'function') throw new TypeError('Source watcher requires onChange')
    root = path.resolve(root)
    if (!stat(root)?.isDirectory()) throw new Error(`Watch root is not an available directory: ${root}`)
    refresh(false)
  })
  return {
    add(file) {
      perform(() => {
        file = input(file)
        const id = key(file)
        if (output(file) || inputs.has(id)) return
        ancestors(path.dirname(file))
        if (!observed.has(id)) {
          capture(file, observed, true)
          if (fallback && author(file)) observed.get(id).stamp = null
        }
        inputs.set(id, file)
      })
    },
    replace(files) {
      perform(() => {
        const replacement = new Map()
        for (const value of files) {
          const file = input(value)
          if (!output(file)) replacement.set(key(file), file)
        }
        inputs = replacement
        refresh(false, 'change', fallback)
      })
    },
    setFallback(value) {
      perform(() => {
        if (typeof value !== 'boolean') throw new TypeError('setFallback requires a boolean')
        if (fallback === value) return
        if (!value) {
          // Keep a dormant baseline without keeping fallback watches or sending callbacks
          // in exact mode. It distinguishes unchanged author files from later rescue edits.
          dormantAuthors = new Map([...observed].filter(([, state]) => author(state.file)))
        } else {
          for (const [id, state] of dormantAuthors) if (!observed.has(id)) observed.set(id, state)
          dormantAuthors.clear()
        }
        fallback = value
        // Reconcile instead of silently taking a new baseline: queued creation/deletion may
        // precede this call, even in directories that exact mode was not watching at all.
        refresh(value)
      })
    },
    close() {
      if (closed) return
      const error = dispose()
      observed.clear()
      dormantAuthors.clear()
      inputs.clear()
      if (error) { onError(error); throw error }
    },
  }
}

module.exports = { createSourceWatcher }
