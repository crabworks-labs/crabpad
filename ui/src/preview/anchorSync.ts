/**
 * 预览块级锚点滚动映射（纯函数，node:test 覆盖）。
 *
 * 旧方案 = 双侧像素比例折算：编辑器与预览的「内容高度分布」不同（段落→HTML 块
 * 高度非线性），长文档上比例↔像素换算误差随滚动放大，双向回声越过微差阈值后
 * 乒乓式互相拉扯（滚动一哏一哏的主因之一）。
 *
 * 新方案 = 行序比值 ↔ 块级锚点插值：渲染完成后测量 .preview-body 直接子块的
 * offsetTop（块序即文档行序的粗粒度镜像），编辑器推「可视首行/总行数」比值，
 * 预览按锚点序列线性插值得目标 scrollTop——首行↔首块、末行↔末块、中间按块
 * 连续插值，两端高度差异大时仍贴合内容。反向（预览→编辑器）同型二分反推。
 */

/** 测量容器块级锚点（直接子元素 offsetTop 升序；空容器返回 [0] 保证非空契约） */
export function measureAnchors(container: HTMLElement): number[] {
  const out: number[] = []
  for (const el of Array.from(container.children)) {
    if (el instanceof HTMLElement) out.push(el.offsetTop)
  }
  return out.length > 0 ? out : [0]
}

/** 行序比值 [0,1] → 预览目标 scrollTop（块级线性插值，钳位 [0,maxScroll]）。
 * anchors 单调递增；单块/空数组时返回 0（无可映射内容）。 */
export function lineRatioToScrollTop(anchors: number[], maxScroll: number, lineRatio: number): number {
  const n = anchors.length
  if (n <= 1) return 0
  const r = Math.min(1, Math.max(0, lineRatio))
  const pos = r * (n - 1)
  const i = Math.floor(pos)
  const frac = pos - i
  const a = anchors[i] ?? 0
  const b = i + 1 < n ? anchors[i + 1] : a
  const top = a + (b - a) * frac
  return Math.max(0, Math.min(maxScroll, top))
}

/** 预览 scrollTop → 行序比值 [0,1]（二分定位相邻锚点对后线性插值） */
export function scrollTopToLineRatio(anchors: number[], maxScroll: number, scrollTop: number): number {
  const n = anchors.length
  if (n <= 1 || maxScroll <= 0) return 0
  const top = Math.min(maxScroll, Math.max(0, scrollTop))
  let lo = 0
  let hi = n - 1
  while (lo < hi - 1) {
    const mid = (lo + hi) >> 1
    if (anchors[mid] <= top) lo = mid
    else hi = mid
  }
  const a = anchors[lo]
  const b = lo + 1 < n ? anchors[lo + 1] : a
  const frac = b > a ? (top - a) / (b - a) : 0
  return Math.min(1, Math.max(0, (lo + frac) / (n - 1)))
}
