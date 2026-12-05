// SPDX-License-Identifier: AGPL-3.0-or-later
// Schema evidence: lingion/sleepy JwNewUrpParser, JwNewZfParser,
// JwQzAppParser and JwKingosoftParser (GPL-3.0). Independently implemented.
import type { ImportTable } from './index'
import { parseWeeks } from '../../shared/domain/academic'

export type SchoolProtocol = 'urp' | 'zhengfang' | 'qiangzhi' | 'kingosoft'
export const protocolLabels: Record<SchoolProtocol, string> = { urp: 'URP', zhengfang: '正方', qiangzhi: '强智', kingosoft: 'Kingosoft（青果）' }
const headers = ['课程名', '星期', '开始节次', '结束节次', '周次', '教师', '地点']
type RecordValue = Record<string, unknown>
function object(value: unknown): RecordValue {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('记录必须是 JSON 对象')
  return value as RecordValue
}
function list(value: unknown, field: string): unknown[] {
  if (!Array.isArray(value) || value.length > 10000) throw new Error(`${field} 必须是有界数组`)
  return value
}
function str(value: unknown): string {
  if (value === undefined || value === null) return ''
  if (typeof value !== 'string' && typeof value !== 'number') throw new Error('字段必须是文本或数字')
  return String(value).trim()
}
function integer(value: unknown, limit = 60): number {
  const text = str(value)
  if (!/^\d+$/.test(text) || Number(text) < 1 || Number(text) > limit) throw new Error('星期、节次或周次超出范围')
  return Number(text)
}
function sections(value: unknown): Array<[number, number]> {
  const text = str(value).replace(/节$/, '').trim()
  return text.split(/[,，;；]/).map(part => {
    const packed = /^0\d(?:\d{2})*$/.test(part) && part.length % 2 === 0
    if (packed) {
      const values = part.match(/\d{2}/g)!.map(v => integer(v))
      if (values.some((v, i) => i > 0 && v !== values[i - 1]! + 1)) throw new Error('补零节次必须连续')
      return [values[0]!, values[values.length - 1]!] as [number, number]
    }
    const match = /^(\d+)\s*(?:-\s*(\d+))?$/.exec(part.trim())
    if (!match) throw new Error('无法识别节次')
    const start = integer(match[1]), end = integer(match[2] ?? match[1])
    if (end < start) throw new Error('结束节次早于开始节次')
    return [start, end] as [number, number]
  })
}
function weeks(value: unknown): string { return parseWeeks(str(value).replace(/^\{(.*)\}$/, '$1')).join(',') }
function bitmap(value: unknown): string {
  const bits = str(value)
  if (!/^[01]{1,60}$/.test(bits)) throw new Error('URP classWeek 必须是 1–60 位周次位图')
  const result = [...bits].flatMap((bit, i) => bit === '1' ? [i + 1] : [])
  if (!result.length) throw new Error('周次位图没有上课周')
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
  const result = (): ImportTable => ({ headers: [...headers], rows, errors: [], detectedType: protocol ? protocolLabels[protocol] : '未知 JSON' })
  try {
    if (!protocol) throw new Error('未识别教务 JSON 结构，请选择可见表格或使用文件导入')
    if (detected && selected && detected !== selected) throw new Error('所选教务类型与 JSON 结构不匹配')
    const add = (name: unknown, day: unknown, nodes: Array<[number, number]>, week: string, teacher: unknown, room: unknown) => {
      const title = str(name)
      if (!title) throw new Error('课程名不能为空')
      for (const [start, end] of nodes) {
        if (rows.length >= 20000) throw new Error('课程记录过多')
        rows.push([title, String(integer(day, 7)), String(start), String(end), week, str(teacher), str(room)])
      }
    }
    if (protocol === 'urp') {
      for (const group of list(object(data).dateList, 'dateList')) {
        for (const item of list(object(group).selectCourseList, 'selectCourseList')) {
          const course = object(item)
          const places = list(course.timeAndPlaceList, 'timeAndPlaceList')
          if (!places.length) throw new Error('课程缺少时间地点安排')
          for (const place of places) {
            const p = object(place), start = integer(p.classSessions), end = start + integer(p.continuingSession) - 1
            if (end > 60) throw new Error('结束节次超出范围')
            add(course.courseName ?? p.coureName, p.classDay, [[start, end]], bitmap(p.classWeek), course.attendClassTeacher, [p.campusName, p.teachingBuildingName, p.classroomName].map(str).join(''))
          }
        }
      }
    } else if (protocol === 'zhengfang') {
      for (const item of list(object(data).kbList, 'kbList')) {
        const c = object(item)
        if (['teaxms', 'jxcdmcs', 'jcdm2', 'zcs'].some(key => key in c)) throw new Error('检测到非正方字段，不能按正方解释')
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
      if (!Array.isArray(root.weeks)) throw new Error('强智移动接口单次响应仅包含一周，请读取完整 weeks 响应集合，或改用可见课表')
      for (const response of list(root.weeks, 'weeks')) {
        for (const grid of list(object(response).data, 'data')) {
          for (const item of list(object(grid).courses, 'courses')) {
            const c = object(item), time = str(c.classTime)
            if (!/^[1-7](?:\d{4})+(?:\d{2})?$/.test(time) && !/^[1-7]\d{2}$/.test(time)) throw new Error('强智 classTime 编码无效')
            const nodes: Array<[number, number]> = []
            for (let i = 1; i < time.length; i += 4) nodes.push(...sections(`${time.slice(i, i + 2)}-${time.slice(i + 2, i + 4) || time.slice(i, i + 2)}`))
            add(c.courseName, time[0], nodes, weeks(c.classWeek || c.classWeekDetails), c.teacherName, c.classroomNub || c.classroomName || c.location)
          }
        }
      }
      }
    } else {
      for (const [week, bucket] of list(data, 'Kingosoft 周数组').entries()) {
        if (week >= 60) throw new Error('教学周超出 60 周')
        if (bucket === null || bucket === '') continue
        const b = object(bucket)
        if (!Object.keys(b).some(key => /^week[1-7]$/.test(key))) throw new Error('青果周记录缺少 week1–week7')
        for (let day = 1; day <= 7; day++) {
          if (b[`week${day}`] === undefined) continue
          for (const item of list(b[`week${day}`], `week${day}`)) {
            const c = object(item)
            add(c.kcmc, day, sections(c.jcxx), String(week + 1), c.rkjs, c.skdd)
          }
        }
      }
    }
    if (!rows.length) throw new Error('没有读取到课程，请确认已打开完整学期课表')
    // Repeated mobile responses must not create duplicate import rows.
    const unique = new Map(rows.map(row => [JSON.stringify(row), row]))
    return { ...result(), rows: [...unique.values()] }
  } catch (cause) {
    return { ...result(), rows: [], errors: [{ row: 1, field: 'file', message: `${protocol ? protocolLabels[protocol] : '教务'}课表解析失败：${cause instanceof Error ? cause.message : '数据结构无效'}；未导入任何记录` }] }
  }
}
