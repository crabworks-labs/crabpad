const fs = require('node:fs')
const path = require('node:path')

// Read-only migration oracle: comments and formatting are not Rust tokens.
function tokens(source) {
  const result = []
  source = source.replace(/\r\n/g, '\n')
  let position = 0
  const add = (kind, end) => {
    result.push({ kind, value: source.slice(position, end), position })
    position = end
  }
  while (position < source.length) {
    const rest = source.slice(position)
    if (/^\s/.test(rest)) { position++; continue }
    if (rest.startsWith('//')) {
      const end = source.indexOf('\n', position)
      position = end < 0 ? source.length : end + 1
      continue
    }
    if (rest.startsWith('/*')) {
      let depth = 1, end = position + 2
      while (end < source.length && depth) {
        if (source.startsWith('/*', end)) { depth++; end += 2 }
        else if (source.startsWith('*/', end)) { depth--; end += 2 }
        else end++
      }
      if (depth) throw new Error(`Unclosed Rust comment at ${position}`)
      position = end
      continue
    }
    const raw = /^(?:br|cr|r)(#*)"/.exec(rest)
    if (raw) {
      const closing = '"' + raw[1]
      const end = source.indexOf(closing, position + raw[0].length)
      if (end < 0) throw new Error(`Unclosed Rust raw string at ${position}`)
      add('raw', end + closing.length)
      continue
    }
    const string = /^(?:b|c)?"/.exec(rest)
    if (string) {
      let end = position + string[0].length
      while (end < source.length) {
        if (source[end] === '\\') end += 2
        else if (source[end++] === '"') break
      }
      if (source[end - 1] !== '"') throw new Error(`Unclosed Rust string at ${position}`)
      add('string', end)
      continue
    }
    const character = /^(?:b)?'(?:[^'\\\n]|\\(?:[nrt0'"\\]|x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}))'/u.exec(rest)
    if (character) { add('char', position + character[0].length); continue }
    const word = /^[a-zA-Z_][a-zA-Z_0-9]*/.exec(rest)
    if (word) { add('word', position + word[0].length); continue }
    add('punctuation', position + 1)
  }
  return result
}

function functions(source, file = '') {
  source = source.replace(/\r\n/g, '\n')
  const lexed = tokens(source), result = []
  for (let index = 0; index < lexed.length; index++) {
    if (lexed[index].value !== 'fn' || lexed[index + 1]?.kind !== 'word') continue
    let begin = index + 2
    while (begin < lexed.length && !['{', ';'].includes(lexed[begin].value)) begin++
    if (lexed[begin]?.value !== '{') continue
    let depth = 1, end = begin + 1
    for (; end < lexed.length && depth; end++) {
      if (lexed[end].value === '{') depth++
      else if (lexed[end].value === '}') depth--
    }
    if (depth) throw new Error(`Unclosed Rust function ${file}:${lexed[index + 1].value}`)
    result.push({ name: lexed[index + 1].value, file,
      line: source.slice(0, lexed[index].position).split('\n').length,
      tokens: lexed.slice(begin + 1, end - 1) })
  }
  return result
}

function literals(fn) {
  return fn.tokens.filter(token => ['raw', 'string', 'char'].includes(token.kind))
    .map(token => token.kind === 'string' ? token.value.replace(/\\\n\s*/g, '') : token.value)
}

function rustFiles(directory) {
  return fs.readdirSync(directory, { withFileTypes: true }).flatMap(entry => {
    const file = path.join(directory, entry.name)
    if (entry.isSymbolicLink()) throw new Error(`Linked audit input: ${file}`)
    return entry.isDirectory() ? rustFiles(file) : entry.name.endsWith('.rs') ? [file] : []
  }).sort()
}

module.exports = { tokens, functions, literals, rustFiles }
