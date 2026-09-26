/** 标签条活动标签居中滚动计算（TabBar.vue 驱动；纯函数单测） */

/** 计算「活动标签几何居中」的目标 scrollLeft：
 * cLeft/eLeft = 容器/标签 getBoundingClientRect().left（视口系，与 offsetParent 无关）；
 * 钳位 ≥0；容器未溢出时浏览器自行归零（delta 不产生可见滚动） */
export function centerScrollLeft(
  curScrollLeft: number,
  clientWidth: number,
  cLeft: number,
  eLeft: number,
  eWidth: number,
): number {
  const delta = (eLeft - cLeft) - (clientWidth - eWidth) / 2
  return Math.max(0, Math.round(curScrollLeft + delta))
}
