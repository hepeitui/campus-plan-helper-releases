// @vitest-environment jsdom
// 验证认证页面协议数据经过原生捕获、表格归一后可生成课程预览。
// 以各教务家族的合成页面贯通真实解析链路，核对课程周次及学期关联。
import { afterEach, describe, expect, it, vi } from 'vitest'
import { readFileSync } from 'node:fs'
import { buildImportPreview } from './import-preview'
import { readSchoolTable } from './file-table'
import type { Semester } from '../../shared/domain/academic'
import type { Workspace } from '../../shared/domain/contracts'

const script = readFileSync('src-tauri/src/school_table_capture.js', 'utf8')
const semester: Semester = {
  id: '10000000-0000-4000-8000-000000000001', name: '协议合成课表', timezone: 'Asia/Shanghai',
  week1Monday: '2026-09-07', weekCount: 20,
  sections: [{ section: 3, start: '10:30', end: '11:15' }, { section: 4, start: '11:20', end: '12:05' }],
}
const workspace: Workspace = {
  workspaceId: '10000000-0000-4000-8000-000000000002', deviceId: '10000000-0000-4000-8000-000000000003',
  workspaceRevision: 0, entities: [], settings: { xxtEnabled: false },
}
// 每种协议用例结束后恢复 DOM 替身并清空合成页面。
afterEach(() => { vi.restoreAllMocks(); document.body.replaceChildren() })

describe('authenticated protocol capture through course preview', () => {
  it.each([
    { protocol: 'urp', data: { dateList: [{ selectCourseList: [{ courseName: '数学', attendClassTeacher: '张老师', timeAndPlaceList: [{ classDay: 2, classSessions: 3, continuingSession: 2, classWeek: '10101', classroomName: '201' }] }] }] } },
    { protocol: 'zhengfang', data: { kbList: [{ kcm: '数学', xm: '张老师', xqj: '2', jcs: '3-4', zcd: '1-5周(单)', cdmc: '201' }] } },
    { protocol: 'kingosoft', data: [{ week2: [{ kcmc: '数学', jcxx: '3-4', rkjs: '张老师', skdd: '201' }] }, null, { week2: [{ kcmc: '数学', jcxx: '3-4', rkjs: '张老师', skdd: '201' }] }, '', { week2: [{ kcmc: '数学', jcxx: '3-4', rkjs: '张老师', skdd: '201' }] }] },
    { protocol: 'qiangzhi', data: { weeks: [{ data: [{ courses: [{ courseName: '数学', teacherName: '张老师', classroomNub: '201', classTime: '20304', classWeek: '1,3,5' }] }] }] } },
  ])('$protocol produces dated course previews without manual field mapping', async ({ protocol, data }) => {
    document.body.innerHTML = `<script type="application/json">${JSON.stringify(data)}</script>`
    Object.defineProperty(document, 'readyState', { configurable: true, value: 'complete' })
    const extracted = new Function('document', 'TextEncoder', `return (${script}\n)`)(document, TextEncoder)
    expect(extracted.protocol).toBe(protocol)
    const table = readSchoolTable({ status: 'manual_mapping_required', origin: 'https://jw.example.edu.cn', ...extracted })
    const preview = await buildImportPreview(table, {}, semester, workspace, { sourceKey: '协议合成课表' })
    expect(preview.errors).toEqual([])
    expect(preview.rows.map(row => ({ title: row.payload.title, weekday: row.payload.weekday, start: row.payload.startSection, end: row.payload.endSection, teacher: row.payload.teacher, room: row.payload.location }))).toEqual(
      Array.from({ length: protocol === 'kingosoft' ? 3 : 1 }, () => ({ title: '数学', weekday: 2, start: 3, end: 4, teacher: '张老师', room: '201' })),
    )
    expect([...new Set(preview.rows.flatMap(row => Array.isArray(row.payload.weeks) ? row.payload.weeks.filter((week): week is number => typeof week === 'number') : []))].sort()).toEqual([1, 3, 5])
    expect(preview.draft?.commands.some(command => command.kind === 'course')).toBe(true)
  })
})
