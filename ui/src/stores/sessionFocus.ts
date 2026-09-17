/**
 * 会话恢复收尾的焦点仲裁（纯函数，node --test 直接覆盖）。
 *
 * 背景：双击启动文件（file 关联）时宿主 Init 先发 sessionRestore、后台线程读盘后
 * 再发 fileOpened/fileLarge；多标签会话恢复是逐标签 await 建模，启动文件的打开
 * 消息几乎必然落在恢复窗口内。openFromHost 已激活启动文件标签，但 restoreFromSession
 * 末尾回填会话快照的 active 索引会把焦点抢回旧标签——表现为「双击打开的文件
 * 没有定位到它的标签」。仲裁规则：恢复窗口内有显式打开路径且命中标签 → 优先之；
 * 否则回落快照 active（越界钳位；空标签列 → -1）。
 */

/** 恢复收尾激活索引仲裁：focusPath 命中标签优先，否则快照 active 钳位回落 */
export function resolveRestoredActiveIndex(
  tabs: ReadonlyArray<{ path: string | null }>,
  focusPath: string | null,
  sessionActive: number,
): number {
  if (focusPath !== null) {
    const idx = tabs.findIndex((t) => t.path === focusPath)
    if (idx >= 0) return idx
  }
  const n = tabs.length
  return n > 0 ? Math.max(0, Math.min(sessionActive, n - 1)) : -1
}
