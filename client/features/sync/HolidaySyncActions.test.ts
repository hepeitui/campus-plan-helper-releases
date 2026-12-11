// @vitest-environment jsdom
// 验证节假日设置的手动强制刷新、缓存保留及请求失败反馈。
// 覆盖修改来源、停用、重置和卸载时的旧响应失效，避免写回过期结果。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, type App } from 'vue'
import HolidaySyncActions from './HolidaySyncActions.vue'
import { emptyHolidaySyncState, loadHolidaySyncState, type HolidaySyncState } from './holidays'
// 提前创建可由用例控制的节假日原生请求替身。
const native = vi.hoisted(() => ({ invoke: vi.fn() }))
// 替换原生接口模块；环境检测固定返回可用，以测试原生请求路径。
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native.invoke }))
let app: App | undefined
const sourceUrl = 'https://example.edu/holidays.json'
const body = JSON.stringify({ days: [{ date: '2026-10-01', name: '国庆节', isOffDay: true }] })
// 等待异步节假日请求链和 Vue 渲染完成后再查看结果。
async function settle() { for (let i = 0; i < 20; i++) await Promise.resolve(); await nextTick() }
// 在节假日设置界面中按文案片段定位操作按钮。
function button(host: HTMLElement, text: string) { return Array.from(host.querySelectorAll('button')).find(item => item.textContent?.includes(text))! }
// 用仍在自动刷新有效期内的缓存挂载组件，供手动刷新等用例使用。
async function mount() {
  const state: HolidaySyncState = { ...emptyHolidaySyncState(), enabled: true, sourceUrl, holidays: [{ date: '2026-01-01', name: '元旦', source: sourceUrl }], lastSuccess: new Date().toISOString(), lastCheckedAt: new Date().toISOString(), checkedSourceUrl: sourceUrl }
  const host = document.createElement('div'); document.body.append(host)
  app = createApp(HolidaySyncActions, { state }); app.mount(host); await settle(); return host
}
// 每个用例从空存储开始，并默认让原生端返回有效的节假日数据。
beforeEach(() => { localStorage.clear(); native.invoke.mockReset(); native.invoke.mockResolvedValue({ body, contentType: 'application/json' }) })
// 卸载设置组件、清空文档内容并释放测试中的应用引用。
afterEach(() => { app?.unmount(); app = undefined; document.body.innerHTML = '' })
it('manually requests twice inside the automatic cache window and removes system-calendar controls', async () => {
  const host = await mount()
  expect(native.invoke).not.toHaveBeenCalled()
  expect(host.textContent).not.toContain('一键添加到系统日历')
  button(host, '手动同步').click(); await settle()
  button(host, '手动同步').click(); await settle()
  expect(native.invoke).toHaveBeenCalledTimes(2)
  expect(loadHolidaySyncState().holidays).toEqual([{ date: '2026-10-01', name: '国庆节', source: sourceUrl }])
})
it.each(['source edit', 'disabled', 'reset', 'unmounted'])('does not persist an obsolete response after %s', async action => {
  const host = await mount()
  let resolve!: (value: { body: string; contentType: string }) => void
  // 将首个响应延迟到状态变化之后，并让后续请求保持未完成。
  native.invoke.mockReturnValueOnce(new Promise(value => { resolve = value })).mockImplementation(() => new Promise(() => {}))
  button(host, '手动同步').click(); await settle()
  if (action === 'source edit') {
    const input = host.querySelector('input')!
    input.value = 'https://example.edu/new.json'; input.dispatchEvent(new Event('input', { bubbles: true })); await settle()
  } else if (action === 'disabled') {
    button(host, '关闭同步').click(); await settle()
  } else if (action === 'reset') {
    button(host, '清除本机缓存').click(); await settle()
  } else { app!.unmount(); app = undefined }
  const before = localStorage.getItem('campus-planner.holiday-sync.v1')
  resolve({ body, contentType: 'application/json' }); await settle()
  expect(localStorage.getItem('campus-planner.holiday-sync.v1')).toBe(before)
  if (action === 'source edit') expect(loadHolidaySyncState().sourceUrl).toBe('https://example.edu/new.json')
  if (action === 'disabled') expect(loadHolidaySyncState().enabled).toBe(false)
})
it('shows request failures without replacing the previous successful cache', async () => {
  const host = await mount()
  native.invoke.mockRejectedValue(new Error('HOLIDAY_TIMEOUT'))
  button(host, '手动同步').click(); await settle()
  expect(host.querySelector('[role=\"alert\"]')?.textContent).toContain('HOLIDAY_TIMEOUT')
  const saved = loadHolidaySyncState()
  expect(saved.holidays).toEqual([{ date: '2026-01-01', name: '元旦', source: sourceUrl }])
  expect(saved.lastSuccess).not.toBeNull()
})
