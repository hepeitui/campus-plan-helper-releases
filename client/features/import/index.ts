// SPDX-License-Identifier: AGPL-3.0-or-later
import Papa from 'papaparse'
import { parse } from 'parse5'
import readXlsxFile from 'read-excel-file'
import { Unzip, UnzipInflate } from 'fflate'
import { v4, v5 } from 'uuid'
import type { Command, Entity, ImportDraft, Workspace } from '../../shared/native'
import { parseWeeks, validateSemester, type Semester } from '../../shared/domain/academic'
import { normalizeSchoolProtocol, type SchoolProtocol } from './system-adapters'
import { t } from '../../i18n'

export type ImportField = 'title' | 'weekday' | 'startSection' | 'endSection' | 'weeks' | 'teacher' | 'location' | 'externalId'
export type ColumnMapping = Partial<Record<ImportField, number>>
export interface RowError { row: number; field: string; message: string; context?: string }
export interface ImportTable { headers: string[]; rows: string[][]; errors: RowError[]; recognizedGrid?: boolean; detectedType?: string; sectionTimes?: Semester['sections']; rowMetadata?: Array<{ label?: string; details?: string; time?: { start: string; end: string } }> }
export interface ImportOptions {
  sourceKey: string
  associations?: Record<number, string>
  disableIds?: string[]
  authenticated?: { platform: string; issuerOrigin: string; accountKey: string }
}
export interface FileImportPreview {
  settings: { action: 'add' | 'update' | 'unchanged'; anchor: Semester } | null
  rows: Array<{ row: number; payload: Record<string, unknown>; entityId: string; action: 'add' | 'update' | 'unchanged' }>
  errors: RowError[]
  candidates: Array<{ row: number; entityIds: string[] }>
  draft: ImportDraft | null
}
export interface ManualSchoolCapture { status: 'manual_mapping_required'; origin: string; tables: string[][][]; protocol?: SchoolProtocol; protocolData?: unknown }
export function readSchoolTable(capture: ManualSchoolCapture, tableIndex = -1): ImportTable {
  let origin: URL
  try { origin = new URL(capture.origin) } catch { throw new Error(t('import.errors.invalid-origin')) }
  if (capture.status !== 'manual_mapping_required' || origin.protocol !== 'https:' || origin.username || origin.password || origin.origin !== capture.origin || !Number.isInteger(tableIndex) || !Array.isArray(capture.tables)) throw new Error(t('import.errors.capture-required'))
  if (tableIndex === -1) {
    if (capture.protocolData !== undefined) {
      const input = normalizeSchoolProtocol(capture.protocolData, capture.protocol)
      const grids = capture.tables.filter(matrix => gridHeader(matrix) >= 0).map(schoolGridTable).filter(candidate => !candidate.errors.some(error => error.field === 'file'))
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
function gridHeader(matrix: string[][]): number {
  return matrix.findIndex(row => new Set(row.filter(cell => /^(?:星期|周)[一二三四五六日天]$/.test(cell.trim())).map(cell => weekday(cell.trim()))).size >= 2)
}
function clockRange(value: string): { start: string; end: string } | undefined {
  const match = value.match(/(?<!\d)([0-2]\d:[0-5]\d)\s*[-~～—–至]\s*([0-2]\d:[0-5]\d)(?!\d)/)
  if (!match || match[1]! >= match[2]! || match[1]! >= '24:00' || match[2]! >= '24:00') return undefined
  return { start: match[1]!, end: match[2]! }
}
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
const fieldHeaders: Record<ImportField, string[]> = {
  title: ['课程名', '课程名称', '课程', 'title'], weekday: ['星期', 'weekday'],
  startSection: ['开始节次', 'startSection'], endSection: ['结束节次', 'endSection'],
  weeks: ['教学周', '周次', 'weeks'], teacher: ['教师', '任课教师', 'teacher'],
  location: ['地点', '教室', 'location'], externalId: ['稳定排课 ID', 'externalId'],
}
function automaticMapping(input: ImportTable): ColumnMapping {
  const mapping: ColumnMapping = {}
  for (const field of Object.keys(fieldHeaders) as ImportField[]) {
    const index = input.headers.findIndex(header => fieldHeaders[field].includes(header.trim()))
    if (index >= 0) mapping[field] = index
  }
  return mapping
}
const MAX_BYTES = 16 * 1024 * 1024
const required: ImportField[] = ['title', 'weekday', 'startSection', 'endSection', 'weeks']
const forbidden: Record<string, true> = { script: true, style: true, iframe: true, object: true, template: true }
type HtmlNode = { nodeName: string; value?: string; childNodes?: HtmlNode[]; attrs?: Array<{ name: string; value: string }> }
function text(node: HtmlNode): string {
  if (forbidden[node.nodeName]) return ''
  if (node.nodeName === 'br') return '\n'
  const value = node.nodeName === '#text' ? node.value ?? '' : (node.childNodes ?? []).map(text).join('')
  return /^(?:p|div|li)$/.test(node.nodeName) ? `${value}\n` : value
}
function descendants(node: HtmlNode, name: string): HtmlNode[] {
  if (forbidden[node.nodeName]) return []
  return (node.childNodes ?? []).flatMap(child => child.nodeName === name ? [child] : descendants(child, name))
}
function htmlMatrix(node: HtmlNode): string[][] {
  const matrix: string[][] = []
  for (const [rowIndex, row] of descendants(node, 'tr').entries()) {
    const output = matrix[rowIndex] ??= []
    let column = 0
    for (const cell of (row.childNodes ?? []).filter(child => child.nodeName === 'td' || child.nodeName === 'th')) {
      while (output[column] !== undefined) column++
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
function table(matrix: string[][], errors: RowError[] = []): ImportTable {
  if (!matrix.length) return { headers: [], rows: [], errors: [...errors, { row: 1, field: 'file', message: t('import.errors.empty-table') }] }
  return { headers: matrix[0]!.map((value, i) => value.trim() || t('import.column-number', { index: i + 1 })), rows: matrix.slice(1), errors }
}
/** Pure parsers: HTML is never attached to a DOM; workbook formulas/macros are rejected. */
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
    const archive = new Unzip(entry => {
      if (/vbaProject|macrosheets|externalLinks/i.test(entry.name)) { unsafe = new Error(t('import.errors.active-workbook')); return }
      const isXml = /\.xml$|\.rels$/i.test(entry.name)
      let entrySize = 0
      let tail = ''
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
function active(entity: Entity): Record<string, unknown> | null {
  const first = entity.versions[0]
  if (!first || first.deleted || !first.payload) return null
  if (entity.versions.some(version => version.deleted !== first.deleted || canonical(version.payload) !== canonical(first.payload))) return null
  return first.payload
}
function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`
  if (value && typeof value === 'object') return `{${Object.entries(value).sort(([a], [b]) => a.localeCompare(b)).map(([key, v]) => `${JSON.stringify(key)}:${canonical(v)}`).join(',')}}`
  return JSON.stringify(value) ?? 'null'
}
async function hash(value: unknown): Promise<string> {
  return Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(canonical(value))))).map(byte => byte.toString(16).padStart(2, '0')).join('')
}
function weekday(value: string): number {
  const chinese = value.replace(/^(星期|周)/, '')
  const found = ['一', '二', '三', '四', '五', '六', '日'].indexOf(chinese === '天' ? '日' : chinese)
  return found >= 0 ? found + 1 : Number(value)
}
export async function buildImportPreview(input: ImportTable, mapping: ColumnMapping, semester: Semester, workspace: Workspace, options: ImportOptions): Promise<FileImportPreview> {
  const result: FileImportPreview = { rows: [], errors: [...input.errors], candidates: [], draft: null, settings: null }
  mapping = { ...automaticMapping(input), ...mapping }
  const fail = (row: number, field: string, message: string) => result.errors.push({ row, field, message, ...(row >= 2 ? { context: input.rowMetadata?.[row - 2]?.label ?? input.rows[row - 2]?.[mapping.title ?? -1] } : {}) })
  const known = workspace.entities.filter(entity => entity.kind === 'semester').map(entity => ({ entity, payload: active(entity) }))
  const associated = known.filter(item => item.payload?.importSourceKey === options.sourceKey.trim())
  if (associated.length > 1) { fail(1, 'sourceKey', t('import.errors.multiple-source-semesters')); return result }
  const selected = associated[0] ?? known.find(item => item.entity.id === semester.id)
  if (selected && !selected.payload) { fail(1, 'settings', t('import.errors.settings-conflict')); return result }
  const confirmedSections = semester.sections
  semester = { ...selected?.payload, ...semester, id: selected?.entity.id ?? semester.id, importSourceKey: options.sourceKey.trim(), sections: ((selected?.payload?.sections as Semester['sections'] | undefined) ?? semester.sections).map(section => ({ ...section })) }
  if (!options.sourceKey.trim() || options.sourceKey.trim().length > 256) fail(1, 'sourceKey', t('import.errors.source-name'))
  if (!input.recognizedGrid && required.some(field => mapping[field] === undefined)) {
    fail(1, 'mapping', t('import.errors.unrecognized-table'))
  }
  for (const field of required) if (!Number.isInteger(mapping[field]) || mapping[field]! < 0 || mapping[field]! >= input.headers.length) fail(1, field, t('import.errors.required-column', { field: t(`import.fields.${field}`) }))
  const indexes = Object.values(mapping)
  if (new Set(indexes).size !== indexes.length) fail(1, 'mapping', t('import.errors.duplicate-columns'))
  const auth = options.authenticated
  if (auth) {
    try {
      if (!/^[a-f0-9]{64}$/i.test(auth.accountKey) || new URL(auth.issuerOrigin).protocol !== 'https:' || !auth.platform.trim()) fail(1, 'source', t('import.errors.invalid-source-identity'))
    } catch { fail(1, 'source', t('import.errors.invalid-source-identity')) }
  }
  if (result.errors.length) return result
  const courses = workspace.entities.filter(entity => entity.kind === 'course').map(entity => ({ entity, payload: active(entity) })).filter(item => item.payload)
  const bindings = workspace.entities.filter(entity => entity.kind === 'source_binding').map(active).filter(value => value !== null)
  const commands: Command[] = []
  const resolved = new Map<number, { start: string; end: string }>()
  const missing = new Set<number>(), affected = new Set<string>()
  for (const [index, cells] of input.rows.entries()) {
    const start = Number(cells[mapping.startSection ?? -1]), end = Number(cells[mapping.endSection ?? -1])
    if (!Number.isInteger(start) || !Number.isInteger(end) || start < 1 || end < start || end > 100) continue
    const explicit = input.rowMetadata?.[index]?.time
    if (explicit) {
      if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(explicit.start) || !/^([01]\d|2[0-3]):[0-5]\d$/.test(explicit.end) || explicit.start >= explicit.end) fail(index + 2, 'sections', t('import.errors.invalid-course-time'))
      else resolved.set(index, explicit)
      continue
    }
    const source = new Map(confirmedSections.map(slot => [slot.section, slot]))
    for (const slot of input.sectionTimes ?? []) source.set(slot.section, slot)
    const absent = Array.from({ length: end - start + 1 }, (_, offset) => start + offset).filter(number => !source.has(number))
    if (absent.length) { absent.forEach(number => missing.add(number)); affected.add(cells[mapping.title ?? -1] || t('import.unnamed-course')); continue }
    const slots = Array.from({ length: end - start + 1 }, (_, offset) => source.get(start + offset)!)
    if (slots.some((slot, offset) => slot.start >= slot.end || (offset > 0 && slot.start < slots[offset - 1]!.end))) { fail(index + 2, 'sections', t('import.errors.overlapping-times')); continue }
    resolved.set(index, { start: slots[0]!.start, end: slots[slots.length - 1]!.end })
  }
  if (missing.size) fail(1, 'sections', t('import.errors.missing-section-times', { sections: [...missing].sort((a, b) => a - b).join('、'), courses: [...affected].join('、') }))
  const allocated = new Map<string, number>()
  for (const time of [...resolved.values()].sort((a, b) => `${a.start}/${a.end}`.localeCompare(`${b.start}/${b.end}`))) {
    const key = `${time.start}/${time.end}`
    if (allocated.has(key)) continue
    let slot = semester.sections.find(slot => slot.start === time.start && slot.end === time.end)
    if (!slot) {
      const section = Array.from({ length: 100 }, (_, index) => index + 1).find(number => !semester.sections.some(slot => slot.section === number))
      if (section === undefined) { fail(1, 'sections', t('import.errors.too-many-times')); continue }
      slot = { section, ...time }; semester.sections.push(slot)
    }
    allocated.set(key, slot.section)
  }
  semester.sections.sort((a, b) => a.section - b.section)
  if (!result.errors.length) {
    try { validateSemester(semester) } catch { fail(1, 'settings', t('import.errors.invalid-settings')) }
  }
  const settingsAction = selected ? canonical(selected.payload) === canonical(semester) ? 'unchanged' : 'update' : 'add'
  result.settings = { action: settingsAction, anchor: semester }
  if (settingsAction !== 'unchanged') commands.push({ id: semester.id, kind: 'semester', deleted: false, payload: { ...semester } })
  const seen = new Set<string>()
  for (let index = 0; index < input.rows.length; index++) {
    const cells = input.rows[index]!, row = index + 2
    if (cells.every(cell => !cell.trim())) continue
    const get = (field: ImportField) => mapping[field] === undefined ? '' : (cells[mapping[field]!] ?? '').trim()
    const before = result.errors.length
    const day = weekday(get('weekday')), start = /^\d+$/.test(get('startSection')) ? Number(get('startSection')) : NaN, end = /^\d+$/.test(get('endSection')) ? Number(get('endSection')) : NaN
    if (!get('title')) fail(row, 'title', t('import.errors.name-required'))
    if (!Number.isInteger(day) || day < 1 || day > 7) fail(row, 'weekday', t('import.errors.weekday-range'))
    if (!Number.isInteger(start) || !Number.isInteger(end) || start > end || start < 1 || end > 100) fail(row, 'sections', t('import.errors.section-range'))
    let weeks: number[] = []
    try { if (!get('weeks')) throw new Error('missing'); weeks = parseWeeks(get('weeks'), semester.weekCount) } catch { fail(row, 'weeks', get('weeks') ? t('import.errors.invalid-weeks') : t('import.errors.missing-weeks', { title: get('title') })) }
    if (result.errors.length !== before || !resolved.has(index)) continue
    const externalId = get('externalId') || null
    const imported = { semesterId: semester.id, source: 'file', externalId, title: get('title'), teacher: get('teacher') || null, location: get('location') || null, weekday: day, startSection: start, endSection: end, weeks }
    const businessKey = canonical([semester.id, auth && externalId ? auth.platform : options.sourceKey, externalId ? ['external', externalId] : ['local', imported]])
    const accountKey = auth?.accountKey
    const bindingId = auth ? v5(canonical(['binding', accountKey, businessKey]), workspace.workspaceId) : `file:${await hash([options.sourceKey, businessKey])}`
    const existingBinding = auth ? bindings.find(binding => binding.id === bindingId) : undefined
    if (auth && workspace.entities.some(entity => entity.id === bindingId) && !existingBinding) { fail(row, 'identity', t('import.errors.binding-conflict')); continue }
    const choice = options.associations?.[row]
    const exactLocal = !auth ? workspace.entities.filter(entity => entity.kind === 'course' && entity.versions.some(version => version.payload?.sourceId === bindingId)) : []
    if (exactLocal.length > 1 && !choice) { result.candidates.push({ row, entityIds: exactLocal.map(entity => entity.id) }); continue }
    let entityId = typeof existingBinding?.entityId === 'string' ? existingBinding.entityId : exactLocal.length === 1 ? exactLocal[0]!.id : undefined
    if (!entityId && choice && choice !== 'new') {
      if (!courses.some(course => course.entity.id === choice && course.payload!.semesterId === semester.id)) { fail(row, 'association', t('import.errors.association-unavailable')); continue }
      entityId = choice
    }
    if (!entityId && choice !== 'new') {
      const candidates = courses.filter(course => course.payload!.semesterId === semester.id && course.payload!.title === imported.title && course.payload!.teacher === imported.teacher && course.payload!.weekday === day && course.payload!.startSection === start && course.payload!.endSection === end && (!externalId?.startsWith('shiguang:') || course.payload!.externalId === externalId))
      if (candidates.length === 1) entityId = candidates[0]!.entity.id
      else if (candidates.length > 1) { result.candidates.push({ row, entityIds: candidates.map(candidate => candidate.entity.id) }); continue }
    }
    entityId ??= auth && externalId ? v5(canonical(['course', accountKey, businessKey]), workspace.workspaceId) : v4()
    if (seen.has(bindingId) || seen.has(entityId)) { fail(row, 'identity', t('import.errors.duplicate-course')); continue }
    seen.add(bindingId); seen.add(entityId)
    const existing = workspace.entities.find(entity => entity.id === entityId)
    const prior = existing ? active(existing) : null
    if (existing && (!prior || existing.kind !== 'course')) { fail(row, 'identity', t('import.errors.target-conflict')); continue }
    const sourceId = typeof prior?.sourceId === 'string' ? prior.sourceId : bindingId
    const time = resolved.get(index)!, slot = allocated.get(`${time.start}/${time.end}`)
    if (slot === undefined) continue
    const originalStart = semester.sections.find(item => item.section === start), originalEnd = semester.sections.find(item => item.section === end)
    const unchangedTime = originalStart?.start === time.start && originalEnd?.end === time.end
    const payload = { ...prior, ...imported, startSection: unchangedTime ? start : slot, endSection: unchangedTime ? end : slot, ...(input.rowMetadata?.[index]?.details ? { importDetails: input.rowMetadata[index]!.details } : {}), id: entityId, sourceId }
    const action = prior ? canonical(prior) === canonical(payload) ? 'unchanged' : 'update' : 'add'
    result.rows.push({ row, payload, entityId, action })
    if (action !== 'unchanged') commands.push({ id: entityId, kind: 'course', deleted: false, payload })
    if (auth && !existingBinding) commands.push({ id: bindingId, kind: 'source_binding', deleted: false, payload: { id: bindingId, platform: auth.platform, issuerOrigin: auth.issuerOrigin, accountKey, entityId, businessKey, sourceId, entityKind: 'course' } })
  }
  for (const id of new Set(options.disableIds ?? [])) {
    const target = courses.find(course => course.entity.id === id)
    if (!target || target.payload!.semesterId !== semester.id || seen.has(id)) fail(1, 'disable', t('import.errors.invalid-disable-target'))
    else commands.push({ id, kind: 'course', deleted: true, payload: null })
  }
  if (!result.errors.length && !result.candidates.length) result.draft = { workspaceId: workspace.workspaceId, generation: options.sourceKey, fingerprint: await hash({ input, mapping, semester, options }), commands }
  return result
}
