// @vitest-environment jsdom
// SPDX-License-Identifier: AGPL-3.0-or-later
// 以合成 CSV、HTML、XLSX 和教务表格验证离线读取至课程预览的业务链路。
// 覆盖重导身份、来源歧义、合并单元格与真实作息冲突，确保拒绝不完整或危险输入。
import { describe, expect, it } from 'vitest'
import { zipSync, strToU8 } from 'fflate'
import { webcrypto } from 'node:crypto'
import { buildImportPreview } from './import-preview'
import { readImportFile, readSchoolTable } from './file-table'
import type { ColumnMapping } from './table-model'
import { parseNcst } from './ncst'
import type { Semester } from '../../shared/domain/academic'
import type { Workspace, Command } from '../../shared/domain/contracts'
import { t } from '../../i18n'
Object.defineProperty(globalThis, 'crypto', { value: webcrypto, configurable: true })
const semester: Semester = { id: 'semester-test', name: 'Synthetic test semester', timezone: 'Asia/Shanghai', week1Monday: '2026-09-07', weekCount: 16, sections: [{ section: 1, start: '08:00', end: '08:50' }, { section: 2, start: '09:00', end: '09:50' }] }
// 为每次导入测试创建独立的空工作区，避免课程记录相互影响。
const workspace = (): Workspace => ({ workspaceId: '8d477aad-54c9-41d4-9709-30274853b469', workspaceRevision: 0, deviceId: 'test-device', entities: [], settings: { xxtEnabled: false } })
const mapping: ColumnMapping = { title: 0, weekday: 1, startSection: 2, endSection: 3, weeks: 4 }
const options = { sourceKey: 'synthetic-fixture' }
// 使用兼容 File 的测试样本，避免依赖 jsdom 对 File.arrayBuffer 的支持。
function file(name: string, body: string | Uint8Array): File {
  const bytes = typeof body === 'string' ? new TextEncoder().encode(body) : body
  // 模拟文件的两个读取方法：一个解码为文本，一个返回独立的字节缓冲区。
  return { name, size: bytes.length, text: async () => new TextDecoder().decode(bytes), arrayBuffer: async () => bytes.slice().buffer } as File
}
// 将草稿命令写入测试工作区，模拟保存后的状态供重导比对。
function apply(target: Workspace, commands: Command[]) {
  for (const command of commands) {
    target.entities = target.entities.filter(entity => entity.id !== command.id)
    target.entities.push({ id: command.id, kind: command.kind, revision: 1, versions: [{ versionId: 'test:1', clock: { test: 1 }, deleted: command.deleted, payload: command.payload }] })
  }
}
// OOXML 文件包完全由测试构造，不是从登录后的教务系统获取的样本。
// 构造最小 XLSX 样本，可选添入公式来检验拒绝行为。
function workbook(formula = false): Uint8Array {
  const cells = [['title', 'weekday', 'start', 'end', 'weeks'], ['Test course', '2', '1', '2', '1-8周(单)']]
  const sheet = `<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>${cells.map((row, r) => `<row r="${r + 1}">${row.map((value, c) => `<c r="${String.fromCharCode(65 + c)}${r + 1}" t="inlineStr">${formula && r === 1 && c === 0 ? '<f>HYPERLINK("https://invalid.test")</f>' : ''}<is><t>${value}</t></is></c>`).join('')}</row>`).join('')}</sheetData></worksheet>`
  const entries = {
    '[Content_Types].xml': strToU8('<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>'),
    '_rels/.rels': strToU8('<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>'),
    'xl/workbook.xml': strToU8('<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Synthetic test" sheetId="1" r:id="rId1"/></sheets></workbook>'),
    'xl/_rels/workbook.xml.rels': strToU8('<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>'),
    'xl/worksheets/sheet1.xml': strToU8(sheet),
  }
  // jsdom 的 Uint8Array 和 Node 的 TextEncoder 输出来自不同的 JavaScript 执行环境。
  // fflate 用 instanceof Uint8Array 判断 ZIP 条目是否为文件，因此要统一每个条目的类型，
  // 否则会把字节数据当成目录，导致 OOXML 部件的路径丢失。
  return zipSync(Object.fromEntries(Object.entries(entries).map(([name, bytes]) => [name, Uint8Array.from(bytes)])))
}
describe('offline import consumer behavior (synthetic fixtures)', () => {
  it('maps CSV, normalizes odd weeks and reports invalid rows without committing', async () => {
    const input = await readImportFile(file('test.csv', 'name,day,start,end,weeks\nTest course,周二,1,2,1-8周(单)\n,9,1,3,99'))
    const preview = await buildImportPreview(input, mapping, semester, workspace(), options)
    expect(preview.rows[0]!.payload.weeks).toEqual([1, 3, 5, 7])
    expect(preview.errors.map(error => error.field)).toEqual(expect.arrayContaining(['title', 'weekday', 'sections', 'weeks']))
    expect(preview.draft).toBeNull()
  })
  it('identifies an empty source header by its column ordinal', async () => {
    const input = await readImportFile(file('test.csv', ' ,day,start,end,weeks\nTest course,2,1,2,1'))
    expect(input.headers[0]).toBe(t('import.column-number', { index: 1 }))
    expect(input.rows[0]).toEqual(['Test course', '2', '1', '2', '1'])
  })
  it('reads inert HTML table text without script content or resource loading', async () => {
    const input = await readImportFile(file('test.html', '<script>throw Error("executed")</script><img src="https://invalid.test/a"><table><tr><th>name</th><th>day</th><th>start</th><th>end</th><th>weeks</th></tr><tr><td>Safe<script>bad()</script></td><td>2</td><td>1</td><td>2</td><td>1,3</td></tr></table>'))
    expect(input.rows[0]![0]).toBe('Safe')
    expect((await buildImportPreview(input, mapping, semester, workspace(), options)).rows[0]!.payload.weeks).toEqual([1, 3])
  })
  it('reads synthetic XLSX and rejects formulas before cached values are imported', async () => {
    const bytes = workbook()
    // read-excel-file 的浏览器版本使用 FileReader，因此这里传入真正的 Blob/File 对象。
    const input = await readImportFile(new File([Uint8Array.from(bytes).buffer], 'synthetic-test.xlsx'))
    expect(input.rows[0]![0]).toBe('Test course')
    await expect(readImportFile(file('formula.xlsx', workbook(true)))).rejects.toThrow(t('import.errors.formula-workbook'))
  })
  it('reimports with zero additions and preserves exceptions and local task/course metadata', async () => {
    const input = await readImportFile(file('test.csv', 'name,day,start,end,weeks\nTest course,2,1,2,1-8周(单)'))
    const target = workspace()
    const first = await buildImportPreview(input, mapping, semester, target, options)
    expect(first.settings?.action).toBe('add')
    expect(first.draft!.commands.map(command => command.kind)).toEqual(['semester', 'course'])
    apply(target, first.draft!.commands)
    const course = target.entities.find(entity => entity.kind === 'course')!
    course.versions[0]!.payload!.notes = 'local notes'
    course.versions[0]!.payload!.reminders = [{ minutesBefore: 10 }]
    apply(target, [{ id: 'exception', kind: 'course_exception', deleted: false, payload: { courseId: course.id, kind: 'cancel', originalDate: '2026-09-08' } }, { id: 'task', kind: 'task', deleted: false, payload: { title: 'Local task', status: 'done', projectId: 'project', notes: 'keep' } }])
    const before = JSON.stringify(target.entities.filter(entity => entity.kind !== 'course' && entity.kind !== 'source_binding'))
    const again = await buildImportPreview(input, mapping, { ...semester, id: 'unused-new-anchor' }, target, options)
    expect(again.settings?.action).toBe('unchanged')
    expect(again.settings?.anchor.id).toBe(semester.id)
    expect(again.rows.map(row => row.action)).toEqual(['unchanged'])
    expect(again.draft!.commands).toEqual([])
    expect(again.rows[0]!.payload.notes).toBe('local notes')
    expect(JSON.stringify(target.entities.filter(entity => entity.kind !== 'course' && entity.kind !== 'source_binding'))).toBe(before)
    const omitted = await buildImportPreview({ ...input, rows: [] }, mapping, semester, target, options)
    expect(omitted.draft!.commands).toEqual([])
    const disabled = await buildImportPreview({ ...input, rows: [] }, mapping, semester, target, { ...options, disableIds: [course.id] })
    expect(disabled.draft!.commands).toEqual([{ id: course.id, kind: 'course', deleted: true, payload: null }])
    const changed = await buildImportPreview(input, mapping, { ...semester, week1Monday: '2026-09-14', sections: [{ section: 1, start: '08:10', end: '09:00' }, semester.sections[1]!] }, target, options)
    expect(changed.settings?.action).toBe('update')
    expect(changed.draft!.commands.map(command => command.kind)).toEqual(['semester', 'course'])
    expect(changed.rows[0]!.entityId).toBe(course.id)
    apply(target, changed.draft!.commands)
    expect(target.entities.filter(entity => entity.kind === 'semester')).toHaveLength(1)
    expect(target.entities.filter(entity => entity.kind === 'course')).toHaveLength(1)
    expect(course.versions[0]!.payload!.notes).toBe('local notes')
    expect(target.entities.find(entity => entity.id === 'task')!.versions[0]!.payload!.status).toBe('done')
    expect(target.entities.find(entity => entity.id === 'exception')!.versions[0]!.payload!.originalDate).toBe('2026-09-08')
  })
  it('requires explicit choice for ambiguous candidates and detects duplicate rows', async () => {
    const input = await readImportFile(file('test.csv', 'name,day,start,end,weeks\nTest course,2,1,2,1'))
    const target = workspace()
    const first = await buildImportPreview(input, mapping, semester, target, options)
    const payload = first.rows[0]!.payload
    apply(target, ['a', 'b'].map(id => ({ id, kind: 'course', deleted: false, payload: { ...payload, id } })))
    const ambiguous = await buildImportPreview(input, mapping, semester, target, options)
    expect(ambiguous.candidates[0]!.entityIds).toEqual(['a', 'b'])
    expect(ambiguous.draft).toBeNull()
    const selected = await buildImportPreview(input, mapping, semester, target, { ...options, associations: { 2: 'a' } })
    expect(selected.rows[0]!.entityId).toBe('a')
    const duplicate = await buildImportPreview({ ...input, rows: [...input.rows, ...input.rows] }, mapping, semester, workspace(), options)
    expect(duplicate.errors[0]!.field).toBe('identity')
  })
  it('uses explicit legacy source choice without selecting the first unrelated anchor', async () => {
    const input = await readImportFile(file('test.csv', 'name,day,start,end,weeks\nTest course,2,1,2,1'))
    const target = workspace()
    apply(target, [
      { id: 'unrelated', kind: 'semester', deleted: false, payload: { ...semester, id: 'unrelated', name: 'Other source' } },
      { id: semester.id, kind: 'semester', deleted: false, payload: { ...semester } },
    ])
    const preview = await buildImportPreview(input, mapping, semester, target, options)
    expect(preview.settings?.anchor.id).toBe(semester.id)
    expect(preview.settings?.action).toBe('update')
    apply(target, preview.draft!.commands)
    const repeated = await buildImportPreview(input, mapping, { ...semester, id: 'new-id' }, target, options)
    expect(repeated.draft!.commands).toEqual([])
    expect(repeated.rows[0]!.entityId).toBe(preview.rows[0]!.entityId)
    expect(target.entities.find(entity => entity.id === 'unrelated')!.versions[0]!.payload!.name).toBe('Other source')
  })
  it('rejects missing timetable and non-Monday anchors without producing commands', async () => {
    const input = await readImportFile(file('test.csv', 'name,day,start,end,weeks\nTest course,2,1,2,1'))
    const missing = await buildImportPreview(input, mapping, { ...semester, sections: [] }, workspace(), options)
    expect(missing.errors).toEqual([expect.objectContaining({
      field: 'sections',
      message: expect.stringContaining('缺少第 1、2 节真实时间'),
    })])
    expect(missing.errors[0]!.message).toContain('Test course')
    expect(missing.draft).toBeNull()
    const nonMonday = await buildImportPreview(input, mapping, { ...semester, week1Monday: '2026-09-08' }, workspace(), options)
    expect(nonMonday.errors).toEqual([expect.objectContaining({ field: 'settings' })])
    expect(nonMonday.draft).toBeNull()
  })
  it('uses deterministic workspace namespaced authenticated IDs across devices', async () => {
    const input = await readImportFile(file('test.csv', 'name,day,start,end,weeks,id\nTest course,2,1,2,1,stable-42'))
    const authenticated = { platform: 'test', issuerOrigin: 'https://example.test', accountKey: 'a'.repeat(64) }
    const a = await buildImportPreview(input, { ...mapping, externalId: 5 }, semester, workspace(), { ...options, authenticated })
    const b = await buildImportPreview(input, { ...mapping, externalId: 5 }, semester, workspace(), { sourceKey: 'other-file', authenticated })
    expect(a.rows[0]!.entityId).toBe(b.rows[0]!.entityId)
  })
  it('never guesses a successful school adapter from login or unknown markup', () => {
    expect(() => parseNcst({ url: 'https://xjw1.ncst.edu.cn/login', html: '<input type="password">' }, semester)).toThrow('SCHOOL_LOGIN_REQUIRED')
    expect(() => parseNcst({ url: 'https://xjw1.ncst.edu.cn/student/courseSelect/courseSelectResult/index', html: '<table></table>', authenticated: true }, semester)).toThrow('SCHOOL_FORMAT_UNSUPPORTED')
  })
  it('expands a school timetable grid from the matching weekday cells', () => {
    const input=readSchoolTable({status:'manual_mapping_required',origin:'https://xjw1.ncst.edu.cn',tables:[[['节次/时间','星期一','星期二'],['第1节','高等数学\n1-16周',''],['第2节','','英语\n1-16周']]]},0)
    expect(input.headers.slice(0,5)).toEqual(['课程名','星期','开始节次','结束节次','周次'])
    expect(input.rows).toEqual(expect.arrayContaining([['高等数学','1','1','1','1-16周','',''],['英语','2','2','2','1-16周','','']]))
  })
  it('automatically imports the screenshot-shaped NCST grid with no user mapping', async () => {
    const course = '数据库原理与应用C_03\n曹如梅*\n1-4,6-16周\n1-2节\n曹妃甸校区HE座 HE-401'
    const capture = { status: 'manual_mapping_required' as const, origin: 'https://xjw1.ncst.edu.cn', tables: [
      [['学生信息', '学号'], ['示例', '000000']],
      [
        ['2026年秋季学期课表'],
        ['', '', '星期一', '星期二', '星期三', '星期四', '星期五', '星期六', '星期日'],
        ['上午', '第1节(08:30-09:15)', course, course, '', '', '', '', ''],
        ['上午', '第2节(09:20-10:05)', course, course, '', '', '', '', ''],
        ['下午', '第1节(08:30-09:15)', course.replace('1-4,6-16周', '5周'), '', '', '', '', '', ''],
        ['下午', '第2节(09:20-10:05)', course.replace('HE-401', 'HE-402'), '', '', '', '', '', ''],
      ],
    ] }
    const input = readSchoolTable(capture)
    const preview = await buildImportPreview(input, {}, semester, workspace(), options)
    expect(input.recognizedGrid).toBe(true)
    expect(input.rows).toHaveLength(4)
    expect(preview.errors).toEqual([])
    expect(preview.rows).toHaveLength(4)
    expect(preview.rows[0]!.payload).toMatchObject({
      title: '数据库原理与应用C_03', weekday: 1,
      weeks: [1, 2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16],
      teacher: null, location: '曹妃甸校区HE座 HE-401',
      importDetails: expect.stringContaining('曹如梅*'),
    })
    expect(preview.rows[1]!.payload.weekday).toBe(2)
    const first = preview.rows[0]!.payload
    const timetable = preview.settings!.anchor.sections
    expect({
      start: timetable.find(slot => slot.section === first.startSection)?.start,
      end: timetable.find(slot => slot.section === first.endSection)?.end,
    }).toEqual({ start: '08:30', end: '10:05' })
    expect(preview.rows[2]!.payload.weeks).toEqual([5])
    expect(preview.rows[3]!.payload.location).toBe('曹妃甸校区HE座 HE-402')
    expect(preview.draft?.commands.filter(command => command.kind === 'course')).toHaveLength(4)
    expect(workspace().entities).toEqual([])
  })
  it('reports missing teaching weeks instead of guessing them for a recognized course', async () => {
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://xjw1.ncst.edu.cn', tables: [
      [['', '', '星期一', '星期二'], ['上午', '第1节(08:30-09:15)', '数据库原理\n1-2节', '']],
    ] })
    const preview = await buildImportPreview(input, {}, semester, workspace(), options)
    expect(preview.draft).toBeNull()
    expect(preview.errors).toEqual(expect.arrayContaining([expect.objectContaining({ field: 'weeks', message: expect.stringContaining('未显示教学周') })]))
    expect(preview.errors.some(error => error.message.includes('请选择必需列'))).toBe(false)
  })
  it('gives a nontechnical recovery action for unsupported captured tables', async () => {
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://xjw1.ncst.edu.cn', tables: [[['学生', '学号'], ['示例', '000000']]] })
    const preview = await buildImportPreview(input, {}, semester, workspace(), options)
    expect(preview.draft).toBeNull()
    expect(preview.errors[0]?.message).toBe(t('import.errors.unrecognized-table'))
  })
  it('combines repeated merged cells using adjacent row periods when the cell omits sections', async () => {
    const course = '高等数学\n1-16周'
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://xjw1.ncst.edu.cn', tables: [
      [['时间', '时间', '星期一', '星期二'], ['上午', '第1节', course, ''], ['上午', '第2节', course, '']],
    ] })
    expect(input.rows).toEqual([['高等数学', '1', '1', '2', '1-16周', '', '']])
    expect((await buildImportPreview(input, {}, semester, workspace(), options)).errors).toEqual([])
  })
  it('does not silently assign weekdays from an unexpanded merged-cell capture', async () => {
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://xjw1.ncst.edu.cn', tables: [
      [['时间', '时间', '星期一', '星期二'], ['上午', '第1节', '高等数学\n1-16周'], ['第2节', '英语\n1-16周']],
    ] })
    const preview = await buildImportPreview(input, {}, semester, workspace(), options)
    expect(preview.rows).toEqual([])
    expect(preview.draft).toBeNull()
    expect(preview.errors[0]?.message).toContain('无法确定课程对应星期')
  })
  it('aggregates missing ninth through twelfth sections without inventing time', async () => {
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', tables: [
      [['节次', '星期一', '星期二'], ['第9-10节', '晚课甲\n1-16周', ''], ['第11-12节', '', '晚课乙\n1-16周']],
    ] })
    const preview = await buildImportPreview(input, {}, { ...semester, sections: [] }, workspace(), options)
    expect(preview.errors).toHaveLength(1)
    expect(preview.errors[0]).toMatchObject({ field: 'sections', message: expect.stringContaining('9、10、11、12') })
    expect(preview.errors[0]!.message).toContain('晚课甲')
    expect(preview.errors[0]!.message).toContain('晚课乙')
    expect(preview.draft).toBeNull()
  })
  it('shares HTML grid source times and preserves identity when source times are corrected', async () => {
    // 生成包含可调开课时间的 HTML 网格，用于比较作息更正前后的导入。
    const html = (start: string) => `<table><tr><td>资料</td></tr></table><table><tr><th>时间</th><th>星期一</th><th>星期二</th></tr><tr><td>第9-10节</td><td>晚课<br>无标签名字<br>1-16周<br>${start}-20:35</td><td></td></tr></table>`
    const input = await readImportFile(file('grid.html', html('19:00')))
    const target = workspace()
    const first = await buildImportPreview(input, {}, { ...semester, sections: [] }, target, options)
    expect(first.errors).toEqual([])
    expect(first.rows[0]!.payload.importDetails).toContain('无标签名字')
    apply(target, first.draft!.commands)
    const course = target.entities.find(entity => entity.kind === 'course')!
    course.versions[0]!.payload!.notes = '保留备注'
    const corrected = await readImportFile(file('grid.html', html('19:10')))
    const again = await buildImportPreview(corrected, {}, first.settings!.anchor, target, options)
    expect(again.errors).toEqual([])
    expect(again.rows[0]!.entityId).toBe(first.rows[0]!.entityId)
    expect(again.rows[0]!.payload.notes).toBe('保留备注')
    expect(again.settings!.anchor.sections.find(slot => slot.section === again.rows[0]!.payload.startSection)?.start).toBe('19:10')
    expect(first.settings!.anchor.sections).toEqual(expect.arrayContaining([{ section: 1, start: '19:00', end: '20:35' }]))
  })
  it('uses sibling single-section schedules but never splits a combined interval', async () => {
    const grid = [['节次', '星期一', '星期二'], ['第9-10节', '晚课\n1-16周', '']]
    // 将同一课表与不同的同页作息搭配，模拟用户读取教务表格。
    const capture = (schedule: string[][]) => readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', tables: [schedule, grid] })
    const good = await buildImportPreview(capture([['第9节', '19:00-19:45'], ['第10节', '19:50-20:35']]), {}, { ...semester, sections: [] }, workspace(), options)
    expect(good.errors).toEqual([])
    const bad = await buildImportPreview(capture([['第9-10节', '19:00-20:35']]), {}, { ...semester, sections: [] }, workspace(), options)
    expect(bad.errors[0]!.field).toBe('sections')
  })
  it('expands HTML rowspans and takes the complete course interval across source period rows', async () => {
    const input = await readImportFile(file('merged.html', '<table><tr><th>时间</th><th>星期一</th><th>星期二</th></tr><tr><td>第1节(08:30-09:15)</td><td rowspan="2">数据库<br>曹老师<br>1-16周<br>1-2节</td><td></td></tr><tr><td>第2节(09:20-10:05)</td><td></td></tr></table>'))
    const preview = await buildImportPreview(input, {}, { ...semester, sections: [] }, workspace(), options)
    expect(preview.errors).toEqual([])
    expect(preview.rows).toHaveLength(1)
    const course = preview.rows[0]!.payload
    expect(preview.settings!.anchor.sections.find(slot => slot.section === course.startSection)).toMatchObject({ start: '08:30', end: '10:05' })
  })
  it('keeps different source times for the same period number without overwriting existing slots', async () => {
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', tables: [
      [['时间', '星期一', '星期二'], ['第1节(08:30-09:15)', '甲\n1-16周', ''], ['第1节(14:00-14:45)', '', '乙\n1-16周']],
    ] })
    const preview = await buildImportPreview(input, {}, semester, workspace(), options)
    expect(preview.errors).toEqual([])
    const starts = preview.rows.map(row => preview.settings!.anchor.sections.find(slot => slot.section === row.payload.startSection)?.start)
    expect(starts).toEqual(['08:30', '14:00'])
    expect(preview.settings!.anchor.sections.slice(0, 2)).toEqual(semester.sections)
  })
  it('enriches protocol records with matching grid times before confirmed manual slots', async () => {
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', protocolData: { kbList: [{ kcm: '数学', xqj: '1', jcs: '1-2', zcd: '1-16', xm: '', cdmc: '' }] }, tables: [
      [['节次', '星期一', '星期二'], ['第1节', '数学\n1-16周\n08:30-10:05', ''], ['第2节', '数学\n1-16周\n08:30-10:05', '']],
    ] })
    const preview = await buildImportPreview(input, {}, semester, workspace(), options)
    expect(preview.errors).toEqual([])
    expect(preview.settings!.anchor.sections.find(slot => slot.section === preview.rows[0]!.payload.startSection)).toMatchObject({ start: '08:30', end: '10:05' })
    expect(input.rows[0]).toEqual(['数学', '1', '1', '2', '1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16', '', ''])
  })
  it('uses independent source schedules for protocol records without borrowing another course interval', async () => {
    const capture = { status: 'manual_mapping_required' as const, origin: 'https://school.test', protocolData: { kbList: [{ kcm: '数学', xqj: '1', jcs: '1-2', zcd: '1-16' }] }, tables: [
      [['节次', '星期一', '星期二'], ['第1-2节', '其他课程\n1-16周\n14:00-15:35', '']],
    ] }
    expect((await buildImportPreview(readSchoolTable(capture), {}, { ...semester, sections: [] }, workspace(), options)).draft).toBeNull()
    const input = readSchoolTable({ ...capture, tables: [...capture.tables, [['第1节', '08:30-09:15'], ['第2节', '09:20-10:05']]] })
    const preview = await buildImportPreview(input, {}, semester, workspace(), options)
    expect(preview.errors).toEqual([])
    expect(preview.settings!.anchor.sections.find(slot => slot.section === preview.rows[0]!.payload.startSection)).toMatchObject({ start: '08:30', end: '10:05' })
  })
  it('keeps complete body times while merging adjacent implicit course sections', async () => {
    const course = '数学\n1-16周\n08:30-10:05'
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', tables: [
      [['节次', '星期一', '星期二'], ['第1节(08:30-09:15)', course, ''], ['第2节(09:20-09:55)', course, '']],
    ] })
    const preview = await buildImportPreview(input, {}, { ...semester, sections: [] }, workspace(), options)
    expect(preview.errors).toEqual([])
    expect(preview.settings!.anchor.sections.find(slot => slot.section === preview.rows[0]!.payload.startSection)).toMatchObject({ start: '08:30', end: '10:05' })
  })
  it.each([
    { name: 'missing final time', headings: ['第1节(08:30-09:15)', '第2节'] },
    { name: 'missing middle time', headings: ['第1节(08:30-09:15)', '第2节', '第3节(10:20-11:05)'] },
    { name: 'overlapping time', headings: ['第1节(08:30-09:15)', '第2节(09:10-09:55)'] },
    { name: 'reversed time', headings: ['第1节(10:30-11:15)', '第2节(09:20-10:05)'] },
  ])('rejects incomplete merged heading intervals: $name', async ({ headings }) => {
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', tables: [
      [['节次', '星期一', '星期二'], ...headings.map(heading => [heading, '数学\n1-16周', ''])],
    ] })
    const preview = await buildImportPreview(input, {}, { ...semester, sections: [] }, workspace(), options)
    expect(preview.draft).toBeNull()
    expect(preview.errors.some(error => error.field === 'sections')).toBe(true)
  })
  it('requires every section of explicit heading-only ranges and rejects conflicting middle periods', async () => {
    for (const headings of [
      ['第1节(08:30-09:15)', '第3节(10:20-11:05)'],
      ['第1节(08:30-09:15)', '第2节(09:20-10:05)', '第2节(09:30-10:15)', '第3节(10:20-11:05)'],
    ]) {
      const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', tables: [
        [['节次', '星期一', '星期二'], ...headings.map(heading => [heading, '数学\n1-16周\n1-3节', ''])],
      ] })
      const preview = await buildImportPreview(input, {}, { ...semester, sections: [] }, workspace(), options)
      expect(preview.draft).toBeNull()
      expect(preview.errors.some(error => error.field === 'sections')).toBe(true)
    }
  })
  it('rejects contradictory matching protocol grid times and schedules despite confirmed manual slots', async () => {
    const protocolData = { kbList: [{ kcm: '数学', xqj: '1', jcs: '1-2', zcd: '1-16' }] }
    for (const tables of [
      [
        [['节次', '星期一', '星期二'], ['第1-2节', '数学\n1-16周\n08:30-10:05', '']],
        [['节次', '星期一', '星期二'], ['第1-2节', '数学\n1-16周\n14:00-15:35', '']],
      ],
      [[['第1节', '08:30-09:15'], ['第1节', '08:40-09:25'], ['第2节', '09:30-10:15']]],
    ]) {
      const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', protocolData, tables })
      const preview = await buildImportPreview(input, {}, semester, workspace(), options)
      expect(preview.draft).toBeNull()
      expect(preview.errors.some(error => error.field === 'sections')).toBe(true)
    }
  })
  it('keeps protocol reimport identity when matching source grid times change', async () => {
    // 保持协议课程不变，仅修改匹配网格的时间来构造重导输入。
    const capture = (start: string) => readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', protocolData: { kbList: [{ kcm: '数学', xqj: '1', jcs: '1-2', zcd: '1-16' }] }, tables: [
      [['节次', '星期一', '星期二'], ['第1-2节', `数学\n1-16周\n${start}-10:05`, '']],
    ] })
    const target = workspace()
    const first = await buildImportPreview(capture('08:30'), {}, semester, target, options)
    apply(target, first.draft!.commands)
    const again = await buildImportPreview(capture('08:40'), {}, first.settings!.anchor, target, options)
    expect(again.errors).toEqual([])
    expect(again.rows[0]!.entityId).toBe(first.rows[0]!.entityId)
    expect(again.settings!.anchor.sections.find(slot => slot.section === again.rows[0]!.payload.startSection)).toMatchObject({ start: '08:40', end: '10:05' })
  })
  it('uses the full ordered heading interval for adjacent implicit course sections', async () => {
    const input = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://school.test', tables: [
      [['节次', '星期一', '星期二'], ['第1节(08:30-09:15)', '数学\n1-16周', ''], ['第2节(09:20-10:05)', '数学\n1-16周', ''], ['第3节(10:20-11:05)', '数学\n1-16周', '']],
    ] })
    const preview = await buildImportPreview(input, {}, semester, workspace(), options)
    expect(preview.errors).toEqual([])
    expect(preview.rows).toHaveLength(1)
    expect(preview.settings!.anchor.sections.find(slot => slot.section === preview.rows[0]!.payload.startSection)).toMatchObject({ start: '08:30', end: '11:05' })
  })
})
