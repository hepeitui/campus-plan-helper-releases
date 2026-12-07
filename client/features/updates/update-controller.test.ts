// 验证 Windows 与 Android 更新检查、下载、校验、取消和安装权限接续。
// 使用可控依赖检查单飞、迟到结果、真实字节进度及签名失败，不将交给安装器当成已安装。
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createUpdateController, type AndroidUpdateSnapshot, type UpdateDependencies } from './update-controller'
import type { DownloadEvent } from '@tauri-apps/plugin-updater'

function snapshot(status: AndroidUpdateSnapshot['status'] = 'available', canRequestInstalls = false): AndroidUpdateSnapshot {
  return { status, update: { id: 'opaque-id', version: '2.0.0', versionCode: 20, notes: '<b>plain notes</b>', size: 1000, abi: 'aarch64' }, downloaded: 0, total: 1000, error: null, canRequestInstalls }
}
afterEach(() => { vi.useRealTimers() })
function setup(platform: 'windows' | 'windows-portable' | 'android' | 'unsupported' = 'windows', native = true) {
  const candidate = { version: '2.0.0', body: '<script>not HTML</script>', close: vi.fn(async () => {}), downloadAndInstall: vi.fn(async (_event?: (event: DownloadEvent) => void) => {}) }
  const deps = {
    native: vi.fn(() => native), platform: vi.fn(async () => platform), version: vi.fn(async () => '1.0.0'),
    check: vi.fn<UpdateDependencies['check']>(async () => candidate), openRelease: vi.fn(async () => {}),
    checkAndroid: vi.fn(async () => snapshot()), androidStatus: vi.fn<UpdateDependencies['androidStatus']>(async () => ({ ...snapshot('idle'), update: null })),
    downloadAndroid: vi.fn(async (_id: string) => snapshot('ready')),
    installAndroid: vi.fn(async (_id: string) => snapshot('installer-opened')),
    cancelAndroid: vi.fn(async (_id: string) => snapshot('cancelled')), openInstallSettings: vi.fn(async () => {}),
    readPreference: vi.fn<UpdateDependencies['readPreference']>(() => null), writePreference: vi.fn((_value: string) => {}),
  }
  return { controller: createUpdateController(deps), deps, candidate }
}

describe('application updater', () => {
  it('deduplicates startup and manual checks without downloading until explicit installation', async () => {
    const { controller, deps, candidate } = setup()
    await Promise.all([controller.start(), controller.start(), controller.check(), controller.check()])
    expect(deps.check).toHaveBeenCalledTimes(1)
    expect(controller.state.status).toBe('available')
    expect(candidate.downloadAndInstall).not.toHaveBeenCalled()
    await controller.install()
    expect(candidate.downloadAndInstall).toHaveBeenCalledTimes(1)
  })

  it('distinguishes a failed check from a successful no-update response and retains a retry candidate', async () => {
    const { controller, deps, candidate } = setup()
    await controller.check()
    deps.check.mockRejectedValueOnce(new Error('network offline'))
    await controller.check()
    expect(controller.state.status).toBe('error')
    expect(controller.state.error).toContain('network offline')
    expect(controller.state.version).toBe('2.0.0')
    await controller.install()
    expect(candidate.downloadAndInstall).toHaveBeenCalledOnce()
    // Use a fresh controller: a Windows installer has already taken ownership above.
    const fresh = setup()
    fresh.deps.check.mockResolvedValueOnce(null)
    await fresh.controller.check()
    expect(fresh.controller.state.status).toBe('current')
    expect(fresh.controller.state.error).toBe('')
  })

  it('deduplicates installation and never reports success on a signature failure; retry remains explicit', async () => {
    const { controller, candidate } = setup()
    await controller.check()
    let rejectDownload!: (error: Error) => void
    candidate.downloadAndInstall.mockImplementationOnce(event => new Promise<void>((_resolve, reject) => {
      rejectDownload = reject
      event?.({ event: 'Started', data: {} })
      event?.({ event: 'Progress', data: { chunkLength: 123 } })
      event?.({ event: 'Finished' })
    }))
    const first = controller.install()
    const second = controller.install()
    expect(first).toBe(second)
    expect(controller.state.total).toBeUndefined()
    expect(controller.state.downloaded).toBe(123)
    rejectDownload(new Error('invalid signature'))
    await first
    expect(controller.state.status).toBe('error')
    expect(controller.state.error).toContain('invalid signature')
    expect(candidate.downloadAndInstall).toHaveBeenCalledTimes(1)
    await controller.install()
    expect(candidate.downloadAndInstall).toHaveBeenCalledTimes(2)
    expect(controller.state.status).toBe('installing')
  })
  it.each(['android', 'windows-portable', 'unsupported'] as const)('never invokes the Windows updater on %s', async platform => {
    const { controller, deps } = setup(platform)
    await controller.start(); await controller.check(); await controller.install(); await controller.openRelease()
    expect(deps.check).not.toHaveBeenCalled()
    expect(deps.openRelease).toHaveBeenCalledTimes(platform === 'android' || platform === 'windows-portable' ? 1 : 0)
  })

  it('does not invoke native commands in a browser', async () => {
    const { controller, deps } = setup('windows', false)
    await controller.start(); await controller.check(); await controller.install(); await controller.openRelease()
    expect(controller.state.platform).toBe('browser')
    expect(deps.platform).not.toHaveBeenCalled()
    expect(deps.version).not.toHaveBeenCalled()
    expect(deps.check).not.toHaveBeenCalled()
    expect(deps.openRelease).not.toHaveBeenCalled()
  })

  it.each(['windows', 'android'] as const)('persists only the auto-check preference and honors it at startup on %s', async platform => {
    const { deps } = setup(platform)
    deps.readPreference.mockReturnValue('false')
    const controller = createUpdateController(deps)
    await controller.start()
    expect(deps.check).not.toHaveBeenCalled()
    controller.setAutoCheck(true)
    expect(deps.writePreference).toHaveBeenCalledExactlyOnceWith('true')
    await controller.check()
    expect(platform === 'android' ? deps.checkAndroid : deps.check).toHaveBeenCalledOnce()
    expect(deps.writePreference).toHaveBeenCalledTimes(1)
  })

  it('checks Android at startup without downloading and continues permission handoff without redownloading', async () => {
    const { controller, deps } = setup('android')
    await Promise.all([controller.start(), controller.start(), controller.check()])
    expect(deps.checkAndroid).toHaveBeenCalledOnce()
    expect(deps.downloadAndroid).not.toHaveBeenCalled()
    deps.installAndroid.mockResolvedValueOnce(snapshot('permission-required'))
    await controller.install()
    expect(controller.state.status).toBe('permission-required')
    expect(deps.downloadAndroid).toHaveBeenCalledExactlyOnceWith('opaque-id')
    expect(deps.openInstallSettings).not.toHaveBeenCalled()
    await controller.openInstallSettings()
    expect(deps.openInstallSettings).toHaveBeenCalledOnce()
    deps.androidStatus.mockResolvedValueOnce(snapshot('permission-required', true))
    await controller.refresh()
    expect(controller.state.canRequestInstalls).toBe(true)
    expect(deps.installAndroid).toHaveBeenCalledTimes(1)
    await controller.install()
    expect(deps.downloadAndroid).toHaveBeenCalledTimes(1)
    expect(controller.state.status).toBe('installer-opened')
    await controller.install()
    expect(deps.downloadAndroid).toHaveBeenCalledTimes(1)
    expect(deps.installAndroid).toHaveBeenCalledTimes(3)
    controller.dispose()
  })

  it('polls actual Android progress, cancels without installer handoff and ignores late download completion', async () => {
    vi.useFakeTimers()
    const { controller, deps } = setup('android')
    await controller.check()
    let complete!: (value: AndroidUpdateSnapshot) => void
    deps.downloadAndroid.mockImplementationOnce(() => new Promise(resolve => { complete = resolve }))
    const action = controller.install()
    expect(controller.install()).toBe(action)
    deps.androidStatus.mockResolvedValueOnce({ ...snapshot('downloading'), downloaded: 450 })
    await vi.advanceTimersByTimeAsync(450)
    expect(controller.state.downloaded).toBe(450)
    expect(controller.state.total).toBe(1000)
    await controller.cancel()
    complete(snapshot('ready'))
    await action
    expect(controller.state.status).toBe('cancelled')
    expect(deps.installAndroid).not.toHaveBeenCalled()
    const calls = deps.androidStatus.mock.calls.length
    await vi.advanceTimersByTimeAsync(1000)
    expect(deps.androidStatus).toHaveBeenCalledTimes(calls)
    await controller.install()
    expect(deps.downloadAndroid).toHaveBeenCalledTimes(2)
    controller.dispose()
  })

  it('keeps Android signature failures retryable and stops polling when disposed', async () => {
    vi.useFakeTimers()
    const { controller, deps } = setup('android')
    await controller.check()
    deps.downloadAndroid.mockRejectedValueOnce(new Error('invalid signature'))
    await controller.install()
    expect(controller.state.status).toBe('error')
    expect(controller.state.error).toContain('invalid signature')
    expect(deps.installAndroid).not.toHaveBeenCalled()
    await controller.install()
    expect(controller.state.status).toBe('installer-opened')
    controller.dispose()
    const calls = deps.androidStatus.mock.calls.length
    await vi.advanceTimersByTimeAsync(1000)
    await controller.refresh()
    expect(deps.androidStatus).toHaveBeenCalledTimes(calls)
  })
  it('keeps Windows byte progress honest and blocks repeated actions after installer handoff', async () => {
    const { controller, deps, candidate } = setup()
    await controller.check()
    candidate.downloadAndInstall.mockImplementationOnce(async event => {
      event?.({ event: 'Started', data: { contentLength: 1000 } })
      event?.({ event: 'Progress', data: { chunkLength: 250 } })
      expect(controller.state.downloaded).toBe(250)
      expect(controller.state.total).toBe(1000)
      expect(controller.state.status).toBe('downloading')
      await controller.check()
      event?.({ event: 'Finished' })
    })
    await controller.install()
    await controller.check()
    await controller.install()
    expect(deps.check).toHaveBeenCalledOnce()
    expect(candidate.downloadAndInstall).toHaveBeenCalledOnce()
    expect(controller.state.status).toBe('installing')
  })
})
