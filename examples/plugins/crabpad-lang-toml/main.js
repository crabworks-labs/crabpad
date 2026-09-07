/**
 * crabpad-lang-toml 动态入口：注册 crabpad-lang-toml.format 命令回调（P-B formatUnified
 * 接线消费）。命令 id 须以插件 id 为前缀（ctx.commands.register 的前缀校验要求）。
 * 示例格式化：行去尾空白 + 表头前保证恰好一空行——示例级实现，非严格格式化器。
 */
;(function (g) {
  'use strict'
  g.CrabPadPlugin = {
    activate: function (ctx) {
      ctx.commands.register('crabpad-lang-toml.format', function () {
        var text = ctx.documents.getText()
        if (text === null) return
        var formatted = formatToml(text)
        if (formatted !== null && formatted !== text) ctx.documents.setText(formatted)
      })
      // P-C：TOML 预览器（键值表格渲染）
      ctx.preview.register('toml', function (text) {
        return renderTomlTable(text)
      })
      // P-C：状态栏插件项（点击 = 触发格式化命令）
      ctx.ui.statusBarItem({
        id: 'crabpad-lang-toml.status',
        text: 'TOML',
        tooltip: 'crabpad-lang-toml 插件已启用（点击执行格式化）',
        onClick: function () { ctx.commands.execute('crabpad-lang-toml.format') },
      })
      ctx.log.log('crabpad-lang-toml activated')
    },
  }

  /** 示例格式化：行去尾空白 + 表头前保证恰好一空行 */
  function formatToml(text) {
    var lines = text.split(/\r?\n/).map(function (l) { return l.replace(/\s+$/, '') })
    var out = []
    for (var i = 0; i < lines.length; i++) {
      var l = lines[i]
      if (/^\s*\[/.test(l) && out.length > 0 && out[out.length - 1] !== '') out.push('')
      if (l !== '' || out.length === 0 || out[out.length - 1] !== '') out.push(l)
    }
    while (out.length > 0 && out[out.length - 1] === '') out.pop()
    return out.join('\n')
  }

  /** TOML → 键值表格 HTML（节/键/值三列；注释行跳过，多行值原样截断显示） */
  function renderTomlTable(text) {
    var rows = []
    var section = ''
    var escaped = text.split(/\r?\n/).map(function (l) {
      return l.replace(/[&<>"]/g, function (c) {
        return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]
      })
    })
    for (var i = 0; i < escaped.length; i++) {
      var line = escaped[i].trim()
      if (line === '' || line.charAt(0) === '#') continue
      var sec = /^\[\[?(.+?)\]?\]$/.exec(line)
      if (sec) { section = sec[1]; continue }
      var kv = /^([A-Za-z0-9_.\-"]+)\s*=\s*(.*)$/.exec(line)
      if (kv) rows.push({ k: kv[1], v: kv[2], s: section })
    }
    var html = '<table class="toml-preview-table"><tr><th>Section</th><th>Key</th><th>Value</th></tr>'
    for (var j = 0; j < rows.length; j++) {
      html += '<tr><td>' + rows[j].s + '</td><td>' + rows[j].k + '</td><td><code>' + rows[j].v + '</code></td></tr>'
    }
    return html + '</table>'
  }
})(this)