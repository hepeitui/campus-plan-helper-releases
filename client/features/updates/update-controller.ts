// 统一维护 Windows 安装版与 Android 的更新状态、检查偏好及显式安装流程。
// 合并并发操作，跟踪真实下载及 Android 轮询和权限接续；便携版与浏览器不调用 Windows 更新器。
import { t } from '../../i18n'
import { reactive, readonly } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { getVersion } from '@tauri-apps/api/app'
import { check as checkUpdate, type DownloadEvent } from '@tauri-apps/plugin-updater'

type Platform = 'windows' | 'windows-portable' | 'android' | 'unsupported' | 'browser'
type Candidate = { version: string; body?: string; downloadAndInstall(onEvent?: (event: DownloadEvent) => void): Promise<void>; close(): Promise<void> }
export interface AndroidUpdateSnapshot {
  status: 'idle' | 'checking' | 'available' | 'downloading' | 'verifying' | 'ready' | 'permission-required' | 'installer-opened' | 'cancelled' | 'error'
  update: { id: string; version: string; versionCode: number; notes: string; size: number; abi: string } | null
  downloaded: number
  total: number | null
  error: string | null
  canRequestInstalls: boolean
}
export interface UpdateDependencies {
  native(): boolean
  platform(): Promise<Exclude<Platform, 'browser'>>
  version(): Promise<string>
  check(): Promise<Candidate | null>
  openRelease(): Promise<void>
  checkAndroid(): Promise<AndroidUpdateSnapshot>
  androidStatus(): Promise<AndroidUpdateSnapshot>
  downloadAndroid(updateId: string): Promise<AndroidUpdateSnapshot>
  installAndroid(updateId: string): Promise<AndroidUpdateSnapshot>
  cancelAndroid(updateId: string): Promise<AndroidUpdateSnapshot>
  openInstallSettings(): Promise<void>
  readPreference(): string | null
  writePreference(value: string): void
}
const preferenceKey = 'campus-planner-update-auto-check'
const defaults: UpdateDependencies = {
  native: isTauri,
  platform: () => invoke('app_update_platform'),
  version: getVersion,
  check: () => checkUpdate({ timeout: 15000 }),
  openRelease: () => invoke('open_app_release_page'),
  checkAndroid: () => invoke('check_android_app_update'),
  androidStatus: () => invoke('android_app_update_status'),
  downloadAndroid: updateId => invoke('download_android_app_update', { updateId }),
  installAndroid: updateId => invoke('install_android_app_update', { updateId }),
  cancelAndroid: updateId => invoke('cancel_android_app_update', { updateId }),
  openInstallSettings: () => invoke('open_android_app_update_install_settings'),
  readPreference: () => localStorage.getItem(preferenceKey),
  writePreference: value => localStorage.setItem(preferenceKey, value),
}
export function createUpdateController(deps: UpdateDependencies = defaults) {
  let autoCheck = true
  try { autoCheck = deps.readPreference() !== 'false' } catch { /* Storage can be unavailable in a WebView. */ }
  const state = reactive({ platform: 'browser' as Platform, initialized: false, currentVersion: '', autoCheck,
    status: 'idle' as AndroidUpdateSnapshot['status'] | 'current' | 'installing',
    version: '', notes: '', error: '', preferenceError: '', downloaded: 0, total: undefined as number | undefined, canRequestInstalls: false })
  let candidate: Candidate | null = null
  let initialization: Promise<void> | undefined
  let checking: Promise<void> | undefined
  let installing: Promise<void> | undefined
  let started = false
  let updateId = ''
  let verifiedId = ''
  let disposed = false
  let generation = 0
  let poll: ReturnType<typeof setTimeout> | undefined
  let refreshing: Promise<void> | undefined
  function stopPolling() { clearTimeout(poll); poll = undefined }
  function applyAndroid(snapshot: AndroidUpdateSnapshot) {
    if (disposed) return
    state.status = snapshot.status
    state.version = snapshot.update?.version ?? ''
    state.notes = snapshot.update?.notes ?? ''
    updateId = snapshot.update?.id ?? ''
    if (['ready', 'permission-required', 'installer-opened'].includes(snapshot.status)) verifiedId = updateId
    else if (snapshot.status === 'available' || snapshot.status === 'cancelled' || !updateId) verifiedId = ''
    state.downloaded = snapshot.downloaded
    state.total = snapshot.total && snapshot.total > 0 ? snapshot.total : undefined
    state.error = snapshot.error ?? ''
    state.canRequestInstalls = snapshot.canRequestInstalls
    stopPolling()
    if (snapshot.status === 'downloading' || snapshot.status === 'verifying') {
      poll = setTimeout(() => { void refresh() }, 450)
    }
  }
  function refresh(): Promise<void> {
    if (refreshing) return refreshing
    if (disposed || state.platform !== 'android' || checking) return Promise.resolve()
    const token = generation
    refreshing = (async () => {
      try { const snapshot = await deps.androidStatus(); if (token === generation) applyAndroid(snapshot) }
      catch (error) { if (token === generation && !disposed) { stopPolling(); state.error = t('updates.errors.status', { error: message(error) }) } }
    })().finally(() => { refreshing = undefined })
    return refreshing
  }
  function dispose() { disposed = true; generation++; stopPolling() }
  const message = (error: unknown) => error instanceof Error ? error.message : String(error)
  function initialize(): Promise<void> {
    if (initialization) return initialization
    initialization = (async () => {
      if (!deps.native()) { state.initialized = true; return }
      state.platform = 'unsupported'
      try {
        state.platform = await deps.platform()
        state.currentVersion = await deps.version()
        if (state.platform === 'android') applyAndroid(await deps.androidStatus())
        state.initialized = true
      } catch (error) {
        state.status = 'error'; state.error = t('updates.errors.initialize', { error: message(error) })
        initialization = undefined
      }
    })()
    return initialization
  }
  function check(): Promise<void> {
    if (disposed || ['installing', 'downloading', 'verifying'].includes(state.status)) return Promise.resolve()
    if (installing) return installing
    if (checking) return checking
    checking = (async () => {
      await initialize()
      if (!state.initialized || (state.platform !== 'windows' && state.platform !== 'android')) return
      state.status = 'checking'; state.error = ''
      try {
        if (state.platform === 'android') {
          generation++; stopPolling()
          const snapshot = await deps.checkAndroid()
          applyAndroid(snapshot)
          if (snapshot.status === 'idle' && !snapshot.update) state.status = 'current'
          return
        }
        const next = await deps.check()
        const previous = candidate
        candidate = next
        state.version = next?.version ?? ''; state.notes = next?.body ?? ''
        state.status = next ? 'available' : 'current'
        if (previous && previous !== next) void previous.close().catch(() => {})
      } catch (error) {
        state.status = 'error'; state.error = t('updates.errors.check', { error: message(error) })
      }
    })().finally(() => { checking = undefined })
    return checking
  }
  function install(): Promise<void> {
    if (installing) return installing
    if (disposed) return Promise.resolve()
    if (state.platform === 'android') {
      if (checking || !updateId || ['checking', 'downloading', 'verifying'].includes(state.status)) return Promise.resolve()
      const selected = updateId
      let token = ++generation
      stopPolling()
      const ready = verifiedId === selected
      state.error = ''
      installing = (async () => {
        try {
          if (!ready) {
            state.status = 'downloading'; state.downloaded = 0; state.total = undefined
            poll = setTimeout(() => { void refresh() }, 450)
            const snapshot = await deps.downloadAndroid(selected)
            if (token !== generation || disposed) return
            token = ++generation
            applyAndroid(snapshot)
            if (snapshot.status !== 'ready') return
          }
          const snapshot = await deps.installAndroid(selected)
          if (token === generation) token = ++generation
          if (token === generation) applyAndroid(snapshot)
        } catch (error) {
          if (token === generation && !disposed) { stopPolling(); state.status = 'error'; state.error = t('updates.errors.install', { error: message(error) }) }
        }
      })().finally(() => { installing = undefined })
      return installing
    }
    if (checking || !candidate || state.platform !== 'windows' || state.status === 'installing') return Promise.resolve()
    const selected = candidate
    state.status = 'downloading'; state.error = ''; state.downloaded = 0; state.total = undefined
    installing = (async () => {
      try {
        await selected.downloadAndInstall(event => {
          if (event.event === 'Started') { state.total = event.data.contentLength && event.data.contentLength > 0 ? event.data.contentLength : undefined; state.downloaded = 0 }
          else if (event.event === 'Progress') state.downloaded += event.data.chunkLength
          else state.status = 'installing'
        })
        state.status = 'installing'
      } catch (error) {
        state.status = 'error'; state.error = t('updates.errors.install', { error: message(error) })
      }
    })().finally(() => { installing = undefined })
    return installing
  }
  async function start() {
    if (started) return
    started = true
    await initialize()
    if (state.autoCheck && (state.platform === 'windows' || state.platform === 'android')) await check()
  }
  function setAutoCheck(value: boolean) {
    state.autoCheck = value; state.preferenceError = ''
    try { deps.writePreference(String(value)) } catch { state.preferenceError = t('updates.errors.preference') }
  }
  async function cancel() {
    if (disposed || state.platform !== 'android' || !updateId || !['downloading', 'verifying'].includes(state.status)) return
    generation++; stopPolling()
    try { applyAndroid(await deps.cancelAndroid(updateId)) }
    catch (error) { state.error = t('updates.errors.cancel', { error: message(error) }); void refresh() }
  }
  async function openInstallSettings() {
    if (disposed || state.platform !== 'android' || state.status !== 'permission-required') return
    try { await deps.openInstallSettings() } catch (error) { state.error = t('updates.errors.permission-settings', { error: message(error) }) }
  }
  async function openRelease() {
    await initialize()
    if (state.platform !== 'android' && state.platform !== 'windows-portable') return
    try { await deps.openRelease(); state.error = '' } catch (error) { state.error = t('updates.errors.release-page', { error: message(error) }) }
  }
  return { state: readonly(state), initialize, start, check, install, cancel, refresh, dispose, openInstallSettings, setAutoCheck, openRelease }
}
export const appUpdates = createUpdateController()
