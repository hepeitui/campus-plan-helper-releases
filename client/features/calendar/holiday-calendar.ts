import type { EventInput } from '@fullcalendar/core'
import type { Holiday } from '../sync/holidays'
import { ObservanceItem } from '../../shared/domain/planning'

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
