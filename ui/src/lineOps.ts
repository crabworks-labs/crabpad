/**
 * 行操作纯函数（P4 编辑菜单 · N++ Line Operations 对齐）：
 * 排序（数字感知）/ 去重 / 删空行 / 行转置。全部不触 Monaco，
 * 由 documents store 取选区行应用后 executeEdits 写回（undo 栈可回退）。
 */

/** 行数组数字感知排序比较器：整体数字行按数值比较，否则 localeCompare（zh 排序） */
function compareLines(a: string, b: string): number {
  const na = numericValue(a)
  const nb = numericValue(b)
  if (na !== null && nb !== null) return na - nb
  if (na !== null) return -1 // 数字行排在非数字行前（稳定预期）
  if (nb !== null) return 1
  return a.localeCompare(b, 'zh')
}

/** 行首起（允许前后空白）的完整数字；非数字行返回 null */
function numericValue(line: string): number | null {
  const t = line.trim()
  if (t === '' || !/^-?\d+(\.\d+)?$/.test(t)) return null
  const n = Number(t)
  return Number.isFinite(n) ? n : null
}

/** 升序排序（数字感知；相等保持稳定 — Array.prototype.sort 现代引擎保证稳定） */
export function sortAscending(lines: string[]): string[] {
  return [...lines].sort(compareLines)
}

/** 降序排序 */
export function sortDescending(lines: string[]): string[] {
  return [...lines].sort(compareLines).reverse()
}

/** 去除重复行（保留每行首次出现的位置） */
export function removeDuplicateLines(lines: string[]): string[] {
  const seen = new Set<string>()
  const out: string[] = []
  for (const l of lines) {
    if (seen.has(l)) continue
    seen.add(l)
    out.push(l)
  }
  return out
}

/** 删除空行（仅空白字符的行也算空） */
export function removeEmptyLines(lines: string[]): string[] {
  return lines.filter((l) => l.trim() !== '')
}

/** 行转置：当前行与上一行交换（首行 no-op 返回 null 表示无变化） */
export function transposeWithPrevious(lines: string[], currentIndex: number): string[] | null {
  if (currentIndex <= 0 || currentIndex >= lines.length) return null
  const out = [...lines]
  const tmp = out[currentIndex - 1]
  out[currentIndex - 1] = out[currentIndex]
  out[currentIndex] = tmp
  return out
}
