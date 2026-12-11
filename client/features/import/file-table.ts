// SPDX-License-Identifier: AGPL-3.0-or-later
// 将 CSV、惰性 HTML、受限 XLSX 与教务捕获统一读取为导入表格。
// 展开网格和合并单元格并关联真实作息；限制体积、拒绝公式宏及冲突时间，不猜缺失数据。
import Papa from 'papaparse'
import { parse } from 'parse5'
import readXlsxFile from 'read-excel-file'
import { Unzip, UnzipInflate } from 'fflate'
import { parseWeeks } from '../../shared/domain/academic'
import { normalizeSchoolProtocol } from './system-adapters'
import { automaticMapping, canonical, table, weekday } from './table-model'
import type { ImportTable, ManualSchoolCapture, RowError } from './table-model'
import { t } from '../../i18n'

// 将已验证的 HTTPS 教务捕获转为导入表，优先处理协议数据或唯一可识别的课表。
export function readSchoolTable(capture: ManualSchoolCapture, tableIndex = -1): ImportTable {
  let origin: URL
  try { origin = new URL(capture.origin) } catch { throw new Error(t('import.errors.invalid-origin')) }
  if (capture.status !== 'manual_mapping_required' || origin.protocol !== 'https:' || origin.username || origin.password || origin.origin !== capture.origin || !Number.isInteger(tableIndex) || !Array.isArray(capture.tables)) throw new Error(t('import.errors.capture-required'))
  if (tableIndex === -1) {
    if (capture.protocolData !== undefined) {
      const input = normalizeSchoolProtocol(capture.protocolData, capture.protocol)
      const grids = capture.tables.filter(matrix => gridHeader(matrix) >= 0).map(schoolGridTable).filter(candidate => !candidate.errors.some(error => error.field === 'file'))
      // 用课程字段和规范化周次构造匹配键，以便从页面网格补充真实时间。
      const courseKey = (row: string[]) => {
        try { return canonical([row.slice(0, 4), parseWeeks(row[4] ?? ''), row.slice(5, 7)]) } catch { return undefined }
      }
      input.rowMetadata = input.rows.map(row => {
        const key = courseKey(row)
        const matches = grids.flatMap(grid => grid.rows.flatMap((candidate, index) => {
          if (!key || courseKey(candidate) !== key) return []
          input.errors.push(...grid.errors.filter(error => error.row === index + 2))
          const time = grid.rowMetadata?.[index]?.time
          return time ? [time] : []
        }))
        const times = [...new Map(matches.map(time => [canonical(time), time])).values()]
        if (times.length > 1) input.errors.push({ row: 1, field: 'sections', message: t('import.errors.conflicting-course-time', { title: row[0] }) })
        return times.length === 1 ? { time: times[0] } : {}
      })
      return withSiblingTimes(input, capture.tables)
    }
    const candidates = capture.tables.filter(matrix => gridHeader(matrix) >= 0).map(schoolGridTable).filter(candidate => candidate.rows.length && !candidate.errors.length)
    const unique = candidates.filter((candidate, index) => candidates.findIndex(other => canonical([other.rows, other.rowMetadata]) === canonical([candidate.rows, candidate.rowMetadata])) === index)
    if (unique.length === 1) return withSiblingTimes(unique[0]!, capture.tables)
    if (unique.length > 1) return { headers: [], rows: [], errors: [{ row: 1, field: 'file', message: t('import.errors.multiple-tables') }] }
    return capture.tables.filter(matrix => gridHeader(matrix) >= 0).map(schoolGridTable)[0] ?? table(capture.tables[0] ?? [])
  }
  const matrix = capture.tables[tableIndex]
  if (!matrix) throw new Error(t('import.errors.table-not-found'))
  return withSiblingTimes(gridHeader(matrix) >= 0 ? schoolGridTable(matrix) : table(matrix), capture.tables)
}
// 找出至少含两个不同星期标题的网格表头，找不到时返回 -1。
function gridHeader(matrix: string[][]): number {
  return matrix.findIndex(row => new Set(row.filter(cell => /^(?:星期|周)[一二三四五六日天]$/.test(cell.trim())).map(cell => weekday(cell.trim()))).size >= 2)
}
// 提取有效且按先后顺序排列的起止时间；无有效时间段时返回空。
function clockRange(value: string): { start: string; end: string } | undefined {
  const match = value.match(/(?<!\d)([0-2]\d:[0-5]\d)\s*[-~～—–至]\s*([0-2]\d:[0-5]\d)(?!\d)/)
  if (!match || match[1]! >= match[2]! || match[1]! >= '24:00' || match[2]! >= '24:00') return undefined
  return { start: match[1]!, end: match[2]! }
}
// 从同页其他表补充单节作息，并对依赖冲突节次的课程报错。
function withSiblingTimes(input: ImportTable, matrices: string[][][]): ImportTable {
  const times = new Map<number, { start: string; end: string }>((input.sectionTimes ?? []).map(slot => [slot.section, { start: slot.start, end: slot.end }]))
  const conflicts = new Set<number>()
  for (const matrix of matrices) {
    if (gridHeader(matrix) >= 0) continue
    for (const row of matrix) {
      const value = row.join(' '), section = value.match(/(?:第\s*)?(\d+)\s*节/), time = clockRange(value)
      if (!section || !time || /第?\s*\d+\s*[-~～—至]\s*\d+\s*节/.test(value)) continue
      const number = Number(section[1]), prior = times.get(number)
      if (prior && (prior.start !== time.start || prior.end !== time.end)) conflicts.add(number)
      else times.set(number, time)
    }
  }
  const mapping = automaticMapping(input)
  const errors = [...input.errors]
  for (const [index, row] of input.rows.entries()) {
    if (input.rowMetadata?.[index]?.time) continue
    const start = Number(row[mapping.startSection ?? -1]), end = Number(row[mapping.endSection ?? -1])
    if ([...conflicts].some(number => number >= start && number <= end)) errors.push({ row: index + 2, field: 'sections', message: t('import.errors.conflicting-sections') })
  }
  return { ...input, errors, sectionTimes: [...times].filter(([number]) => !conflicts.has(number)).map(([section, time]) => ({ section, ...time })) }
}
// 按星期列和节次解析可见课表，合并连续的重复课程格并保留可确定的时间。
function schoolGridTable(matrix: string[][]): ImportTable {
  const headers = ['课程名', '星期', '开始节次', '结束节次', '周次', '教师', '地点'], rows: string[][] = []
  const rowMetadata: NonNullable<ImportTable['rowMetadata']> = []
  const periods = new Map<number, { start: string; end: string }>()
  const conflictingPeriods = new Set<number>()
  for (const sourceRow of matrix.slice(gridHeader(matrix) + 1)) {
    const heading = sourceRow.slice(0, matrix[gridHeader(matrix)]!.findIndex(value => weekday(value.trim()) >= 1)).join(' ')
    const section = heading.match(/第?\s*(\d+)\s*节/), time = clockRange(heading)
    if (!section || !time || /第?\s*\d+\s*[-~～—至]\s*\d+\s*节/.test(heading)) continue
    const number = Number(section[1]), prior = periods.get(number)
    if (prior && (prior.start !== time.start || prior.end !== time.end)) conflictingPeriods.add(number)
    else periods.set(number, time)
  }
  const header = gridHeader(matrix)
  const weekdayColumns = matrix[header]!.map((value, index) => ({ index, day: weekday(value.trim()) })).filter(item => item.day >= 1 && item.day <= 7)
  const seen = new Set<string>()
  const errors: RowError[] = []
  const previous = new Map<number, { raw: string; sourceIndex: number; row: string[]; times: Array<{ start: string; end: string } | undefined> }>()
  for (const [sourceIndex, sourceRow] of matrix.slice(header + 1).entries()) {
    const period = sourceRow.slice(0, weekdayColumns[0]!.index).map(cell => cell.match(/第?\s*(\d+)\s*(?:[-~～—至]\s*(\d+)\s*)?节/)).find(match => match)
    if (period && sourceRow.length < matrix[header]!.length) {
      return { headers, rows: [], errors: [{ row: header + sourceIndex + 2, field: 'file', message: t('import.errors.merged-cells') }], recognizedGrid: true }
    }
    for (const column of weekdayColumns) {
      const raw = (sourceRow[column.index] ?? '').trim()
      if (!raw || /^(?:无|暂无|[-—]+)$/.test(raw)) continue
      const lines = raw.split(/\r?\n/).map(value => value.trim()).filter(Boolean)
      const title = lines[0]!
      const weeks = raw.match(/\d+(?:\s*[-~～—至,，、]\s*\d+)*\s*周(?:\s*[（(]?[单双](?:周)?[）)]?)?/)?.[0] ?? ''
      const explicitSection = raw.match(/(?:第\s*)?(\d+)\s*(?:[-~～—至]\s*(\d+)\s*)?节/)
      const section = explicitSection ?? period
      if (!section) continue
      const prior = previous.get(column.index)
      if (!explicitSection && prior?.raw === raw && prior.sourceIndex === sourceIndex - 1 && Number(prior.row[3]) + 1 === Number(section[1])) {
        prior.row[3] = section[2] ?? section[1]!
        const metadata = rowMetadata[rows.indexOf(prior.row)]!
        prior.times.push(clockRange(sourceRow.slice(0, weekdayColumns[0]!.index).join(' ')))
        if (!clockRange(raw)) {
          const complete = prior.times.every((time, index) => time && (index === 0 || (prior.times[index - 1] && prior.times[index - 1]!.end <= time.start)))
          metadata.time = complete ? { start: prior.times[0]!.start, end: prior.times[prior.times.length - 1]!.end } : undefined
          if (prior.times.some((time, index) => time && index > 0 && prior.times[index - 1] && prior.times[index - 1]!.end > time.start)) {
            errors.push({ row: rows.indexOf(prior.row) + 2, field: 'sections', message: t('import.errors.overlapping-times') })
          }
        }
        prior.sourceIndex = sourceIndex
        continue
      }
      const teacher = lines.find(value => /^(教师|老师)[:：]/.test(value))?.replace(/^(教师|老师)[:：]\s*/, '') ?? ''
      const location = lines.find(value => /^(地点|教室|校区)[:：]/.test(value))?.replace(/^(地点|教室|校区)[:：]\s*/, '')
        ?? lines.find(value => /校区/.test(value) && /(?:座|楼|室|[A-Za-z]+[-－]\d+)/.test(value)) ?? ''
      const row = [title, String(column.day), section?.[1] ?? '', section?.[2] ?? section?.[1] ?? '', weeks, teacher, location]
      const headingTime = clockRange(sourceRow.slice(0, weekdayColumns[0]!.index).join(' '))
      const slots = Array.from({ length: Number(row[3]) - Number(row[2]) + 1 }, (_, offset) => {
        const number = Number(row[2]) + offset
        return conflictingPeriods.has(number) ? undefined : periods.get(number)
      })
      const complete = slots.length > 0 && slots.every((slot, index) => slot && (index === 0 || (slots[index - 1] && slots[index - 1]!.end <= slot.start)))
      const localTime = period && Number(period[1]) === Number(row[2]) && Number(period[2] ?? period[1]) === Number(row[3]) ? headingTime : undefined
      const time = clockRange(raw) ?? localTime ?? (complete ? { start: slots[0]!.start, end: slots[slots.length - 1]!.end } : undefined)
      if (!clockRange(raw) && !localTime && slots.some((slot, index) => (conflictingPeriods.has(Number(row[2]) + index)) || (slot && index > 0 && slots[index - 1] && slots[index - 1]!.end > slot.start))) {
        errors.push({ row: rows.length + 2, field: 'sections', message: t('import.errors.conflicting-times') })
      }
      const key = JSON.stringify([row, time])
      if (seen.has(key)) continue
      seen.add(key)
      rows.push(row)
      rowMetadata.push({ label: t('import.course-day-label', { title, day: column.day }), details: lines.slice(1).join('\n'), ...(time ? { time } : {}) })
      previous.set(column.index, { raw, sourceIndex, row, times: [headingTime] })
    }
  }
  return { headers, rows, rowMetadata, errors: rows.length ? errors : [{ row: 1, field: 'file', message: t('import.errors.empty-capture') }], recognizedGrid: true, detectedType: t('import.visible-grid'), sectionTimes: [...periods].filter(([number]) => !conflictingPeriods.has(number)).map(([section, time]) => ({ section, ...time })) }
}
const MAX_BYTES = 16 * 1024 * 1024
const forbidden: Record<string, true> = { script: true, style: true, iframe: true, object: true, template: true }
type HtmlNode = { nodeName: string; value?: string; childNodes?: HtmlNode[]; attrs?: Array<{ name: string; value: string }> }
// 从惰性 HTML 节点递归提取文字并保留分隔行，跳过不应读取的节点。
function text(node: HtmlNode): string {
  if (forbidden[node.nodeName]) return ''
  if (node.nodeName === 'br') return '\n'
  const value = node.nodeName === '#text' ? node.value ?? '' : (node.childNodes ?? []).map(text).join('')
  return /^(?:p|div|li)$/.test(node.nodeName) ? `${value}\n` : value
}
// 查找指定标签的后代节点，不进入已排除的内容。
function descendants(node: HtmlNode, name: string): HtmlNode[] {
  if (forbidden[node.nodeName]) return []
  return (node.childNodes ?? []).flatMap(child => child.nodeName === name ? [child] : descendants(child, name))
}
// 将 HTML 表格展开为二维文本，按原有行列位置填充合并单元格。
function htmlMatrix(node: HtmlNode): string[][] {
  const matrix: string[][] = []
  for (const [rowIndex, row] of descendants(node, 'tr').entries()) {
    const output = matrix[rowIndex] ??= []
    let column = 0
    for (const cell of (row.childNodes ?? []).filter(child => child.nodeName === 'td' || child.nodeName === 'th')) {
      while (output[column] !== undefined) column++
      // 读取单元格跨行或跨列数，未设置时为 1，并限制跨度。
      const span = (name: string) => {
        const raw = cell.attrs?.find(attribute => attribute.name === name)?.value ?? '1'
        if (!/^\d+$/.test(raw) || Number(raw) < 1 || Number(raw) > 100) throw new Error(t('import.errors.unsupported-span'))
        return Number(raw)
      }
      const height = span('rowspan'), width = span('colspan'), value = text(cell).trim()
      for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) (matrix[rowIndex + y] ??= [])[column + x] = value
      column += width
    }
  }
  return matrix.filter(row => row.length)
}
/** 只解析内容：不把 HTML 挂载到 DOM，也不接受含公式或宏的工作簿。 */
// 按扩展名读取本地 CSV、HTML 或 XLSX，并转成统一导入表。
export async function readImportFile(file: File): Promise<ImportTable> {
  if (file.size > MAX_BYTES) throw new Error(t('import.errors.file-too-large'))
  const extension = file.name.split('.').pop()?.toLowerCase()
  if (extension === 'csv') {
    const parsed = Papa.parse<string[]>(await file.text().catch(() => { throw new Error(t('import.errors.file-read-failed')) }), { skipEmptyLines: 'greedy' })
    return table(parsed.data, parsed.errors.map(error => ({ row: (error.row ?? 0) + 1, field: 'file', message: t(`import.csv.${error.code}`) })))
  }
  if (extension === 'html' || extension === 'htm') {
    const document = parse(await file.text().catch(() => { throw new Error(t('import.errors.file-read-failed')) })) as HtmlNode
    const matrices = descendants(document, 'table').map(htmlMatrix)
    return readSchoolTable({ status: 'manual_mapping_required', origin: 'https://file.invalid', tables: matrices })
  }
  if (extension === 'xlsx') {
    // 在 File 没有 arrayBuffer 方法时注册读取回调，成功返回字节，失败则报告读取错误。
    const buffer = typeof file.arrayBuffer === 'function' ? await file.arrayBuffer().catch(() => { throw new Error(t('import.errors.file-read-failed')) }) : await new Promise<ArrayBuffer>((resolve, reject) => {
      const reader = new FileReader()
      reader.onerror = () => reject(new Error(t('import.errors.file-read-failed')))
      reader.onload = () => resolve(reader.result as ArrayBuffer)
      reader.readAsArrayBuffer(file)
    })
    const bytes = new Uint8Array(buffer)
    let expanded = 0
    const decoder = new TextDecoder()
    let unsafe: Error | undefined
    // 检查每个工作簿条目，拒绝宏和外部链接，并注册分块检查。
    const archive = new Unzip(entry => {
      if (/vbaProject|macrosheets|externalLinks/i.test(entry.name)) { unsafe = new Error(t('import.errors.active-workbook')); return }
      const isXml = /\.xml$|\.rels$/i.test(entry.name)
      let entrySize = 0
      let tail = ''
      // 分块限制解压体积，并检查 XML 中不允许的公式和声明。
      entry.ondata = (error, chunk) => {
        if (error) { unsafe = new Error(t('import.errors.invalid-workbook')); return }
        expanded += chunk.length
        entrySize += chunk.length
        if (expanded > 64 * 1024 * 1024 || entrySize > 16 * 1024 * 1024) {
          unsafe = new Error(t('import.errors.workbook-too-large')); entry.terminate(); return
        }
        if (!isXml) return
        const xml = tail + decoder.decode(chunk)
        if (/<(?:\w+:)?f(?:\s|>|\/)|<!DOCTYPE|<!ENTITY/i.test(xml)) {
          unsafe = new Error(t('import.errors.formula-workbook')); entry.terminate(); return
        }
        tail = xml.slice(-128)
      }
      entry.start()
    })
    archive.register(UnzipInflate)
    for (let offset = 0; offset < bytes.length; offset += 1024) {
      try { archive.push(bytes.subarray(offset, offset + 1024), offset + 1024 >= bytes.length) }
      catch { throw new Error(t('import.errors.invalid-workbook')) }
      if (unsafe) throw unsafe
    }
    const rows = await readXlsxFile(buffer).catch(() => { throw new Error(t('import.errors.invalid-workbook')) })
    return table(rows.map(row => row.map(cell => cell === null ? '' : cell instanceof Date ? cell.toISOString() : String(cell))))
  }
  throw new Error(t('import.errors.unsupported-format'))
}
