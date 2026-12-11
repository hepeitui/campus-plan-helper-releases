// @vitest-environment jsdom
// 验证更新通知将说明作为惰性文本展示，并要求明确保存后安装动作。
// 覆盖下载失败后的进度与设置重挂载，避免丢失错误或自动重启安装。
import { afterEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, type App } from 'vue'
import AppUpdateNotice from './AppUpdateNotice.vue'
import AppUpdateSettings from './AppUpdateSettings.vue'
import { appUpdates } from './update-controller'
import type { DownloadEvent } from '@tauri-apps/plugin-updater'

// 提前建立 Windows 检查与安装替身，分别记录检查和明确安装动作。
const mocks = vi.hoisted(() => ({ check: vi.fn(), install: vi.fn() }))
// 模拟已安装版 Windows 应用；isTauri 返回真，原生平台查询返回 Windows。
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: vi.fn(async () => 'windows') }))
// 用异步版本查询替身返回当前安装版本。
vi.mock('@tauri-apps/api/app', () => ({ getVersion: vi.fn(async () => '1.0.0') }))
// 将 Windows 更新查询接到可控替身，使测试可以提供发布说明和安装结果。
vi.mock('@tauri-apps/plugin-updater', () => ({ check: mocks.check }))
const apps: App[] = []
// 卸载已登记的更新界面，释放组件引用并清空测试页面。
afterEach(() => { apps.forEach(app => app.unmount()); apps.length = 0; document.body.innerHTML = '' })

it('keeps notes inert, requires explicit save-and-install action, and preserves failed progress across settings remounts', async () => {
  mocks.check.mockResolvedValue({ version: '2.0.0', body: '<img src=x onerror=alert(1)>', close: vi.fn(), downloadAndInstall: mocks.install })
  // 模拟总大小未知的下载，报告一块数据后以签名校验失败结束。
  mocks.install.mockImplementation(async (event: (event: DownloadEvent) => void) => {
    event({ event: 'Started', data: {} })
    event({ event: 'Progress', data: { chunkLength: 2048 } })
    throw new Error('signature rejected')
  })
  await appUpdates.check()
  const host = document.createElement('div'); document.body.append(host)
  const notice = createApp(AppUpdateNotice); apps.push(notice); notice.mount(host)
  const settingsHost = document.createElement('div'); document.body.append(settingsHost)
  let settings = createApp(AppUpdateSettings); settings.mount(settingsHost)
  await nextTick()
  expect(host.querySelector('img')).toBeNull()
  expect(host.textContent).toContain('<img src=x onerror=alert(1)>')
  expect(mocks.install).not.toHaveBeenCalled()
  const install = host.querySelector('button')!
  expect(install.textContent).toContain('已保存，确认下载并退出安装')
  install.click()
  for (let i = 0; i < 8; i++) await Promise.resolve()
  await nextTick()
  expect(host.querySelector('[role=alert]')?.textContent).toContain('signature rejected')
  expect(appUpdates.state.status).toBe('error')
  expect(appUpdates.state.total).toBeUndefined()
  expect(host.textContent).not.toContain('100%')
  expect(host.querySelector('button')?.textContent).toContain('确认重试')
  settings.unmount()
  settings = createApp(AppUpdateSettings); apps.push(settings); settings.mount(settingsHost)
  await nextTick()
  expect(settingsHost.textContent).toContain('2.0.0')
  expect(mocks.check).toHaveBeenCalledTimes(1)
  expect(mocks.install).toHaveBeenCalledTimes(1)
})
