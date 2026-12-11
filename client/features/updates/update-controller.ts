// 统一维护 Windows 安装版与 Android 的更新状态、检查偏好及显式安装流程。
// 合并并发操作，跟踪真实下载及 Android 轮询和权限接续；便携版与浏览器不调用 Windows 更新器。
import { t } from '../../i18n'
import { reactive, readonly } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { getVersion } from '@tauri-apps/api/app'
import { check as checkUpdate, type DownloadEvent } from '@tauri-apps/plugin-updater'

type Platform = 'windows' | 'windows-portable' | 'android' | 'unsupported' | 'browser'
// downloadAndInstall 下载并交给 Windows 安装器，可上报进度；close 释放不再使用的候选对象。
type Candidate = { version: string; body?: string; downloadAndInstall(onEvent?: (event: DownloadEvent) => void): Promise<void>; close(): Promise<void> }
export interface AndroidUpdateSnapshot {
  status: 'idle' | 'checking' | 'available' | 'downloading' | 'verifying' | 'ready' | 'permission-required' | 'installer-opened' | 'cancelled' | 'error'
  update: { id: string; version: string; versionCode: number; notes: string; size: number; abi: string } | null
  downloaded: number
  total: number | null
  error: string | null
  errorStage: 'check' | 'install' | null
  canRequestInstalls: boolean
}
export interface UpdateDependencies {
  // 判断当前是否运行在可调用原生命令的 Tauri 环境中。
  native(): boolean
  // 识别原生平台及 Windows 安装版与便携版的区别。
  platform(): Promise<Exclude<Platform, 'browser'>>
  // 读取当前安装的应用版本。
  version(): Promise<string>
  // 查询 Windows 安装版更新；没有更新时返回空值。
  check(): Promise<Candidate | null>
  // 通过原生端打开应用的发布页面。
  openRelease(): Promise<void>
  // 请求 Android 检查更新并返回检查后的状态。
  checkAndroid(): Promise<AndroidUpdateSnapshot>
  // 读取 Android 当前的更新快照，不主动发起检查。
  androidStatus(): Promise<AndroidUpdateSnapshot>
  // 按候选 ID 下载 Android 安装包并取得处理结果。
  downloadAndroid(updateId: string): Promise<AndroidUpdateSnapshot>
  // 请求将指定 Android 安装包交给系统安装器。
  installAndroid(updateId: string): Promise<AndroidUpdateSnapshot>
  // 取消指定 Android 更新的下载或校验并返回最新状态。
  cancelAndroid(updateId: string): Promise<AndroidUpdateSnapshot>
  // 打开 Android 的系统安装权限设置页。
  openInstallSettings(): Promise<void>
  // 读取持久化的自动检查偏好；尚未保存时返回空值。
  readPreference(): string | null
  // 保存表示自动检查开关的字符串。
  writePreference(value: string): void
}
const preferenceKey = 'campus-planner-update-auto-check'
const defaults: UpdateDependencies = {
  // 使用 Tauri 的运行环境检测，避免浏览器调用原生命令。
  native: isTauri,
  // 通过原生命令查询本次运行支持的更新平台。
  platform: () => invoke('app_update_platform'),
  // 从 Tauri 应用元数据读取当前版本。
  version: getVersion,
  // 调用 Windows 更新插件查询候选版本，最多等待 15 秒。
  check: () => checkUpdate({ timeout: 15000 }),
  // 让原生端在系统浏览器打开项目发布页面。
  openRelease: () => invoke('open_app_release_page'),
  // 委托 Android 原生端检查可用更新。
  checkAndroid: () => invoke('check_android_app_update'),
  // 向原生端读取 Android 的进度、校验和安装权限状态。
  androidStatus: () => invoke('android_app_update_status'),
  // 将选中的候选 ID 传入原生下载命令。
  downloadAndroid: updateId => invoke('download_android_app_update', { updateId }),
  // 让原生端处理安装权限，并尝试打开指定候选的系统安装器。
  installAndroid: updateId => invoke('install_android_app_update', { updateId }),
  // 请求原生端取消指定候选正在进行的下载或校验。
  cancelAndroid: updateId => invoke('cancel_android_app_update', { updateId }),
  // 委托原生端打开 Android 系统安装权限设置。
  openInstallSettings: () => invoke('open_android_app_update_install_settings'),
  // 从网页存储读取自动检查偏好，不读取更新进度。
  readPreference: () => localStorage.getItem(preferenceKey),
  // 只将自动检查偏好写入网页存储。
  writePreference: value => localStorage.setItem(preferenceKey, value),
}
// 创建可替换原生依赖的更新控制器，向界面提供只读状态和操作入口。
export function createUpdateController(deps: UpdateDependencies = defaults) {
  let autoCheck = true
  try { autoCheck = deps.readPreference() !== 'false' } catch { /* WebView 中可能无法使用存储。 */ }
  const state = reactive({ platform: 'browser' as Platform, initialized: false, currentVersion: '', autoCheck,
    status: 'idle' as AndroidUpdateSnapshot['status'] | 'current' | 'installing',
    version: '', notes: '', error: '', checkError: '', statusError: '', preferenceError: '', downloaded: 0, total: undefined as number | undefined, canRequestInstalls: false })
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
  // 清除待执行的 Android 状态查询计时器。
  function stopPolling() { clearTimeout(poll); poll = undefined }
  // 将 Android 快照同步到界面，记录已校验的候选，并只在下载或校验期间继续轮询。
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
    const error = snapshot.error ?? ''
    // 状态读取会重放原生检查失败，不能覆盖更新的检查请求异常。
    if (snapshot.errorStage === 'check') state.checkError ||= error
    state.error = snapshot.errorStage === 'check' ? '' : error
    state.statusError = ''
    state.canRequestInstalls = snapshot.canRequestInstalls
    stopPolling()
    if (snapshot.status === 'downloading' || snapshot.status === 'verifying') {
      // 稍后再读取原生进度，避免持续立即查询。
      poll = setTimeout(() => { void refresh() }, 450)
    }
  }
  // 合并并发的 Android 状态查询，忽略检查、安装或取消之后失效的旧响应。
  function refresh(): Promise<void> {
    if (refreshing) return refreshing
    if (disposed || state.platform !== 'android' || checking) return Promise.resolve()
    const token = generation
    // 查询原生状态；失败时停止轮询并显示错误，结束后允许再次刷新。
    refreshing = (async () => {
      try { const snapshot = await deps.androidStatus(); if (token === generation) applyAndroid(snapshot) }
      catch (error) { if (token === generation && !disposed) { stopPolling(); state.statusError = t('updates.errors.status', { error: message(error) }) } }
    })().finally(() => { refreshing = undefined })
    return refreshing
  }
  // 停止轮询并使尚未返回的 Android 操作失效。
  function dispose() { disposed = true; generation++; stopPolling() }
  // 提取异常消息；对于不是 Error 的拒绝原因则转成字符串。
  const message = (error: unknown) => error instanceof Error ? error.message : String(error)
  // 识别更新平台、读取当前版本及 Android 快照，复用同一次初始化请求。
  function initialize(): Promise<void> {
    if (initialization) return initialization
    // 浏览器直接完成初始化、不调用原生端；原生初始化失败后允许重试。
    initialization = (async () => {
      if (!deps.native()) { state.initialized = true; return }
      state.platform = 'unsupported'
      state.checkError = ''
      try {
        state.platform = await deps.platform()
        state.currentVersion = await deps.version()
        if (state.platform === 'android') applyAndroid(await deps.androidStatus())
        state.initialized = true
      } catch (error) {
        state.status = 'error'; state.checkError = t('updates.errors.initialize', { error: message(error) })
        initialization = undefined
      }
    })()
    return initialization
  }
  // 在支持的安装版 Windows 或 Android 上检查新版本，不下载也不安装。
  function check(): Promise<void> {
    if (disposed || ['installing', 'downloading', 'verifying'].includes(state.status)) return Promise.resolve()
    if (installing) return installing
    if (checking) return checking
    // 等待平台就绪再检查；Windows 换候选时释放旧对象，检查失败则保留它供重试。
    checking = (async () => {
      await initialize()
      if (!state.initialized || (state.platform !== 'windows' && state.platform !== 'android')) return
      state.status = 'checking'; state.error = ''; state.checkError = ''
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
        state.status = 'error'; state.checkError = t('updates.errors.check', { error: message(error) })
      }
    })().finally(() => { checking = undefined })
    return checking
  }
  // 响应用户确认开始安装，复用尚在进行的操作；Android 已校验的包不再下载。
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
      // 等待 Android 下载和校验就绪后再请求安装器，取消后的结果不再推进安装。
      installing = (async () => {
        try {
          if (!ready) {
            state.status = 'downloading'; state.downloaded = 0; state.total = undefined
            // 下载命令未返回时，先通过独立状态查询获取进度。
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
    // 交给 Windows 更新插件下载和启动安装，并保留失败原因供界面显示。
    installing = (async () => {
      try {
        // 从插件事件累计实际字节数；下载结束表示进入安装阶段，而非安装成功。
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
  // 应用启动时只执行一次，初始化后按用户偏好与平台决定是否自动检查。
  async function start() {
    if (started) return
    started = true
    await initialize()
    if (state.autoCheck && (state.platform === 'windows' || state.platform === 'android')) await check()
  }
  // 更新自动检查开关并尝试持久化，存储失败时单独提示。
  function setAutoCheck(value: boolean) {
    state.autoCheck = value; state.preferenceError = ''
    try { deps.writePreference(String(value)) } catch { state.preferenceError = t('updates.errors.preference') }
  }
  // 只取消 Android 正在下载或校验的更新，使之前的进度和下载结果失效。
  async function cancel() {
    if (disposed || state.platform !== 'android' || !updateId || !['downloading', 'verifying'].includes(state.status)) return
    generation++; stopPolling()
    try { applyAndroid(await deps.cancelAndroid(updateId)) }
    catch (error) { state.error = t('updates.errors.cancel', { error: message(error) }); void refresh() }
  }
  // 仅在 Android 确实需要安装权限时打开系统设置，不将跳转视为授权或安装成功。
  async function openInstallSettings() {
    if (disposed || state.platform !== 'android' || state.status !== 'permission-required') return
    try { await deps.openInstallSettings() } catch (error) { state.error = t('updates.errors.permission-settings', { error: message(error) }) }
  }
  // 初始化后为 Android 或 Windows 便携版打开发布页，并向界面报告打开失败。
  async function openRelease() {
    await initialize()
    if (state.platform !== 'android' && state.platform !== 'windows-portable') return
    try { await deps.openRelease(); state.error = '' } catch (error) { state.error = t('updates.errors.release-page', { error: message(error) }) }
  }
  return { state: readonly(state), initialize, start, check, install, cancel, refresh, dispose, openInstallSettings, setAutoCheck, openRelease }
}
export const appUpdates = createUpdateController()
