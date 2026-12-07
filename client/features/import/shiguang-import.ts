// SPDX-License-Identifier: AGPL-3.0-or-later
// 将适配器内存候选中的课程、基础作息和组合时间表归一为导入表与学期。
// 保留真实自定义时间并校验日期及节次，缺时或非周一起点要求本人校对而不猜测。
import { addDays, dateDay, validateSemester, type Semester } from '../../shared/domain/academic'
import type { ImportTable } from './table-model'
import { t } from '../../i18n'

const headers = ['课程名称', '星期', '开始节次', '结束节次', '教学周', '教师', '地点', '稳定排课 ID']
type JsonObject = Record<string, unknown>
type Slot = { number: number; startTime: string; endTime: string }
const object = (value: unknown): value is JsonObject => !!value && typeof value === 'object' && !Array.isArray(value)
function integer(value: unknown, min: number, max: number): number {
  if (typeof value !== 'number' || !Number.isInteger(value) || value < min || value > max) throw new Error(t('import.shiguang.integer-range', { min, max }))
  return value
}
function time(value: unknown): string {
  if (typeof value !== 'string' || !/^([01]\d|2[0-3]):[0-5]\d$/.test(value)) throw new Error(t('import.shiguang.clock-format'))
  return value
}
function date(value: unknown): string {
  if (typeof value !== 'string') throw new Error(t('import.shiguang.date-format'))
  dateDay(value)
  return value
}
function slots(value: unknown): Slot[] {
  if (!Array.isArray(value)) throw new Error(t('import.shiguang.slots-array'))
  const seen = new Set<number>()
  return value.map(item => {
    if (!object(item)) throw new Error(t('import.shiguang.section-object'))
    const number = integer(item.number, 1, 100), startTime = time(item.startTime), endTime = time(item.endTime)
    if (seen.has(number) || startTime >= endTime) throw new Error(t('import.shiguang.invalid-slot'))
    seen.add(number)
    return { number, startTime, endTime }
  })
}
function optionalText(value: unknown): string {
  if (value === undefined || value === null) return ''
  if (typeof value !== 'string') throw new Error(t('import.shiguang.text-field'))
  return value.trim()
}

/** Pure preparation: callers preview table with the returned semester before saving either. */
export function prepareShiguangImport(payload: unknown, semester: Semester): { table: ImportTable; semester: Semester } {
  const table: ImportTable = { headers: [...headers], rows: [], rowMetadata: [], errors: [], recognizedGrid: true, detectedType: t('import.shiguang-type') }
  const settings: Semester = { ...semester, sections: semester.sections.map(section => ({ ...section })) }
  const fail = (row: number, field: string, error: unknown) => table.errors.push({ row, field, message: error instanceof Error ? error.message : t('import.shiguang.invalid-data') })
  if (!object(payload)) { fail(1, 'payload', new Error(t('import.shiguang.payload-object'))); return { table, semester: settings } }
  let base: Slot[] = []
  const overrides: Array<{ start: string; end: string; slots: Slot[] }> = []
  try {
    if (payload.config !== undefined) {
      if (!object(payload.config)) throw new Error(t('import.shiguang.config-object'))
      if (payload.config.semesterStartDate !== undefined) {
        const start = date(payload.config.semesterStartDate)
        if (!settings.week1Monday) {
          if (((dateDay(start) + 3) % 7 + 7) % 7 !== 0) throw new Error(t('import.shiguang.start-not-monday'))
          settings.week1Monday = start
        }
      }
      if (payload.config.semesterTotalWeeks !== undefined) settings.weekCount = integer(payload.config.semesterTotalWeeks, 1, 60)
    }
    if (settings.sections.length) validateSemester(settings)
    else {
      integer(settings.weekCount, 1, 60)
      if (!settings.name.trim() || settings.timezone !== 'Asia/Shanghai' || ((dateDay(settings.week1Monday) + 3) % 7 + 7) % 7 !== 0) throw new Error(t('import.shiguang.settings-required'))
    }
  } catch (error) { fail(1, 'config', error) }
  try { base = payload.timeSlots === undefined ? [] : slots(payload.timeSlots) } catch (error) { fail(1, 'timeSlots', error) }
  try {
    if (payload.comboSchedule !== undefined && payload.comboSchedule !== null) {
      if (!object(payload.comboSchedule) || !Array.isArray(payload.comboSchedule.publicSchedules)) throw new Error(t('import.shiguang.public-schedules-array'))
      for (const item of payload.comboSchedule.publicSchedules) {
        if (!object(item)) throw new Error(t('import.shiguang.combo-object'))
        const start = date(item.startDate), end = date(item.endDate)
        if (start > end) throw new Error(t('import.shiguang.combo-date-order'))
        if (overrides.some(other => start <= other.end && end >= other.start)) throw new Error(t('import.shiguang.combo-overlap'))
        overrides.push({ start, end, slots: slots(item.timeSlots) })
      }
    }
  } catch (error) { fail(1, 'comboSchedule', error) }
  if (!Array.isArray(payload.courses)) { fail(1, 'courses', new Error(t('import.shiguang.courses-array'))); return { table, semester: settings } }
  if (table.errors.length) return { table, semester: settings }
  const groups: Array<{ title: string; day: number; teacher: string; location: string; start: string; end: string; weeks: number[]; identity: string }> = []
  const missingTimeRows = new Set<number>()
  payload.courses.forEach((course, index) => {
    try {
      if (!object(course)) throw new Error(t('import.shiguang.course-object'))
      const title = optionalText(course.name), teacher = optionalText(course.teacher), location = optionalText(course.position)
      if (!title) throw new Error(t('import.errors.name-required'))
      const day = integer(course.day, 1, 7)
      if (!Array.isArray(course.weeks) || !course.weeks.length) throw new Error(t('import.shiguang.weeks-array'))
      const weeks = [...new Set(course.weeks.map(week => integer(week, 1, settings.weekCount)))].sort((a, b) => a - b)
      if (course.isCustomTime !== undefined && typeof course.isCustomTime !== 'boolean') throw new Error(t('import.shiguang.custom-time-boolean'))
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
          for (let number = first; number <= last; number++) if (!available.has(number)) {
            missingTimeRows.add(index + 2)
            throw new Error(t('import.shiguang.missing-time', { week, section: number }))
          }
          start = available.get(first)!.startTime; end = available.get(last)!.endTime
          for (let number = first + 1; number <= last; number++) if (available.get(number)!.startTime < available.get(number - 1)!.endTime) throw new Error(t('import.shiguang.overlapping-times'))
        }
        if (start >= end) throw new Error(t('import.shiguang.end-after-start'))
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
  const missingTime = table.errors.filter(error => missingTimeRows.has(error.row))
  if (missingTime.length) {
    table.errors = table.errors.filter(error => !missingTime.includes(error))
    table.errors.push({ row: missingTime[0]!.row, field: 'sections', context: [...new Set(missingTime.map(error => error.context).filter(Boolean))].join('、'), message: t('import.shiguang.missing-school-times', { details: [...new Set(missingTime.map(error => t('import.context-error', { context: error.context ?? t('import.course'), error: error.message })))].join('；') }) })
  }
  // Sorting before allocating makes both section numbers and identities independent of input order.
  groups.sort((a, b) => JSON.stringify([a.start, a.end, a.identity]).localeCompare(JSON.stringify([b.start, b.end, b.identity])))
  const seen = new Set<string>()
  for (const group of groups) {
    const externalId = `shiguang:${JSON.stringify([group.identity, group.start, group.end])}`
    if (seen.has(externalId)) { fail(1, 'identity', new Error(t('import.shiguang.duplicate-schedule'))); continue }
    seen.add(externalId)
    let section = settings.sections.find(item => item.start === group.start && item.end === group.end)
    if (!section) {
      const number = Array.from({ length: 100 }, (_, i) => i + 1).find(number => !settings.sections.some(item => item.section === number))
      if (number === undefined) { fail(1, 'sections', new Error(t('import.shiguang.too-many-sections'))); continue }
      section = { section: number, start: group.start, end: group.end }
      settings.sections.push(section)
    }
    table.rows.push([group.title, String(group.day), String(section.section), String(section.section), group.weeks.join(','), group.teacher, group.location, externalId])
    table.rowMetadata!.push({ label: t('import.course-day-label', { title: group.title, day: group.day }), details: [group.teacher, group.location].filter(Boolean).join('\n'), time: { start: group.start, end: group.end } })
  }
  settings.sections.sort((a, b) => a.section - b.section)
  try { validateSemester(settings) } catch (error) { fail(1, 'settings', error) }
  return { table, semester: settings }
}
