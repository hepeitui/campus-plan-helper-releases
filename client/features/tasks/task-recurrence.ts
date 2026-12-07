// 以上海时区和原始锚点按日、周或月展开有限可见任务实例。
// 为列表保留必要完成历史，并按实例键修改状态，不复制实体或逐月累积日期漂移。
import { DateTime } from 'luxon'
import { t } from '../../i18n'
import type { Task, TaskOccurrence, TaskStatus } from '../../shared/domain/workspace'

const zone = 'Asia/Shanghai'
const parse = (value: string) => DateTime.fromISO(value, { zone }).setZone(zone)
function anchor(task: Task): DateTime { return parse(task.start || task.due || task.date || '') }
function validRule(task: Task): boolean {
  const rule = task.recurrence
  return !!rule && ['day', 'week', 'month'].includes(rule.unit) && Number.isInteger(rule.interval) && rule.interval >= 1 && rule.interval <= 1000 && anchor(task).isValid
}
function indexNear(task: Task, target: DateTime): number {
  const base = anchor(task), rule = task.recurrence!
  const distance = rule.unit === 'month' ? (target.year - base.year) * 12 + target.month - base.month : target.startOf('day').diff(base.startOf('day'), 'days').days / (rule.unit === 'week' ? 7 : 1)
  return Math.max(0, Math.floor(distance / rule.interval))
}
function occurrence(task: Task, index: number): TaskOccurrence | null {
  const rule = task.recurrence!, base = anchor(task)
  const shifted = base.plus(rule.unit === 'month' ? { months: index * rule.interval } : { days: index * rule.interval * (rule.unit === 'week' ? 7 : 1) })
  if (!shifted.isValid || (rule.until && shifted.toISODate()! > rule.until)) return null
  const delta = shifted.toMillis() - base.toMillis()
  const move = (value: string | null | undefined) => value == null ? value : parse(value).plus({ milliseconds: delta }).toISO()
  const start = move(task.start), due = move(task.due)
  const date = task.date ? parse(task.date).plus({ days: shifted.startOf('day').diff(base.startOf('day'), 'days').days }).toISODate() : task.date
  // Preserve the original first key verbatim, including its RFC3339 offset spelling.
  const key = index === 0 ? task.start || task.due || task.date! : start || due || date!
  return { ...task, id: `${task.id}/${key}`, entityId: task.id, occurrenceKey: key, start, due, date, status: task.occurrenceStatuses?.[key] ?? 'todo' }
}
function overlaps(task: Task, from: DateTime, to: DateTime, boundariesOnly = false): boolean {
  if (boundariesOnly) return [task.start, task.due].some(value => value && parse(value) >= from && parse(value) < to)
  const value = task.due || task.start || task.date
  if (!value) return false
  const boundary = parse(value)
  return boundary < to && (task.due || task.start ? boundary >= from : boundary.plus({ days: 1 }) > from)
}

/** Jump directly to the visible neighborhood; work is proportional to visible instances. */
export function expandTaskOccurrences(tasks: Task[], range: { start: string; end: string }, boundariesOnly = false): TaskOccurrence[] {
  const from = parse(range.start), to = parse(range.end)
  if (!from.isValid || !to.isValid || to <= from) return []
  const result: TaskOccurrence[] = []
  for (const task of tasks) {
    if (!task.recurrence) { if (overlaps(task, from, to, boundariesOnly)) result.push({ ...task, entityId: task.id }); continue }
    if (!validRule(task)) continue
    const duration = task.start && task.due ? Math.max(0, parse(task.due).toMillis() - parse(task.start).toMillis()) : 0
    const lower = from.minus({ milliseconds: duration })
    for (let index = Math.max(0, indexNear(task, lower) - 1); ; index++) {
      const item = occurrence(task, index)
      if (!item || parse((boundariesOnly ? item.start : null) || item.due || item.start || item.date!) >= to) break
      if (overlaps(item, from, to, boundariesOnly)) result.push(item)
    }
  }
  return result
}

export function tasksForList(tasks: Task[], now: string | number | Date): TaskOccurrence[] {
  const current = typeof now === 'string' ? parse(now) : DateTime.fromJSDate(now instanceof Date ? now : new Date(now), { zone })
  if (!current.isValid) return []
  const result: TaskOccurrence[] = []
  for (const task of tasks) {
    if (!task.recurrence) { result.push({ ...task, entityId: task.id }); continue }
    if (!validRule(task)) continue
    const selected = new Map<string, TaskOccurrence>()
    // Only explicit history is materialized, and only if its key still matches the rule.
    for (const [key, status] of Object.entries(task.occurrenceStatuses ?? {})) {
      if (status === 'todo') continue
      const date = parse(key)
      if (!date.isValid) continue
      const item = occurrence(task, indexNear(task, date))
      if (item?.occurrenceKey === key) selected.set(key, item)
    }
    const offset = task.start && task.due ? Math.max(0, parse(task.due).toMillis() - parse(task.start).toMillis()) : 0
    let index = Math.max(0, indexNear(task, current.minus({ milliseconds: offset })) - 1)
    for (;;) {
      const item = occurrence(task, index++)
      if (!item) break
      const boundary = parse(item.due || item.start || item.date!)
      const stillCurrent = item.start || item.due ? boundary >= current : boundary.toISODate()! >= current.toISODate()!
      if (!stillCurrent || item.status === 'done') continue
      selected.set(item.occurrenceKey!, item)
      break
    }
    result.push(...selected.values())
  }
  return result
}

export function taskStatusPayload(payload: Record<string, unknown>, status: TaskStatus, occurrenceKey?: string): Record<string, unknown> {
  if (!payload.recurrence) return { ...payload, status }
  if (!occurrenceKey) throw new Error(t('tasks.select-occurrence'))
  const statuses = payload.occurrenceStatuses
  return { ...payload, occurrenceStatuses: { ...(statuses && typeof statuses === 'object' && !Array.isArray(statuses) ? statuses : {}), [occurrenceKey]: status } }
}
