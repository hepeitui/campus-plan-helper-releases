/*
 * 判断持久化时间是否为带明确时区的 RFC3339 时刻，供任务和日程校验复用。
 * 先限制日期时间与偏移格式，再校验日历日期和可解析性，拒绝浏览器本地时间及纯日期。
 */
import { dateDay } from './academic'

/** Accept only explicit RFC3339 instants, never browser-local dates or times. */
export function validInstant(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}T(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d(?:\.\d+)?(?:Z|[+-](?:[01]\d|2[0-3]):[0-5]\d)$/i.test(value)) return false
  try {
    dateDay(value.slice(0, 10))
    return Number.isFinite(Date.parse(value))
  } catch {
    return false
  }
}
