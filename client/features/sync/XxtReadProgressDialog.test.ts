// @vitest-environment jsdom
// 验证学习通读取弹窗反映真实阶段、耗时、取消结算和保存结果。
// 覆盖单飞、迟到通道、工作区切换、错误脱敏及焦点约束，不把请求取消当作已取消。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App } from 'vue'
import XxtReadProgressDialog from './XxtReadProgressDialog.vue'
import { previewXxtSync, syncXxtNow } from './xxt-native'
import type { XxtReadProgress } from './xxt-read-progress'
// 提前创建学习通原生命令的测试替身，供模拟模块使用。
const ipc = vi.hoisted(() => ({ invoke: vi.fn() }))
const workspace = ref({ workspaceId: 'one' })
// 替换工作区模块；获取函数只提供可切换的测试工作区。
vi.mock('../../shared/state/workspace', () => ({ useWorkspace: () => ({ workspace }) }))
// 替换原生接口；环境检测固定为原生，模拟通道的默认消息处理器为空操作。
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: ipc.invoke, Channel: class { onmessage: (value: XxtReadProgress) => void = () => {} } }))
let app: App
let resolve: (value: unknown) => void
let reject: (reason: unknown) => void
let args: { operationId: string; onProgress: { onmessage: (value: XxtReadProgress) => void } }
// 等待异步原生响应及紧接着的 Vue 渲染。
async function settle() { await Promise.resolve(); await nextTick() }
// 向当前测试通道发送一条带默认计数的进度，允许用例覆盖所需字段。
function progress(patch: Partial<XxtReadProgress> = {}) {
  args.onProgress.onmessage({ operationId: args.operationId, sequence: 1, stage: 'assignments', coursesRead: 2, coursesTotal: 5, assignmentsRead: 4, examsRead: 1, noticesRead: 3, noticePagesRead: 2, cancellable: true, ...patch })
}
// 取得弹窗当前唯一的操作按钮，用于点击或核对状态。
function button() { return document.querySelector('button')! }
// 重置工作区，准备可手动结算的原生读取，并挂载进度弹窗。
beforeEach(() => {
  workspace.value = { workspaceId: 'one' }
  // 模拟原生命令：取消立即获准，读取则保存通道并等待用例决定结果。
  ipc.invoke.mockImplementation((command, parameters) => {
    if (command === 'cancel_xxt_read') return Promise.resolve(true)
    args = parameters
    return new Promise((yes, no) => { resolve = yes; reject = no })
  })
  vi.spyOn(HTMLElement.prototype, 'getClientRects').mockReturnValue({ length: 1 } as DOMRectList)
  const host = document.createElement('div'); document.body.append(host)
  app = createApp(XxtReadProgressDialog); app.mount(host)
})
// 卸载弹窗、清空页面，并还原原生调用和 DOM 测量替身。
afterEach(() => { app.unmount(); document.body.innerHTML = ''; vi.restoreAllMocks(); ipc.invoke.mockReset() })
it('opens immediately, shows actual progress and elapsed time, rejects overlap and closes only on resolution', async () => {
  vi.useFakeTimers()
  const pending = previewXxtSync(['assignments'], true)
  await nextTick()
  expect(document.querySelector('[role="dialog"]')).not.toBeNull()
  expect(document.querySelector('progress')?.hasAttribute('value')).toBe(false)
  expect(document.activeElement?.getAttribute('role')).toBe('dialog')
  await expect(syncXxtNow()).rejects.toThrow('正在进行')
  progress(); await nextTick()
  expect(document.querySelector('progress')?.getAttribute('value')).toBe('2')
  expect(document.body.textContent).toContain('2 / 5')
  expect(document.body.textContent).toContain('作业4')
  progress({ sequence: 0, assignmentsRead: 900 }); progress({ operationId: 'old', sequence: 99, assignmentsRead: 800 }); await nextTick()
  expect(document.body.textContent).not.toContain('900'); expect(document.body.textContent).not.toContain('800')
  vi.advanceTimersByTime(3000); await nextTick(); expect(document.body.textContent).toContain('已用时 3 秒')
  resolve({ preview: {} }); await pending; await nextTick()
  expect(document.querySelector('[role="dialog"]')).toBeNull()
  progress({ sequence: 100 }); await nextTick(); expect(document.querySelector('[role="dialog"]')).toBeNull()
  vi.useRealTimers()
})
it('retains provider failure as an alert without leaking error content, and Escape closes it', async () => {
  const pending = syncXxtNow().catch(error => error)
  reject(new Error('https://private.example/account')); await pending; await nextTick()
  expect(document.querySelector('[role="alert"]')?.textContent).toContain('读取失败')
  expect(document.body.textContent).not.toContain('private.example')
  document.querySelector('[role="dialog"]')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
  await nextTick(); expect(document.querySelector('[role="dialog"]')).toBeNull()
})
it('waits for real cancellation settlement and reports cancellation distinctly', async () => {
  const pending = previewXxtSync(['exams'], false).catch(error => error)
  await nextTick(); button().click(); await settle()
  expect(ipc.invoke).toHaveBeenLastCalledWith('cancel_xxt_read', { operationId: args.operationId })
  expect(button().disabled).toBe(true)
  expect(document.body.textContent).toContain('正在取消')
  reject('XXT_READ_CANCELLED'); await pending; await nextTick()
  expect(document.body.textContent).toContain('已取消读取')
  expect(document.querySelector('[role="alert"]')).toBeNull()
  button().click(); await nextTick()
})
it('adopts actual success even after cancellation and disables cancellation during saving', async () => {
  const pending = syncXxtNow()
  await nextTick(); button().click(); await settle()
  progress({ stage: 'saving', cancellable: false }); await nextTick()
  expect(button().disabled).toBe(true)
  resolve({ workspace: { workspaceId: 'one' } }); expect(await pending).toEqual({ workspace: { workspaceId: 'one' } })
  await nextTick(); expect(document.querySelector('[role="dialog"]')).toBeNull()
})
it('does not cancel on Escape while saving and traps Tab even without an enabled action', async () => {
  const pending = syncXxtNow(); progress({ stage: 'saving', cancellable: false }); await nextTick()
  const dialog = document.querySelector('[role="dialog"]')!
  const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true }); dialog.dispatchEvent(tab)
  expect(tab.defaultPrevented).toBe(true)
  dialog.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); await settle()
  expect(ipc.invoke).toHaveBeenCalledTimes(1)
  resolve({}); await pending
})
it('drops callbacks and settlement after a workspace change without releasing the single-flight early', async () => {
  const pending = syncXxtNow(); await nextTick()
  workspace.value = { workspaceId: 'two' }; progress(); await nextTick()
  expect(document.querySelector('[role="dialog"]')).toBeNull()
  await expect(syncXxtNow()).rejects.toThrow('正在进行')
  reject('provider failed'); await pending.catch(() => {}); await nextTick()
  expect(document.querySelector('[role="dialog"]')).toBeNull()
  const newer = syncXxtNow(); await nextTick(); expect(document.querySelector('[role="dialog"]')).not.toBeNull()
  resolve({}); await newer
})
it('keeps reading after cancellation rejection and allows retry without claiming cancellation', async () => {
  const pending = syncXxtNow()
  ipc.invoke.mockResolvedValueOnce(false)
  await nextTick(); button().click(); await settle()
  expect(document.querySelector('[role="alert"]')?.textContent).toContain('取消请求未被接受')
  expect(button().disabled).toBe(false)
  expect(document.body.textContent).not.toContain('已取消读取')
  resolve({}); await pending
})
it('ignores the old channel after a newer read starts and restores focus on close', async () => {
  const trigger = document.createElement('button'); document.body.append(trigger); trigger.focus()
  const first = syncXxtNow(); const oldArgs = args; resolve({}); await first; await nextTick()
  const second = previewXxtSync(['notices'], true); await nextTick()
  oldArgs.onProgress.onmessage({ operationId: oldArgs.operationId, sequence: 500, stage: 'notices', coursesRead: 999, coursesTotal: 999, assignmentsRead: 999, examsRead: 999, noticesRead: 999, noticePagesRead: 999, cancellable: true })
  await nextTick(); expect(document.body.textContent).not.toContain('999')
  const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true })
  button().focus(); button().dispatchEvent(tab); expect(tab.defaultPrevented).toBe(true)
  resolve({}); await second; await nextTick()
  expect(document.activeElement).toBe(trigger)
})
it.each(['exams', 'notices', 'preparing', 'saving'] as const)('uses category-neutral indeterminate progress during %s without a parsed catalog', async stage => {
  const pending = syncXxtNow()
  progress({ stage, coursesRead: 0, coursesTotal: null, cancellable: stage !== 'saving' }); await nextTick()
  expect(document.body.textContent).not.toContain('已读取课程')
  expect(document.body.textContent).not.toContain('没有课程')
  expect(document.body.textContent).not.toContain('总数尚未确定')
  expect(document.querySelector('progress')?.hasAttribute('value')).toBe(false)
  resolve({}); await pending
})
it('distinguishes a parsed empty course catalog from unknown category totals', async () => {
  const pending = previewXxtSync(['assignments'], true)
  progress({ stage: 'assignments', coursesRead: 0, coursesTotal: 0 }); await nextTick()
  expect(document.body.textContent).toContain('没有课程')
  expect(document.body.textContent).not.toContain('总数尚未确定')
  expect(document.querySelector('progress')).toBeNull()
  resolve({}); await pending
})
it.each([
  ['学习通请求失败或超时', '读取超时'],
  ['XXT_AUTH_REQUIRED: 会话已过期', '登录已失效或被拒绝'],
  ['XXT_LOGIN_VERIFY: 验证码', '要求本人验证'],
  ['XXT_LOGIN_UPDATE: 更新资料', '会话无法续登'],
  ['PREVIEW_STALE', '工作区、授权或来源内容已变化'],
  ['作业：缺少 workEnc', '无法安全识别或不完整'],
  ['XXT_LOGIN_NETWORK: 连接中断', '网络或服务器暂时异常'],
  ['XXT_HTTP_SERVER: 学习通服务器暂时异常（HTTP 500）', '这不代表密码错误'],
  ['XXT_HTTP_RATE_LIMIT: HTTP 429', '不要连续登录'],
  ['XXT_HTTP_ACCESS: HTTP 401', '无法确认登录是否失效'],
  ['XXT_HTTP_ACCESS: HTTP 403', '无法确认登录是否失效'],
  ['XXT_HTTP_REJECTED: HTTP 404', '网络或服务器暂时异常'],
  ['XXT_NETWORK: 学习通连接失败', '检查网络或代理'],
])('classifies %s safely without reflecting private error details', async (cause, expected) => {
  const pending = syncXxtNow().catch(error => error)
  reject(`${cause} https://private.invalid/secret account=private-account cookie=private-cookie`)
  await pending; await nextTick()
  expect(document.querySelector('[role="alert"]')?.textContent).toContain(expected)
  expect(document.body.textContent).not.toContain('private')
  expect(document.body.textContent).not.toContain('检查连接状态')
  button().click(); await nextTick()
})
