// 验证重复任务按原始日期锚点展开，并在日历、列表和今日视图共享边界语义。
// 覆盖月末不漂移、长跨度跳转、跨日起止与单次完成历史，不无限展开历史待办。
import { describe, expect, it } from 'vitest'
import type { Task } from '../../shared/domain/workspace'
import { taskGroups, taskTimeline } from '../../shared/domain/workspace'
import { expandTaskOccurrences, tasksForList, taskStatusPayload } from './task-recurrence'
import { taskCalendarEvents } from './task-calendar'

const base: Task = { id: 'schedule', title: '任务', status: 'todo' }
const range = { start: '2026-01-01', end: '2026-04-01' }

describe('recurring task consumer boundaries', () => {
  it.each([
    ['day', ['2026-01-01', '2026-01-03', '2026-01-05']],
    ['week', ['2026-01-01', '2026-01-15', '2026-01-29']],
    ['month', ['2026-01-01', '2026-03-01']],
  ] as const)('expands every two %s with inclusive until', (unit, dates) => {
    const tasks = expandTaskOccurrences([{ ...base, date: '2026-01-01', recurrence: { unit, interval: 2, until: unit === 'day' ? '2026-01-05' : unit === 'week' ? '2026-01-29' : '2026-03-01' } }], range)
    expect(tasks.map(task => task.date)).toEqual(dates)
    expect(tasks.every(task => task.start == null && task.due == null)).toBe(true)
  })

  it('keeps the original month-end anchor and leaps directly across decades', () => {
    const task: Task = { ...base, date: '1986-01-31', recurrence: { unit: 'month', interval: 1 } }
    expect(expandTaskOccurrences([task], range).map(item => item.date)).toEqual(['2026-01-31', '2026-02-28', '2026-03-31'])
  })

  it('preserves cross-day saved boundaries but displays only the deadline', () => {
    const task: Task = { ...base, start: '2026-01-01T23:00:00+08:00', due: '2026-01-02T01:30:00+08:00', recurrence: { unit: 'day', interval: 2 } }
    const [item] = expandTaskOccurrences([task], { start: '2026-01-04', end: '2026-01-05' })
    expect(item?.start).toBe('2026-01-03T23:00:00.000+08:00')
    expect(item?.due).toBe('2026-01-04T01:30:00.000+08:00')
  })

  it('looks back a long start-to-due offset in calendar, list and today without changing the first key', () => {
    const task: Task = { ...base, start: '2026-11-01T09:00:00+08:00', due: '2026-12-01T09:00:00+08:00', recurrence: { unit: 'day', interval: 1 } }
    const visible = { start: '2026-12-01', end: '2026-12-02' }
    const instances = expandTaskOccurrences([task], visible)
    expect(instances).toHaveLength(1)
    expect(instances[0]).toMatchObject({ occurrenceKey: task.start, due: '2026-12-01T09:00:00.000+08:00' })
    const list = tasksForList([task], '2026-12-01T08:00:00+08:00')
    expect(list).toHaveLength(1)
    expect(list[0]?.occurrenceKey).toBe(task.start)
    expect(taskGroups(list, '2026-12-01T08:00:00+08:00').today).toEqual(list)
    expect(taskTimeline(list).scheduled[0]?.kind).toBe('milestone')
    const events = taskCalendarEvents([task], { range: visible })
    expect(events).toHaveLength(1)
    expect(events[0]?.start).toBe('2026-12-01T09:00:00.000+08:00')
    expect(events[0]).not.toHaveProperty('end')
  })

  it('includes a midnight deadline at the lower edge and retains deadlines after the anchor until date', () => {
    const task: Task = { ...base, start: '2026-11-30T23:00:00+08:00', due: '2026-12-01T00:00:00+08:00', recurrence: { unit: 'day', interval: 1, until: '2026-12-01' } }
    const first = expandTaskOccurrences([task], { start: '2026-12-01', end: '2026-12-02' })
    expect(first.map(item => item.occurrenceKey)).toEqual([task.start])
    expect(expandTaskOccurrences([task], { start: '2026-12-02', end: '2026-12-03' }).map(item => item.due)).toEqual(['2026-12-02T00:00:00.000+08:00'])
    expect(expandTaskOccurrences([task], { start: '2026-12-03', end: '2026-12-04' })).toEqual([])
  })

  it('preserves single-sided starts and deadlines in boundary mode', () => {
    const tasks: Task[] = [
      { ...base, id: 'due', due: '2026-01-01T10:00:00+08:00', recurrence: { unit: 'week', interval: 2 } },
      { ...base, id: 'start', start: '2026-01-01T10:00:00+08:00', recurrence: { unit: 'week', interval: 2 } },
      { ...base, id: 'date', date: '2026-01-01', recurrence: { unit: 'week', interval: 2 } },
    ]
    const events = taskCalendarEvents(tasks, { range: { start: '2026-01-15', end: '2026-01-16' }, boundariesOnly: true })
    expect(events.map(event=>[event.extendedProps.entityId,event.extendedProps.boundary,event.start])).toEqual([
      ['due','due','2026-01-15T10:00:00.000+08:00'],['start','start','2026-01-15T10:00:00.000+08:00'],
    ])
    expect(events.every(event=>!('end' in event))).toBe(true)
    const instances = expandTaskOccurrences(tasks, { start: '2026-01-15', end: '2026-01-16' })
    expect(instances.find(task => task.entityId === 'due')?.start).toBeUndefined()
    expect(instances.find(task => task.entityId === 'start')?.due).toBeUndefined()
  })

  it('renders recurring starts even when their deadlines fall outside the visible range', () => {
    const task: Task = { ...base, start: '2026-01-01T23:00:00+08:00', due: '2026-01-02T01:00:00+08:00', recurrence: { unit: 'day', interval: 2, until: '2026-01-03' } }
    const first = taskCalendarEvents([task], { range: { start: '2026-01-03', end: '2026-01-04' }, boundariesOnly: true })
    expect(first.map(event => [event.extendedProps.boundary, event.start])).toEqual([['start', '2026-01-03T23:00:00.000+08:00']])
    const second = taskCalendarEvents([task], { range: { start: '2026-01-04', end: '2026-01-05' }, boundariesOnly: true })
    expect(second.map(event => [event.extendedProps.boundary, event.start])).toEqual([['due', '2026-01-04T01:00:00.000+08:00']])
    expect(first[0].extendedProps.occurrenceKey).toBe(second[0].extendedProps.occurrenceKey)
  })

  it('completes only the selected instance and retains explicit history without historical todo flooding', () => {
    const task: Task = { ...base, date: '2026-01-01', recurrence: { unit: 'day', interval: 2 } }
    const payload = taskStatusPayload({ ...task, location: '图书馆' }, 'done', '2026-01-03')
    const changed = { ...task, ...payload } as Task
    expect(changed.status).toBe('todo')
    expect(changed.location).toBe('图书馆')
    expect(tasksForList([changed], '2026-01-03T12:00:00+08:00').map(item => [item.date, item.status])).toEqual([['2026-01-03', 'done'], ['2026-01-05', 'todo']])
    expect(expandTaskOccurrences([changed], { start: '2026-01-05', end: '2026-01-06' })[0]?.status).toBe('todo')
    expect(() => taskStatusPayload(payload, 'done')).toThrow()
    const revised = { ...changed, recurrence: { unit: 'week' as const, interval: 1 } }
    expect(tasksForList([revised], '2026-01-08T12:00:00+08:00').some(item => item.date === '2026-01-03')).toBe(false)
  })

  it('keeps ordinary tasks and date-only identities without classifying source metadata', () => {
    const tasks: Task[] = [
      { ...base, date: '2026-01-03', sourceId: 'manual', legacyEventType: 'exam' },
      { ...base, id: 'xxt', date: '2026-01-03', sourceId: 'xxt', legacyEventType: 'personal' },
      { ...base, id: 'unscheduled', status: 'in_progress' },
    ]
    const list = tasksForList(tasks, '2026-01-03T12:00:00+08:00')
    expect(taskGroups(list, '2026-01-03T12:00:00+08:00').today.map(task => task.entityId)).toEqual(['schedule', 'xxt'])
    expect(taskGroups(list, '2026-01-04T12:00:00+08:00').overdue).toHaveLength(2)
    expect(taskTimeline(list).scheduled[0]).toMatchObject({ kind: 'date', start: '2026-01-03', end: null, task: { entityId: 'schedule' } })
    expect(taskTimeline(list).unscheduled[0]?.entityId).toBe('unscheduled')
    expect(taskStatusPayload({ ...tasks[2], notes: '保留' }, 'done')).toMatchObject({ status: 'done', notes: '保留' })
  })
})
