// SPDX-License-Identifier: AGPL-3.0-or-later
import { addDays, dateDay, validateSemester, type Semester } from '../../shared/domain/academic'
import type { ImportTable } from './index'

const headers = ['课程名称', '星期', '开始节次', '结束节次', '教学周', '教师', '地点', '稳定排课 ID']
type JsonObject = Record<string, unknown>
type Slot = { number: number; startTime: string; endTime: string }
const object = (value: unknown): value is JsonObject => !!value && typeof value === 'object' && !Array.isArray(value)
function integer(value: unknown, min: number, max: number): number {
  if (typeof value !== 'number' || !Number.isInteger(value) || value < min || value > max) throw new Error(`须为 ${min}–${max} 的整数`)
  return value
}
function time(value: unknown): string {
  if (typeof value !== 'string' || !/^([01]\d|2[0-3]):[0-5]\d$/.test(value)) throw new Error('时间须为 HH:mm，不会猜测缺失时间')
  return value
}
function date(value: unknown): string {
  if (typeof value !== 'string') throw new Error('日期须为 YYYY-MM-DD')
  dateDay(value)
  return value
}
function slots(value: unknown): Slot[] {
  if (!Array.isArray(value)) throw new Error('timeSlots 须为数组')
  const seen = new Set<number>()
  return value.map(item => {
    if (!object(item)) throw new Error('节次须为对象')
    const number = integer(item.number, 1, 100), startTime = time(item.startTime), endTime = time(item.endTime)
    if (seen.has(number) || startTime >= endTime) throw new Error('节次重复或时间范围无效')
    seen.add(number)
    return { number, startTime, endTime }
  })
}
function optionalText(value: unknown): string {
  if (value === undefined || value === null) return ''
  if (typeof value !== 'string') throw new Error('文字字段须为字符串')
  return value.trim()
}

/** Pure preparation: callers preview table with the returned semester before saving either. */
export function prepareShiguangImport(payload: unknown, semester: Semester): { table: ImportTable; semester: Semester } {
  const table: ImportTable = { headers: [...headers], rows: [], rowMetadata: [], errors: [], recognizedGrid: true, detectedType: '拾光课表' }
  const settings: Semester = { ...semester, sections: semester.sections.map(section => ({ ...section })) }
  const fail = (row: number, field: string, error: unknown) => table.errors.push({ row, field, message: error instanceof Error ? error.message : '拾光数据无效' })
  if (!object(payload)) { fail(1, 'payload', new Error('拾光数据须为完整对象')); return { table, semester: settings } }
  let base: Slot[] = []
  const overrides: Array<{ start: string; end: string; slots: Slot[] }> = []
  try {
    if (payload.config !== undefined) {
      if (!object(payload.config)) throw new Error('config 须为对象')
      if (payload.config.semesterStartDate !== undefined) {
        const start = date(payload.config.semesterStartDate)
        if (!settings.week1Monday) {
          if (((dateDay(start) + 3) % 7 + 7) % 7 !== 0) throw new Error('拾光开学日不是周一，请明确填写第一教学周周一；不会自动猜测周次锚点')
          settings.week1Monday = start
        }
      }
      if (payload.config.semesterTotalWeeks !== undefined) settings.weekCount = integer(payload.config.semesterTotalWeeks, 1, 60)
    }
    if (settings.sections.length) validateSemester(settings)
    else {
      integer(settings.weekCount, 1, 60)
      if (!settings.name.trim() || settings.timezone !== 'Asia/Shanghai' || ((dateDay(settings.week1Monday) + 3) % 7 + 7) % 7 !== 0) throw new Error('请填写第一教学周周一及课表名称')
    }
  } catch (error) { fail(1, 'config', error) }
  try { base = payload.timeSlots === undefined ? [] : slots(payload.timeSlots) } catch (error) { fail(1, 'timeSlots', error) }
  try {
    if (payload.comboSchedule !== undefined && payload.comboSchedule !== null) {
      if (!object(payload.comboSchedule) || !Array.isArray(payload.comboSchedule.publicSchedules)) throw new Error('comboSchedule.publicSchedules 须为数组')
      for (const item of payload.comboSchedule.publicSchedules) {
        if (!object(item)) throw new Error('组合时间表须为对象')
        const start = date(item.startDate), end = date(item.endDate)
        if (start > end) throw new Error('组合时间表开始日期晚于结束日期')
        if (overrides.some(other => start <= other.end && end >= other.start)) throw new Error('组合时间表日期重叠，无法确定实际时间')
        overrides.push({ start, end, slots: slots(item.timeSlots) })
      }
    }
  } catch (error) { fail(1, 'comboSchedule', error) }
  if (!Array.isArray(payload.courses)) { fail(1, 'courses', new Error('courses 须为数组')); return { table, semester: settings } }
  if (table.errors.length) return { table, semester: settings }
  const groups: Array<{ title: string; day: number; teacher: string; location: string; start: string; end: string; weeks: number[]; identity: string }> = []
  payload.courses.forEach((course, index) => {
    try {
      if (!object(course)) throw new Error('课程须为对象')
      const title = optionalText(course.name), teacher = optionalText(course.teacher), location = optionalText(course.position)
      if (!title) throw new Error('课程名称不能为空')
      const day = integer(course.day, 1, 7)
      if (!Array.isArray(course.weeks) || !course.weeks.length) throw new Error('课程周次须为非空数组')
      const weeks = [...new Set(course.weeks.map(week => integer(week, 1, settings.weekCount)))].sort((a, b) => a - b)
      if (course.isCustomTime !== undefined && typeof course.isCustomTime !== 'boolean') throw new Error('isCustomTime 须为布尔值')
      const custom = course.isCustomTime === true
      const first = custom ? 0 : integer(course.startSection, 1, 100), last = custom ? 0 : integer(course.endSection, first, 100)
      const identity = JSON.stringify([title, teacher, location, day, custom ? ['custom', time(course.customStartTime), time(course.customEndTime)] : ['sections', first, last]])
      const byTime = new Map<string, typeof groups[number]>()
      for (const week of weeks) {
        const actualDate = addDays(settings.week1Monday, (week - 1) * 7 + day - 1)
        const override = overrides.find(item => actualDate >= item.start && actualDate <= item.end)
        const available = new Map(base.map(slot => [slot.number, slot]))
        for (const slot of override?.slots ?? []) available.set(slot.number, slot)
        let start: string, end: string
        if (custom) { start = time(course.customStartTime); end = time(course.customEndTime) }
        else {
          for (let number = first; number <= last; number++) if (!available.has(number)) throw new Error(`第 ${week} 周缺少第 ${number} 节时间，不会猜测`)
          start = available.get(first)!.startTime; end = available.get(last)!.endTime
          for (let number = first + 1; number <= last; number++) if (available.get(number)!.startTime < available.get(number - 1)!.endTime) throw new Error('课程节次时间倒序或重叠')
        }
        if (start >= end) throw new Error('课程结束时间须晚于开始时间')
        const key = `${start}/${end}`
        let group = byTime.get(key)
        if (!group) { group = { title, teacher, location, day, start, end, weeks: [], identity }; byTime.set(key, group) }
        group.weeks.push(week)
      }
      groups.push(...byTime.values())
    } catch (error) {
      fail(index + 2, 'course', error)
      if (object(course) && typeof course.name === 'string') table.errors[table.errors.length - 1]!.context = course.name
    }
  })
  const missingTime = table.errors.filter(error => /缺少第 \d+ 节时间/.test(error.message))
  if (missingTime.length) {
    table.errors = table.errors.filter(error => !missingTime.includes(error))
    table.errors.push({ row: missingTime[0]!.row, field: 'sections', context: [...new Set(missingTime.map(error => error.context).filter(Boolean))].join('、'), message: `缺少真实学校作息：${[...new Set(missingTime.map(error => `${error.context ?? '课程'}：${error.message}`))].join('；')}。请补全来源 timeSlots 后重新导入，不会猜测时长。` })
  }
  // Sorting before allocating makes both section numbers and identities independent of input order.
  groups.sort((a, b) => JSON.stringify([a.start, a.end, a.identity]).localeCompare(JSON.stringify([b.start, b.end, b.identity])))
  const seen = new Set<string>()
  for (const group of groups) {
    const externalId = `shiguang:${JSON.stringify([group.identity, group.start, group.end])}`
    if (seen.has(externalId)) { fail(1, 'identity', new Error('存在相同排课，请先合并重复课程')); continue }
    seen.add(externalId)
    let section = settings.sections.find(item => item.start === group.start && item.end === group.end)
    if (!section) {
      const number = Array.from({ length: 100 }, (_, i) => i + 1).find(number => !settings.sections.some(item => item.section === number))
      if (number === undefined) { fail(1, 'sections', new Error('真实时间需要超过 100 个节次，无法导入；未截断课程')); continue }
      section = { section: number, start: group.start, end: group.end }
      settings.sections.push(section)
    }
    table.rows.push([group.title, String(group.day), String(section.section), String(section.section), group.weeks.join(','), group.teacher, group.location, externalId])
    table.rowMetadata!.push({ label: `${group.title} · 星期${group.day}`, details: [group.teacher, group.location].filter(Boolean).join('\n'), time: { start: group.start, end: group.end } })
  }
  settings.sections.sort((a, b) => a.section - b.section)
  try { validateSemester(settings) } catch (error) { fail(1, 'settings', error) }
  return { table, semester: settings }
}
