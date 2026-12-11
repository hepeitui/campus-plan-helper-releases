// @vitest-environment jsdom
// 验证无需账号的本地提醒设置、系统权限刷新及 Android 设置跳转。
// 检查保存中的已确认值、失败回退和工作区切换后的迟到响应隔离。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App } from 'vue'
import LocalReminderSettings from './LocalReminderSettings.vue'
// 提前创建供原生提醒模块替身使用的能力标志和操作记录。
const mocks = vi.hoisted(() => ({ available: true, status: vi.fn(), configure: vi.fn(), permission: vi.fn(), settings: vi.fn() }))
const workspace = ref({ workspaceId: 'workspace' })
// 用可切换的测试工作区替代应用状态；useWorkspace 返回同一个响应式标识。
vi.mock('../../shared/state/workspace', () => ({ useWorkspace: () => ({ workspace }) }))
// 替换原生提醒调用；xxtNativeAvailable 读取测试设定的可用性。
vi.mock('../sync/xxt-native', () => ({ xxtNativeAvailable: () => mocks.available, xxtAutomationStatus: mocks.status, configureXxtAutomation: mocks.configure, requestXxtNotificationPermission: mocks.permission, openXxtAutomationSettings: mocks.settings }))
const state = { settings: { backgroundEnabled: false, systemNotificationsEnabled: false, exactRemindersEnabled: false }, backgroundState: 'disabled', notificationPermission: 'denied', exactAlarmPermission: 'unknown', launchAtLogin: false, lastRunAt: null, nextRunAt: null, lastError: null }
let app: App | undefined
// 等待提醒操作的微任务和 Vue 的 DOM 更新。
async function settle() { for (let i = 0; i < 16; i++) await Promise.resolve(); await nextTick() }
// 挂载提醒设置组件，等待初次读取完成后返回测试容器。
async function mount() { const host = document.createElement('div'); document.body.append(host); app = createApp(LocalReminderSettings); app.mount(host); await settle(); return host }
// 根据可见标签找到对应的提醒复选框。
function input(host: HTMLElement, text: string) { return Array.from(host.querySelectorAll('label')).find(label => label.textContent?.includes(text))!.querySelector('input')! }
// 根据按钮文案定位要点击的提醒操作。
function button(host: HTMLElement, text: string) { return Array.from(host.querySelectorAll('button')).find(value => value.textContent?.includes(text))! }
// ES2022 不支持 Promise.withResolvers。
// 暴露 Promise 的完成函数，让测试决定原生操作何时返回。
function deferred() { let resolve!: (value: unknown) => void; const promise = new Promise(done => { resolve = done }); return { promise, resolve } }
// 为每个用例恢复默认工作区和 Windows 权限状态；保存替身将提交的字段合并到初始设置。
beforeEach(() => { workspace.value = { workspaceId: 'workspace' }; mocks.available = true; mocks.status.mockResolvedValue(state); mocks.configure.mockImplementation(async patch => ({ ...state, settings: { ...state.settings, ...patch } })); mocks.permission.mockResolvedValue({ ...state, notificationPermission: 'granted' }); vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0') })
// 卸载提醒设置组件并清理 DOM 与模拟调用，避免影响下一用例。
afterEach(() => { app?.unmount(); app = undefined; document.body.innerHTML = ''; vi.restoreAllMocks(); vi.resetAllMocks() })
it('configures offline reminders with one field and the expected workspace, without an account', async () => { const host = await mount(); input(host, '开启系统通知').click(); await settle(); expect(mocks.status).toHaveBeenCalledWith('workspace'); expect(mocks.configure).toHaveBeenCalledWith({ systemNotificationsEnabled: true }, 'workspace'); expect(host.textContent).toContain('无需学习通登录'); expect(host.textContent).toContain('退出后不能提醒'); expect(host.textContent).not.toContain('关闭界面后后台运行') })
it('honestly disables native controls in a browser', async () => { mocks.available = false; const host = await mount(); expect(host.textContent).toContain('浏览器无法配置'); expect(host.querySelector('input')).toBeNull(); expect(mocks.status).not.toHaveBeenCalled() })
it.each([['Windows NT 10.0', '开启系统通知', 'systemNotificationsEnabled'], ['Android 14', '开启精确提醒', 'exactRemindersEnabled']] as const)('rolls back failed checkbox changes on %s', async (agent, label, key) => { vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(agent); mocks.configure.mockRejectedValue(new Error('设置写入失败')); const host = await mount(); const value = input(host, label); value.click(); expect(value.checked).toBe(false); await settle(); expect(value.checked).toBe(false); expect(mocks.configure).toHaveBeenCalledWith({ [key]: true }, 'workspace'); expect(host.textContent).toContain('设置写入失败') })
it('shows only confirmed checkbox values while saving', async () => { const pending = deferred(); mocks.configure.mockReturnValue(pending.promise); const host = await mount(); const value = input(host, '开启系统通知'); value.click(); expect(value.checked).toBe(false); await settle(); expect(value.checked).toBe(false); pending.resolve({ ...state, settings: { ...state.settings, systemNotificationsEnabled: true } }); await settle(); expect(value.checked).toBe(true) })
it.each(['workspace', 'disposed'])('ignores a late save after %s invalidation', async change => { const pending = deferred(); mocks.configure.mockReturnValue(pending.promise); const host = await mount(); input(host, '开启系统通知').click(); await settle(); if (change === 'workspace') workspace.value = { workspaceId: 'other' }; else { app?.unmount(); app = undefined }; await settle(); pending.resolve({ ...state, lastError: '旧工作区错误' }); await settle(); expect(host.textContent).not.toContain('旧工作区错误'); if (change === 'workspace') expect(mocks.status).toHaveBeenLastCalledWith('other') })
it('ignores late status from the previous workspace', async () => { const pending = deferred(); mocks.status.mockReturnValueOnce(pending.promise); const host = await mount(); workspace.value = { workspaceId: 'other' }; await settle(); pending.resolve({ ...state, lastError: '旧状态' }); await settle(); expect(host.textContent).not.toContain('旧状态'); expect(mocks.status).toHaveBeenLastCalledWith('other') })
it.each(['focus', 'visibilitychange'])('refreshes actual device permissions on %s', async event => { const host = await mount(); mocks.status.mockResolvedValue({ ...state, notificationPermission: 'granted' }); if (event === 'focus') window.dispatchEvent(new Event(event)); else document.dispatchEvent(new Event(event)); await settle(); expect(host.textContent).toContain('通知权限：已允许') })
it('requests permission and opens each real Android settings target', async () => { vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Android 14'); const host = await mount(); button(host, '请求通知权限').click(); await settle(); expect(mocks.permission).toHaveBeenCalledOnce(); expect(host.textContent).toContain('通知权限：已允许'); for (const [label, target] of [['打开系统通知设置', 'notifications'], ['申请精确提醒权限', 'exact_alarm'], ['查看后台与电池设置', 'battery']]) { button(host, label!).click(); await settle(); expect(mocks.settings).toHaveBeenLastCalledWith(target) } expect(host.textContent).toContain('精确提醒权限：由系统设置控制') })
