// 将节假日缓存映射为只读全天日历事件。
// 复用纪念日的可见范围判断，按日期和名称去重而不合并同日不同节日。
import type { EventInput } from '@fullcalendar/core'
import type { Holiday } from '../sync/holidays'
import { ObservanceItem } from '../../shared/domain/planning'

// 取出范围内的节日生成日历条目，使其在同日事件中优先排列。
export function holidayCalendarEvents(holidays: readonly Holiday[], range: { start: string; end: string }): EventInput[] {
  const seen = new Set<string>()
  return holidays.flatMap(holiday => {
    const id = `holiday:${holiday.date}:${holiday.name}`
    const item = new ObservanceItem({ id, title: holiday.name, date: holiday.date })
    if (!item.visibleIn(range)) return []
    if (seen.has(id)) return []
    seen.add(id)
    return [{ id: item.id, title: item.title, start: item.data.date, allDay: true, editable: false, interactive: false, classNames: ['holiday-event'], extendedProps: { holiday: true, entityKind: 'observance', holidayOrder: -1, actualTime: item.data.date } }]
  })
}
