// SPDX-License-Identifier: AGPL-3.0-or-later
// 定义表格导入各阶段共用的行、映射、捕获和预览契约。
// 提供表头识别、星期解析及稳定序列化，使读取与预览共享一致的字段语义。
import type { ImportDraft } from '../../shared/domain/contracts'
import type { Semester } from '../../shared/domain/academic'
import type { SchoolProtocol } from './system-adapters'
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
const fieldHeaders: Record<ImportField, string[]> = {
  title: ['课程名', '课程名称', '课程', 'title'], weekday: ['星期', 'weekday'],
  startSection: ['开始节次', 'startSection'], endSection: ['结束节次', 'endSection'],
  weeks: ['教学周', '周次', 'weeks'], teacher: ['教师', '任课教师', 'teacher'],
  location: ['地点', '教室', 'location'], externalId: ['稳定排课 ID', 'externalId'],
}
// 按已知中英文表头别名定位各导入字段的首个匹配列。
export function automaticMapping(input: ImportTable): ColumnMapping {
  const mapping: ColumnMapping = {}
  for (const field of Object.keys(fieldHeaders) as ImportField[]) {
    const index = input.headers.findIndex(header => fieldHeaders[field].includes(header.trim()))
    if (index >= 0) mapping[field] = index
  }
  return mapping
}
// 将矩阵首行作为表头，为空白列生成编号，并保留解析错误。
export function table(matrix: string[][], errors: RowError[] = []): ImportTable {
  if (!matrix.length) return { headers: [], rows: [], errors: [...errors, { row: 1, field: 'file', message: t('import.errors.empty-table') }] }
  return { headers: matrix[0]!.map((value, i) => value.trim() || t('import.column-number', { index: i + 1 })), rows: matrix.slice(1), errors }
}
// 按固定的对象键顺序递归序列化，供去重和稳定标识使用。
export function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`
  if (value && typeof value === 'object') return `{${Object.entries(value).sort(([a], [b]) => a.localeCompare(b)).map(([key, v]) => `${JSON.stringify(key)}:${canonical(v)}`).join(',')}}`
  return JSON.stringify(value) ?? 'null'
}
// 将中文星期或数字文本转成星期数值，范围由调用方校验。
export function weekday(value: string): number {
  const chinese = value.replace(/^(星期|周)/, '')
  const found = ['一', '二', '三', '四', '五', '六', '日'].indexOf(chinese === '天' ? '日' : chinese)
  return found >= 0 ? found + 1 : Number(value)
}
