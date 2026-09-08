/**
 * crabpad-lang-json 动态入口：嗅探 + 四命令（format/minify/escape/unescape 经
 * ctx.host.format 调宿主 lang.rs）。命令契约：入参 { text, selection }，返回新文本
 * string（未处理返回 undefined，写回由 documents.formatViaPlugin 完成）；
 * 宿主错误 throw Error → formatViaPlugin 统一弹窗展示。
 */
;(function (g) {
  'use strict'
  g.CrabPadPlugin = {
    activate: function (ctx) {
      ctx.languages.registerSniffer('json', sniffJson)
      function hostFormatCmd(format, action) {
        return function (args) {
          if (!args || typeof args.text !== 'string') return
          return ctx.host.format(format, action, args.text).then(function (r) {
            if (r.error) throw new Error(r.error)
            return r.text
          })
        }
      }
      ctx.commands.register('crabpad-lang-json.format', hostFormatCmd('json', 'format'))
      ctx.commands.register('crabpad-lang-json.minify', hostFormatCmd('json', 'minify'))
      ctx.commands.register('crabpad-lang-json.escape', hostFormatCmd('json', 'escape'))
      ctx.commands.register('crabpad-lang-json.unescape', hostFormatCmd('json', 'unescape'))
    },
  }

  /** JSON 嗅探：整体可解析（2MB 上限防大文本嗅探卡顿；保守规则与原 sniff.ts 一致） */
  function sniffJson(text) {
    var t = text.replace(/^\s+/, '')
    if (t.charAt(0) !== '{' && t.charAt(0) !== '[') return false
    if (text.length > 2 * 1024 * 1024) return false
    try { JSON.parse(text); return true } catch (e) { return false }
  }
})(this)
