// 以上海时区和原始锚点按日、周或月展开有限可见任务实例。
// 为列表保留必要完成历史，并按实例键修改状态，不复制实体或逐月累积日期漂移。
import { DateTime } from 'luxon'
import { t } from '../../i18n'
import type { Task, TaskOccurrence, TaskStatus } from '../../shared/domain/workspace'

const zone = 'Asia/Shanghai'
// 解析 ISO 日期或时间，并将结果统一到上海时区。
const parse = (value: string) => DateTime.fromISO(value, { zone }).setZone(zone)
// 按开始、截止、全天日期的顺序选取重复任务的原始锚点。
function anchor(task: Task): DateTime { return parse(task.start || task.due || task.date || '') }
// 检查重复单位、间隔和锚点是否可用于展开实例。
function validRule(task: Task): boolean {
  const rule = task.recurrence
  return !!rule && ['day', 'week', 'month'].includes(rule.unit) && Number.isInteger(rule.interval) && rule.interval >= 1 && rule.interval <= 1000 && anchor(task).isValid
}
// 根据目标日期估算附近的非负实例序号，无需从首个实例逐次推进。
function indexNear(task: Task, target: DateTime): number {
  const base = anchor(task), rule = task.recurrence!
  const distance = rule.unit === 'month' ? (target.year - base.year) * 12 + target.month - base.month : target.startOf('day').diff(base.startOf('day'), 'days').days / (rule.unit === 'week' ? 7 : 1)
  return Math.max(0, Math.floor(distance / rule.interval))
}
// 从原始锚点计算指定序号的实例，套用该实例的状态，不越过重复截止日期。
function occurrence(task: Task, index: number): TaskOccurrence | null {
  const rule = task.recurrence!, base = anchor(task)
  const shifted = base.plus(rule.unit === 'month' ? { months: index * rule.interval } : { days: index * rule.interval * (rule.unit === 'week' ? 7 : 1) })
  if (!shifted.isValid || (rule.until && shifted.toISODate()! > rule.until)) return null
  const delta = shifted.toMillis() - base.toMillis()
  // 将已有的开始或截止时间平移相同的毫秒数，并保留空值。
  const move = (value: string | null | undefined) => value == null ? value : parse(value).plus({ milliseconds: delta }).toISO()
  const start = move(task.start), due = move(task.due)
  const date = task.date ? parse(task.date).plus({ days: shifted.startOf('day').diff(base.startOf('day'), 'days').days }).toISODate() : task.date
  // 原样保留首个实例的键，包括 RFC3339 时区偏移量的写法。
  const key = index === 0 ? task.start || task.due || task.date! : start || due || date!
  return { ...task, id: `${task.id}/${key}`, entityId: task.id, occurrenceKey: key, start, due, date, status: task.occurrenceStatuses?.[key] ?? 'todo' }
}
// 判断任务是否与半开可见范围相交，边界模式只检查真实的起止时刻。
function overlaps(task: Task, from: DateTime, to: DateTime, boundariesOnly = false): boolean {
  if (boundariesOnly) return [task.start, task.due].some(value => value && parse(value) >= from && parse(value) < to)
  const value = task.due || task.start || task.date
  if (!value) return false
  const boundary = parse(value)
  return boundary < to && (task.due || task.start ? boundary >= from : boundary.plus({ days: 1 }) > from)
}

// 返回可见范围内的普通任务和重复任务实例，按显示模式选择判断边界。
/** 直接跳到可见范围附近，计算量与可见实例数成正比。 */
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

// 为列表保留普通任务，并为每组重复任务选择有效历史和下一个未完成实例。
export function tasksForList(tasks: Task[], now: string | number | Date): TaskOccurrence[] {
  const current = typeof now === 'string' ? parse(now) : DateTime.fromJSDate(now instanceof Date ? now : new Date(now), { zone })
  if (!current.isValid) return []
  const result: TaskOccurrence[] = []
  for (const task of tasks) {
    if (!task.recurrence) { result.push({ ...task, entityId: task.id }); continue }
    if (!validRule(task)) continue
    const selected = new Map<string, TaskOccurrence>()
    // 只生成有明确记录且实例键仍符合重复规则的历史实例。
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

// 构造状态更新载荷；重复任务要求实例键，并保留同组其他实例的状态。
export function taskStatusPayload(payload: Record<string, unknown>, status: TaskStatus, occurrenceKey?: string): Record<string, unknown> {
  if (!payload.recurrence) return { ...payload, status }
  if (!occurrenceKey) throw new Error(t('tasks.select-occurrence'))
  const statuses = payload.occurrenceStatuses
  return { ...payload, occurrenceStatuses: { ...(statuses && typeof statuses === 'object' && !Array.isArray(statuses) ? statuses : {}), [occurrenceKey]: status } }
}
