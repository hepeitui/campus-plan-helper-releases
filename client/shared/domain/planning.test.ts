/*
 * 验证纪念日保持纯日期且不进入待办，任务以截止点展示而日程保留独立区间。
 * 从领域命令经工作区投影检查实际日历输出，并切换设备时区验证日期不漂移；
 * 同时拒绝无效日期与零长度日程，完成任务不再产生待办边界。
 */
import { expect, it } from 'vitest'
import { Settings } from 'luxon'
import { ObservanceItem, ScheduleItem, TaskItem } from './planning'
import { projectWorkspace } from './workspace'
import { observanceCalendarEvents } from '../../features/calendar/observance-calendar'

it('keeps date-only observances out of todos and projects them without clock times', () => {
  const item = new ObservanceItem({ id: 'anniversary', title: '纪念日', date: '2028-02-29' })
  const command = item.saveCommand()
  expect(command.payload).toStrictEqual({ title: '纪念日', date: '2028-02-29' })
  const projected = projectWorkspace({ workspaceId: 'workspace', workspaceRevision: 1, deviceId: 'device', settings: { cloudEnabled: false, xxtEnabled: false }, entities: [{ id: command.id, kind: command.kind, revision: 1, versions: [{ versionId: 'v1', clock: { device: 1 }, deleted: false, payload: command.payload }] }] })
  expect(projected.tasks).toEqual([])
  expect(projected.schedules).toEqual([])
  expect(projected.observances).toEqual([item.data])
  const range = { start: '2028-02-29', end: '2028-03-01' }
  expect(observanceCalendarEvents(projected.observances, { range })).toEqual([expect.objectContaining({ title: '纪念日', start: '2028-02-29', allDay: true })])
  expect(observanceCalendarEvents(projected.observances, { range, boundariesOnly: true })).toEqual([])
  expect(item.visibleIn({ start: '2028-02-28', end: '2028-02-29' })).toBe(false)
  expect(item.deleteCommand()).toEqual({ id: item.id, kind: 'observance', deleted: true, payload: null })
  for (const date of ['2026-02-29', '2028-02-29T00:00:00Z']) {
    expect(() => new ObservanceItem({ ...item.data, date }).saveCommand()).toThrow()
  }
})
it('preserves due-first task points and independent task completion semantics', () => {
  const task = new TaskItem({ id: 'task', title: 'Task', status: 'todo', start: '2026-12-01T12:00:00+08:00', due: '2026-12-01T14:00:00+08:00', date: '2026-12-02' })
  expect(task.calendarBoundaries()).toEqual([{ boundary: 'due', time: task.data.due }])
  expect(task.calendarBoundaries(true)).toEqual([{ boundary: 'start', time: task.data.start }, { boundary: 'due', time: task.data.due }])
  expect(new TaskItem({ ...task.data, status: 'done' }).calendarBoundaries()).toEqual([])
  const schedule = new ScheduleItem({ id: 'schedule', title: 'Schedule', start: task.data.start!, end: task.data.due! })
  expect(schedule.interval()).toEqual({ start: Date.parse(task.data.start!), end: Date.parse(task.data.due!) })
  expect(new ScheduleItem({ ...schedule.data, end: schedule.data.start }).interval()).toBeUndefined()
  expect(schedule.saveCommand().payload).not.toHaveProperty('status')
})
it('keeps calendar dates independent of the device time zone', () => {
  const previousZone = Settings.defaultZone
  try {
    Settings.defaultZone = 'Pacific/Apia'
    const date = '2011-12-30'
    const observance = new ObservanceItem({ id: 'anniversary', title: '纪念日', date })
    expect(observance.saveCommand().payload).toStrictEqual({ title: '纪念日', date })
    expect(observance.visibleIn({ start: date, end: '2011-12-31' })).toBe(true)
    expect(new TaskItem({ id: 'task', title: '任务', status: 'todo', date }).calendarBoundaries())
      .toEqual([{ boundary: 'date', time: date }])
  } finally {
    Settings.defaultZone = previousZone
  }
})
