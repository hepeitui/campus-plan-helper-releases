// @vitest-environment jsdom
// 验证学习通登录、范围预览、确认加入、自动读取授权及本地状态刷新交互。
// 以可控异步响应覆盖凭据清理、取消、工作区及修订隔离，只有持久化成功才报告新增。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App } from 'vue'
import XxtSourceActions from './XxtSourceActions.vue'
import type { Entity } from '../../shared/domain/contracts'
// 提前创建登录、导入、自动化及事件监听的测试替身。
const mocks = vi.hoisted(() => ({ available: true, cancel: vi.fn(), apply: vi.fn(), preview: vi.fn(), connect: vi.fn(), status: vi.fn(), configure: vi.fn(), disconnect: vi.fn(), adopt: vi.fn(), listen: vi.fn(), automation: vi.fn(), configureAutomation: vi.fn(), permission: vi.fn(), settings: vi.fn(), launch: vi.fn() }))
const currentWorkspace = ref<{ workspaceId: string; workspaceRevision: number; entities?: Entity[] }>({ workspaceId: 'workspace', workspaceRevision: 1 })
// 替换工作区模块；其获取函数返回可切换的测试工作区及采纳替身。
vi.mock('../../shared/state/workspace', () => ({ useWorkspace: () => ({ workspace: currentWorkspace, adopt: mocks.adopt }) }))
// 让原生事件模块使用可由各用例控制的监听替身。
vi.mock('@tauri-apps/api/event', () => ({ listen: mocks.listen }))
// 用测试替身接管学习通原生命令，避免用例访问实际设备和账户。
vi.mock('./xxt-native', () => ({
  // 读取用例配置的原生能力标记，以切换浏览器与原生界面。
  xxtNativeAvailable: () => mocks.available, cancelXxtLogin: mocks.cancel,
  xxtSyncStatus: mocks.status, connectXxtSync: mocks.connect, previewXxtSync: mocks.preview,
  applyXxtSync: mocks.apply, configureXxtSync: mocks.configure, disconnectXxtSync: mocks.disconnect,
  xxtAutomationStatus: mocks.automation, configureXxtAutomation: mocks.configureAutomation,
  requestXxtNotificationPermission: mocks.permission, openXxtAutomationSettings: mocks.settings, setXxtLaunchAtLogin: mocks.launch,
}))
let app: App | undefined
const disconnected = { connected: false, remembered: false, credentialsSaved: false, enabled: false, intervalMinutes: 60, categories: [], lastSuccess: null, lastError: null }
const connected = { ...disconnected, connected: true, accountLabel: '同学' }
const saved = { ...connected, categories: ['assignments'], lastSuccess: '2026-11-21T09:00:00Z' }
const localAutomation = { settings: { backgroundEnabled: false, systemNotificationsEnabled: false, exactRemindersEnabled: false }, backgroundState: 'disabled', notificationPermission: 'denied', exactAlarmPermission: 'unknown', launchAtLogin: false, lastRunAt: null, nextRunAt: null, lastError: null }
// 推进多轮微任务，等待学习通状态请求和组件更新。
async function settle() { for (let i = 0; i < 16; i++) await Promise.resolve(); await nextTick() }
// 在指定挂载节点中按可见文案片段查找按钮。
function button(host: HTMLElement, text: string) { return Array.from(host.querySelectorAll('button')).find(value => value.textContent?.includes(text))! }
// 确认目标按钮可点击，再触发操作并等待反馈渲染。
async function click(host: HTMLElement, text: string) { const value = button(host, text); expect(value.disabled).toBe(false); value.click(); await settle() }
// 按设置标签点击真实的复选框，再等待相应状态变化。
async function check(host: HTMLElement, text: string) { const label = Array.from(host.querySelectorAll('label')).find(value => value.textContent?.includes(text))!; (label.querySelector('input') as HTMLInputElement).click(); await settle() }
// 生成含指定修订的任务版本，可用删除标记表示已移除的任务。
function task(id: string, revision = 1, deleted = false): Entity { return { id, kind: 'task', revision, versions: [{ versionId: `${id}-${revision}`, clock: {}, deleted, payload: deleted ? null : { title: id } }] } }
// 向登录表单填入测试账户与密码，并派发用户输入事件。
async function credentials(host: HTMLElement) {
  for (const [name, value] of [['account', 'test-account'], ['password', 'test-secret']]) {
    const input = host.querySelector(`input[name="${name}"]`) as HTMLInputElement
    input.value = value!; input.dispatchEvent(new Event('input', { bubbles: true }))
  }
  await nextTick()
}
// 填入测试凭据并提交登录，作为读取等后续操作的前置步骤。
async function login(host: HTMLElement) { await credentials(host); await click(host, '登录并连接') }
// 挂载独立的来源设置界面，并允许用例监听导入结果。
async function mount(imported = vi.fn()) {
  const host = document.createElement('div'); document.body.append(host)
  app = createApp(XxtSourceActions, { onImported: imported }); app.mount(host); await settle(); return host
}
// 每个用例从空工作区和未连接状态开始，并预置可覆盖的原生响应。
beforeEach(() => {
  currentWorkspace.value = { workspaceId: 'workspace', workspaceRevision: 1, entities: [] }
  mocks.listen.mockResolvedValue(() => {})
  mocks.available = true
  mocks.status.mockResolvedValue(disconnected); mocks.connect.mockResolvedValue(connected)
  mocks.automation.mockResolvedValue(localAutomation)
  mocks.cancel.mockResolvedValue(undefined)
  // 模拟原生端返回已合并本次修改的设备自动化设置。
  mocks.configureAutomation.mockImplementation(async patch => ({ ...localAutomation, settings: { ...localAutomation.settings, ...patch } }))
  mocks.permission.mockResolvedValue({ ...localAutomation, notificationPermission: 'granted' })
  mocks.preview.mockResolvedValue({ preview: { previewId: 'preview', added: 1, updated: 0, deleted: 0 }, items: [{ id: 'a', title: '第一章习题', notes: '高等数学', due: '2026-11-22T18:30:00+08:00', category: 'assignments', url: 'https://mooc1.chaoxing.com/work' }] })
  mocks.apply.mockResolvedValue({ workspace: { workspaceId: 'workspace', workspaceRevision: 2, entities: [task('a')] }, status: saved })
})
// 卸载本次界面并清空页面和模拟调用，隔离各用例。
afterEach(() => { app?.unmount(); document.body.innerHTML = ''; vi.resetAllMocks() })
it.each([false, true])('joins in one click and reports only persisted task additions (failure=%s)', async failure => {
  if (failure) mocks.apply.mockRejectedValue(new Error('PREVIEW_STALE'))
  const imported = vi.fn(); const host = await mount(imported); await login(host)
  await click(host, '读取并加入')
  expect(mocks.preview).toHaveBeenCalledWith(['assignments', 'exams'], true)
  expect(mocks.apply).toHaveBeenCalledWith('preview', false, 60)
  expect(mocks.configureAutomation).not.toHaveBeenCalled()
  if (failure) {
    expect(imported).not.toHaveBeenCalled()
    expect(host.textContent).toContain('加入失败')
    expect(host.textContent).not.toContain('已加入当前工作区')
  } else {
    expect(imported).toHaveBeenCalledWith({ workspaceId: 'workspace', workspaceRevision: 2, entities: [task('a')] })
    expect(host.textContent).toContain('新增 1 个任务，更新 0 个任务，删除 0 个任务')
    expect(host.textContent).toContain('定期同步未启用')
  }
})

it('enables automatic reads only after explicit opt-in and resets it when scope changes', async () => {
  const host = await mount(); await login(host)
  await check(host, '加入后定期')
  await click(host, '读取并加入')
  expect(mocks.apply).toHaveBeenCalledWith('preview', true, 60)
  await check(host, '通知')
  await click(host, '读取并加入')
  expect(mocks.apply).toHaveBeenLastCalledWith('preview', false, 60)
})
it('shows unsupported help without login or read controls in a browser', async () => {
  mocks.available = false
  const host = await mount()
  expect(host.textContent).toContain('浏览器无法登录或读取本机来源')
  const privacy = host.querySelector<HTMLDetailsElement>('.privacy-details')!
  expect(privacy.open).toBe(false)
  privacy.querySelector('summary')!.click()
  expect(privacy.open).toBe(true)
  expect(privacy.textContent).toContain('不签到、不答题、不提交、不下载')
  expect(privacy.textContent).toContain('登录不授权读取范围、定期同步或后台运行')
  expect(host.querySelector('button')).toBeNull()
  expect(mocks.status).not.toHaveBeenCalled()
})
it('keeps disable and disconnect controls available and never treats configuration as an import', async () => {
  mocks.status.mockResolvedValue({ ...saved, enabled: true })
  mocks.configure.mockResolvedValue(saved)
  mocks.disconnect.mockResolvedValue(disconnected)
  const imported = vi.fn(); const host = await mount(imported)
  await click(host, '停用定期同步')
  expect(host.textContent).toContain('定期同步未启用')
  await click(host, '断开账号')
  expect(host.textContent).toContain('尚未连接账号')
  expect(host.textContent).toContain('已导入任务保留')
  expect(imported).not.toHaveBeenCalled()
})
it.each(['different workspace', 'newer revision', 'disposed'])('ignores an in-flight join after %s', async change => {
  mocks.status.mockResolvedValue(saved)
  let resolve!: (value: unknown) => void
  mocks.apply.mockReturnValue(new Promise(value => { resolve = value }))
  const imported = vi.fn(); const host = await mount(imported)
  await click(host, '读取并加入')
  if (change === 'different workspace') currentWorkspace.value = { workspaceId: 'other', workspaceRevision: 1, entities: [] }
  else if (change === 'newer revision') currentWorkspace.value = { workspaceId: 'workspace', workspaceRevision: 3, entities: [] }
  else { app?.unmount(); app = undefined }
  resolve({ workspace: { workspaceId: 'workspace', workspaceRevision: 2, entities: [task('a')] }, status: saved })
  await settle()
  expect(imported).not.toHaveBeenCalled()
  expect(host.textContent).not.toContain('已加入当前工作区')
})
it('updates freshness from background persistence and refreshes authoritative errors', async () => {
  mocks.status.mockResolvedValueOnce(saved).mockResolvedValueOnce({ ...saved, lastError: '登录已失效' })
  const host = await mount()
  const callback = mocks.listen.mock.calls[0]![1]
  callback({ payload: { workspace: { workspaceId: 'workspace', workspaceRevision: 2 }, status: { ...saved, lastSuccess: '2026-11-21T10:00:00Z' } } })
  await settle()
  expect(host.textContent).toContain('2026-11-21T10:00:00Z')
  await click(host, '刷新账号状态')
  expect(host.textContent).toContain('登录已失效')
})
it('revokes a pending read immediately and ignores its late preview', async () => {
  mocks.status.mockResolvedValue(connected)
  let finishRead!: (value: unknown) => void
  let finishDisconnect!: (value: unknown) => void
  mocks.preview.mockReturnValue(new Promise(value => { finishRead = value }))
  mocks.disconnect.mockReturnValue(new Promise(value => { finishDisconnect = value }))
  const imported = vi.fn(); const host = await mount(imported)
  button(host, '读取并加入').click(); await settle()
  expect(button(host, '登录并连接').disabled).toBe(true)
  await click(host, '断开账号并取消读取')
  expect(mocks.disconnect).toHaveBeenCalledTimes(1)
  expect(button(host, '登录并连接').disabled).toBe(true)
  expect(button(host, '断开账号并取消读取').disabled).toBe(true)
  finishDisconnect(disconnected); await settle()
  expect(host.textContent).toContain('已断开并取消读取')
  expect(host.textContent).toContain('已导入任务保留')
  await credentials(host)
  expect(button(host, '登录并连接').disabled).toBe(false)
  finishRead({ preview: { previewId: 'late', added: 1, updated: 0, deleted: 0 }, items: [{ id: 'late', title: '不应显示的旧预览', category: 'assignments' }] })
  await settle()
  expect(mocks.apply).not.toHaveBeenCalled()
  expect(host.textContent).toContain('尚未连接账号')
  expect(imported).not.toHaveBeenCalled()
})
it('displays postcommit configuration warnings without misleading login advice', async () => {
  mocks.status.mockResolvedValue({ ...saved, lastError: '数据已保存，但配置持久化失败' })
  const host = await mount()
  expect(host.querySelector('[role="alert"]')?.textContent).toContain('数据已保存，但配置持久化失败')
  expect(host.querySelector('[role="alert"]')?.textContent).not.toContain('重新登录')
})
it('uses the selected reminder option and restores old granted scope without adding exams', async () => {
  mocks.status.mockResolvedValue(saved)
  const host = await mount()
  await check(host, '默认提醒')
  await click(host, '读取并加入')
  expect(mocks.preview).toHaveBeenCalledWith(['assignments'], false)
})

it('shows merge and missing-time warnings only after a successful join', async () => {
  mocks.status.mockResolvedValue(connected)
  mocks.preview.mockResolvedValue({
    preview: { previewId: 'exam', added: 2, updated: 0, deleted: 0 },
    items: [{ id: 'exam', title: '期末考试', category: 'exams', start: null }],
    notes: ['考试开考与本地结束时间冲突，已保留本地时间。'],
  })
  const host = await mount(); await click(host, '读取并加入')
  expect(host.querySelector('[aria-label="来源合并说明"]')?.textContent).toContain('已保留本地时间')
  expect(host.textContent).toContain('开考时间未确认，未安排考试提醒')
})
it('rejects background reads without saved automatic authorization', async () => {
  const host = await mount()
  await check(host, '关闭界面后后台运行')
  expect(mocks.configureAutomation).not.toHaveBeenCalled()
  expect(host.textContent).toContain('请先记住登录')
  const input = Array.from(host.querySelectorAll('label')).find(label => label.textContent?.includes('关闭界面后后台运行'))!.querySelector('input')!
  expect(input.getAttribute('role')).toBe('switch')
  expect(input.checked).toBe(false)
})
it.each(['workspace', 'revision', 'unmount'])('does not apply an old read after %s changes', async change => {
  mocks.status.mockResolvedValue(connected)
  let finish!: (value: unknown) => void
  mocks.preview.mockReturnValue(new Promise(resolve => { finish = resolve }))
  const host = await mount(); await click(host, '读取并加入')
  if (change === 'workspace') currentWorkspace.value = { workspaceId: 'other', workspaceRevision: 1, entities: [] }
  else if (change === 'revision') currentWorkspace.value = { workspaceId: 'workspace', workspaceRevision: 3, entities: [] }
  else { app?.unmount(); app = undefined }
  finish({ preview: { previewId: 'stale' }, items: [] }); await settle()
  expect(mocks.apply).not.toHaveBeenCalled()
})
it('requires a persistent session even when automatic saved-scope reads are enabled', async () => {
  mocks.status.mockResolvedValue({ ...saved, enabled: true, remembered: false })
  const host = await mount()
  await check(host, '关闭界面后后台运行')
  expect(mocks.configureAutomation).not.toHaveBeenCalled()
  expect(host.textContent).toContain('本机登录信息：未保存账号密码')
})
it('enables authorized background reads independently of system notifications', async () => {
  mocks.status.mockResolvedValue({ ...saved, enabled: true, remembered: true })
  const host = await mount()
  await check(host, '关闭界面后后台运行')
  expect(mocks.configureAutomation).toHaveBeenCalledWith({ backgroundEnabled: true }, 'workspace')
})
it.each([
  ['Windows NT 10.0', '关闭界面后后台运行', 'settings', 'backgroundEnabled'],
  ['Windows NT 10.0', 'Windows 登录时启动', 'launch', 'launchAtLogin'],
] as const)('rolls back a real checkbox click on IPC failure: %s %s', async (userAgent, labelText, operation, key) => {
  vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(userAgent)
  mocks.status.mockResolvedValue({ ...saved, enabled: true, remembered: true })
  const failure = new Error('系统设置写入失败')
  if (operation === 'launch') mocks.launch.mockRejectedValue(failure)
  else mocks.configureAutomation.mockRejectedValue(failure)
  const host = await mount()
  const input = Array.from(host.querySelectorAll('label')).find(label => label.textContent?.includes(labelText))!.querySelector('input')!
  expect(input.checked).toBe(false)
  input.click()
  expect(input.checked).toBe(false)
  await settle()
  expect(input.checked).toBe(false)
  expect(host.textContent).toContain('系统设置写入失败')
  if (operation === 'launch') expect(mocks.launch).toHaveBeenCalledWith(true)
  else expect(mocks.configureAutomation).toHaveBeenCalledWith({ [key]: true }, 'workspace')
  vi.restoreAllMocks()
})
it('does not request old workspace automation after a late source status', async () => {
  let finish!: (value: unknown) => void
  mocks.status.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await mount()
  currentWorkspace.value = { workspaceId: 'other', workspaceRevision: 1 }
  await settle()
  finish(saved); await settle()
  expect(mocks.automation.mock.calls).toEqual([['other']])
})
it('leaves device notification controls to local settings', async () => {
  const host = await mount()
  expect(host.textContent).not.toContain('开启系统通知')
  expect(host.textContent).not.toContain('开启精确提醒')
})


it.each([true, false])('submits local credentials and retains the password only when remembered (remember=%s)', async remember => {
  let finish!: (value: unknown) => void
  mocks.connect.mockReturnValue(new Promise(resolve => { finish = resolve }))
  const host = await mount()
  expect((host.querySelector('input[type=password]') as HTMLInputElement).type).toBe('password')
  const passwordInput = host.querySelector<HTMLInputElement>('#xxt-password')!
  expect(host.querySelector<HTMLLabelElement>('label[for="xxt-password"]')?.control).toBe(passwordInput)
  expect(passwordInput.getAttribute('aria-describedby')).toBe('xxt-password-hint')
  expect(host.querySelector<HTMLInputElement>('input[role="switch"]')?.checked).toBe(true)
  if (!remember) await check(host, '记住登录，在本机')
  await credentials(host)
  button(host, '登录并连接').click(); await nextTick()
  expect((host.querySelector('input[type=password]') as HTMLInputElement).value).toBe(remember ? 'test-secret' : '')
  expect(mocks.connect).toHaveBeenCalledWith('test-account', 'test-secret', remember)
  expect(host.textContent).not.toContain('test-secret')
  expect(passwordInput.disabled).toBe(true)
  finish({ ...connected, remembered: remember, credentialsSaved: remember }); await settle()
  expect((host.querySelector('input[name=account]') as HTMLInputElement).value).toBe('test-account')
  expect((host.querySelector('input[type=password]') as HTMLInputElement).value).toBe(remember ? 'test-secret' : '')
  expect(host.textContent).toContain(remember ? '已加密保存账号密码，会话过期时可尝试自动续登' : '本机登录信息：未保存账号密码')
  expect(mocks.preview).not.toHaveBeenCalled()
  expect(mocks.configureAutomation).not.toHaveBeenCalled()
  expect(host.textContent).toContain('定期同步未启用')
})
it.each([true, false])('does not authorize anything after a failed password login (remember=%s)', async remember => {
  mocks.connect.mockRejectedValue(new Error('XXT_AUTH_REQUIRED: 登录失败，请检查账号密码'))
  const host = await mount()
  if (!remember) await check(host, '记住登录，在本机')
  await login(host)
  expect((host.querySelector('input[type=password]') as HTMLInputElement).value).toBe(remember ? 'test-secret' : '')
  expect(host.textContent).toContain('尚未连接账号')
  expect(mocks.apply).not.toHaveBeenCalled(); expect(mocks.configure).not.toHaveBeenCalled()
  expect(mocks.configureAutomation).not.toHaveBeenCalled()
})
it.each([true, false])('cancels native login and ignores a late successful response (remember=%s)', async remember => {
  let finish!: (value: unknown) => void
  mocks.connect.mockReturnValue(new Promise(resolve => { finish = resolve }))
  const host = await mount()
  if (!remember) await check(host, '记住登录，在本机')
  await login(host); await click(host, '取消登录')
  expect(mocks.cancel).toHaveBeenCalledTimes(1)
  finish({ ...saved, credentialsSaved: true }); await settle()
  expect(host.textContent).toContain('尚未连接账号')
  expect(host.textContent).toContain('已取消登录')
  expect((host.querySelector('input[name=account]') as HTMLInputElement).value).toBe('test-account')
  expect((host.querySelector('input[type=password]') as HTMLInputElement).value).toBe(remember ? 'test-secret' : '')
})
it.each(['workspace', 'unmount'])('clears unsubmitted password on %s', async change => {
  const host = await mount(); await credentials(host)
  if (change === 'workspace') { currentWorkspace.value = { workspaceId: 'other', workspaceRevision: 1 }; await settle(); expect((host.querySelector('input[type=password]') as HTMLInputElement).value).toBe('') }
  else { app?.unmount(); app = undefined; expect(host.querySelector('input[type=password]')).toBeNull() }
  expect(mocks.connect).not.toHaveBeenCalled()
})
it.each(['workspace', 'unmount'])('revokes a pending native login on %s', async change => {
  let finish!: (value: unknown) => void
  mocks.connect.mockReturnValue(new Promise(resolve => { finish = resolve }))
  const host = await mount(); await login(host)
  if (change === 'workspace') { currentWorkspace.value = { workspaceId: 'other', workspaceRevision: 1 }; await settle() }
  else { app?.unmount(); app = undefined }
  expect(mocks.cancel).toHaveBeenCalledTimes(1)
  finish({ ...saved, credentialsSaved: true }); await settle()
  if (change === 'workspace') {
    expect(host.textContent).toContain('尚未连接账号')
    expect((host.querySelector('input[type=password]') as HTMLInputElement).value).toBe('')
  }
})
it('distinguishes an old cookie-only grant from saved renewal credentials', async () => {
  mocks.status.mockResolvedValue({ ...saved, remembered: true, credentialsSaved: false })
  const host = await mount()
  expect(host.textContent).toContain('仅保存会话，没有可自动续登的账号密码')
  expect(host.textContent).not.toContain('本机登录信息：已加密保存账号密码')
})

it.each(['click', 'submit'])('logs in once with silent autofill via %s and blocks duplicate submission', async method => {
  // 应用的目标版本是 ES2022，当时还没有 Promise.withResolvers。
  let reject!: (error: Error) => void
  mocks.connect.mockReturnValue(new Promise((_resolve, fail) => { reject = fail }))
  const host = await mount()
  ;(host.querySelector('input[name=account]') as HTMLInputElement).value = ' autofilled-account '
  ;(host.querySelector('input[name=password]') as HTMLInputElement).value = 'autofilled-secret'
  const form = host.querySelector('form')!
  if (method === 'click') button(host, '登录并连接').click()
  else form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
  form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
  await settle()
  expect(mocks.connect).toHaveBeenCalledExactlyOnceWith('autofilled-account', 'autofilled-secret', true)
  expect((host.querySelector('input[name=password]') as HTMLInputElement).value).toBe('autofilled-secret')
  expect(button(host, '正在登录').disabled).toBe(true)
  reject(new Error('XXT_LOGIN_NETWORK: 网络异常')); await settle()
  expect(host.textContent).toContain('XXT_LOGIN_NETWORK: 网络异常')
  expect((host.querySelector('input[name=account]') as HTMLInputElement).value).toBe('autofilled-account')
  expect((host.querySelector('input[name=password]') as HTMLInputElement).value).toBe('autofilled-secret')
  expect(button(host, '登录并连接').disabled).toBe(false)
})

it('does not let a focus refresh swallow a login click or overwrite its result', async () => {
  const host = await mount()
  let resolve!: (value: unknown) => void
  mocks.status.mockReturnValue(new Promise(finish => { resolve = finish }))
  window.dispatchEvent(new Event('focus')); await nextTick()
  await credentials(host)
  await click(host, '登录并连接')
  expect(mocks.connect).toHaveBeenCalledTimes(1)
  resolve(disconnected); await settle()
  expect(host.textContent).toContain('已连接：同学')
  expect(host.textContent).toContain('账号已验证')
})

it('does not call a disconnected login response successful', async () => {
  mocks.connect.mockResolvedValue({ ...disconnected, lastError: '会话未建立' })
  const host = await mount(); await login(host)
  expect(host.querySelector('form [role=alert]')?.textContent).toContain('登录未连接账号：会话未建立')
  expect(host.querySelector('form')?.textContent).not.toContain('登录成功')
  expect(host.textContent).toContain('尚未连接账号')
  expect(button(host, '读取并加入').disabled).toBe(true)
})

it.each([false, true])('reports rejected login beside the action without erasing prior connection (connected=%s)', async existing => {
  mocks.status.mockResolvedValue(existing ? saved : disconnected)
  mocks.connect.mockRejectedValue(new Error('XXT_LOGIN_REDIRECT: 重定向到未授权地址'))
  const host = await mount(); await login(host)
  const feedback = host.querySelector('form [role=alert]')
  expect(feedback?.textContent).toContain('本次登录失败')
  expect(feedback?.textContent).toContain('XXT_LOGIN_REDIRECT: 重定向到未授权地址')
  expect(feedback?.textContent).toContain(existing ? '原有账号连接状态保留，本次登录未成功' : '尚未连接账号')
  expect(host.textContent).toContain(existing ? '已连接：同学' : '尚未连接账号')
  expect(button(host, '读取并加入').disabled).toBe(!existing)
  expect(host.querySelector('form')?.textContent).not.toContain('登录成功')
})

it('clears failed feedback on retry, shows pending locally, then confirms a connected result', async () => {
  mocks.connect.mockRejectedValueOnce(new Error('密码错误'))
  const host = await mount(); await login(host)
  expect(host.querySelector('form [role=alert]')?.textContent).toContain('密码错误')
  let finish!: (value: unknown) => void
  mocks.connect.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await login(host)
  expect(host.querySelector('form [role=alert]')).toBeNull()
  expect(host.querySelector('form [role=status]')?.textContent).toContain('正在验证学习通账号')
  expect(host.textContent).not.toContain('密码错误')
  expect(button(host, '正在登录').disabled).toBe(true)
  expect(button(host, '读取并加入').disabled).toBe(true)
  finish(connected); await settle()
  expect(host.querySelector('form [role=status]')?.textContent).toContain('登录成功')
  expect(host.querySelector('form [role=status]')?.textContent).not.toContain('正在验证')
  expect(button(host, '读取并加入').disabled).toBe(false)
  await click(host, '读取并加入')
  expect(host.querySelector('form [role=status]')?.textContent).toContain('登录成功')
  expect(host.querySelector('fieldset [role=status]')?.textContent).toContain('新增 1 个任务')
})

it('replaces login success with disconnect failure without claiming the session was removed', async () => {
  const host = await mount(); await login(host)
  mocks.disconnect.mockRejectedValue(new Error('无法断开'))
  await click(host, '断开')
  expect(host.querySelector('form [role=alert]')?.textContent).toContain('断开账号失败')
  expect(host.querySelector('form')?.textContent).not.toContain('登录成功')
  expect(host.textContent).toContain('已连接：同学')
})

it('keeps an existing connection when cancelling re-login and ignores its late rejection', async () => {
  mocks.status.mockResolvedValue(saved)
  let reject!: (error: Error) => void
  mocks.connect.mockReturnValue(new Promise((_resolve, fail) => { reject = fail }))
  const host = await mount(); await login(host); await click(host, '取消登录')
  reject(new Error('迟到的登录错误')); await settle()
  expect(host.querySelector('form [role=status]')?.textContent).toContain('已取消登录')
  expect(host.querySelector('form [role=alert]')).toBeNull()
  expect(host.textContent).toContain('已连接：同学')
  expect(host.textContent).not.toContain('迟到的登录错误')
})

it('shows pending reads and timeout errors beside the read action without undoing login success', async () => {
  // 目标版本 ES2022 不支持 Promise.withResolvers。
  let reject!: (error: Error) => void
  mocks.preview.mockReturnValueOnce(new Promise((_resolve, fail) => { reject = fail }))
  const imported = vi.fn()
  const host = await mount(imported); await login(host); await click(host, '读取并加入')
  expect(host.querySelector('fieldset [role=status]')?.textContent).toContain('正在读取，尚未保存')
  expect(button(host, '读取并加入').disabled).toBe(true)
  expect(host.querySelector('form [role=status]')?.textContent).toContain('登录成功')
  reject(new Error('XXT_READ_NETWORK: 读取响应正文超时')); await settle()
  const error = host.querySelector('fieldset [role=alert]')
  expect(error?.textContent).toContain('账号已连接，但读取失败，未保存来源内容')
  expect(error?.textContent).toContain('XXT_READ_NETWORK: 读取响应正文超时')
  expect(error?.textContent).not.toContain('登录失败')
  expect(host.querySelector('fieldset [role=status]')).toBeNull()
  expect(host.querySelector('form [role=status]')?.textContent).toContain('登录成功')
  expect(host.textContent).toContain('已连接：同学')
  expect(button(host, '读取并加入').disabled).toBe(false)
  expect(imported).not.toHaveBeenCalled()
  expect(mocks.apply).not.toHaveBeenCalled()
  await click(host, '读取并加入')
  expect(host.querySelector('fieldset [role=alert]')).toBeNull()
  expect(host.querySelector('fieldset [role=status]')?.textContent).toContain('新增 1 个任务')
})
it('reports read cancellation separately from login and provider failures', async () => {
 mocks.status.mockResolvedValue(connected)
 mocks.preview.mockRejectedValue('XXT_READ_CANCELLED')
 const host = await mount()
 await click(host, '读取并加入')
 expect(host.textContent).toContain('已取消读取，未保存来源内容。')
 expect(host.textContent).not.toContain('读取失败')
 expect(host.textContent).not.toContain('登录失败')
 expect(mocks.apply).not.toHaveBeenCalled()
})

it.each([true, false])('refreshes local status with pending and success feedback without erasing inputs (remember=%s)', async remember => {
  const host = await mount()
  if (!remember) await check(host, '记住登录，在本机')
  await login(host)
  let finish!: (value: unknown) => void
  mocks.status.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const calls = mocks.status.mock.calls.length
  button(host, '刷新账号状态').click(); await settle()
  expect(host.textContent).toContain('正在读取本机账号状态')
  expect(button(host, '正在刷新账号状态').disabled).toBe(true)
  button(host, '正在刷新账号状态').click()
  window.dispatchEvent(new Event('focus')); await settle()
  expect(mocks.status).toHaveBeenCalledTimes(calls + 1)
  expect(button(host, '登录并连接').disabled).toBe(false)
  finish(connected); await settle()
  expect(host.textContent).toContain('已刷新本机账号状态，未重新登录或联网验证会话')
  expect((host.querySelector('input[name=account]') as HTMLInputElement).value).toBe('test-account')
  expect((host.querySelector('input[name=password]') as HTMLInputElement).value).toBe(remember ? 'test-secret' : '')
})

it('reports local refresh failure and permits retry without changing the connection or credentials', async () => {
  const host = await mount(); await login(host)
  mocks.status.mockRejectedValueOnce(new Error('LOCAL_STATUS_ERROR'))
  await click(host, '刷新账号状态')
  expect(host.querySelector('form [role=alert]')?.textContent).toContain('刷新本机账号状态失败，未重新登录或联网验证')
  expect(host.textContent).toContain('已连接：同学')
  expect((host.querySelector('input[name=password]') as HTMLInputElement).value).toBe('test-secret')
  mocks.status.mockResolvedValueOnce(connected)
  await click(host, '刷新账号状态')
  expect(host.querySelector('form [role=alert]')).toBeNull()
  expect(host.textContent).toContain('已刷新本机账号状态')
})

it.each(['focus', 'manual'])('preserves completed join feedback during %s refresh', async source => {
  mocks.status.mockResolvedValue(saved)
  const host = await mount(); await click(host, '读取并加入')
  if (source === 'focus') { window.dispatchEvent(new Event('focus')); await settle() }
  else await click(host, '刷新账号状态')
  expect(host.querySelector('fieldset [role=status]')?.textContent).toContain('新增 1 个任务')
  expect(mocks.apply).toHaveBeenCalledTimes(1)
})

it('lets login supersede a pending manual refresh without late status or feedback overwrite', async () => {
  const host = await mount()
  let finish!: (value: unknown) => void
  mocks.status.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  await click(host, '刷新账号状态')
  await login(host)
  finish(disconnected); await settle()
  expect(host.textContent).toContain('已连接：同学')
  expect(host.textContent).toContain('登录成功')
  expect(host.textContent).not.toContain('已刷新本机账号状态')
  expect(host.textContent).not.toContain('正在读取本机账号状态')
})

it('clears both remembered inputs after explicit disconnect succeeds', async () => {
  const host = await mount(); await login(host)
  mocks.disconnect.mockRejectedValueOnce(new Error('断开失败')).mockResolvedValueOnce(disconnected)
  await click(host, '断开账号')
  expect((host.querySelector('input[name=account]') as HTMLInputElement).value).toBe('test-account')
  expect((host.querySelector('input[name=password]') as HTMLInputElement).value).toBe('test-secret')
  await click(host, '断开账号')
  expect((host.querySelector('input[name=account]') as HTMLInputElement).value).toBe('')
  expect((host.querySelector('input[name=password]') as HTMLInputElement).value).toBe('')
})

it.each([
  [true, 'success'], [false, 'success'],
  [true, 'failure'], [false, 'failure'],
  [true, 'cancel'], [false, 'cancel'],
] as const)('retains silent autofill only as requested through %s/%s and subsequent refresh', async (remember, outcome) => {
  // ES2022 不支持 Promise.withResolvers。
  let finish!: (value: unknown) => void
  let reject!: (reason: Error) => void
  mocks.connect.mockReturnValueOnce(new Promise((resolve, fail) => { finish = resolve; reject = fail }))
  const host = await mount()
  if (!remember) await check(host, '记住登录，在本机')
  ;(host.querySelector('input[name=account]') as HTMLInputElement).value = ' autofilled-account '
  ;(host.querySelector('input[name=password]') as HTMLInputElement).value = 'autofilled-secret'
  button(host, '登录并连接').click(); await settle()
  if (outcome === 'cancel') await click(host, '取消登录')
  if (outcome === 'failure') reject(new Error('登录失败'))
  else finish(connected)
  await settle()
  mocks.status.mockResolvedValueOnce(outcome === 'success' ? connected : disconnected)
  await click(host, '刷新账号状态')
  expect((host.querySelector('input[name=account]') as HTMLInputElement).value).toBe('autofilled-account')
  expect((host.querySelector('input[name=password]') as HTMLInputElement).value).toBe(remember ? 'autofilled-secret' : '')
})

it('ignores a late focus status after joining', async () => {
  mocks.status.mockResolvedValue(saved)
  const host = await mount()
  let finish!: (value: unknown) => void
  mocks.status.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  window.dispatchEvent(new Event('focus')); await settle()
  await click(host, '读取并加入')
  finish({ ...disconnected, categories: ['notices'] }); await settle()
  expect(host.textContent).toContain('已连接：同学')
  expect(host.querySelector('fieldset [role=status]')?.textContent).toContain('新增 1 个任务')
})

it('does not carry remembered credentials into another workspace or restore them on return', async () => {
  const host = await mount(); await login(host)
  for (const workspaceId of ['other', 'workspace']) {
    currentWorkspace.value = { workspaceId, workspaceRevision: 1 }; await settle()
    expect((host.querySelector('input[name=account]') as HTMLInputElement).value).toBe('')
    expect((host.querySelector('input[name=password]') as HTMLInputElement).value).toBe('')
  }
})

it.each(['focus', 'manual'])('keeps unsaved selected scope and automatic authorization on unchanged status via %s', async source => {
  mocks.status.mockResolvedValue(saved)
  const host = await mount()
  await check(host, '考试'); await check(host, '加入后定期')
  if (source === 'focus') { window.dispatchEvent(new Event('focus')); await settle() }
  else await click(host, '刷新账号状态')
  await click(host, '读取并加入')
  expect(mocks.preview).toHaveBeenCalledWith(['assignments', 'exams'], true)
  expect(mocks.apply).toHaveBeenCalledWith('preview', true, 60)
})

it.each([
  { name: 'bindings and duplicate source items', before: [], after: [task('a'), { ...task('binding'), kind: 'source_binding' as const }], counts: '新增 1 个任务，更新 0 个任务，删除 0 个任务' },
  { name: 'unchanged repeated import', before: [task('a')], after: [task('a')], counts: '新增 0 个任务，更新 0 个任务，删除 0 个任务' },
  { name: 'updated existing task', before: [task('a')], after: [task('a', 2)], counts: '新增 0 个任务，更新 1 个任务，删除 0 个任务' },
  { name: 'deleted task', before: [task('a')], after: [task('a', 2, true)], counts: '新增 0 个任务，更新 0 个任务，删除 1 个任务' },
  { name: 'empty complete read', before: [], after: [], counts: '新增 0 个任务，更新 0 个任务，删除 0 个任务' },
])('counts committed task changes rather than preview totals: $name', async ({ before, after, counts }) => {
  currentWorkspace.value.entities = before
  mocks.status.mockResolvedValue(connected)
  mocks.preview.mockResolvedValue({ preview: { previewId: 'counts', added: 99, updated: 99, deleted: 99 }, items: after.length ? [{ id: 'a' }, { id: 'a' }] : [] })
  mocks.apply.mockResolvedValue({ workspace: { workspaceId: 'workspace', workspaceRevision: 2, entities: after }, status: saved })
  const host = await mount(); await click(host, '读取并加入')
  expect(host.querySelector('fieldset [role=status]')?.textContent).toContain(counts)
  expect(mocks.apply).toHaveBeenCalledWith('counts', false, 60)
})

it('reports pending join separately and preserves committed warning and feedback after parent adoption', async () => {
  mocks.status.mockResolvedValue(connected)
  let finish!: (value: unknown) => void
  mocks.apply.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const imported = vi.fn(value => { currentWorkspace.value = value })
  const host = await mount(imported); await click(host, '读取并加入')
  expect(host.querySelector('fieldset [role=status]')?.textContent).toContain('正在加入当前工作区')
  expect(host.textContent).not.toContain('新增 1 个任务')
  finish({ workspace: { workspaceId: 'workspace', workspaceRevision: 2, entities: [task('a')] }, status: { ...saved, lastError: '数据已保存，但配置持久化失败' } })
  await settle()
  expect(imported).toHaveBeenCalledTimes(1)
  expect(host.querySelector('fieldset [role=alert]')?.textContent).toContain('新增 1 个任务')
  expect(host.querySelector('fieldset [role=alert]')?.textContent).toContain('保存后警告：数据已保存，但配置持久化失败')
  expect(host.textContent).not.toContain('加入失败')
})

it('snapshots periodic permission and custom interval before awaiting the read', async () => {
  mocks.status.mockResolvedValue({ ...connected, intervalMinutes: 90 })
  let finish!: (value: unknown) => void
  mocks.preview.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const host = await mount(); await check(host, '加入后定期')
  await click(host, '读取并加入')
  const input = host.querySelector('input[type=number]') as HTMLInputElement
  input.value = '120'; input.dispatchEvent(new Event('input', { bubbles: true }))
  finish({ preview: { previewId: 'snapshot' }, items: [] }); await settle()
  expect(mocks.apply).toHaveBeenCalledWith('snapshot', true, 90)
})

it.each(['scope', 'reminders'])('rejects a late read after %s changes even if restored', async change => {
  mocks.status.mockResolvedValue(connected)
  let finish!: (value: unknown) => void
  mocks.preview.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const host = await mount(); await click(host, '读取并加入')
  const input = change === 'scope'
    ? host.querySelector('input[value=notices]') as HTMLInputElement
    : Array.from(host.querySelectorAll('label')).find(label => label.textContent?.includes('默认提醒'))!.querySelector('input')!
  input.checked = !input.checked; input.dispatchEvent(new Event('change', { bubbles: true }))
  input.checked = !input.checked; input.dispatchEvent(new Event('change', { bubbles: true }))
  finish({ preview: { previewId: 'old' }, items: [] }); await settle()
  expect(mocks.apply).not.toHaveBeenCalled()
})

it('does not publish a late join result after its selected scope changes', async () => {
  mocks.status.mockResolvedValue(connected)
  let finish!: (value: unknown) => void
  mocks.apply.mockReturnValueOnce(new Promise(resolve => { finish = resolve }))
  const imported = vi.fn(); const host = await mount(imported)
  await click(host, '读取并加入')
  const input = host.querySelector('input[value=notices]') as HTMLInputElement
  input.checked = true; input.dispatchEvent(new Event('change', { bubbles: true }))
  finish({ workspace: { workspaceId: 'workspace', workspaceRevision: 2, entities: [task('a')] }, status: saved }); await settle()
  expect(imported).not.toHaveBeenCalled()
  expect(host.textContent).not.toContain('已加入当前工作区')
})

it('keeps the existing custom interval while allowing the 30 minute minimum', async () => {
  mocks.status.mockResolvedValue({ ...connected, intervalMinutes: 30 })
  const host = await mount(); await click(host, '读取并加入')
  expect(mocks.apply).toHaveBeenCalledWith('preview', false, 30)
})
