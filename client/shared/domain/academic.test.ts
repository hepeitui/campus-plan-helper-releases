/*
 * 覆盖教学周解析、真实学校分钟作息及调停补课后的课次展示。
 * 使用合成实体验证冲突与缺失父记录不被误取值或丢弃，并检查任务分组、
 * 时间线和预计截止说明保留已知日期精度，不凭空补造时间。
 */
import { describe, expect, it } from 'vitest'
import { addDays, expandCourse, parseWeeks, shanghaiDate, type CoursePattern, type Semester } from './academic'
import { dueEstimateDetails, projectWorkspace, taskGroups, taskTimeline } from './workspace'
import type { Entity, Workspace } from './contracts'

const semester: Semester = { id: 'semester', name: '测试学期', timezone: 'Asia/Shanghai', week1Monday: '2026-09-07', weekCount: 16, sections: [{ section: 1, start: '08:00', end: '08:50' }, { section: 2, start: '09:00', end: '09:50' }] }
const course: CoursePattern = { id: 'course', sourceId: 'file-local', semesterId: semester.id, source: 'file', externalId: null, title: '测试课程', teacher: null, location: null, weekday: 2, startSection: 1, endSection: 2, weeks: [1, 3, 5] }
// 构造只有一个版本的测试实体，空载荷代表已删除。
function entity(id: string, kind: Entity['kind'], payload: object | null): Entity {
  return { id, kind, revision: 1, versions: [{ versionId: 'A:1', clock: { A: 1 }, deleted: payload === null, payload: payload === null ? null : { ...payload } }] }
}
// 把传入的实体放进固定标识和设置的测试工作区。
function workspace(entities: Entity[]): Workspace { return { workspaceId: 'workspace', workspaceRevision: 1, deviceId: 'A', entities, settings: { xxtEnabled: false } } }

describe('Shanghai academic calendar', () => {
  it('expands the approved fixture and preserves cancellation and movement', () => {
    const original = expandCourse(course, semester)
    expect(original.map(item => item.date)).toEqual(['2026-09-08', '2026-09-22', '2026-10-06'])
    expect(original[0]?.start).toBe('2026-09-08T08:00:00+08:00')
    expect(original[0]?.end).toBe('2026-09-08T09:50:00+08:00')
    const exceptions = [
      { id: 'cancel', courseId: course.id, originalDate: '2026-09-22', kind: 'cancel' as const },
      { id: 'move', courseId: course.id, originalDate: '2026-10-06', kind: 'move' as const, date: '2026-10-08', start: '10:00', end: '11:50' },
    ]
    const actual = expandCourse(course, semester, exceptions)
    expect(actual.map(item => item.date)).toEqual(['2026-09-08', '2026-10-08'])
    expect(actual[1]?.start).toBe('2026-10-08T10:00:00+08:00')
    expect(actual[1]?.end).toBe('2026-10-08T11:50:00+08:00')
    expect(expandCourse({ ...course }, semester, exceptions)).toEqual(actual)
  })
  it('preserves half-hour school starts and exact non-hour ending minutes', () => {
    const halfHourSchool: Semester = {
      ...semester,
      sections: [{ section: 1, start: '08:30', end: '09:20' }],
    }
    const occurrences = expandCourse({ ...course, endSection: 1, weeks: [1] }, halfHourSchool)
    expect(occurrences.map(({ start, end }) => ({ start, end }))).toEqual([
      { start: '2026-09-08T08:30:00+08:00', end: '2026-09-08T09:20:00+08:00' },
    ])
  })
  it('parses teaching-week parity, ranges and discrete weeks without ISO week assumptions', () => {
    expect(parseWeeks('1-8周(单)', 16)).toEqual([1, 3, 5, 7])
    expect(parseWeeks('9-16周（双）', 16)).toEqual([10, 12, 14, 16])
    expect(parseWeeks('5、1，3,3', 16)).toEqual([1, 3, 5])
    for (const value of ['', '0', '17', '4-2', '1-3垃圾', '1,,2', '2(单)']) expect(() => parseWeeks(value, 16)).toThrow()
  })
  it('rejects missing or invalid sections, invalid dates and invalid weeks', () => {
    expect(() => expandCourse({ ...course, endSection: 3 }, semester)).toThrow()
    expect(() => expandCourse({ ...course, startSection: 2, endSection: 1 }, semester)).toThrow()
    expect(() => expandCourse({ ...course, weeks: [0, 3] }, semester)).toThrow()
    expect(() => expandCourse({ ...course, weeks: [] }, semester)).toThrow()
    expect(() => expandCourse(course, { ...semester, sections: [] })).toThrow()
    expect(() => addDays('2026-02-30', 1)).toThrow()
    expect(shanghaiDate('2026-09-07T17:00:00Z')).toBe('2026-09-08')
  })
  it('adds extra classes without replacing the ordinary occurrence', () => {
    expect(expandCourse(course, semester, [{ id: 'extra', courseId: course.id, originalDate: '2026-09-08', kind: 'extra', date: '2026-09-10', start: '10:00', end: '11:00' }])).toHaveLength(4)
  })
})
describe('shared workspace projections', () => {
  it('retains orphan records, pauses deleted parents and rebuilds after restoration in any order', () => {
    const child = entity(course.id, 'course', course)
    const missing = projectWorkspace(workspace([child]))
    expect(missing.courses).toHaveLength(1)
    expect(missing.occurrences).toEqual([])
    expect(missing.missingParents[0]?.reason).toBe('missing')
    const deleted = projectWorkspace(workspace([child, entity(semester.id, 'semester', null)]))
    expect(deleted.missingParents[0]?.reason).toBe('deleted')
    const parent = entity(semester.id, 'semester', semester)
    expect(projectWorkspace(workspace([child, parent])).occurrences).toHaveLength(3)
    expect(projectWorkspace(workspace([parent, child])).occurrences).toEqual(projectWorkspace(workspace([child, parent])).occurrences)
  })
  it('does not select an arbitrary conflicting head and accepts equivalent causal heads', () => {
    const parent = entity(semester.id, 'semester', semester)
    parent.versions.push({ versionId: 'B:1', clock: { B: 1 }, deleted: false, payload: { ...semester, name: '另一个学期' } })
    const projected = projectWorkspace(workspace([entity(course.id, 'course', course), parent]))
    expect(projected.conflicts).toHaveLength(1)
    expect(projected.occurrences).toEqual([])
    parent.versions[1]!.payload = { ...semester }
    expect(projectWorkspace(workspace([parent, entity(course.id, 'course', course)])).occurrences).toHaveLength(3)
  })
  it('keeps tasks with missing projects and does not invent timeline dates', () => {
    const task = { id: 'task', title: 'Task', status: 'todo' as const, projectId: 'missing', due: '2026-09-08T12:00:00+08:00' }
    const projection = projectWorkspace(workspace([entity(task.id, 'task', task)]))
    expect(projection.tasks).toEqual([task])
    expect(projection.missingParents[0]?.parentId).toBe('missing')
    expect(taskTimeline(projection.tasks).scheduled[0]).toEqual({ task, kind: 'milestone', start: null, end: task.due })
    expect(taskGroups(projection.tasks, '2026-09-08T08:00:00+08:00').today).toEqual([task])
    expect(taskTimeline([{ ...task, due: null }]).unscheduled).toHaveLength(1)
  })
  it('groups and projects a task by deadline rather than its optional start', () => {
    const task = { id: 'task', title: 'Task', status: 'todo' as const, start: '2026-12-01T09:00:00+08:00', due: '2026-12-02T15:30:00+08:00' }
    const groups = taskGroups([task], '2026-12-01T08:00:00+08:00')
    expect(groups.today).toEqual([])
    expect(groups.upcoming).toEqual([task])
    expect(taskTimeline([task]).scheduled).toEqual([{ task, kind: 'milestone', start: null, end: task.due }])
  })
  it.each(['assignments', 'exams'])('omits saved untimed XXT %s without changing entities or parent accounting', category => {
    const entities = Array.from({ length: 38 }, (_, index) => {
      const id = `assignment-${index}`, sourceId = `binding-${index}`
      return [
        entity(id, 'task', { title: '未安排作业', status: 'todo', start: null, due: null, date: null, sourceId, projectId: 'missing-project' }),
        entity(sourceId, 'source_binding', { platform: 'xxt', issuerOrigin: 'https://i.chaoxing.com', entityId: id, entityKind: 'task', businessKey: `${category}:${index}` }),
      ]
    }).flat()
    const saved = workspace(entities)
    const before = structuredClone(saved)
    const projected = projectWorkspace(saved)
    expect(projected.tasks).toEqual([])
    expect(projected.missingParents).toHaveLength(38)
    expect(projected.missingParents.every(item => item.parentId === 'missing-project' && item.reason === 'missing')).toBe(true)
    expect(projected.conflicts).toEqual([])
    expect(saved).toEqual(before)
    expect(saved.entities).toHaveLength(76)
  })
  it('preserves dated work and exams and requires a genuine resolved source binding', () => {
    const binding = { platform: 'xxt', issuerOrigin: 'https://i.chaoxing.com', entityKind: 'task', businessKey: 'assignments:stable' }
    const cases = [
      { id: 'local-start', task: { start: '2026-11-28T09:00:00+08:00' }, binding },
      { id: 'local-due', task: { due: '2026-11-28T10:00:00+08:00' }, binding },
      { id: 'inferred-day', task: { date: '2026-11-28', dueEstimate: { value: '2026-11-28', precision: 'day', observedAt: '2026-11-27T10:00:00+08:00', basis: 'server', remaining: '1天' } }, binding },
      { id: 'manual-day', task: { date: '2026-11-28' }, binding },
      { id: 'notice', task: {}, binding: { ...binding, businessKey: 'notices:stable' } },
      { id: 'exam', task: { due: '2026-11-28T10:00:00+08:00' }, binding: { ...binding, businessKey: 'exams:stable' } },
      { id: 'other-platform', task: {}, binding: { ...binding, platform: 'manual' } },
      { id: 'other-origin', task: {}, binding: { ...binding, issuerOrigin: 'https://example.com' } },
      { id: 'wrong-entity', task: {}, binding: { ...binding, entityId: 'someone-else' } },
      { id: 'wrong-kind', task: {}, binding: { ...binding, entityKind: 'course' } },
      { id: 'empty-key', task: {}, binding: { ...binding, businessKey: 'assignments:' } },
    ]
    const entities = cases.flatMap(item => [
      entity(item.id, 'task', { title: '学习通作业', status: 'todo', sourceId: `binding-${item.id}`, ...item.task }),
      entity(`binding-${item.id}`, 'source_binding', { entityId: item.id, ...item.binding }),
    ])
    entities.push(
      entity('xxt-assignments-manual', 'task', { title: '学习通作业', status: 'todo' }),
      entity('unreferenced', 'task', { title: '学习通作业', status: 'todo', sourceId: 'local-import' }),
      entity('unreferenced-binding', 'source_binding', { ...binding, entityId: 'unreferenced' }),
      entity('wrong-binding-kind', 'task', { title: '学习通作业', status: 'todo', sourceId: 'not-a-binding' }),
      entity('not-a-binding', 'project', { ...binding, entityId: 'wrong-binding-kind', name: 'Local project' }),
    )
    const saved = workspace(entities), before = structuredClone(saved)
    expect(projectWorkspace(saved).tasks.map(task => task.id).sort()).toEqual([...cases.map(item => item.id), 'xxt-assignments-manual', 'unreferenced', 'wrong-binding-kind'].sort())
    expect(saved).toEqual(before)
  })
  it('retains unresolved binding diagnostics and never chooses a conflicting task head to hide', () => {
    const binding = { platform: 'xxt', issuerOrigin: 'https://i.chaoxing.com', entityKind: 'task', businessKey: 'assignments:stable' }
    // 构造没有时间、以 ID 派生来源绑定的作业实体。
    const task = (id: string) => entity(id, 'task', { title: '作业', status: 'todo', sourceId: `binding-${id}` })
    const conflictingBinding = entity('binding-conflict', 'source_binding', { ...binding, entityId: 'conflict' })
    conflictingBinding.versions.push({ versionId: 'B:1', clock: { B: 1 }, deleted: false, payload: { ...binding, entityId: 'conflict', businessKey: 'notices:stable' } })
    const conflictingTask = task('task-conflict')
    conflictingTask.versions.push({ versionId: 'B:1', clock: { B: 1 }, deleted: false, payload: { ...conflictingTask.versions[0]!.payload, date: '2026-11-28' } })
    const saved = workspace([
      task('conflict'), conflictingBinding, task('deleted'), entity('binding-deleted', 'source_binding', null),
      conflictingTask, entity('binding-task-conflict', 'source_binding', { ...binding, entityId: 'task-conflict' }),
    ])
    const before = structuredClone(saved), projected = projectWorkspace(saved)
    expect(projected.tasks.map(task => task.id)).toEqual(['conflict', 'deleted'])
    expect(projected.conflicts.map(item => item.id)).toEqual(['binding-conflict', 'task-conflict'])
    expect(projected.missingParents.map(item => [item.entity.id, item.reason])).toEqual([['conflict', 'conflict'], ['deleted', 'deleted']])
    expect(saved).toEqual(before)
  })
})

describe('estimated deadline display', () => {
  it.each([
    ['second', '秒'],
    ['minute', '分钟'],
    ['hour', '小时'],
    ['day', '天'],
  ] as const)('keeps %s precision and literal source text without modifying saved provenance', (precision, unit) => {
    const value = precision === 'day' ? '2026-12-05' : '2026-12-05T12:00:00+08:00'
    const task = {
      ...(precision === 'day' ? { date: value } : { due: value }),
      dueEstimate: { value, observedAt: '2026-12-04T12:00:00+08:00', precision, basis: 'local' as const, remaining: '原文 {days} @school' },
    }
    const saved = structuredClone(task)
    const detailed = dueEstimateDetails(task)
    const compact = dueEstimateDetails(task, false)
    expect(detailed).toContain(`精度：${unit}`)
    expect(detailed).toContain(task.dueEstimate.remaining)
    expect(detailed).toContain(`本机接收时间：${task.dueEstimate.observedAt}`)
    expect(compact).not.toContain(task.dueEstimate.remaining)
    expect(compact).toContain(`精度：${unit}`)
    expect(compact).toContain(task.dueEstimate.observedAt)
    expect(task).toEqual(saved)
  })
})
