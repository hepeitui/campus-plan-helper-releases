// 将日程投影为占用区间或独立起止标记，附带地点与实际时间说明。
// 由领域对象校验真实时间，使用半开范围避免边缘重复显示。
import type { EventInput } from '@fullcalendar/core'
import { DateTime } from 'luxon'
import { t } from '../../i18n'
import type { Schedule } from '../../shared/domain/workspace'
import { ScheduleItem } from '../../shared/domain/planning'

/** Occupancy intervals use half-open overlap; boundary markers use half-open points. */
export function scheduleCalendarEvents(schedules: Schedule[], options: { range?: { start: string; end: string }; boundariesOnly?: boolean } = {}): EventInput[] {
  const from = options.range ? DateTime.fromISO(options.range.start, { zone: 'Asia/Shanghai' }).toMillis() : -Infinity
  const to = options.range ? DateTime.fromISO(options.range.end, { zone: 'Asia/Shanghai' }).toMillis() : Infinity
  if (Number.isNaN(from) || Number.isNaN(to) || to <= from) return []
  return schedules.flatMap<EventInput>(schedule => {
    const interval = new ScheduleItem(schedule).interval()
    if (!interval) return []
    const { start, end } = interval
    const actualTime = t('calendar.actual-time-range', { start: DateTime.fromISO(schedule.start).setZone('Asia/Shanghai').toFormat('yyyy-MM-dd HH:mm'), end: DateTime.fromISO(schedule.end).setZone('Asia/Shanghai').toFormat('yyyy-MM-dd HH:mm') })
    if (options.boundariesOnly) {
      return (['start', 'end'] as const).filter(boundary => {
        const point = boundary === 'start' ? start : end
        return point >= from && point < to
      }).map(boundary => ({
        id: `schedule/${schedule.id}/${boundary}`, title: schedule.title,
        start: schedule[boundary], allDay: false, classNames: ['personal-event', 'calendar-point'],
        extendedProps: { entityId: schedule.id, entityKind: 'schedule', boundary, actualTime: t(boundary === 'start' ? 'calendar.start-time' : 'calendar.end-time', { time: DateTime.fromISO(schedule[boundary]).setZone('Asia/Shanghai').toFormat('HH:mm') }), location: schedule.location },
      }))
    }
    if (end <= from || start >= to) return []
    return [{
      id: `schedule/${schedule.id}`, title: schedule.title,
      start: schedule.start, end: schedule.end, allDay: false,
      classNames: ['personal-event'],
      extendedProps: { entityId: schedule.id, entityKind: 'schedule', boundary: 'range', actualTime, location: schedule.location },
    }]
  })
}
