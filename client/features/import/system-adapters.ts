// SPDX-License-Identifier: AGPL-3.0-or-later
// Schema evidence: lingion/sleepy JwNewUrpParser, JwNewZfParser,
// JwQzAppParser and JwKingosoftParser (GPL-3.0). Independently implemented.
// 识别四类教务数据结构，并将排课、周次与节次归一为通用导入表格。
// 严格校验完整候选；不把协议标签或当前周快照当作完整学期课表。
import type { ImportTable } from './table-model'
import { parseWeeks } from '../../shared/domain/academic'
import { t } from '../../i18n'

export type SchoolProtocol = 'urp' | 'zhengfang' | 'qiangzhi' | 'kingosoft'
export const protocolLabels: Record<SchoolProtocol, string> = { urp: 'URP', zhengfang: '正方', qiangzhi: '强智', kingosoft: 'Kingosoft（青果）' }
const headers = ['课程名', '星期', '开始节次', '结束节次', '周次', '教师', '地点']
type RecordValue = Record<string, unknown>
function object(value: unknown): RecordValue {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error(t('import.system.record-object'))
  return value as RecordValue
}
function list(value: unknown, field: string): unknown[] {
  if (!Array.isArray(value) || value.length > 10000) throw new Error(t('import.system.bounded-array', { field }))
  return value
}
function str(value: unknown): string {
  if (value === undefined || value === null) return ''
  if (typeof value !== 'string' && typeof value !== 'number') throw new Error(t('import.system.text-or-number'))
  return String(value).trim()
}
function integer(value: unknown, limit = 60): number {
  const text = str(value)
  if (!/^\d+$/.test(text) || Number(text) < 1 || Number(text) > limit) throw new Error(t('import.system.out-of-range'))
  return Number(text)
}
function sections(value: unknown): Array<[number, number]> {
  const text = str(value).replace(/节$/, '').trim()
  return text.split(/[,，;；]/).map(part => {
    const packed = /^0\d(?:\d{2})*$/.test(part) && part.length % 2 === 0
    if (packed) {
      const values = part.match(/\d{2}/g)!.map(v => integer(v))
      if (values.some((v, i) => i > 0 && v !== values[i - 1]! + 1)) throw new Error(t('import.system.continuous-sections'))
      return [values[0]!, values[values.length - 1]!] as [number, number]
    }
    const match = /^(\d+)\s*(?:-\s*(\d+))?$/.exec(part.trim())
    if (!match) throw new Error(t('import.system.unrecognized-sections'))
    const start = integer(match[1]), end = integer(match[2] ?? match[1])
    if (end < start) throw new Error(t('import.system.section-order'))
    return [start, end] as [number, number]
  })
}
function weeks(value: unknown): string { return parseWeeks(str(value).replace(/^\{(.*)\}$/, '$1')).join(',') }
function bitmap(value: unknown): string {
  const bits = str(value)
  if (!/^[01]{1,60}$/.test(bits)) throw new Error(t('import.system.urp-bitmap'))
  const result = [...bits].flatMap((bit, i) => bit === '1' ? [i + 1] : [])
  if (!result.length) throw new Error(t('import.system.empty-bitmap'))
  return result.join(',')
}
export function detectSchoolProtocol(data: unknown): SchoolProtocol | undefined {
  if (Array.isArray(data)) return data.some(v => v && typeof v === 'object' && Object.keys(v).some(k => /^week[1-7]$/.test(k))) ? 'kingosoft' : undefined
  if (!data || typeof data !== 'object') return undefined
  const root = data as RecordValue
  if ('dateList' in root) return 'urp'
  if ('kbList' in root) return 'zhengfang'
  if (Array.isArray(root.courses)) return 'qiangzhi'
  if ('weeks' in root || (Array.isArray(root.data) && root.data.some(v => v && typeof v === 'object' && 'courses' in v))) return 'qiangzhi'
  return undefined
}
/** Exact observed roots only: arbitrary script evaluation and recursive field guessing are forbidden. */
export function normalizeSchoolProtocol(data: unknown, selected?: SchoolProtocol): ImportTable {
  const detected = detectSchoolProtocol(data), protocol = selected ?? detected
  const rows: string[][] = []
  const result = (): ImportTable => ({ headers: [...headers], rows, errors: [], detectedType: protocol ? protocolLabels[protocol] : t('import.unknown-json') })
  try {
    if (!protocol) throw new Error(t('import.system.unrecognized-json'))
    if (detected && selected && detected !== selected) throw new Error(t('import.system.protocol-mismatch'))
    const add = (name: unknown, day: unknown, nodes: Array<[number, number]>, week: string, teacher: unknown, room: unknown) => {
      const title = str(name)
      if (!title) throw new Error(t('import.errors.name-required'))
      for (const [start, end] of nodes) {
        if (rows.length >= 20000) throw new Error(t('import.system.too-many-records'))
        rows.push([title, String(integer(day, 7)), String(start), String(end), week, str(teacher), str(room)])
      }
    }
    if (protocol === 'urp') {
      for (const group of list(object(data).dateList, 'dateList')) {
        for (const item of list(object(group).selectCourseList, 'selectCourseList')) {
          const course = object(item)
          const places = list(course.timeAndPlaceList, 'timeAndPlaceList')
          if (!places.length) throw new Error(t('import.system.missing-schedule'))
          for (const place of places) {
            const p = object(place), start = integer(p.classSessions), end = start + integer(p.continuingSession) - 1
            if (end > 60) throw new Error(t('import.system.end-section-range'))
            add(course.courseName ?? p.coureName, p.classDay, [[start, end]], bitmap(p.classWeek), course.attendClassTeacher, [p.campusName, p.teachingBuildingName, p.classroomName].map(str).join(''))
          }
        }
      }
    } else if (protocol === 'zhengfang') {
      for (const item of list(object(data).kbList, 'kbList')) {
        const c = object(item)
        if (['teaxms', 'jxcdmcs', 'jcdm2', 'zcs'].some(key => key in c)) throw new Error(t('import.system.non-zhengfang'))
        add(c.kcm ?? c.kcmc, c.xqj, sections(c.jcs), weeks(c.zcd), c.xm, c.cdmc)
      }
    } else if (protocol === 'qiangzhi') {
      const root = object(data)
      if (Array.isArray(root.courses)) {
        for (const item of list(root.courses, 'courses')) {
          const c = object(item)
          add(c.kcmc, c.xqj, sections(c.jc), weeks(c.zs), c.jsxm, c.jsmc)
        }
      } else {
      if (!Array.isArray(root.weeks)) throw new Error(t('import.system.qiangzhi-incomplete'))
      for (const response of list(root.weeks, 'weeks')) {
        for (const grid of list(object(response).data, 'data')) {
          for (const item of list(object(grid).courses, 'courses')) {
            const c = object(item), time = str(c.classTime)
            if (!/^[1-7](?:\d{4})+(?:\d{2})?$/.test(time) && !/^[1-7]\d{2}$/.test(time)) throw new Error(t('import.system.qiangzhi-time'))
            const nodes: Array<[number, number]> = []
            for (let i = 1; i < time.length; i += 4) nodes.push(...sections(`${time.slice(i, i + 2)}-${time.slice(i + 2, i + 4) || time.slice(i, i + 2)}`))
            add(c.courseName, time[0], nodes, weeks(c.classWeek || c.classWeekDetails), c.teacherName, c.classroomNub || c.classroomName || c.location)
          }
        }
      }
      }
    } else {
      for (const [week, bucket] of list(data, t('import.system.kingosoft-weeks')).entries()) {
        if (week >= 60) throw new Error(t('import.system.too-many-weeks'))
        if (bucket === null || bucket === '') continue
        const b = object(bucket)
        if (!Object.keys(b).some(key => /^week[1-7]$/.test(key))) throw new Error(t('import.system.kingosoft-missing-days'))
        for (let day = 1; day <= 7; day++) {
          if (b[`week${day}`] === undefined) continue
          for (const item of list(b[`week${day}`], `week${day}`)) {
            const c = object(item)
            add(c.kcmc, day, sections(c.jcxx), String(week + 1), c.rkjs, c.skdd)
          }
        }
      }
    }
    if (!rows.length) throw new Error(t('import.system.no-courses'))
    // Repeated mobile responses must not create duplicate import rows.
    const unique = new Map(rows.map(row => [JSON.stringify(row), row]))
    return { ...result(), rows: [...unique.values()] }
  } catch (cause) {
    return { ...result(), rows: [], errors: [{ row: 1, field: 'file', message: t('import.errors.parse-failed', { protocol: protocol ? protocolLabels[protocol] : t('import.system.name'), error: cause instanceof Error ? cause.message : t('import.errors.invalid-structure') }) }] }
  }
}
