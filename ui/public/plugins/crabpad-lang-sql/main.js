/**
 * crabpad-lang-sql 动态入口：嗅探 + format 命令（宿主 lang.rs 执行）。
 * 命令契约：入参 { text, selection }，返回新文本 string；宿主错误 throw → 统一弹窗。
 */
;(function (g) {
  'use strict'
  g.CrabPadPlugin = {
    activate: function (ctx) {
      ctx.languages.registerSniffer('sql', sniffSql)
      ctx.commands.register('crabpad-lang-sql.format', function (args) {
        if (!args || typeof args.text !== 'string') return
        return ctx.host.format('sql', 'format', args.text).then(function (r) {
          if (r.error) throw new Error(r.error)
          return r.text
        })
      })
    },
  }

  /** SQL 嗅探：首非空行引导词（大小写不敏感，防 selectx 误判；与原 sniff.ts 一致） */
  var SQL_LEAD_WORDS = ['select', 'insert', 'update', 'delete', 'create', 'alter', 'drop', 'with', 'truncate', 'merge', 'explain']
  function sniffSql(text) {
    var lines = text.split('\n')
    for (var i = 0; i < lines.length; i++) {
      var l = lines[i].replace(/^\s+|\s+$/g, '')
      if (l === '') continue
      var low = l.toLowerCase()
      for (var j = 0; j < SQL_LEAD_WORDS.length; j++) {
        var w = SQL_LEAD_WORDS[j]
        if (low.indexOf(w) === 0 && (l.length === w.length || /\W/.test(l.charAt(w.length)))) return true
      }
      return false
    }
    return false
  }
})(this)
