/** 字符串复制封装（底栏路径点击 / 标签右键复制项共用）：
 * 优先 navigator.clipboard.writeText，失败回退隐藏 textarea + document.execCommand('copy')
 * （WebView2 app.local origin 的 clipboard 权限不可靠时兜底必需）。 */

/** 复制纯文本到系统剪贴板；成功返回 true，两种通道均失败返回 false */
export async function copyText(text: string): Promise<boolean> {
  if (text === '') return false
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text)
      return true
    }
  } catch {
    // 权限/可用性拒绝 → 走 execCommand 兜底
  }
  try {
    const ta = document.createElement('textarea')
    ta.value = text
    ta.style.position = 'fixed'
    ta.style.left = '-9999px'
    ta.style.top = '0'
    document.body.appendChild(ta)
    ta.focus()
    ta.select()
    const ok = document.execCommand('copy')
    document.body.removeChild(ta)
    return ok
  } catch {
    return false
  }
}
