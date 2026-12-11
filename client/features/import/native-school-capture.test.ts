// @vitest-environment jsdom
// 在隔离 DOM 中执行原生课表捕获脚本，验证网格坐标及教务协议候选提取。
// 覆盖登录页、隐藏表格、跨框架访问与大小限制，确保不读取凭据或执行页面表达式。
import { afterEach, describe, expect, it, vi } from 'vitest'
import { readFileSync } from 'node:fs'

const script = readFileSync('src-tauri/src/school_table_capture.js', 'utf8')
const extract = new Function('document', 'TextEncoder', 'window', `return (${script}\n)`)
// 用合成页面和会话数据运行原生捕获脚本，返回它实际提取的候选。
function capture(html: string, session: Record<string, unknown> = {}) {
  document.body.innerHTML = html
  Object.defineProperty(document, 'readyState', { configurable: true, value: 'complete' })
  // 让测试 DOM 把无 hidden 属性的元素视为可见，以模拟 WebView 布局。
  vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function(this: Element) {
    return (this.hasAttribute('hidden') ? [] : [{ width: 10, height: 10 }]) as unknown as DOMRectList
  })
  return extract(document, TextEncoder, session)
}
// 每例后恢复布局相关替换并清除测试页面。
afterEach(() => { vi.restoreAllMocks(); document.body.replaceChildren() })

describe('authenticated WebView table extraction', () => {
  it('preserves weekday coordinates across morning and course merged cells', () => {
    const result = capture(`<table>
      <tr><th colspan="2">时间</th><th>星期一</th><th>星期二</th></tr>
      <tr><th rowspan="2">上午</th><th>第1节(08:30-09:15)</th><td rowspan="2">数据库原理\n1-4,6-16周\n1-2节\nHE-401</td><td></td></tr>
      <tr><th>第2节(09:20-10:05)</th><td>网络原理\n1-16周\n2节</td></tr>
    </table>`)
    expect(result.tables[0][0]).toEqual(['时间', '时间', '星期一', '星期二'])
    expect(result.tables[0][2]).toEqual(['上午', '第2节(09:20-10:05)', '数据库原理\n1-4,6-16周\n1-2节\nHE-401', '网络原理\n1-16周\n2节'])
  })
  it('does not misclassify a timetable with a login menu as a login page', () => {
    expect(capture('<a>退出登录</a><table><tr><th>课程</th></tr><tr><td>网络安全</td></tr></table>').tables[0][1]).toEqual(['网络安全'])
  })
  it('rejects a visible login form without exposing its password', () => {
    const result = capture('<input type="password" value="fixture-secret"><table><tr><th>登录</th></tr><tr><td>请登录</td></tr></table>')
    expect(result).toEqual({ error: 'SCHOOL_LOGIN_PAGE' })
  })
  it('bounds amplified merged cells and excludes hidden tables', () => {
    expect(capture('<table hidden><tr><td>hidden</td></tr><tr><td>hidden</td></tr></table>').tables).toEqual([])
    vi.restoreAllMocks()
    expect(capture(`<table><tr><td colspan="100">${'课程'.repeat(3000)}</td></tr><tr><td>empty</td></tr></table>`)).toEqual({ error: 'SCHOOL_CAPTURE_TOO_LARGE' })
  })
})

describe('bounded family session extraction', () => {
  const zfRow = { kcmc: '数据库', xm: '老师', xqj: '1', jcs: '1-2', zcd: '1-16周', cdmc: 'A101' }
  // 将数据包装成教务页面内嵌的 JSON 脚本标签。
  const embedded = (value: unknown) => `<script type="application/json">${JSON.stringify(value)}</script>`

  it('parses JSON-string page globals and strips credentials without evaluating expressions', () => {
    const payload = { token: 'secret-token', kbList: [{ ...zfRow, cookie: 'secret-cookie' }] }
    expect(capture('', { kbxx_json: JSON.stringify(payload) }).protocolData).toEqual({ kbList: [zfRow] })
    vi.restoreAllMocks()
    expect(capture('', { kbxx_json: `JSON.parse(${JSON.stringify(JSON.stringify(payload))})` }).protocolData).toBeUndefined()
  })
  it('recognizes wrapped Zhengfang records rather than protocol labels and removes credentials', () => {
    const result = capture(embedded({ protocol: 'urp', token: 'secret-token', data: [{ kbList: [{ ...zfRow, password: 'secret-password' }] }] }))
    expect(result.protocol).toBe('zhengfang')
    expect(result.protocolData).toEqual({ kbList: [zfRow] })
    expect(JSON.stringify(result)).not.toContain('secret')
    expect(capture(embedded({ protocol: 'zhengfang', kbList: [{ kcmc: 'label only' }] })).protocolData).toBeUndefined()
  })

  it('reads authenticated own page variables without getters or storage', () => {
    // 记录敏感属性取值器是否被调用，若调用则立即抛错。
    const getter = vi.fn(() => { throw new Error('credential getter executed') })
    const session = { kbxx_json: { kbList: [zfRow] } }
    Object.defineProperty(session, 'kbxx', { get: getter })
    expect(capture('', session).protocolData).toEqual({ kbList: [zfRow] })
    expect(getter).not.toHaveBeenCalled()
    vi.restoreAllMocks()
    expect(capture('').protocolData).toBeUndefined()
  })

  it('preserves URP arrangements and Kingosoft empty week positions', () => {
    const urp = { dateList: [{ selectCourseList: [{ courseName: '算法', attendClassTeacher: '李',
      timeAndPlaceList: [{ classDay: 2, classSessions: 3, continuingSession: 2, classWeek: '1011', classroomName: '102' }] }] }] }
    expect(capture(`<script>var kbxx_json = ${JSON.stringify(urp)};</script>`).protocolData).toEqual(urp)
    vi.restoreAllMocks()
    const kingosoft = [null, '', { week1: [{ kcmc: '算法', jcxx: '3-4', skdd: '102', rkjs: '李', cookie: 'secret' }] }]
    const result = capture(embedded(kingosoft))
    expect(result.protocol).toBe('kingosoft')
    expect(result.protocolData.slice(0, 2)).toEqual([null, ''])
    expect(result.protocolData[2].week1[0]).toEqual({ kcmc: '算法', jcxx: '3-4', skdd: '102', rkjs: '李' })
  })

  it('captures all static Qiangzhi weeks but never treats current-week response as complete', () => {
    const course = { courseName: '算法', classTime: '10304', classWeek: '1-4', teacherName: '李' }
    const weeks = [{ data: [{ courses: [course] }] }, { data: [{ courses: [{ ...course, courseName: '晚周课程', classWeek: '8-16' }] }] }]
    expect(capture(embedded({ weeks, token: 'secret' })).protocolData).toEqual({ weeks })
    vi.restoreAllMocks()
    expect(capture(embedded(weeks[0])).protocolData).toBeUndefined()
  })

  it('never executes assignment expressions or exports unrelated page data', () => {
    const execute = vi.fn()
    const result = capture(`<script>window.execute(); var kbxx_json = (() => ${JSON.stringify({ kbList: [zfRow] })})();</script>`, { execute })
    expect(execute).not.toHaveBeenCalled()
    expect(JSON.stringify(result)).not.toContain('execute')
  })

  it('bounds item counts and the complete serialized protocol payload', () => {
    expect(capture(embedded({ kbList: Array.from({ length: 1001 }, () => zfRow) }))).toEqual({ error: 'SCHOOL_CAPTURE_TOO_LARGE' })
    vi.restoreAllMocks()
    expect(capture('', { kbxx_json: { kbList: [{ ...zfRow, kcmc: '课'.repeat(180000) }] } })).toEqual({ error: 'SCHOOL_CAPTURE_TOO_LARGE' })
  })

  it('extracts explicit classic Qiangzhi DOM coordinates without HTML or row guesses', () => {
    const headers = ['时间', '星期一', '星期二', '星期三', '星期四', '星期五', '星期六', '星期日']
    const result = capture(`<table id="kbtable"><tr>${headers.map(day => `<th>${day}</th>`).join('')}</tr>
      <tr><td>上午</td><td><div class="kbcontent">算法<br><font title="老师">李</font><br><font title="教室">102</font><br><font title="周次(节次)">1-16周[3-4节]</font></div></td>${'<td></td>'.repeat(6)}</tr></table>`)
    expect(result.protocolData).toEqual({ courses: [{ kcmc: '算法', xqj: 1, jc: '3-4节', zs: '1-16周', jsmc: '102', jsxm: '李' }] })
    expect(result.tables.length).toBe(1)
  })

  it('uses same-origin child documents while inaccessible frames remain isolated', () => {
    const frame = document.createElement('iframe')
    document.body.replaceChildren(frame)
    const child = frame.contentDocument!
    child.body.innerHTML = embedded({ kbList: [zfRow] })
    Object.defineProperty(child, 'readyState', { configurable: true, value: 'complete' })
    Object.defineProperty(document, 'readyState', { configurable: true, value: 'complete' })
    const result = extract(document, TextEncoder, {})
    expect(result.protocolData).toEqual({ kbList: [zfRow] })
    // 让框架文档的取值器模拟浏览器拒绝跨源访问。
    Object.defineProperty(frame, 'contentDocument', { configurable: true, get() { throw new Error('cross-origin') } })
    expect(extract(document, TextEncoder, {}).protocolData).toBeUndefined()
  })
})
