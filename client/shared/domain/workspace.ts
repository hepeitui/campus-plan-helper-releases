/*
 * 把持久化工作区投影为可展示的课程、任务、日程、纪念日与冲突及依赖问题。
 * 比较因果头的实际内容并按父子依赖解析，展开有效课次，再提供任务分组与时间线。
 * 分歧版本不擅自取值，展示过滤不删除保存记录，预计截止说明仅在原边界未变时有效。
 */
import { t } from '../../i18n'
import type { Entity, Workspace } from './contracts'
import { expandCourse, shanghaiDate, type Semester, type CoursePattern, type CourseException, type CourseOccurrence } from './academic'

export type ReminderRule = { minutesBefore: number }
export type TaskStatus = 'todo' | 'in_progress' | 'done'
export type TaskRecurrence = { unit: 'day' | 'week' | 'month'; interval: number; until?: string | null }
export type DueEstimate = { value: string; observedAt: string; precision: 'second' | 'minute' | 'hour' | 'day'; basis: 'server' | 'local'; remaining: string }
/** Provenance is valid only while its original boundary remains unchanged. */
export function activeDueEstimate(task: { due?: unknown; date?: unknown; dueEstimate?: unknown }): DueEstimate | undefined {
  const estimate = task.dueEstimate as DueEstimate | null | undefined
  if (!estimate || !estimate.value || !['second', 'minute', 'hour', 'day'].includes(estimate.precision)) return undefined
  return estimate.precision === 'day'
    ? !task.due && estimate.value === task.date ? estimate : undefined
    : estimate.value === task.due ? estimate : undefined
}
export function dueEstimateDetails(task: { due?: unknown; date?: unknown; dueEstimate?: unknown }, includeRemaining = true): string {
  const estimate = activeDueEstimate(task)
  if (!estimate) return ''
  return t(includeRemaining ? 'estimate.details-remaining' : 'estimate.details', {
    unit: t(`common.${estimate.precision}`),
    remaining: estimate.remaining,
    basis: t(estimate.basis === 'server' ? 'estimate.server-time' : 'estimate.received-time'),
    observedAt: estimate.observedAt,
  })
}
/** Plain persisted DTOs; planning.ts owns behavior and emits plain IPC commands. */
export type Task = { id: string; title: string; status: TaskStatus; projectId?: string | null; notes?: string | null; date?: string | null; start?: string | null; due?: string | null; dueEstimate?: DueEstimate | null; location?: string | null; legacyEventType?: string | null; recurrence?: TaskRecurrence | null; occurrenceStatuses?: Record<string, TaskStatus>; reminders?: ReminderRule[]; sourceId?: string | null; sourceStatus?: string | null }
export type Schedule = { id: string; title: string; start: string; end: string; notes?: string | null; location?: string | null; reminders?: ReminderRule[] }
/** Plain persisted DTO: date-only, deliberately without time or task status. */
export type Observance = { id: string; title: string; date: string }
export type TaskOccurrence = Task & { entityId: string; occurrenceKey?: string }
export type Project = { id: string; name: string; notes?: string | null; color?: string | null }
export type MissingParent = { entity: Entity; parentId: string; reason: 'missing' | 'deleted' | 'conflict' | 'blocked' }
export type WorkspaceProjection = {
  semesters: Semester[]; courses: CoursePattern[]; exceptions: CourseException[]; tasks: Task[]; schedules: Schedule[]; observances: Observance[]; projects: Project[]
  occurrences: CourseOccurrence[]; conflicts: Entity[]; missingParents: MissingParent[]; invalid: Array<{ entity: Entity; message: string }>
}
function canonical(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value) ?? 'undefined'
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`
  return `{${Object.entries(value).sort(([a], [b]) => a.localeCompare(b)).map(([key, item]) => `${JSON.stringify(key)}:${canonical(item)}`).join(',')}}`
}
/** Native store already retains maximal causal heads. Equal-value heads display once, never resolve divergent heads here. */
export function projectWorkspace(workspace: Workspace): WorkspaceProjection {
  const output: WorkspaceProjection = { semesters: [], courses: [], exceptions: [], tasks: [], schedules: [], observances: [], projects: [], occurrences: [], conflicts: [], missingParents: [], invalid: [] }
  const entities = new Map(workspace.entities.map(entity => [entity.id, entity]))
  const resolved = new Map<string, Record<string, unknown>>()
  const state = new Map<string, 'deleted' | 'conflict' | 'blocked'>()
  for (const entity of [...workspace.entities].sort((a, b) => a.id.localeCompare(b.id))) {
    const first = entity.versions[0]
    if (!first) { state.set(entity.id, 'blocked'); output.invalid.push({ entity, message: t('workspace.missing-version') }); continue }
    const signature = canonical({ deleted: first.deleted, payload: first.payload })
    if (entity.versions.some(version => canonical({ deleted: version.deleted, payload: version.payload }) !== signature)) {
      output.conflicts.push(entity); state.set(entity.id, 'conflict'); continue
    }
    if (first.deleted) { state.set(entity.id, 'deleted'); continue }
    if (!first.payload) { state.set(entity.id, 'blocked'); output.invalid.push({ entity, message: t('workspace.missing-payload') }); continue }
    resolved.set(entity.id, { ...first.payload, id: entity.id })
  }
  const blocked = new Set<string>()
  const parent = (entity: Entity, id: unknown, kind?: Entity['kind']): boolean => {
    if (typeof id !== 'string' || !id) return true
    const target = entities.get(id)
    const reason = !target ? 'missing' : state.get(id) ?? (blocked.has(id) || (kind && target.kind !== kind) ? 'blocked' : undefined)
    if (reason) { output.missingParents.push({ entity, parentId: id, reason }); blocked.add(entity.id); return false }
    return true
  }
  // Process parents first so child dependency suspension is independent of delivery order.
  for (const kind of ['semester', 'project', 'source_binding', 'course', 'task', 'schedule', 'observance', 'course_exception'] as const) {
    for (const [id, payload] of resolved) {
      const entity = entities.get(id)!
      if (entity.kind !== kind) continue
      if (kind === 'semester') output.semesters.push(payload as unknown as Semester)
      if (kind === 'project') output.projects.push(payload as unknown as Project)
      if (kind === 'course') { output.courses.push(payload as unknown as CoursePattern); parent(entity, payload.semesterId, 'semester') }
      if (kind === 'task') { output.tasks.push(payload as unknown as Task); parent(entity, payload.projectId, 'project') }
      if (kind === 'schedule') output.schedules.push(payload as unknown as Schedule)
      if (kind === 'observance') output.observances.push(payload as unknown as Observance)
      if (kind === 'course_exception') { output.exceptions.push(payload as unknown as CourseException); parent(entity, payload.courseId, 'course') }
      // sourceId may be a local import identifier, not necessarily a source_binding entity ID.
      if (typeof payload.sourceId === 'string' && entities.get(payload.sourceId)?.kind === 'source_binding') parent(entity, payload.sourceId, 'source_binding')
    }
  }
  // Display-only omission: keep saved entities and dependency/conflict accounting intact.
  output.tasks = output.tasks.filter(task => {
    if (task.start || task.due || task.date || !task.sourceId) return true
    const source = entities.get(task.sourceId)
    const binding = resolved.get(task.sourceId)
    return !(source?.kind === 'source_binding' && binding && !blocked.has(source.id)
      && binding.platform === 'xxt' && binding.issuerOrigin === 'https://i.chaoxing.com'
      && binding.entityKind === 'task' && binding.entityId === task.id
      && typeof binding.businessKey === 'string' && /^(assignments|exams):.+/.test(binding.businessKey))
  })
  // An unresolved exception can hide a cancellation/move: pause its known parent course, not just the exception.
  const pausedCourses = new Set<string>()
  for (const entity of output.conflicts) if (entity.kind === 'course_exception') {
    for (const version of entity.versions) if (typeof version.payload?.courseId === 'string') pausedCourses.add(version.payload.courseId)
  }
  for (const course of output.courses) {
    if (blocked.has(course.id) || pausedCourses.has(course.id)) continue
    const semester = output.semesters.find(item => item.id === course.semesterId)
    if (!semester) continue
    try {
      output.occurrences.push(...expandCourse(course, semester, output.exceptions.filter(item => item.courseId === course.id && !blocked.has(item.id))))
    } catch (error) {
      output.invalid.push({ entity: entities.get(course.id)!, message: error instanceof Error ? error.message : String(error) })
    }
  }
  output.occurrences.sort((a, b) => a.start.localeCompare(b.start) || a.id.localeCompare(b.id))
  return output
}
export function taskGroups<T extends Task>(tasks: T[], now: string | number | Date) {
  const today = shanghaiDate(now), instant = new Date(now).getTime()
  const groups: Record<'today' | 'upcoming' | 'overdue' | 'unscheduled' | 'done', T[]> = { today: [], upcoming: [], overdue: [], unscheduled: [], done: [] }
  for (const task of tasks) {
    if (task.status === 'done') groups.done.push(task)
    else if (task.due && new Date(task.due).getTime() < instant) groups.overdue.push(task)
    else if (!task.start && !task.due && task.date) groups[task.date < today ? 'overdue' : task.date === today ? 'today' : 'upcoming'].push(task)
    else if ((task.due || task.start) && shanghaiDate((task.due || task.start)!) === today) groups.today.push(task)
    else if (task.due || task.start) groups.upcoming.push(task)
    else groups.unscheduled.push(task)
  }
  return groups
}
export type TimelineItem<T extends Task = Task> = { task: T; kind: 'milestone' | 'start' | 'date'; start: string | null; end: string | null }
export function taskTimeline<T extends Task>(tasks: T[]): { scheduled: TimelineItem<T>[]; unscheduled: T[] } {
  const scheduled: TimelineItem<T>[] = [], unscheduled: T[] = []
  for (const task of tasks) {
    if (task.due) scheduled.push({ task, kind: 'milestone', start: null, end: task.due })
    else if (task.start) scheduled.push({ task, kind: 'start', start: task.start, end: null })
    else if (task.date) scheduled.push({ task, kind: 'date', start: task.date, end: null })
    else unscheduled.push(task)
  }
  return { scheduled, unscheduled }
}
