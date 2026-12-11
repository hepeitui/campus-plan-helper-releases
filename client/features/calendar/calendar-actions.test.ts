// 验证日历选区生成任务边界及单次课程取消后的工作区投影。
// 以合成实体应用命令，检查修订号、调课替换与补课删除互不误伤。
import { describe, expect, it } from 'vitest'
import type { Entity, Workspace } from '../../shared/domain/contracts'
import type { CoursePattern, Semester } from '../../shared/domain/academic'
import { projectWorkspace } from '../../shared/domain/workspace'
import { calendarTaskRange, cancelCourseOccurrence, type CalendarMutation } from './calendar-actions'
import { taskCalendarEvents } from '../tasks/task-calendar'

const semester: Semester = { id: 'semester', name: '学期', timezone: 'Asia/Shanghai', week1Monday: '2026-09-07', weekCount: 16, sections: [{ section: 1, start: '08:00', end: '09:00' }] }
const course: CoursePattern = { id: 'course', sourceId: 'file', semesterId: semester.id, source: 'file', externalId: null, title: '课程', teacher: null, location: null, weekday: 1, startSection: 1, endSection: 1, weeks: [1, 2, 3] }
// 构造带固定修订号的测试实体，空载荷表示已删除。
function entity(id: string, kind: Entity['kind'], payload: Record<string, unknown> | null): Entity {
 return { id, kind, revision: 7, versions: [{ versionId: 'A:7', clock: { A: 7 }, deleted: payload === null, payload }] }
}
// 构造含同一学期两门课的测试工作区，用于检查取消是否影响其他课程。
function fixture(): Workspace {
 return { workspaceId: 'workspace', workspaceRevision: 7, deviceId: 'A', settings: { xxtEnabled: false }, entities: [entity(semester.id, 'semester', { ...semester }), entity(course.id, 'course', { ...course }), entity('other', 'course', { ...course, id: 'other' })] }
}
// 在测试工作区应用命令，仅替换命令指向的实体。
function apply(workspace: Workspace, action: CalendarMutation) {
 const command = action.command
 return { ...workspace, entities: [...workspace.entities.filter(item => item.id !== command.id), entity(command.id, command.kind, command.deleted ? null : command.payload)] }
}
describe('optional calendar task boundaries', () => {
 it('projects unified date-only, start-only and due-only tasks without manufacturing an instant', () => {
  const workspace = fixture()
  const tasks = [
   { id: 'date', title: '全天', status: 'todo', date: '2026-09-07', start: null, due: null },
   { id: 'start', title: '开始', status: 'todo', start: '2026-09-07T09:00:00+08:00' },
   { id: 'due', title: '截止', status: 'todo', due: '2026-09-07T10:00:00+08:00' },
  ]
  workspace.entities.push(...tasks.map(task => entity(task.id, 'task', task)))
  const projected = projectWorkspace(workspace)
  expect(projected.tasks).toEqual([...tasks].sort((a, b) => a.id.localeCompare(b.id)))
  const entries = taskCalendarEvents(projected.tasks)
  expect(entries.find(item => item.id === 'task/date')).toMatchObject({ start: '2026-09-07', allDay: true })
  expect(entries.find(item => item.id === 'task/start')).toMatchObject({ start: tasks[1]!.start, allDay: false })
  expect(entries.find(item => item.id === 'task/due')).toMatchObject({ start: tasks[2]!.due, allDay: false })
  expect(entries.every(item => item.end === undefined)).toBe(true)
 })
 it('seeds selections without fabricating missing boundaries', () => {
  expect(calendarTaskRange('2026-09-07', '2026-09-10', true)).toEqual({ date: '2026-09-07', start: null, due: null })
  expect(calendarTaskRange('2026-09-07T01:00:00Z', '2026-09-07T02:00:00Z')).toEqual({ date: '2026-09-07', start: '2026-09-07T09:00:00.000+08:00', due: '2026-09-07T10:00:00.000+08:00' })
  expect(calendarTaskRange('2026-09-07T01:00:00Z').due).toBeNull()
 })
})
describe('calendar occurrence cancellation through workspace projection', () => {
 it('replaces the exact moved exception with cancellation without restoring the original or touching other classes', () => {
  const workspace = fixture()
  const payload = { courseId: course.id, originalDate: '2026-09-07', kind: 'move', date: '2026-09-09', start: '10:00', end: '11:00', notes: '保留备注' }
  const moved = entity('move-id', 'course_exception', payload)
  workspace.entities.push(moved)
  const before = projectWorkspace(workspace)
  const occurrence = before.occurrences.find(item => item.exceptionId === moved.id)!
  const action = cancelCourseOccurrence(occurrence, { entity: moved, payload }, 'unused')
  expect(action.revision).toBe(7)
  expect(action.command.id).toBe(moved.id)
  const after = projectWorkspace(apply(workspace, action))
  expect(after.invalid).toEqual([])
  expect(after.occurrences).toEqual(before.occurrences.filter(item => item.id !== occurrence.id))
  expect(after.occurrences.filter(item => item.courseId === course.id).map(item => item.date)).toEqual(['2026-09-14', '2026-09-21'])
 })
 it('tombstones only the selected extra exception even when multiple extras share the original and destination dates', () => {
  const workspace = fixture()
  const payload = { courseId: course.id, originalDate: '2026-09-07', kind: 'extra', date: '2026-09-07', start: '10:00', end: '11:00' }
  const extra = entity('extra-one', 'course_exception', payload)
  workspace.entities.push(extra, entity('extra-two', 'course_exception', { ...payload, start: '12:00', end: '13:00' }))
  const before = projectWorkspace(workspace)
  const occurrence = before.occurrences.find(item => item.exceptionId === extra.id)!
  const action = cancelCourseOccurrence(occurrence, { entity: extra, payload }, 'unused')
  expect(action.command.deleted).toBe(true)
  expect(action.revision).toBe(7)
  const after = projectWorkspace(apply(workspace, action))
  expect(after.invalid).toEqual([])
  expect(after.occurrences).toEqual(before.occurrences.filter(item => item.id !== occurrence.id))
  expect(after.occurrences.some(item => item.exceptionId === 'extra-two')).toBe(true)
  expect(after.occurrences.filter(item => item.courseId === course.id && item.originalDate === '2026-09-07')).toHaveLength(2)
 })
})
