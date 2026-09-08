/**
 * crabpad-lang-xml 动态入口：嗅探 + format 命令（宿主 lang.rs 执行）。
 * 命令契约：入参 { text, selection }，返回新文本 string；宿主错误 throw → 统一弹窗。
 */
;(function (g) {
  'use strict'
  g.CrabPadPlugin = {
    activate: function (ctx) {
      ctx.languages.registerSniffer('xml', sniffXml)
      ctx.commands.register('crabpad-lang-xml.format', function (args) {
        if (!args || typeof args.text !== 'string') return
        return ctx.host.format('xml', 'format', args.text).then(function (r) {
          if (r.error) throw new Error(r.error)
          return r.text
        })
      })
    },
  }

  /** XML 嗅探：<?xml 引导或标签结构粗验（与原 sniff.ts 一致） */
  function sniffXml(text) {
    var t = text.replace(/^\s+/, '')
    if (t.indexOf('<?xml') === 0) return true
    if (t.charAt(0) !== '<') return false
    return /^<[A-Za-z_][\w.:-]*[\s>/]/.test(t) && (t.indexOf('</') >= 0 || t.indexOf('/>') >= 0)
  }
})(this)
