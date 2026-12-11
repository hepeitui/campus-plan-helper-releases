/*
 * 定义学期、课程模式和调停补课记录，并将教学周展开为上海时区的具体课次。
 * 以严格日期运算、周次解析及学校节次校验保留真实作息，再应用取消、移动和加课例外；
 * 教学周以首周周一为锚点，不使用自然周编号代替。
 */
import { t } from '../../i18n'

export type Semester = {
  id: string; name: string; timezone: 'Asia/Shanghai'; week1Monday: string; weekCount: number
  sections: Array<{ section: number; start: string; end: string }>
  importSourceKey?: string
}
export type CoursePattern = {
  id: string; sourceId: string; semesterId: string; source: 'ncst' | 'file'; externalId: string | null
  title: string; teacher: string | null; location: string | null; weekday: 1 | 2 | 3 | 4 | 5 | 6 | 7
  startSection: number; endSection: number; weeks: number[]
  importDetails?: string
}
export type CourseException = { id: string; courseId: string; originalDate: string } & (
  { kind: 'cancel'; date?: null; start?: null; end?: null } |
  { kind: 'move' | 'extra'; date: string; start: string; end: string }
)
export type CourseOccurrence = { id: string; courseId: string; originalDate: string; date: string; start: string; end: string; title: string; teacher: string | null; location: string | null; importDetails?: string; occurrenceKind: 'normal' | 'move' | 'extra'; exceptionId: string | null }
const dayMs = 86400000
// 校验真实的日历日期，并转成从 UTC 纪元起算的天数。
export function dateDay(date: string): number {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) throw new Error(t('validation.date-format'))
  const value = Date.parse(`${date}T00:00:00Z`)
  if (!Number.isFinite(value) || new Date(value).toISOString().slice(0, 10) !== date) throw new Error(t('validation.invalid-date'))
  return value / dayMs
}
// 在纯日期上加减整数天，不受设备时区影响。
export function addDays(date: string, days: number): string {
  if (!Number.isInteger(days)) throw new Error(t('validation.integer-days'))
  return new Date((dateDay(date) + days) * dayMs).toISOString().slice(0, 10)
}
// 按上海时间取出给定时刻对应的日历日期。
export function shanghaiDate(instant: string | number | Date): string {
  const value = new Date(instant).getTime()
  if (!Number.isFinite(value)) throw new Error(t('validation.invalid-time'))
  return new Date(value + 8 * 3600000).toISOString().slice(0, 10)
}
// 校验日期和钟点，再拼成带上海时区偏移的时刻字符串。
export function shanghaiTimestamp(date: string, time: string): string {
  dateDay(date); validateTime(time)
  return `${date}T${time}:00+08:00`
}
// 限制学校钟点为有效的 24 小时制 HH:mm。
function validateTime(time: string): void {
  if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(time)) throw new Error(t('validation.clock-format'))
}
// 解析中文周次文本中的区间、单周和双周，返回学期内去重且升序的周次。
export function parseWeeks(input: string, weekCount = 60): number[] {
  if (!Number.isInteger(weekCount) || weekCount < 1 || weekCount > 60) throw new Error(t('validation.week-count'))
  const normalized = input.trim().replace(/[（]/g, '(').replace(/[）]/g, ')').replace(/[，、；;]/g, ',').replace(/[～~—–至]/g, '-').replace(/\s+/g, '')
  if (!normalized) throw new Error(t('validation.weeks-required'))
  const weeks = new Set<number>()
  for (const part of normalized.split(',')) {
    const match = /^(\d+)(?:-(\d+))?周?(?:\((单|双)周?\)|(单|双)周?)?$/.exec(part)
    if (!match) throw new Error(t('validation.invalid-week', { value: part }))
    const start = Number(match[1]), end = Number(match[2] ?? match[1]), parity = match[3] ?? match[4]
    if (start < 1 || end > weekCount || end < start) throw new Error(t('validation.week-out-of-range', { value: part }))
    for (let week = start; week <= end; week++) if (!parity || week % 2 === (parity === '单' ? 1 : 0)) weeks.add(week)
  }
  if (!weeks.size) throw new Error(t('validation.empty-weeks'))
  return [...weeks].sort((a, b) => a - b)
}
// 校验上海时区、首周周一、总周数以及节次编号和作息时段。
export function validateSemester(semester: Semester): void {
  if (!semester.name.trim() || semester.timezone !== 'Asia/Shanghai' || (dateDay(semester.week1Monday) + 3) % 7 !== 0) throw new Error(t('validation.semester-anchor'))
  if (!Number.isInteger(semester.weekCount) || semester.weekCount < 1 || semester.weekCount > 60 || !semester.sections.length) throw new Error(t('validation.semester-incomplete'))
  const seen = new Set<number>()
  for (const section of semester.sections) {
    validateTime(section.start); validateTime(section.end)
    if (!Number.isInteger(section.section) || section.section < 1 || section.section > 100 || seen.has(section.section) || section.start >= section.end) throw new Error(t('validation.invalid-sections'))
    seen.add(section.section)
  }
}
// 确认课程归属该学期，且教学周、节次和实际起止时间均可展开。
export function validateCourse(course: CoursePattern, semester: Semester): void {
  validateSemester(semester)
  if (course.semesterId !== semester.id || !course.title.trim() || !course.sourceId.trim() || !['ncst', 'file'].includes(course.source)) throw new Error(t('validation.invalid-course'))
  if (!Number.isInteger(course.weekday) || course.weekday < 1 || course.weekday > 7 || !Number.isInteger(course.startSection) || !Number.isInteger(course.endSection) || course.startSection > course.endSection) throw new Error(t('validation.invalid-weekday-section'))
  for (let n = course.startSection; n <= course.endSection; n++) if (!semester.sections.some(section => section.section === n)) throw new Error(t('validation.missing-section', { section: n }))
  if (!course.weeks.length || course.weeks.some((week, index) => !Number.isInteger(week) || week < 1 || week > semester.weekCount || (index > 0 && week <= course.weeks[index - 1]!))) throw new Error(t('validation.sorted-weeks'))
  const start = semester.sections.find(s => s.section === course.startSection)!.start
  const end = semester.sections.find(s => s.section === course.endSection)!.end
  if (start >= end) throw new Error(t('validation.course-end-after-start'))
}
// 按学期作息展开课程，再应用停课、调课和补课例外并按开始时间排序。
export function expandCourse(course: CoursePattern, semester: Semester, exceptions: CourseException[] = []): CourseOccurrence[] {
  validateCourse(course, semester)
  const start = semester.sections.find(s => s.section === course.startSection)!.start
  const end = semester.sections.find(s => s.section === course.endSection)!.end
  const occurrences = new Map<string, CourseOccurrence>()
  // 以指定日期、钟点及例外信息构造一节课，沿用原课程的展示信息。
  const make = (id: string, originalDate: string, date: string, from: string, to: string, occurrenceKind: CourseOccurrence['occurrenceKind'] = 'normal', exceptionId: string | null = null): CourseOccurrence => ({ id, courseId: course.id, originalDate, date, start: shanghaiTimestamp(date, from), end: shanghaiTimestamp(date, to), title: course.title, teacher: course.teacher, location: course.location, ...(course.importDetails ? { importDetails: course.importDetails } : {}), occurrenceKind, exceptionId })
  for (const week of course.weeks) {
    const date = addDays(semester.week1Monday, (week - 1) * 7 + course.weekday - 1)
    occurrences.set(date, make(`${course.id}:${date}`, date, date, start, end))
  }
  const changed = new Set<string>()
  for (const exception of exceptions.filter(item => item.courseId === course.id)) {
    dateDay(exception.originalDate)
    if (exception.kind !== 'extra') {
      if (!occurrences.has(exception.originalDate) || changed.has(exception.originalDate)) throw new Error(t('validation.exception-conflict'))
      changed.add(exception.originalDate)
    }
    if (exception.kind === 'cancel') {
      if (exception.date != null || exception.start != null || exception.end != null) throw new Error(t('validation.cancel-has-time'))
      occurrences.delete(exception.originalDate)
    } else {
      validateTime(exception.start); validateTime(exception.end); dateDay(exception.date)
      if (exception.start >= exception.end) throw new Error(t('validation.invalid-exception-time'))
      const occurrence = make(exception.kind === 'extra' ? exception.id : `${course.id}:${exception.originalDate}`, exception.originalDate, exception.date, exception.start, exception.end, exception.kind, exception.id)
      occurrences.set(exception.kind === 'extra' ? `extra:${exception.id}` : exception.originalDate, occurrence)
    }
  }
  return [...occurrences.values()].sort((a, b) => a.start.localeCompare(b.start) || a.id.localeCompare(b.id))
}
