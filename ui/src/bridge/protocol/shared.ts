/* 基础守卫（protocol 域文件共用；isObject 亦供组合层 parse 使用） */
export function isObject(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null
}

export function isNonnegativeNumber(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v) && v >= 0
}
