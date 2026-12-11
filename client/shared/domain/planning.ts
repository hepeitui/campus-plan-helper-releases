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

/** 领域行为与 JSON DTO 分开定义，只有数据载荷通过 IPC 传递。 */
export abstract class PlanningItem<T extends { id: string; title: string }> {
  abstract readonly kind: 'task' | 'schedule' | 'observance'
  // 保存领域条目的原始数据，供不同安排类型复用。
  constructor(readonly data: T) {}
  // 读取此安排在工作区中的实体 ID。
  get id(): string { return this.data.id }
  // 读取要展示或校验的安排标题。
  get title(): string { return this.data.title }
  // 将条目拆成实体 ID 和普通载荷，供工作区保存。
  saveCommand(): Command {
    const { id, ...payload } = this.data
    return { id, kind: this.kind, deleted: false, payload }
  }
  // 为当前实体生成不带业务载荷的删除命令。
  deleteCommand(): Command { return { id: this.id, kind: this.kind, deleted: true, payload: null } }
}
export class TaskItem extends PlanningItem<Task> {
  readonly kind = 'task'
  // 将未完成任务表示为日历上的单点，通常优先用截止时间，只看起止时返回已有边界。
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
  // 将日程起止时间转换成毫秒区间，缺少明确时刻或结束不晚于开始时不返回区间。
  interval(): { start: number; end: number } | undefined {
    const { start, end } = this.data
    if (!validInstant(start) || !validInstant(end)) return undefined
    const interval = { start: Date.parse(start), end: Date.parse(end) }
    return interval.end > interval.start ? interval : undefined
  }
}
// 检查字符串是否为有效的纯日历日期，不接受带时间的值。
export function validDate(value: string): boolean {
  return /^\d{4}-\d{2}-\d{2}$/.test(value) && DateTime.fromISO(value, { zone: 'UTC' }).toISODate() === value
}
export class ObservanceItem extends PlanningItem<Observance> {
  readonly kind = 'observance'
  // 仅在普通视图显示落在左闭右开日期区间内的有效纪念日。
  visibleIn(range: { start: string; end: string }, boundariesOnly = false): boolean {
    return !boundariesOnly && validDate(this.data.date) && this.data.date >= range.start && this.data.date < range.end
  }
  // 校验名称和日期后生成纪念日保存命令，只写入标题和纯日期。
  override saveCommand(): Command {
    if (!this.title.trim() || !validDate(this.data.date)) throw new Error(t('entity.validation.name-date-required'))
    return { id: this.id, kind: this.kind, deleted: false, payload: { title: this.title, date: this.data.date } }
  }
}
