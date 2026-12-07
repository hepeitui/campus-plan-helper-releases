// 将日历选区转为上海时区任务边界，并构造取消单次课程的修订命令。
// 调课复用原例外，补课仅删除对应例外；不在此执行持久化。
import { DateTime } from 'luxon'
import { t } from '../../i18n'
import type { Command } from '../../shared/domain/contracts'
import type { CourseOccurrence } from '../../shared/domain/academic'
import type { Row } from '../../shared/state/workspace'

export type TaskRange = { date?: string | null; start?: string | null; due?: string | null }
export type CalendarMutation = { command: Command; revision: number }
export function calendarTaskRange(start: string, end?: string, allDay = false): TaskRange {
  const from = DateTime.fromISO(start, { zone: 'Asia/Shanghai' }).setZone('Asia/Shanghai')
  if (!from.isValid) throw new Error(t('calendar.errors.invalid-date'))
  if (allDay) return { date: from.toISODate()!, start: null, due: null }
  const due = end ? DateTime.fromISO(end, { zone: 'Asia/Shanghai' }).setZone('Asia/Shanghai') : null
  if (due && (!due.isValid || due < from)) throw new Error(t('calendar.errors.invalid-end'))
  return { date: from.toISODate()!, start: from.toISO()!, due: due?.toISO() ?? null }
}
export function cancelCourseOccurrence(occurrence: CourseOccurrence, exception: Row | undefined, newId: string): CalendarMutation {
  if (occurrence.exceptionId && (!exception || exception.entity.id !== occurrence.exceptionId || exception.entity.kind !== 'course_exception')) throw new Error(t('calendar.errors.exception-changed'))
  if (occurrence.occurrenceKind === 'extra') {
    if (!exception) throw new Error(t('calendar.errors.extra-missing'))
    return { command: { id: exception.entity.id, kind: 'course_exception', deleted: true, payload: null }, revision: exception.entity.revision }
  }
  return {
    command: { id: exception?.entity.id ?? newId, kind: 'course_exception', deleted: false, payload: { courseId: occurrence.courseId, originalDate: occurrence.originalDate, kind: 'cancel', date: null, start: null, end: null, notes: exception?.payload.notes ?? '', reminders: [] } },
    revision: exception?.entity.revision ?? 0,
  }
}
