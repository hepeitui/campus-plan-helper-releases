// 验证 URP、正方、强智和青果的显式协议结构转为统一课程行。
// 覆盖周位图、分段节次、完整周集合和畸形记录，拒绝静默部分导入。
import { describe, expect, it } from 'vitest'
import { detectSchoolProtocol, normalizeSchoolProtocol } from './system-adapters'
import { readSchoolTable } from './file-table'
import { t } from '../../i18n'

const urp = { dateList: [{ selectCourseList: [{ courseName: '数学', attendClassTeacher: '张老师', timeAndPlaceList: [{ classDay: 2, classSessions: 3, continuingSession: 2, classWeek: '10101', campusName: '东区', teachingBuildingName: '一楼', classroomName: '201' }] }] }] }
const zf = { kbList: [{ kcm: '数学', xm: '张老师', xqj: '2', jcs: '3-4,6-7', zcd: '1-5周(单)', cdmc: '201' }] }
describe('verified protocol-family schemas', () => {
  it('decodes URP nested arrangements and exact bitmap weeks', () => {
    expect(detectSchoolProtocol(urp)).toBe('urp')
    expect(normalizeSchoolProtocol(urp).rows).toEqual([['数学', '2', '3', '4', '1,3,5', '张老师', '东区一楼201']])
  })
  it('expands explicit Zhengfang section segments', () => {
    const result = normalizeSchoolProtocol(zf)
    expect(result.errors).toEqual([])
    expect(result.rows.map(row => row.slice(1, 5))).toEqual([['2', '3', '4', '1,3,5'], ['2', '6', '7', '1,3,5']])
  })
  it('preserves Kingosoft semester-week bucket positions', () => {
    const result = normalizeSchoolProtocol([null, '', { week2: [{ kcmc: '数学', jcxx: '3-4', rkjs: '张老师', skdd: '201' }] }])
    expect(result.rows).toEqual([['数学', '2', '3', '4', '3', '张老师', '201']])
  })
  it('normalizes explicit semantic Qiangzhi DOM extraction', () => {
    expect(normalizeSchoolProtocol({ courses: [{ kcmc: '数学', xqj: 2, jc: '0304', zs: '1-5周(单)', jsxm: '张老师', jsmc: '201' }] }, 'qiangzhi').rows).toEqual([['数学', '2', '3', '4', '1,3,5', '张老师', '201']])
  })
  it('supports complete Qiangzhi mobile response collections, not current-week snapshots', () => {
    const response = { data: [{ courses: [{ courseName: '数学', teacherName: '张老师', classroomNub: '201', classTime: '20304', classWeek: '1-3,5' }] }] }
    expect(normalizeSchoolProtocol({ weeks: [response, response] }).rows).toEqual([['数学', '2', '3', '4', '1,2,3,5', '张老师', '201']])
    expect(normalizeSchoolProtocol(response).errors[0]?.message).toContain(t('import.system.qiangzhi-incomplete'))
  })
  it('rejects all rows when any schedule is malformed, without silent partial import', () => {
    const result = normalizeSchoolProtocol({ kbList: [...zf.kbList, { ...zf.kbList[0], jcs: '未知' }] })
    expect(result.rows).toEqual([])
    expect(result.errors[0]?.message).toContain('未导入任何记录')
    expect(normalizeSchoolProtocol(urp, 'zhengfang').errors[0]?.message).toContain('不匹配')
    expect(normalizeSchoolProtocol({ secret: 'not a schedule' }).errors).toHaveLength(1)
  })
  it('dispatches HTTPS protocol captures and preserves legacy table arrays', () => {
    expect(readSchoolTable({ status: 'manual_mapping_required', origin: 'https://jw.example.edu.cn', tables: [], protocolData: urp }).detectedType).toBe('URP')
    expect(readSchoolTable({ status: 'manual_mapping_required', origin: 'https://jw.example.edu.cn', tables: [[['课程名'], ['数学']]] }).rows).toEqual([['数学']])
    expect(() => readSchoolTable({ status: 'manual_mapping_required', origin: 'http://jw.example.edu.cn', tables: [] })).toThrow('HTTPS')
  })
})
