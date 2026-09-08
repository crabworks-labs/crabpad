/**
 * crabpad-lang-svg 动态入口：SVG 预览器（.svg 扩展名匹配器，data URL 单 <img>
 * 浏览器安全静态模式——脚本不执行、外链不加载）；残缺 SVG 由 PreviewPane 的
 * img 错误捕获委托呈现错误盒。
 */
;(function (g) {
  'use strict'
  g.CrabPadPlugin = {
    activate: function (ctx) {
      ctx.preview.register('.svg', function (text) {
        return '<div class="preview-svg"><img alt="" src="' + svgToDataUrl(text) + '" /></div>'
      })
    },
  }

  /** SVG 源 → data URL（原 preview.ts svgToDataUrl 同款：UTF-8 百分号 → Latin-1 → base64；
   * 任何字符（含中文/emoji）均安全） */
  function svgToDataUrl(svg) {
    return 'data:image/svg+xml;base64,' + g.btoa(g.unescape(g.encodeURIComponent(svg)))
  }
})(this)
