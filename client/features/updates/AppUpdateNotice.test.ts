// @vitest-environment jsdom
// 验证检查失败只在设置提示，更新通知保留缓存版本及独立的下载／安装错误。
// 更新说明作为文本展示，只有明确确认才下载并交给安装器。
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
const flush = async () => { for (let i = 0; i < 16; i++) await Promise.resolve(); await nextTick() }

it('keeps startup and manual check failures in settings and leaves the cached release installable', async () => {
  mocks.check.mockResolvedValue({ version: '2.0.0', body: '<img src=x onerror=alert(1)>', close: vi.fn(), downloadAndInstall: mocks.install })
  mocks.check.mockRejectedValueOnce(new Error('startup offline'))
  // 模拟总大小未知的下载，报告一块数据后以签名校验失败结束。
  mocks.install.mockImplementation(async (event: (event: DownloadEvent) => void) => {
    event({ event: 'Started', data: {} })
    event({ event: 'Progress', data: { chunkLength: 2048 } })
    throw new Error('signature rejected')
  })
  await appUpdates.start()
  const host = document.createElement('div'); document.body.append(host)
  const notice = createApp(AppUpdateNotice); apps.push(notice); notice.mount(host)
  const settingsHost = document.createElement('div'); document.body.append(settingsHost)
  let settings = createApp(AppUpdateSettings); settings.mount(settingsHost)
  await flush()
  expect(host.querySelector('section')).toBeNull()
  expect(settingsHost.querySelector('[role=alert]')?.textContent).toContain('startup offline')
  settingsHost.querySelector('button')!.click()
  await flush()
  expect(settingsHost.querySelector('[role=alert]')).toBeNull()
  expect(host.textContent).toContain('2.0.0')
  mocks.check.mockRejectedValueOnce(new Error('manual check offline'))
  settingsHost.querySelector('button')!.click()
  await flush()
  expect(settingsHost.querySelector('[role=alert]')?.textContent).toContain('manual check offline')
  expect(host.querySelector('[role=alert]')).toBeNull()
  expect(host.textContent).toContain('2.0.0')
  expect(host.querySelector('img')).toBeNull()
  expect(host.textContent).toContain('<img src=x onerror=alert(1)>')
  expect(mocks.install).not.toHaveBeenCalled()
  const install = host.querySelector('button')!
  expect(install.textContent).toContain('已保存，确认下载并退出安装')
  install.click()
  await flush()
  expect(host.querySelector('[role=alert]')?.textContent).toContain('signature rejected')
  expect(appUpdates.state.status).toBe('error')
  expect(appUpdates.state.total).toBeUndefined()
  expect(host.textContent).not.toContain('100%')
  expect(host.querySelector('button')?.textContent).toContain('确认重试')
  settings.unmount()
  settings = createApp(AppUpdateSettings); apps.push(settings); settings.mount(settingsHost)
  await nextTick()
  expect(settingsHost.textContent).toContain('2.0.0')
  expect(mocks.check).toHaveBeenCalledTimes(3)
  expect(mocks.install).toHaveBeenCalledTimes(1)
})
