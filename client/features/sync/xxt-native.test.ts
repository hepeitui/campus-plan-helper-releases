// @vitest-environment jsdom
// 验证学习通原生能力检测依赖 IPC 而非浏览器标识，包含 Android 场景。
// 检查无原生环境的断开状态，以及记住登录同意与取消请求的准确参数传递。
import { afterEach, expect, it, vi } from 'vitest'
import { cancelXxtLogin, connectXxtSync, xxtNativeAvailable, xxtSyncStatus } from './xxt-native'
// 提前创建原生调用替身和可切换的 IPC 能力标记。
const native = vi.hoisted(() => ({ available: true, invoke: vi.fn() }))
// 模拟 Tauri 模块；环境判断读取用例提供的能力标记而非浏览器标识。
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => native.available, invoke: native.invoke }))
// 还原用例替换的全局变量，以及默认可用的原生能力。
afterEach(() => { vi.unstubAllGlobals(); native.available = true })
it('supports Android inside native IPC', () => {
  vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0 (Linux; Android 14)' })
  expect(xxtNativeAvailable()).toBe(true)
})
it('detects native IPC independently of user agent', () => {
  vi.stubGlobal('navigator', { userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)' })
  expect(xxtNativeAvailable()).toBe(true)
  native.available = false
  expect(xxtNativeAvailable()).toBe(false)
  native.available = true
  vi.stubGlobal('navigator', undefined)
  expect(xxtNativeAvailable()).toBe(true)
})
it('returns disconnected status without invoking absent native APIs', async () => {
  native.available = false
  native.invoke.mockClear()
  expect(await xxtSyncStatus()).toMatchObject({ connected: false, enabled: false, lastSuccess: null })
  await expect(connectXxtSync('test-account', 'test-secret', false)).rejects.toThrow('需要原生应用')
  expect(native.invoke).not.toHaveBeenCalled()
})
it('passes local login consent and cancels the pending native request', async () => {
  native.invoke.mockClear()
  await connectXxtSync('test-account', 'test-secret', true)
  expect(native.invoke).toHaveBeenCalledWith('connect_xxt_sync', { account: 'test-account', password: 'test-secret', remember: true })
  await cancelXxtLogin()
  expect(native.invoke).toHaveBeenLastCalledWith('cancel_xxt_login', undefined)
})
