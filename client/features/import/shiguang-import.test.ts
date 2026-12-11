// 验证适配器候选归一后经真实导入预览保留自定义时间、课程节次和稳定身份。
// 覆盖组合课表补时、实际日期边界、首周周一校对与缺时恢复，不修改输入候选。
import { describe, expect, it } from 'vitest'
import { prepareShiguangImport } from './shiguang-import'
import { buildImportPreview } from './import-preview'
import { expandCourse, type CoursePattern, type Semester } from '../../shared/domain/academic'
import type { Workspace } from '../../shared/domain/contracts'
import { useI18n } from '../../i18n'

const semester: Semester = { id: '10000000-0000-4000-8000-000000000001', name: '秋季', timezone: 'Asia/Shanghai', week1Monday: '2026-09-07', weekCount: 20, sections: [{ section: 1, start: '08:00', end: '08:45' }] }
const workspace: Workspace = { workspaceId: '10000000-0000-4000-8000-000000000002', deviceId: '10000000-0000-4000-8000-000000000003', workspaceRevision: 0, entities: [], settings: { xxtEnabled: false } }
const course = { name: '数学', teacher: '张老师', position: '201', day: 1, startSection: 1, endSection: 2, weeks: [1, 2, 3] }
const timeSlots = [{ number: 1, startTime: '09:00', endTime: '09:45' }, { number: 2, startTime: '10:00', endTime: '10:45' }]
const config = { semesterStartDate: '2026-09-09', semesterTotalWeeks: 3 }
// 先归一适配器候选再生成真实导入预览，返回两个阶段的结果供比对。
async function preview(payload: unknown, state = workspace) {
  const prepared = prepareShiguangImport(payload, semester)
  return { prepared, result: await buildImportPreview(prepared.table, {}, prepared.semester, state, { sourceKey: '拾光' }) }
}

describe('Shiguang normalization through import preview', () => {
  it('preserves custom clock time and existing course sections without mutating input', async () => {
    const old: CoursePattern = { id: 'old', sourceId: 'old-source', semesterId: semester.id, source: 'file', externalId: null, title: '数学', teacher: '张老师', location: '201', weekday: 1, startSection: 1, endSection: 1, weeks: [1] }
    const state: Workspace = { ...workspace, entities: [{ id: old.id, kind: 'course', revision: 1, versions: [{ versionId: 'old-v1', clock: { [workspace.deviceId]: 1 }, payload: { ...old }, deleted: false }] }] }
    const { prepared, result } = await preview({ timeSlots, courses: [{ ...course, isCustomTime: true, customStartTime: '08:00', customEndTime: '08:45' }] }, state)
    expect(result.errors).toEqual([])
    expect(result.rows[0]!.entityId).not.toBe('old')
    expect(result.rows[0]!.action).toBe('add')
    expect(prepared.table.rowMetadata?.[0]).toMatchObject({ details: '张老师\n201', time: { start: '08:00', end: '08:45' } })
    expect(result.rows[0]!.payload.importDetails).toBe('张老师\n201')
    expect(expandCourse(result.rows[0]!.payload as CoursePattern, prepared.semester)[0]).toMatchObject({ start: '2026-09-07T08:00:00+08:00', end: '2026-09-07T08:45:00+08:00' })
    expect(prepared.semester.sections).toEqual(semester.sections)
    expect(semester.sections).toEqual([{ section: 1, start: '08:00', end: '08:45' }])
  })

  it('fills missing combo slots from base and applies inclusive actual-date boundaries', async () => {
    const { prepared, result } = await preview({ config, timeSlots, courses: [course], comboSchedule: { publicSchedules: [{ startDate: '2026-09-14', endDate: '2026-09-14', timeSlots: [{ number: 1, startTime: '08:30', endTime: '09:15' }] }] } })
    expect(prepared.semester.week1Monday).toBe('2026-09-07')
    expect(prepared.semester.weekCount).toBe(3)
    expect(result.errors).toEqual([])
    const occurrences = result.rows.flatMap(row => expandCourse(row.payload as CoursePattern, prepared.semester)).sort((a, b) => a.date.localeCompare(b.date))
    expect(occurrences.map(item => [item.date, item.start.slice(11, 16), item.end.slice(11, 16)])).toEqual([['2026-09-07', '09:00', '10:45'], ['2026-09-14', '08:30', '10:45'], ['2026-09-21', '09:00', '10:45']])
    expect(new Set(result.rows.map(row => row.payload.externalId)).size).toBe(2)
    expect(prepared.semester.sections[0]).toEqual(semester.sections[0])
  })

  it('imports custom-only data without a base timetable and never assumes manual slots were confirmed', async () => {
    const custom = await preview({ courses: [{ ...course, isCustomTime: true, customStartTime: '13:05', customEndTime: '14:35' }] })
    expect(custom.result.errors).toEqual([])
    expect(custom.result.rows).toHaveLength(1)
    expect(expandCourse(custom.result.rows[0]!.payload as CoursePattern, custom.prepared.semester)[0]!.start).toBe('2026-09-07T13:05:00+08:00')
    const unconfirmed = await preview({ courses: [{ ...course, endSection: 1 }] })
    expect(unconfirmed.result.draft).toBeNull()
    expect(unconfirmed.prepared.table.errors[0]!.message).toContain('缺少第 1 节时间')
    expect(unconfirmed.prepared.table.errors[0]!.context).toBe('数学')
    const confirmed = await preview({ courses: [{ ...course, endSection: 1 }], timeSlots: semester.sections.map(item => ({ number: item.section, startTime: item.start, endTime: item.end })) })
    expect(confirmed.result.errors).toEqual([])
    expect(expandCourse(confirmed.result.rows[0]!.payload as CoursePattern, confirmed.prepared.semester)[0]!.start).toBe('2026-09-07T08:00:00+08:00')
  })

  it('keeps missing-time recovery grouped when translated wording has no Chinese recognition terms', () => {
    const composer = useI18n()
    const original = structuredClone(composer.getLocaleMessage('zh-CN'))
    composer.mergeLocaleMessage('zh-CN', { import: { shiguang: { 'missing-time': 'Week {week}: slot {section} unavailable', 'missing-school-times': 'Complete timetable: {details}' } } })
    try {
      const prepared = prepareShiguangImport({ courses: [course, { ...course, name: '物理' }] }, semester)
      expect(prepared.table.errors).toEqual([expect.objectContaining({
        field: 'sections',
        context: '数学、物理',
        message: expect.stringContaining('Complete timetable:'),
      })])
      expect(prepared.table.errors[0]!.message).toContain('Week 1: slot 1 unavailable')
      expect(prepared.table.errors[0]!.message).toContain('物理')
      expect(prepared.table.rows).toEqual([])
    } finally {
      composer.setLocaleMessage('zh-CN', original)
    }
  })

  it('requires an explicit Monday for non-Monday source dates and respects manual dates', () => {
    const payload = { config, timeSlots, courses: [course] }
    expect(prepareShiguangImport(payload, { ...semester, week1Monday: '' }).table.errors[0]!.message).toContain('第一教学周周一')
    const monday = prepareShiguangImport({ ...payload, config: { ...config, semesterStartDate: '2026-09-07' } }, { ...semester, week1Monday: '' })
    expect(monday.table.errors).toEqual([])
    expect(monday.semester.week1Monday).toBe('2026-09-07')
    const manual = prepareShiguangImport(payload, { ...semester, week1Monday: '2026-08-31' })
    expect(manual.table.errors).toEqual([])
    expect(manual.semester.week1Monday).toBe('2026-08-31')
  })

  it('is repeatable after saving and independent of input ordering', async () => {
    const payload = { timeSlots, courses: [course, { ...course, name: '英语', day: 2 }] }
    const first = await preview(payload)
    const reversed = prepareShiguangImport({ ...payload, courses: [...payload.courses].reverse(), timeSlots: [...timeSlots].reverse() }, semester)
    expect(reversed).toEqual(first.prepared)
    const state: Workspace = { ...workspace, entities: first.result.draft!.commands.map(command => ({ id: command.id, kind: command.kind, revision: 1, versions: [{ versionId: `${command.id}:v1`, clock: { [workspace.deviceId]: 1 }, payload: command.payload, deleted: command.deleted }] })) }
    const second = await preview(payload, state)
    expect(second.result.errors).toEqual([])
    expect(second.result.rows.map(row => row.action)).toEqual(['unchanged', 'unchanged'])
  })

  it.each([
    null,
    { timeSlots, courses: [{ ...course, weeks: [] }] },
    { timeSlots, courses: [{ ...course, weeks: [0] }] },
    { timeSlots, courses: [{ ...course, weeks: ['1'] }] },
    { timeSlots, courses: [{ ...course, day: 8 }] },
    { timeSlots: [], courses: [course] },
    { timeSlots, courses: [{ ...course, isCustomTime: true, customStartTime: '9:00', customEndTime: '10:00' }] },
    { timeSlots, courses: [{ ...course, isCustomTime: true, customStartTime: '10:00', customEndTime: '09:00' }] },
    { config: { semesterStartDate: '2026-02-30' }, timeSlots, courses: [course] },
    { config: { semesterTotalWeeks: 61 }, timeSlots, courses: [course] },
    { timeSlots: [...timeSlots, timeSlots[0]], courses: [course] },
    { timeSlots, courses: [course], comboSchedule: { publicSchedules: [{ startDate: '2026-09-14', endDate: '2026-09-01', timeSlots: [] }] } },
  ])('reports invalid data and blocks all saving: %j', async payload => {
    const { prepared, result } = await preview(payload)
    expect(prepared.table.errors.length).toBeGreaterThan(0)
    expect(result.draft).toBeNull()
  })

  it('reports the section limit instead of dropping courses silently', () => {
    const full = { ...semester, sections: Array.from({ length: 100 }, (_, i) => ({ section: i + 1, start: '08:00', end: '08:45' })) }
    const result = prepareShiguangImport({ timeSlots, courses: [course] }, full)
    expect(result.table.errors.some(error => error.message.includes('100'))).toBe(true)
    expect(result.semester.sections).toHaveLength(100)
  })
})
