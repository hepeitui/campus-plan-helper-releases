// 将日程投影为占用区间或独立起止标记，附带地点与实际时间说明。
// 由领域对象校验真实时间，使用半开范围避免边缘重复显示。
import type { EventInput } from '@fullcalendar/core'
import { DateTime } from 'luxon'
import { t } from '../../i18n'
import type { Schedule } from '../../shared/domain/workspace'
import { ScheduleItem } from '../../shared/domain/planning'

// 根据显示模式为有效日程生成占用块，或分别生成开始、结束标记。
/** 占用区间按半开区间判断是否相交；边界标记按时间点是否落在半开范围内判断。 */
export function scheduleCalendarEvents(schedules: Schedule[], options: { range?: { start: string; end: string }; boundariesOnly?: boolean } = {}): EventInput[] {
  const from = options.range ? DateTime.fromISO(options.range.start, { zone: 'Asia/Shanghai' }).toMillis() : -Infinity
  const to = options.range ? DateTime.fromISO(options.range.end, { zone: 'Asia/Shanghai' }).toMillis() : Infinity
  if (Number.isNaN(from) || Number.isNaN(to) || to <= from) return []
  return schedules.flatMap<EventInput>(schedule => {
    const interval = new ScheduleItem(schedule).interval()
    if (!interval) return []
    const { start, end } = interval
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
    const localStart = DateTime.fromMillis(start, { zone: 'Asia/Shanghai' })
    const localEnd = DateTime.fromMillis(end, { zone: 'Asia/Shanghai' })
    const actualTime = t('calendar.actual-time-range', { start: localStart.toFormat('yyyy-MM-dd HH:mm'), end: localEnd.toFormat('yyyy-MM-dd HH:mm') })
    const compactTime = localStart.hasSame(localEnd, 'day') ? `${localStart.toFormat('HH:mm')}–${localEnd.toFormat('HH:mm')}` : undefined
    return [{
      id: `schedule/${schedule.id}`, title: schedule.title,
      start: schedule.start, end: schedule.end, allDay: false,
      classNames: ['personal-event'],
      extendedProps: { entityId: schedule.id, entityKind: 'schedule', boundary: 'range', actualTime, compactTime, location: schedule.location },
    }]
  })
}
