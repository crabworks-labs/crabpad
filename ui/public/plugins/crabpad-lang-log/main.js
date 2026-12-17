/** 日志插件只登记视图；索引、拼接和检索由 Rust 工作区域服务执行。 */
;(function (g) {
  'use strict'
  g.CrabPadPlugin = {
    activate: function (ctx) {
      ctx.preview.register('.log*', function (text) {
        return '<pre>' + String(text).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;') + '</pre>'
      }, { kind: 'log' })
    },
  }
})(this)
