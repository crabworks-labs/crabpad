/** 脚本注入（共享）：插件 main.js 与 marked/DOMPurify 等 UMD 包共用，挂 <script> 等 load。 */

export function injectUmdScript(src: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const s = document.createElement('script')
    s.src = src
    s.async = true
    s.onload = () => resolve()
    s.onerror = () => {
      s.remove()
      reject(new Error(`脚本加载失败: ${src}`))
    }
    document.head.appendChild(s)
  })
}
