/**
 * crabpad-lang-markdown 动态入口：嗅探 + format 命令（宿主）+ Markdown 预览器
 * （vendored marked+DOMPurify 经 ctx.host.loadScript 装载——AMD define 摘除防御内置，
 *  返回净化 HTML 字符串，图片占位盒管线由 PreviewPane 统一处理）。
 */
;(function (g) {
  'use strict'
  var libsPromise = null

  g.CrabPadPlugin = {
    activate: function (ctx) {
      ctx.languages.registerSniffer('markdown', sniffMarkdown)
      ctx.commands.register('crabpad-lang-markdown.format', function (args) {
        if (!args || typeof args.text !== 'string') return
        return ctx.host.format('markdown', 'format', args.text).then(function (r) {
          if (r.error) throw new Error(r.error)
          return r.text
        })
      })
      ctx.preview.register('markdown', function (text) {
        return loadLibs(ctx).then(function () {
          return g.DOMPurify.sanitize(g.marked.parse(text), { USE_PROFILES: { html: true } })
        })
      })
    },
  }

  /** 预览库单例装载（marked 选项一次性设好；失败上抛由 PreviewPane 错误盒呈现） */
  function loadLibs(ctx) {
    if (g.marked !== undefined && g.DOMPurify !== undefined) return Promise.resolve()
    if (libsPromise === null) {
      libsPromise = ctx.host.loadScript('vendor/marked/marked.umd.js')
        .then(function () { return ctx.host.loadScript('vendor/dompurify/purify.min.js') })
        .then(function () {
          if (g.marked === undefined || g.DOMPurify === undefined) {
            throw new Error('预览库全局缺失（window.marked / window.DOMPurify）')
          }
          g.marked.setOptions({ gfm: true, breaks: false })
        })
    }
    return libsPromise
  }

  /** Markdown 特征计分嗅探（与原 sniff.ts 一致：标题/围栏代码块 2 分，列表/链接 1 分，≥2 命中） */
  function sniffMarkdown(text) {
    var score = 0
    var lines = text.split('\n')
    for (var i = 0; i < lines.length; i++) {
      var line = lines[i]
      if (/^\s{0,3}#{1,6}(\s|$)/.test(line)) score += 2
      else if (/^\s{0,3}```/.test(line)) score += 2
      else if (/^\s*[-*+]\s/.test(line)) score += 1
      else if (/\[[^\]]+\]\([^)]*\)/.test(line)) score += 1
    }
    return score >= 2
  }
})(this)
