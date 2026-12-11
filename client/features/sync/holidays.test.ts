// @vitest-environment jsdom
// 验证节假日 JSON、ICS、默认来源回退及原生和浏览器传输选择。
// 覆盖跨年缓存、手动强刷、失败保留旧数据与常见节日合并，不把未发布年份视为全量失败。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { emptyHolidaySyncState, holidaySourceUrls, loadHolidaySyncState, parseHolidayPayload, syncHolidaySources, type HolidaySyncState } from './holidays'
// 提前创建可在浏览器与原生环境之间切换的请求替身。
const native = vi.hoisted(() => ({ available: false, invoke: vi.fn() }))
// 模拟原生接口模块；环境判断按用例配置选择传输路径。
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => native.available, invoke: native.invoke }))
const payload = JSON.stringify({ year: 2026, days: [
  { name: '国庆节', date: '2026-10-01', isOffDay: true },
  { name: '国庆节', date: '2026-10-10', isOffDay: false },
  { name: '无效日期', date: '2026-02-30', isOffDay: true },
] })
// 用预备的节假日数据生成带 JSON 内容类型的新响应。
const response = () => new Response(payload, { headers: { 'content-type': 'application/json' } })
// 提供已启用、尚未填充数据的默认节假日状态。
const enabled = (): HolidaySyncState => ({ ...emptyHolidaySyncState(), enabled: true })
// 固定测试时钟并清空存储，默认从无原生接口的环境开始。
beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(new Date('2026-11-28T09:00:00Z')); localStorage.clear(); native.available = false; native.invoke.mockReset() })
// 恢复真实时钟和被替换的全局变量，避免污染其他用例。
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals() })
it('loads the published year without failing when next year is unpublished, excluding workdays and invalid dates', async () => {
  const fetcher = vi.fn<typeof fetch>().mockResolvedValueOnce(response()).mockResolvedValue(new Response('', { status: 404 }))
  const result = await syncHolidaySources(enabled(), fetcher, localStorage)
  expect(result.lastError).toBeNull()
  expect(result.holidays).toContainEqual({ date: '2026-10-01', name: '国庆节', source: 'https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/2026.json' })
  expect(result.holidays).toContainEqual(expect.objectContaining({ date: '2026-03-03', name: '元宵节' }))
  expect(result.holidays).toContainEqual(expect.objectContaining({ date: '2027-02-20', name: '元宵节' }))
  expect(result.holidays.some(day => day.date === '2026-10-10' && day.name === '国庆节')).toBe(false)
  expect(fetcher.mock.calls.map(call => call[0])).toEqual([
    'https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/2026.json',
    'https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/2027.json',
    'https://raw.githubusercontent.com/NateScarlet/holiday-cn/master/2027.json',
  ])
})
it('falls back within the same year rather than merging historical providers', async () => {
  const fetcher = vi.fn<typeof fetch>().mockResolvedValueOnce(new Response('', { status: 502 })).mockResolvedValueOnce(response()).mockResolvedValue(new Response('', { status: 404 }))
  const result = await syncHolidaySources(enabled(), fetcher)
  expect(result.lastError).toBeNull()
  expect(result.holidays.find(day => day.date === '2026-10-01' && day.name === '国庆节')?.source).toBe('https://raw.githubusercontent.com/NateScarlet/holiday-cn/master/2026.json')
})
it('uses native IPC instead of CSP-blocked WebView fetch, while preserving injected transport', async () => {
  native.available = true
  native.invoke.mockResolvedValue({ body: payload, contentType: 'application/json' })
  const browserFetch = vi.fn().mockRejectedValue(new Error('Failed to fetch'))
  vi.stubGlobal('fetch', browserFetch)
  const state = { ...enabled(), sourceUrl: 'https://example.edu/holidays.json' }
  expect((await syncHolidaySources(state)).lastError).toBeNull()
  expect(native.invoke).toHaveBeenCalledWith('fetch_holiday_source', { url: state.sourceUrl })
  expect(browserFetch).not.toHaveBeenCalled()
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(response())
  await syncHolidaySources(state, fetcher)
  expect(fetcher).toHaveBeenCalledOnce()
  expect(native.invoke).toHaveBeenCalledOnce()
})
it('uses real browser fetch for custom ICS and preserves custom URLs', async () => {
  const url = 'https://example.edu/calendar.ics'
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(new Response('BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART;VALUE=DATE:20261001\nSUMMARY:校庆\nEND:VEVENT\nEND:VCALENDAR'))
  vi.stubGlobal('fetch', fetcher)
  const result = await syncHolidaySources({ ...enabled(), sourceUrl: url })
  expect(result.holidays).toEqual([{ date: '2026-10-01', name: '校庆', source: url }])
  expect(result.sourceUrl).toBe(url)
  expect(native.invoke).not.toHaveBeenCalled()
  expect(() => parseHolidayPayload('BEGIN:VEVENT\nDTSTART:20260230\nSUMMARY:无效\nEND:VEVENT', url)).toThrow('未找到有效节假日日期')
})
it('throttles automatic success but forces manual requests and invalidates the cache when changing sources', async () => {
  // 每次刷新都返回新的响应，便于只比较缓存与强刷的请求次数。
  const fetcher = vi.fn<typeof fetch>().mockImplementation(async () => response())
  let state = { ...enabled(), sourceUrl: 'https://example.edu/a.json' }
  state = await syncHolidaySources(state, fetcher)
  await syncHolidaySources(state, fetcher)
  expect(fetcher).toHaveBeenCalledTimes(1)
  state = await syncHolidaySources(state, fetcher, undefined, { force: true })
  await syncHolidaySources(state, fetcher, undefined, { force: true })
  expect(fetcher).toHaveBeenCalledTimes(3)
  await syncHolidaySources({ ...state, sourceUrl: 'https://example.edu/b.json' }, fetcher)
  expect(fetcher).toHaveBeenCalledTimes(4)
})
it('keeps previous holidays and success timestamp on failure, recording the real error', async () => {
  const previous = { ...enabled(), sourceUrl: 'https://example.edu/a.json', holidays: [{ date: '2026-01-01', name: '元旦', source: 'old' }], lastSuccess: '2026-01-01T00:00:00Z' }
  const result = await syncHolidaySources(previous, vi.fn<typeof fetch>().mockRejectedValue(new Error('offline')), localStorage)
  expect(result.holidays).toEqual(previous.holidays)
  expect(result.lastSuccess).toBe(previous.lastSuccess)
  expect(result.lastError).toBe('offline')
  expect(loadHolidaySyncState(localStorage)).toMatchObject(result)
})
it('migrates only known defaults and resolves current and next years at request time', () => {
  localStorage.setItem('campus-planner.holiday-sync.v1', JSON.stringify({ sourceUrl: 'https://raw.githubusercontent.com/NateScarlet/holiday-cn/master/2026.json' }))
  vi.setSystemTime(new Date('2027-01-01T09:00:00Z'))
  expect(loadHolidaySyncState().sourceUrl).toBe('https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/2027.json')
  expect(holidaySourceUrls()).toEqual(['https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/2027.json', 'https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/2028.json'])
  localStorage.setItem('campus-planner.holiday-sync.v1', JSON.stringify({ sourceUrl: 'https://example.edu/custom.json' }))
  expect(loadHolidaySyncState().sourceUrl).toBe('https://example.edu/custom.json')
})

it('refreshes a recent statutory-only default cache and keeps coincident festivals distinct', async () => {
  vi.setSystemTime(new Date('2020-09-30T09:00:00Z'))
  const sourceUrl = holidaySourceUrls()[0]!
  const state = { ...enabled(), sourceUrl, checkedSourceUrl: sourceUrl, lastCheckedAt: new Date().toISOString(), holidays: [{ date: '2020-10-01', name: '国庆节', source: sourceUrl }] }
  // 模拟只含法定国庆节的来源，用来检查同日的中秋节是否另外保留。
  const fetcher = vi.fn<typeof fetch>().mockImplementation(async () => new Response(JSON.stringify({ days: [{ date: '2020-10-01', name: '国庆节', isOffDay: true }] })))
  const result = await syncHolidaySources(state, fetcher)
  expect(fetcher).toHaveBeenCalled()
  expect(result.holidays.filter(day => day.date === '2020-10-01').map(day => day.name).sort()).toEqual(['中秋节', '国庆节'])
  expect(result.holidays).toContainEqual(expect.objectContaining({ date: '2020-01-24', name: '除夕' }))
  const calls = fetcher.mock.calls.length
  await syncHolidaySources(result, fetcher)
  expect(fetcher).toHaveBeenCalledTimes(calls)
})

it('refreshes across New Year within the seven-day cache window', async () => {
  vi.setSystemTime(new Date('2026-12-31T09:00:00Z'))
  // 根据所请求地址的年份生成对应元旦，模拟跨年的来源更新。
  const fetcher = vi.fn<typeof fetch>().mockImplementation(async input => {
    const year = String(input).slice(-9, -5)
    return new Response(JSON.stringify({ days: [{ date: `${year}-01-01`, name: '元旦', isOffDay: true }] }))
  })
  const previous = await syncHolidaySources(enabled(), fetcher)
  vi.setSystemTime(new Date('2027-01-01T09:00:00Z'))
  const result = await syncHolidaySources(previous, fetcher)
  expect(fetcher).toHaveBeenCalledTimes(4)
  expect(result.holidays).toContainEqual(expect.objectContaining({ date: '2028-02-09', name: '元宵节' }))
  expect(result.holidays.some(day => day.date.startsWith('2026-'))).toBe(false)
})

it('merges common festivals through the native default-source transport', async () => {
  native.available = true
  native.invoke.mockResolvedValue({ body: payload, contentType: 'application/json' })
  const browserFetch = vi.fn().mockRejectedValue(new Error('WebView transport must not run'))
  vi.stubGlobal('fetch', browserFetch)
  const result = await syncHolidaySources(enabled())
  expect(result.lastError).toBeNull()
  expect(result.holidays).toContainEqual(expect.objectContaining({ date: '2026-09-10', name: '教师节' }))
  expect(result.holidays).toContainEqual(expect.objectContaining({ date: '2026-08-19', name: '七夕节' }))
  expect(native.invoke).toHaveBeenCalledWith('fetch_holiday_source', { url: holidaySourceUrls()[0] })
  expect(browserFetch).not.toHaveBeenCalled()
})
