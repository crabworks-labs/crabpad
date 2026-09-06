/**
 * UMD 脚本注入（共享）：临时摘除 window.define（Monaco loader.js 注册的 AMD define
 * 会让 UMD 包走 define(...) 分支注册进 Monaco 模块系统，而不挂 window 全局——
 * marked/DOMPurify/插件 main.js 均受此影响；装载完成后恢复，不影响 Monaco 自身加载）。
 */

export function injectUmdScript(src: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const savedDefine = window.define
    if (savedDefine !== undefined) {
      window.define = undefined
    }
    const s = document.createElement('script')
    s.src = src
    s.async = true
    s.onload = () => {
      if (savedDefine !== undefined) {
        window.define = savedDefine
      }
      resolve()
    }
    s.onerror = () => {
      if (savedDefine !== undefined) {
        window.define = savedDefine
      }
      s.remove()
      reject(new Error(`脚本加载失败: ${src}`))
    }
    document.head.appendChild(s)
  })
}