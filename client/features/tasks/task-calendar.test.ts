// 验证任务在日历、列表、今日与时间线中的共享投影及实体身份。
// 覆盖真实截止点、独立边界、重复完成、预计时间和无日期来源任务，不制造占用区间。
import { describe, expect, it } from 'vitest'
import { taskCalendarEvents } from './task-calendar'
import { projectWorkspace, taskGroups, taskTimeline, type Task } from '../../shared/domain/workspace'
import { tasksForList } from './task-recurrence'
import type { Entity, Workspace } from '../../shared/domain/contracts'
import { taskColor } from './task-color'

const task: Task = { id: 'shared-task', title: '提交作业', status: 'todo' }
// 将任务包装成可由真实工作区投影读取的单版本实体。
function entity(value: Task): Entity {
  return { id: value.id, kind: 'task', revision: 1, versions: [{ versionId: 'A:1', clock: { A: 1 }, deleted: false, payload: { ...value } }] }
}
// 用给定实体搭建关闭同步的测试工作区，供各视图共享同一份输入。
function workspace(entities: Entity[]): Workspace {
  return { workspaceId: 'workspace', workspaceRevision: 1, deviceId: 'A', settings: { xxtEnabled: false }, entities }
}

describe('task calendar consumer projection', () => {
  it('uses the saved deadline point and shared entity identity even with a start', () => {
    const tasks = projectWorkspace(workspace([entity({ ...task, start: '2026-11-20T09:00:00+08:00', due: '2026-11-20T10:30:00+08:00' })])).tasks
    const [event] = taskCalendarEvents(tasks)
    expect(event).toMatchObject({ id: 'task/shared-task', title: '提交作业', start: '2026-11-20T10:30:00+08:00', allDay: false, extendedProps: { entityId: 'shared-task', entityKind: 'task', boundary: 'due', status: 'todo' } })
    expect(Date.parse(String(event?.start))).toBe(Date.parse('2026-11-20T02:30:00Z'))
    expect(event).not.toHaveProperty('end')
    expect(event?.classNames).toContain('calendar-point')
    expect(event?.extendedProps.actualTime).toBe('截止 10:30')
  })

  it('renders deadline and start markers without inventing an end or duration', () => {
    const events = taskCalendarEvents([
      { ...task, due: '2026-11-20T23:45:00+08:00' },
      { ...task, id: 'start-only', status: 'in_progress', start: '2026-11-21T00:15:00+08:00' },
    ])
    expect(events.map(event => ({ id: event.id, title: event.title, start: event.start, boundary: event.extendedProps.boundary, status: event.extendedProps.status }))).toEqual([
      { id: 'task/shared-task', title: '提交作业', start: '2026-11-20T23:45:00+08:00', boundary: 'due', status: 'todo' },
      { id: 'task/start-only', title: '提交作业', start: '2026-11-21T00:15:00+08:00', boundary: 'start', status: 'in_progress' },
    ])
    for (const event of events) {
      expect(event).not.toHaveProperty('end')
      expect(event).not.toHaveProperty('duration')
      expect(event.allDay).toBe(false)
    }
  })

  it('omits undated and invalid tasks instead of falling back to today', () => {
    expect(taskCalendarEvents([
      task, { ...task, start: null, due: null },
      { ...task, start: 'not-a-date' },
      { ...task, due: '2026-02-30T09:00:00+08:00' },
      { ...task, start: '2026-11-20' },
      { ...task, start: 'invalid', due: '2026-11-20T10:00:00+08:00' },
      { ...task, start: '2026-11-20T11:00:00+08:00', due: '2026-11-20T10:00:00+08:00' },
    ])).toEqual([])
  })

  it('removes completed tasks across shared task edits without mutating saved state', () => {
    const original: Task = { ...task, start: '2026-11-20T09:00:00+08:00', due: '2026-11-20T10:00:00+08:00' }
    const edited: Task = { ...original, title: '已提交作业', status: 'done', start: null, due: '2026-11-21T12:00:00+08:00' }
    const before = taskCalendarEvents(projectWorkspace(workspace([entity(original)])).tasks)
    const after = taskCalendarEvents(projectWorkspace(workspace([entity(edited)])).tasks)
    expect(before.map(event => event.id)).toEqual(['task/shared-task'])
    expect(after).toEqual([])
    expect(original).toEqual({ id: 'shared-task', title: '提交作业', status: 'todo', start: '2026-11-20T09:00:00+08:00', due: '2026-11-20T10:00:00+08:00' })
    expect(edited.status).toBe('done')
  })

  it.each([false, true])('includes the due lower edge and excludes the upper edge (boundariesOnly=%s)', boundariesOnly => {
    const events = taskCalendarEvents([
      { ...task, start: '2026-11-20T23:00:00+08:00', due: '2026-11-21T00:00:00+08:00' },
      { ...task, id: 'upper', due: '2026-11-22T00:00:00+08:00' },
    ], { boundariesOnly, range: { start: '2026-11-21', end: '2026-11-22' } })
    expect(events.map(event => event.start)).toEqual(['2026-11-21T00:00:00+08:00'])
  })

  it('renders real starts and deadlines independently, never date-only markers or durations', () => {
    const events = taskCalendarEvents([
      { ...task, start: '2026-11-20T23:00:00+08:00', due: '2026-11-21T01:00:00+08:00' },
      { ...task, id: 'start', start: '2026-11-21T09:00:00+08:00' },
      { ...task, id: 'date', date: '2026-11-21' },
      { ...task, id: 'later', start: '2026-11-21T23:00:00+08:00', due: '2026-11-22T01:00:00+08:00' },
    ], { boundariesOnly: true, range: { start: '2026-11-21', end: '2026-11-22' } })
    expect(events.map(event => [event.extendedProps.entityId,event.extendedProps.boundary,event.start])).toEqual([
      ['shared-task','due','2026-11-21T01:00:00+08:00'],
      ['start','start','2026-11-21T09:00:00+08:00'],
      ['later','start','2026-11-21T23:00:00+08:00'],
    ])
    expect(events.every(event => !('end' in event) && event.allDay === false)).toBe(true)
    const sameTime = taskCalendarEvents([{...task,start:'2026-11-21T09:00:00+08:00',due:'2026-11-21T09:00:00+08:00'}],{boundariesOnly:true})
    expect(sameTime.map(event=>event.extendedProps.boundary)).toEqual(['start','due'])
    expect(new Set(sameTime.map(event=>event.id)).size).toBe(2)
  })

  it('keeps midnight and late due points exact, labelled and duration-free', () => {
    const events = taskCalendarEvents([
      { ...task, id: 'midnight', due: '2026-11-21T00:00:00+08:00' },
      { ...task, id: 'late', due: '2026-11-21T23:59:59+08:00' },
    ], { boundariesOnly: true, range: { start: '2026-11-21', end: '2026-11-22' } })
    expect(events.map(event => event.start)).toEqual(['2026-11-21T00:00:00+08:00', '2026-11-21T23:59:59+08:00'])
    expect(events.map(event => event.extendedProps.actualTime)).toEqual(['截止 00:00', '截止 23:59'])
    expect(events.every(event => !('end' in event) && !('duration' in event))).toBe(true)
  })

  it('hides only completed occurrences and shares entity colors across occurrences and end views', () => {
    const recurring: Task = { ...task, due: '2026-11-20T09:00:00+08:00', recurrence: { unit: 'day', interval: 1 }, occurrenceStatuses: { '2026-11-20T09:00:00+08:00': 'done' } }
    const range = { start: '2026-11-20', end: '2026-11-23' }
    const events = taskCalendarEvents([recurring], { range })
    const ends = taskCalendarEvents([recurring], { range, boundariesOnly: true })
    expect(events).toHaveLength(2)
    expect(events.every(event => event.extendedProps.status === 'todo')).toBe(true)
    expect(events.map(event => event.color)).toEqual([taskColor(task.id), taskColor(task.id)])
    expect(ends.map(event => event.color)).toEqual(events.map(event => event.color))
    expect(events.every(event => event.textColor === 'var(--color-text-primary)')).toBe(true)
    expect(events.every(event => event.backgroundColor === `color-mix(in srgb, ${taskColor(task.id)} 12%, var(--color-surface))`)).toBe(true)
    expect(taskColor('other-task')).not.toBe(taskColor(task.id))
    const interval = { ...task, start: '2026-11-20T08:00:00+08:00', due: '2026-11-20T09:00:00+08:00' }
    expect(taskCalendarEvents([interval])[0]?.color).toBe(taskCalendarEvents([interval], { boundariesOnly: true })[0]?.color)
    expect(taskCalendarEvents([interval], { boundariesOnly: true })[0]?.classNames).not.toContain('task-calendar-range')
  })

  it('drops a workspace tombstone from calendar without modifying other tasks', () => {
    const removed = entity({ ...task, due: '2026-11-20T09:00:00+08:00' })
    removed.versions[0]!.deleted = true
    const projected = projectWorkspace(workspace([removed, entity({ ...task, id: 'remaining', due: '2026-11-20T10:00:00+08:00' })])).tasks
    expect(taskCalendarEvents(projected).map(event => event.extendedProps.entityId)).toEqual(['remaining'])
  })

  it('consumes resolved workspace tasks without choosing conflict heads or dropping missing-project tasks', () => {
    const orphan = entity({ ...task, projectId: 'missing', due: '2026-11-20T12:00:00+08:00' })
    const conflict = entity({ ...task, id: 'conflict', due: '2026-11-20T13:00:00+08:00' })
    conflict.versions.push({ versionId: 'B:1', clock: { B: 1 }, deleted: false, payload: { ...task, id: 'conflict', due: '2026-11-20T14:00:00+08:00' } })
    const projected = projectWorkspace(workspace([orphan, conflict]))
    expect(taskCalendarEvents(projected.tasks).map(event => ({ id: event.id, start: event.start }))).toEqual([{ id: 'task/shared-task', start: '2026-11-20T12:00:00+08:00' }])
  })

  it('projects matching estimated instants and day-only dates without marking manual or stale dates', () => {
    const due = '2026-11-20T23:45:00+08:00'
    const dueEstimate = { value: due, observedAt: '2026-11-18T21:55:00+08:00', precision: 'minute', basis: 'server', remaining: '剩余49小时50分钟' } as const
    const events = taskCalendarEvents([
      { ...task, due, dueEstimate },
      { ...task, id: 'day', date: '2026-11-22', dueEstimate: { ...dueEstimate, value: '2026-11-22', precision: 'day', remaining: '剩余2天' } },
      { ...task, id: 'manual', due },
      { ...task, id: 'stale', due: '2026-11-21T23:45:00+08:00', dueEstimate },
    ])
    expect(events[0]).toMatchObject({ title: '预计 · 提交作业', start: due, allDay: false, extendedProps: { boundary: 'due', estimated: true } })
    expect(events[0].extendedProps.metadata).toContain('剩余49小时50分钟')
    expect(events[0]).not.toHaveProperty('end')
    expect(events[1]).toMatchObject({ title: '预计 · 提交作业', start: '2026-11-22', allDay: true, extendedProps: { boundary: 'date', estimated: true } })
    for (const event of events.slice(2)) {
      expect(event.title).toBe('提交作业')
      expect(event.extendedProps).not.toHaveProperty('estimated')
    }
  })
  it('shares untimed assignment and exam omission across calendar, today, list, board and timeline without changing saved tasks', () => {
    // 生成带来源绑定的待办，并允许测试覆盖日期等字段。
    const assignment = (id: string, extra: Partial<Task> = {}): Task => ({ id, title: id, status: 'todo', sourceId: `binding-${id}`, ...extra })
    const tasks: Task[] = [
      assignment('hidden'),
      assignment('start', { start: '2026-11-28T09:00:00+08:00' }),
      assignment('due', { due: '2026-11-28T12:00:00+08:00' }),
      assignment('day', { date: '2026-11-28', dueEstimate: { value: '2026-11-28', observedAt: '2026-11-27T09:00:00+08:00', precision: 'day', basis: 'server', remaining: '1天' } }),
      { id: 'manual', title: '学习通作业', status: 'todo' as const },
      assignment('notice'),
      assignment('exam'),
    ]
    const saved = workspace([
      ...tasks.map(entity),
      ...tasks.filter(value => value.sourceId).map(value => ({
        id: value.sourceId!, kind: 'source_binding' as const, revision: 1,
        versions: [{ versionId: 'A:1', clock: { A: 1 }, deleted: false, payload: {
          platform: 'xxt', issuerOrigin: 'https://i.chaoxing.com', entityKind: 'task', entityId: value.id,
          businessKey: `${value.id === 'notice' ? 'notices' : value.id === 'exam' ? 'exams' : 'assignments'}:${value.id}`,
        } }],
      })),
    ])
    const before = structuredClone(saved)
    const projected = projectWorkspace(saved).tasks
    const list = tasksForList(projected, '2026-11-28T08:00:00+08:00')
    expect(list.map(value => value.id).sort()).toEqual(['day', 'due', 'manual', 'notice', 'start'])
    expect(taskGroups(list, '2026-11-28T08:00:00+08:00').today.map(value => value.id).sort()).toEqual(['day', 'due', 'start'])
    const timeline = taskTimeline(list)
    expect(timeline.scheduled.map(item => item.task.id).sort()).toEqual(['day', 'due', 'start'])
    expect(timeline.unscheduled.map(value => value.id).sort()).toEqual(['manual', 'notice'])
    expect(taskCalendarEvents(projected).map(event => event.extendedProps.entityId).sort()).toEqual(['day', 'due', 'start'])
    expect(saved).toEqual(before)
    expect(saved.entities.filter(value => value.kind === 'task')).toHaveLength(7)
  })
})
