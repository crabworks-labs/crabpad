/**
 * 文件拖放接管：窗口此前完全不拦截拖放，WebView2 默认把拖入文件当导航处理——
 * 可渲染类型（txt/html/图片）直接导航走丢应用，天然不可渲染的文档类型
 * （docx/xlsx/pdf 等）则新打开浏览器/系统默认程序窗口。
 * 这里全局捕获期拦截 dragover/drop：仅当拖放载荷是操作系统文件
 * （dataTransfer.types 含 'Files'）才 preventDefault + stopPropagation——
 * Monaco 选区拖放等应用内 DnD（types 为 text/plain 等）不受影响。
 * 命中的文件经既有 fileOpen 桥命令打开：未知扩展名由 langIdFromPath 兜底
 * plaintext（即「txt 模式」），大文件走既有大文件窗口分流；目录项跳过。
 * 文件完整路径取自 WebView2 非标准 File.path 扩展（标准 Chromium 的 File
 * 不暴露磁盘路径；缺 path 的项静默跳过——宁可不打开也不退回浏览器行为）。
 */

/** WebView2 扩展：拖放来源的 File 带磁盘完整路径（标准 File 无此字段） */
type DroppedFile = File & { path?: string }

/** 从 drop 事件的 DataTransfer 提取可打开文件的磁盘路径（保序去重，目录剔除）。
 * 纯函数，单测直测。 */
export function collectDroppedPaths(dt: DataTransfer): string[] {
  const paths: string[] = []
  const seen = new Set<string>()
  const push = (file: DroppedFile | null): void => {
    const p = file?.path?.trim() ?? ''
    if (p !== '' && !seen.has(p)) {
      seen.add(p)
      paths.push(p)
    }
  }
  if (dt.items.length > 0) {
    for (const item of Array.from(dt.items)) {
      if (item.kind !== 'file') continue
      // 目录项剔除：webkitGetAsEntry 可用的运行时才判得出；取不到 entry 时
      // 保守按文件处理（目录 fileOpen 会在宿主读盘阶段报错回包，不崩溃）
      const entry = item.webkitGetAsEntry?.()
      if (entry !== null && entry !== undefined && entry.isDirectory) continue
      push(item.getAsFile() as DroppedFile | null)
    }
  } else {
    for (const file of Array.from(dt.files)) push(file as DroppedFile)
  }
  return paths
}

/** 安装全局拖放拦截；返回卸载函数。open 通常为桥 client 的 sendFileOpen。 */
export function installFileDrop(open: (path: string) => void): () => void {
  const isOsFileDrag = (e: DragEvent): boolean =>
    Array.from(e.dataTransfer?.types ?? []).includes('Files')
  const onDragOver = (e: DragEvent): void => {
    if (!isOsFileDrag(e)) return
    // 不 preventDefault 则 drop 事件不触发且默认导航生效；dropEffect 给拷贝光标
    e.preventDefault()
    e.stopPropagation()
    if (e.dataTransfer !== null) e.dataTransfer.dropEffect = 'copy'
  }
  const onDrop = (e: DragEvent): void => {
    if (!isOsFileDrag(e)) return
    e.preventDefault()
    e.stopPropagation()
    if (e.dataTransfer === null) return
    for (const p of collectDroppedPaths(e.dataTransfer)) open(p)
  }
  window.addEventListener('dragover', onDragOver, true) // 捕获期：先于 Monaco 等内部监听
  window.addEventListener('drop', onDrop, true)
  return () => {
    window.removeEventListener('dragover', onDragOver, true)
    window.removeEventListener('drop', onDrop, true)
  }
}
