// 将未完成任务实例映射为截止优先的日历点，边界模式分别显示真实开始与截止。
// 保留重复实例身份、实体颜色和预计截止说明，不为无日期任务编造今天或持续时长。
import type { EventInput } from '@fullcalendar/core'
import { DateTime } from 'luxon'
import { t } from '../../i18n'
import { activeDueEstimate, dueEstimateDetails, type Task } from '../../shared/domain/workspace'
import { TaskItem } from '../../shared/domain/planning'
import { expandTaskOccurrences } from './task-recurrence'
import { taskColor } from './task-color'

export type TaskCalendarEvent = EventInput & {
  id: string
  extendedProps: {
    entityId: string
    entityKind: 'task'
    occurrenceKey?: string
    boundary: 'start' | 'due' | 'date'
    status: Task['status']
    estimated?: boolean
    metadata?: string
    actualTime?: string
  }
}

/** Project already-resolved workspace tasks; undated tasks remain in taskTimeline's unscheduled list. */
export function taskCalendarEvents(tasks: Task[], options: { range?: { start: string; end: string }; boundariesOnly?: boolean } = {}): TaskCalendarEvent[] {
  const events: TaskCalendarEvent[] = []
  const occurrences = options.range ? expandTaskOccurrences(tasks, options.range, options.boundariesOnly) : tasks.filter(task => !task.recurrence).map(task => ({ ...task, entityId: task.id, occurrenceKey: undefined }))
  for (const task of occurrences) {
    const boundaries = new TaskItem(task).calendarBoundaries(options.boundariesOnly)
    const color = taskColor(task.entityId)
    for (const { boundary, time } of boundaries) {
      if (options.boundariesOnly && options.range) {
        const point = DateTime.fromISO(time, { zone: 'Asia/Shanghai' })
        if (point < DateTime.fromISO(options.range.start, { zone: 'Asia/Shanghai' }) || point >= DateTime.fromISO(options.range.end, { zone: 'Asia/Shanghai' })) continue
      }
      const actualTime = boundary === 'date' ? undefined : t(boundary === 'due' ? 'calendar.due-time' : 'calendar.start-time', { time: DateTime.fromISO(time).setZone('Asia/Shanghai').toFormat('HH:mm') })
      const estimated = boundary !== 'start' && activeDueEstimate(task)
      events.push({
        id: `task/${task.id}${options.boundariesOnly ? `/${boundary}` : ''}`,
        title: `${estimated ? t('common.estimated-prefix') : ''}${task.title}`,
        start: time,
        allDay: boundary === 'date',
        classNames: ['task-calendar', `task-calendar-${task.status}`, ...(boundary === 'date' ? [] : ['calendar-point'])],
        color,
        backgroundColor: `color-mix(in srgb, ${color} 12%, var(--color-surface))`,
        textColor: 'var(--color-text-primary)',
        extendedProps: { entityId: task.entityId, ...(task.occurrenceKey ? { occurrenceKey: task.occurrenceKey } : {}), entityKind: 'task', boundary, status: task.status, ...(actualTime ? { actualTime } : {}), ...(estimated ? { estimated: true, metadata: dueEstimateDetails(task) } : {}) },
      })
    }
  }
  return events
}
