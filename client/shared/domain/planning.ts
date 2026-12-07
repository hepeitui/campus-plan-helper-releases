/*
 * 为任务、单次日程和纪念日提供独立于持久化 DTO 的领域行为。
 * 生成纯数据保存与删除命令，分别计算截止优先的任务边界、有效占用区间和日期可见性；
 * 校验明确时刻或纯日期，不把任务窗口与纪念日误作日程区间。
 */
import { DateTime } from 'luxon'
import { t } from '../../i18n'
import type { Command } from './contracts'
import type { Task, Schedule, Observance } from './workspace'
import { validInstant } from './instant'

/** Behavior is deliberately separate from JSON DTOs; only payloads cross IPC. */
export abstract class PlanningItem<T extends { id: string; title: string }> {
  abstract readonly kind: 'task' | 'schedule' | 'observance'
  constructor(readonly data: T) {}
  get id(): string { return this.data.id }
  get title(): string { return this.data.title }
  saveCommand(): Command {
    const { id, ...payload } = this.data
    return { id, kind: this.kind, deleted: false, payload }
  }
  deleteCommand(): Command { return { id: this.id, kind: this.kind, deleted: true, payload: null } }
}
export class TaskItem extends PlanningItem<Task> {
  readonly kind = 'task'
  calendarBoundaries(boundariesOnly = false): Array<{ boundary: 'start' | 'due' | 'date'; time: string }> {
    const { start, due, date } = this.data
    if (this.data.status === 'done' || (start != null && !validInstant(start)) || (due != null && !validInstant(due))) return []
    if (start && due && Date.parse(due) < Date.parse(start)) return []
    if (boundariesOnly) {
      const boundaries: Array<{ boundary: 'start' | 'due'; time: string }> = []
      if (start) boundaries.push({ boundary: 'start', time: start })
      if (due) boundaries.push({ boundary: 'due', time: due })
      return boundaries
    }
    if (due) return [{ boundary: 'due', time: due }]
    if (start) return [{ boundary: 'start', time: start }]
    return date && validDate(date) ? [{ boundary: 'date', time: date }] : []
  }
}
export class ScheduleItem extends PlanningItem<Schedule> {
  readonly kind = 'schedule'
  interval(): { start: number; end: number } | undefined {
    const { start, end } = this.data
    if (!validInstant(start) || !validInstant(end)) return undefined
    const interval = { start: Date.parse(start), end: Date.parse(end) }
    return interval.end > interval.start ? interval : undefined
  }
}
export function validDate(value: string): boolean {
  return /^\d{4}-\d{2}-\d{2}$/.test(value) && DateTime.fromISO(value, { zone: 'UTC' }).toISODate() === value
}
export class ObservanceItem extends PlanningItem<Observance> {
  readonly kind = 'observance'
  visibleIn(range: { start: string; end: string }, boundariesOnly = false): boolean {
    return !boundariesOnly && validDate(this.data.date) && this.data.date >= range.start && this.data.date < range.end
  }
  override saveCommand(): Command {
    if (!this.title.trim() || !validDate(this.data.date)) throw new Error(t('entity.validation.name-date-required'))
    return { id: this.id, kind: this.kind, deleted: false, payload: { title: this.title, date: this.data.date } }
  }
}
