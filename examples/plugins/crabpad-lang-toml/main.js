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
})(this)