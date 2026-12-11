// @vitest-environment jsdom
// 验证 Android 更新在系统安装权限往返及设置组件重挂载后保持真实状态。
// 检查继续安装不重复下载，不把进入系统权限页误报为安装成功。
import { afterEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, type App } from 'vue'
import AppUpdateNotice from './AppUpdateNotice.vue'
import AppUpdateSettings from './AppUpdateSettings.vue'
import { appUpdates, type AndroidUpdateSnapshot } from './update-controller'

// 提前建立原生命令和 Windows 检查替身，以区分两条更新路径。
const native = vi.hoisted(() => ({ invoke: vi.fn(), check: vi.fn() }))
// 模拟 Tauri 环境；isTauri 固定返回真，所有原生命令交给可控替身。
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: native.invoke }))
// 固定已安装版本；getVersion 模拟原生接口的异步返回。
vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '1.0.0' }))
// 将 Windows 更新器指向替身，以断言 Android 流程不会使用它。
vi.mock('@tauri-apps/plugin-updater', () => ({ check: native.check }))
const apps: App[] = []
// 卸载已登记的组件，清空页面并停止共享更新控制器的轮询。
afterEach(() => { apps.forEach(app => app.unmount()); document.body.innerHTML = ''; appUpdates.dispose() })
// 等待原生命令模拟响应及由此触发的组件渲染。
const flush = async () => { for (let i = 0; i < 16; i++) await Promise.resolve(); await nextTick() }

it('renders native Android permission continuation across settings remounts without redownload or false success', async () => {
  const update = { id: 'opaque', version: '2.0.0', versionCode: 20, notes: '<img src=x onerror=alert(1)>', size: 1000, abi: 'aarch64' }
  let status: AndroidUpdateSnapshot = { status: 'idle', update: null, downloaded: 0, total: null, error: null, canRequestInstalls: false }
  let installs = 0
  // 按命令推进 Android 更新状态，先要求安装权限，再打开安装器。
  native.invoke.mockImplementation(async (command: string) => {
    if (command === 'app_update_platform') return 'android'
    if (command === 'check_android_app_update') status = { ...status, status: 'available', update }
    if (command === 'download_android_app_update') status = { ...status, status: 'ready', downloaded: 1000, total: 1000 }
    if (command === 'install_android_app_update') status = { ...status, status: ++installs === 1 ? 'permission-required' : 'installer-opened' }
    return status
  })
  await appUpdates.start()
  const host = document.createElement('div'); document.body.append(host)
  const notice = createApp(AppUpdateNotice); apps.push(notice); notice.mount(host)
  const settingsHost = document.createElement('div'); document.body.append(settingsHost)
  let settings = createApp(AppUpdateSettings); settings.mount(settingsHost)
  await flush()
  expect(host.querySelector('img')).toBeNull()
  expect(host.textContent).toContain(update.notes)
  expect(native.invoke.mock.calls.filter(([command]) => command === 'download_android_app_update')).toHaveLength(0)
  host.querySelector('button')!.click(); await flush()
  expect(host.textContent).toContain('无需重新下载')
  // 在更新通知中按文字定位权限相关按钮。
  const button = (text: string) => Array.from(host.querySelectorAll('button')).find(item => item.textContent?.includes(text))!
  expect(button('继续安装').disabled).toBe(true)
  button('打开安装权限设置').click(); await flush()
  status = { ...status, canRequestInstalls: true }
  await appUpdates.refresh(); await flush()
  settings.unmount()
  settings = createApp(AppUpdateSettings); apps.push(settings); settings.mount(settingsHost); await flush()
  expect(settingsHost.textContent).toContain('2.0.0')
  expect(button('继续安装').disabled).toBe(false)
  button('继续安装').click(); await flush()
  expect(host.textContent).toContain('尚未确认安装成功')
  expect(native.invoke.mock.calls.filter(([command]) => command === 'download_android_app_update')).toHaveLength(1)
  expect(native.check).not.toHaveBeenCalled()
})
