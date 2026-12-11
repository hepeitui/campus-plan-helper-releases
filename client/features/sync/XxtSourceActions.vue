<script setup lang="ts">
// 协调学习通本机登录、读取范围与提醒选择、预览加入及自动读取授权。
// 将登录与读取反馈分离，按工作区、修订和操作代次过滤旧响应，清理未授权凭据。
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type { Workspace } from '../../shared/domain/contracts'
import { useWorkspace } from '../../shared/state/workspace'
import { emptyXxtStatus, type XxtCategory, type XxtSyncResult, type XxtAutomationStatus, type XxtAutomationSettings } from './xxt'
import { applyXxtSync, cancelXxtLogin, configureXxtSync, connectXxtSync, disconnectXxtSync, previewXxtSync, xxtNativeAvailable, xxtSyncStatus, xxtAutomationStatus, configureXxtAutomation, setXxtLaunchAtLogin } from './xxt-native'
import { isXxtReadCancelled } from './xxt-read-progress'
import { useI18n } from '../../i18n'
const { t } = useI18n()
const emit = defineEmits<{ imported: [workspace: Workspace] }>()
const { workspace } = useWorkspace()
const available = xxtNativeAvailable()
const status = ref(emptyXxtStatus())
const account = ref('')
const password = ref('')
const remember = ref(true)
const loggingIn = ref(false)
const loginFeedback = ref<{ message: string; error: boolean } | null>(null)
const categories = ref<XxtCategory[]>(['assignments', 'exams'])
const withDefaultReminders = ref(true)
const automation = ref<XxtAutomationStatus | null>(null)
const android = /Android/i.test(navigator.userAgent)
const windows = /Windows/i.test(navigator.userAgent)
// 把原生返回的后台运行状态映射为本地化标签。
const backgroundLabels = computed(() => ({ disabled: t('xxt.background-state.disabled'), scheduled: t('xxt.background-state.scheduled'), running: t('xxt.background-state.running'), restricted: t('xxt.background-state.restricted'), needs_login: t('xxt.background-state.needs-login') }))
const savedNotes = ref<string[]>([])
const automatic = ref(false)
const interval = ref(60)
const busy = ref(false)
const revoking = ref(false)
const notice = ref('')
const readFeedback = ref<{ message: string; error: boolean } | null>(null)
const refreshPending = ref(false)
const refreshFeedback = ref<{ message: string; error: boolean } | null>(null)
let disposed = false
let epoch = 0
let unlisten: UnlistenFn | undefined
// 判断定期读取间隔是否为 30 到 1440 分钟之间的整数。
const validInterval = computed(() => Number.isInteger(interval.value) && interval.value >= 30 && interval.value <= 1440)
let readVersion = 0
// 使在途读取失效，并清除本次定期读取选择、读取反馈和保存备注。
function invalidate() { ++readVersion; automatic.value = false; readFeedback.value = null; savedNotes.value = [] }
let statusVersion = 0
let activeRefresh: { workspaceId: string; manual: boolean } | undefined
// 读取范围或默认提醒发生变化时，立即使原选择下的读取失效。
watch([categories, withDefaultReminders], invalidate, { deep: true, flush: 'sync' })
// 工作区修订变化时，使基于旧修订的读取失效。
watch(() => workspace.value?.workspaceRevision, invalidate, { flush: 'sync' })
// 切换工作区时清除凭据输入和旧反馈，取消尚未完成的登录，再读取新工作区状态。
watch(() => workspace.value?.workspaceId, () => {
  ++epoch
  activeRefresh = undefined; refreshPending.value = false; refreshFeedback.value = null
  password.value = ''; account.value = ''
  loginFeedback.value = null
  if (loggingIn.value) { loggingIn.value = false; void cancelXxtLogin().catch(() => {}) }
  invalidate(); status.value = emptyXxtStatus(); automation.value = null; notice.value = ''; busy.value = revoking.value
  void reloadStatus()
}, { flush: 'sync' })
// 独占执行一次原生操作，使旧状态刷新失效，并按当前工作区处理操作结果。
async function run(action: (current: () => boolean) => Promise<void>) {
  if (busy.value || !available) return
  ++statusVersion
  activeRefresh = undefined; refreshPending.value = false; refreshFeedback.value = null
  busy.value = true; notice.value = ''
  const token = epoch
  const workspaceId = workspace.value?.workspaceId
  // 检查该操作是否仍属于当前工作区，且组件未卸载。
  const current = () => !disposed && token === epoch && workspace.value?.workspaceId === workspaceId
  try { await action(current) }
  catch (error) { if (current()) notice.value = isXxtReadCancelled(error) ? t('xxt.feedback.read-cancelled') : t('xxt.feedback.operation-failed', { error: String(error) }) }
  finally { if (current()) busy.value = false }
}
// 只将当前工作区且不早于当前修订的保存结果通知父组件。
function persisted(result: XxtSyncResult) {
  if (disposed || !workspace.value || result.workspace.workspaceId !== workspace.value.workspaceId || result.workspace.workspaceRevision < workspace.value.workspaceRevision) return false
  status.value = result.status
  emit('imported', result.workspace)
  return true
}
// 从表单读取凭据以兼容静默自动填充，并按记住登录的选择保留或清空密码输入。
async function connect(event: Event) {
  if (busy.value || !available) return
  // 自动填充可能更改控件的值，却不触发 Vue 的 input 事件。
  const form = event.currentTarget as HTMLFormElement
  const accountInput = form.elements.namedItem('account') as HTMLInputElement
  const passwordInput = form.elements.namedItem('password') as HTMLInputElement
  const username = accountInput.value.trim()
  const secret = passwordInput.value
  if (!username || !secret) { loginFeedback.value = { message: t('xxt.feedback.account-required'), error: true }; return }
  account.value = username
  password.value = remember.value ? secret : ''
  passwordInput.value = password.value
  const token = epoch
  loggingIn.value = true
  loginFeedback.value = null
  try {
    await run(async current => {
      try {
        const value = await connectXxtSync(username, secret, remember.value)
        if (!current()) return
        status.value = value; invalidate()
        loginFeedback.value = value.connected
          ? { message: t('xxt.feedback.login-success'), error: false }
          : { message: t('xxt.feedback.login-not-connected', { error: value.lastError || t('xxt.feedback.invalid-session') }), error: true }
      } catch (error) {
        if (current()) loginFeedback.value = { message: t('xxt.feedback.login-error', { error: String(error), connection: status.value.connected ? t('xxt.feedback.previous-connection-kept') : t('xxt.disconnected') }), error: true }
      }
    })
  } finally { if (token === epoch) { if (!remember.value) password.value = ''; loggingIn.value = false } }
}
// 请求取消本机正在进行的登录，并阻止迟到的登录结果更新界面。
async function cancelLogin() {
  if (!loggingIn.value || revoking.value) return
  const token = ++epoch; if (!remember.value) password.value = ''; loggingIn.value = false
  revoking.value = true; busy.value = true
  try {
    await cancelXxtLogin()
    if (!disposed && token === epoch) loginFeedback.value = { message: t('xxt.feedback.login-cancelled'), error: false }
  } catch {
    if (!disposed && token === epoch) loginFeedback.value = { message: t('xxt.feedback.cancel-login-failed'), error: true }
  } finally { if (!disposed) { revoking.value = false; busy.value = false } }
}
// 按选定范围先预览再加入，保存成功后统计任务变化并显示备注。
async function read() {
  if (!validInterval.value || !workspace.value) return
  await run(async current => {
    readFeedback.value = null; savedNotes.value = []
    const workspaceId = workspace.value!.workspaceId
    const revision = workspace.value!.workspaceRevision
    const version = readVersion
    const selected = [...categories.value]
    const reminders = withDefaultReminders.value
    const enableAutomatic = automatic.value
    const minutes = interval.value
    const before = new Map(workspace.value!.entities.filter(entity => entity.kind === 'task').map(entity => [entity.id, { revision: entity.revision, deleted: entity.versions.every(version => version.deleted) }]))
    // 检查读取所用的工作区、修订、范围和提醒选项是否仍有效。
    const currentRead = () => current() && version === readVersion && workspace.value?.workspaceId === workspaceId && workspace.value?.workspaceRevision === revision && selected.join(',') === categories.value.join(',') && reminders === withDefaultReminders.value
    let applying = false
    readFeedback.value = { message: t('xxt.feedback.reading-unsaved'), error: false }
    try {
      const value = await previewXxtSync(selected, reminders)
      if (!currentRead()) return
      applying = true
      readFeedback.value = { message: t('xxt.feedback.joining'), error: false }
      const result = await applyXxtSync(value.preview.previewId, enableAutomatic, minutes)
      if (!currentRead()) return
      let added = 0; let updated = 0; let deleted = 0
      for (const entity of result.workspace.entities) {
        if (entity.kind !== 'task') continue
        const previous = before.get(entity.id)
        const removed = entity.versions.every(version => version.deleted)
        if (!previous) { if (!removed) ++added }
        else if (entity.revision !== previous.revision) {
          if (!previous.deleted && removed) ++deleted
          else if (!removed) ++updated
        }
      }
      if (!persisted(result) || !current()) return
      savedNotes.value = [...(value.notes ?? []), ...value.items.filter(item => item.category === 'exams' && !item.start).map(item => t('xxt.feedback.exam-time-unknown', { title: item.title }))]
      readFeedback.value = { message: t('xxt.feedback.joined', { added, updated, deleted, status: result.status.lastError ? t('xxt.feedback.saved-warning', { error: result.status.lastError }) : result.status.enabled ? t('xxt.feedback.automatic-authorized') : t('xxt.feedback.automatic-not-enabled') }), error: !!result.status.lastError }
    } catch (error) {
      if (currentRead()) readFeedback.value = isXxtReadCancelled(error)
        ? { message: t('xxt.feedback.read-cancelled-unsaved'), error: false }
        : { message: t('xxt.feedback.read-error', { stage: applying ? t('xxt.feedback.join-failed') : status.value.connected ? t('xxt.feedback.connected-read-failed') : t('xxt.feedback.disconnected-read-failed'), error: String(error) }), error: true }
    }
  })
}
// 保存定期读取开关和当前间隔，更新账户状态而不导入记录。
async function configure(enabled: boolean) {
  await run(async current => {
    const value = await configureXxtSync(enabled, interval.value)
    if (!current()) return
    status.value = value
    notice.value = enabled ? t('xxt.feedback.automatic-saved') : t('xxt.feedback.automatic-stopped')
  })
}
// 撤销学习通连接，使在途操作失效，并在确认断开后清空凭据输入。
async function disconnect() {
  if (!available || revoking.value || disposed) return
  const token = ++epoch
  revoking.value = true; busy.value = true; invalidate()
  loggingIn.value = false
  if (!remember.value) password.value = ''
  activeRefresh = undefined; refreshPending.value = false; refreshFeedback.value = null
  notice.value = ''
  loginFeedback.value = { message: t('xxt.feedback.disconnecting'), error: false }
  try {
    const value = await disconnectXxtSync()
    if (disposed || token !== epoch) return
    status.value = value
    if (!value.connected) { account.value = ''; password.value = '' }
    loginFeedback.value = value.connected
      ? { message: t('xxt.feedback.still-connected'), error: true }
      : { message: t('xxt.feedback.disconnected'), error: false }
  } catch (error) {
    if (!disposed && token === epoch) loginFeedback.value = { message: t('xxt.feedback.disconnect-failed', { error: String(error) }), error: true }
  } finally {
    if (!disposed) {
      revoking.value = false; busy.value = false
      if (token !== epoch) void reloadStatus()
    }
  }
}
// 更新账户和设备自动化状态；手动刷新可接替自动刷新，并单独显示反馈。
async function reloadStatus(manual = false) {
  const workspaceId = workspace.value?.workspaceId
  if (!available || busy.value || !workspaceId || (activeRefresh?.workspaceId === workspaceId && (!manual || activeRefresh.manual))) return
  const request = { workspaceId, manual }
  activeRefresh = request
  if (manual) { refreshPending.value = true; refreshFeedback.value = null }
  const version = ++statusVersion
  const token = epoch
  // 确认刷新响应仍是当前工作区的最新请求，且没有被其他操作接替。
  const current = () => !disposed && !busy.value && version === statusVersion && token === epoch && workspace.value?.workspaceId === workspaceId
  try {
    const value = await xxtSyncStatus()
    if (!current()) return
    const scopeChanged = value.categories.length !== status.value.categories.length || value.categories.some(category => !status.value.categories.includes(category))
    status.value = value; interval.value = value.intervalMinutes
    if (scopeChanged && value.categories.length && (value.categories.length !== categories.value.length || value.categories.some(category => !categories.value.includes(category)))) categories.value = [...value.categories]
    const local = await xxtAutomationStatus(workspaceId)
    if (!current()) return
    automation.value = local
    if (manual) refreshFeedback.value = { message: t('xxt.feedback.account-refreshed'), error: false }
  } catch (error) {
    if (current()) {
      if (manual) refreshFeedback.value = { message: t('xxt.feedback.manual-refresh-failed', { error: String(error) }), error: true }
      else notice.value = t('xxt.feedback.refresh-failed', { error: String(error) })
    }
  } finally {
    if (activeRefresh === request) { activeRefresh = undefined; refreshPending.value = false }
  }
}
// 修改当前工作区的一项设备自动化设置；启用后台读取前检查已保存的授权与会话。
async function configureAutomation(key: keyof XxtAutomationSettings, event: Event) {
  const workspaceId = workspace.value?.workspaceId
  const enabled = requestedChecked(event, automation.value?.settings[key] ?? false)
  await run(async current => {
    if (!automation.value || !workspaceId) return
    if (key === 'backgroundEnabled' && enabled && (!status.value.enabled || !status.value.categories.length || !status.value.connected || !status.value.remembered)) {
      notice.value = t('xxt.feedback.background-prerequisites')
      return
    }
    const value = await configureXxtAutomation({ [key]: enabled }, workspaceId)
    if (current()) automation.value = value
  })
}
// 将用户选择的登录时启动开关交给原生端保存，再采用返回的状态。
async function launch(event: Event) {
  const enabled = requestedChecked(event, automation.value?.launchAtLogin ?? false)
  await run(async current => { const value = await setXxtLaunchAtLogin(enabled); if (current()) automation.value = value })
}
// 取出用户想设置的勾选值，同时把控件恢复为原生端已确认的值。
function requestedChecked(event: Event, authoritative: boolean) {
  const input = event.currentTarget as HTMLInputElement
  const desired = input.checked
  input.checked = authoritative
  return desired
}
// 页面可见时重新读取本机状态，以响应重新聚焦或恢复显示。
function resume() { if (document.visibilityState === 'visible') void reloadStatus() }
// 挂载后加载初始状态，并监听页面恢复与原生同步更新事件。
onMounted(() => {
  void reloadStatus()
  document.addEventListener('visibilitychange', resume)
  window.addEventListener('focus', resume)
  // 收到原生同步事件时，只采用当前工作区且修订未过期的状态。
  if (available) void listen<XxtSyncResult>('xxt-sync-updated', event => {
    const value = event.payload
    if (!disposed && !revoking.value && workspace.value?.workspaceId === value.workspace.workspaceId && value.workspace.workspaceRevision >= workspace.value.workspaceRevision) status.value = value.status
  }).then(stop => { if (disposed) stop(); else unlisten = stop }).catch(error => {
    if (!disposed) notice.value = t('xxt.feedback.listener-unavailable', { error: String(error) })
  })
})
// 卸载前解除事件监听、清空凭据输入，并取消仍在进行的登录。
onBeforeUnmount(() => { document.removeEventListener('visibilitychange', resume); window.removeEventListener('focus', resume); account.value = ''; password.value = ''; if (loggingIn.value) void cancelXxtLogin().catch(() => {}); disposed = true; ++epoch; unlisten?.() })
</script>

<template>
  <section class="xxt-source" aria-labelledby="xxt-source-title">
    <header class="source-header">
      <h3 id="xxt-source-title">{{ t('xxt.title') }}</h3>
      <p>{{ t('xxt.description') }}</p>
    </header>
    <p v-if="!available" class="feedback" role="status">{{ t('xxt.native-required') }}</p>
    <template v-else>
      <section class="source-section" aria-labelledby="xxt-login-title">
        <h4 id="xxt-login-title">{{ t('xxt.login-title') }}</h4>
        <div class="account-status">
          <p role="status">{{ status.connected ? t('xxt.connected', { account: status.accountLabel || t('xxt.account') }) : t('xxt.disconnected') }}</p>
          <p>{{ t(status.enabled ? 'xxt.automatic-enabled' : 'xxt.automatic-disabled') }}</p>
          <p>{{ t('xxt.last-success', { time: status.lastSuccess || t('common.none-yet') }) }}</p>
          <p>{{ t('xxt.credentials-label', { status: t(status.credentialsSaved ? 'xxt.credentials-saved' : status.remembered ? 'xxt.session-only' : 'xxt.credentials-unsaved') }) }}</p>
        </div>
        <p v-if="status.lastError" class="feedback error" role="alert">{{ t('xxt.last-error', { error: status.lastError }) }}</p>
        <form @submit.prevent="connect">
          <div class="login-fields">
            <div class="field">
              <label for="xxt-account">{{ t('xxt.account-input') }}</label>
              <input id="xxt-account" v-model="account" name="account" autocomplete="username" aria-describedby="xxt-account-hint" :disabled="busy" required>
              <p id="xxt-account-hint" class="hint">{{ t('xxt.account-hint') }}</p>
            </div>
            <div class="field">
              <label for="xxt-password">{{ t('xxt.password-input') }}</label>
              <input id="xxt-password" v-model="password" name="password" type="password" autocomplete="current-password" aria-describedby="xxt-password-hint" :disabled="busy" required>
              <p id="xxt-password-hint" class="hint">{{ t('xxt.password-hint') }}</p>
            </div>
          </div>
          <label class="switch-row"><span>{{ t('xxt.remember-description') }}</span><input v-model="remember" role="switch" type="checkbox" :disabled="busy"></label>
          <div class="actions">
            <button type="submit" :disabled="busy">{{ t(loggingIn ? 'xxt.logging-in' : 'xxt.login-connect') }}</button>
            <button v-if="loggingIn" type="button" :disabled="revoking" @click="cancelLogin">{{ t('xxt.cancel-login') }}</button>
            <button type="button" :disabled="busy || refreshPending" @click="reloadStatus(true)">{{ t(refreshPending ? 'xxt.refreshing-account' : 'xxt.refresh-account') }}</button>
          </div>
          <p v-if="loggingIn" class="feedback" role="status">{{ t('xxt.verifying-login') }}</p>
          <p v-else-if="loginFeedback" class="feedback" :class="{ error: loginFeedback.error }" :role="loginFeedback.error ? 'alert' : 'status'">{{ loginFeedback.message }}</p>
          <p class="hint">{{ t('xxt.refresh-hint') }}</p>
          <p v-if="refreshPending" class="feedback" role="status">{{ t('xxt.reading-account') }}</p>
          <p v-else-if="refreshFeedback" class="feedback" :class="{ error: refreshFeedback.error }" :role="refreshFeedback.error ? 'alert' : 'status'">{{ refreshFeedback.message }}</p>
        </form>
      </section>
      <fieldset class="source-section" :disabled="busy || !status.connected" aria-describedby="xxt-read-authorization">
        <legend>{{ t('xxt.read-range') }}</legend>
        <p v-if="!status.connected" class="hint">{{ t('xxt.connect-before-read') }}</p>
        <div class="scope-options">
          <label class="check"><input v-model="categories" type="checkbox" value="assignments">{{ t('xxt.read-range-homework') }}</label>
          <label class="check"><input v-model="categories" type="checkbox" value="exams">{{ t('xxt.read-range-exams') }}</label>
          <label class="check"><input v-model="categories" type="checkbox" value="notices">{{ t('xxt.read-range-notifications') }}</label>
        </div>
        <label class="switch-row"><span>{{ t('xxt.default-reminders') }}</span><input v-model="withDefaultReminders" role="switch" type="checkbox" aria-describedby="xxt-reminders-hint"></label>
        <details>
          <summary>{{ t('xxt.reminders-details') }}</summary>
          <p id="xxt-reminders-hint">{{ t('xxt.default-reminders-hint') }}</p>
        </details>
        <label class="switch-row"><span>{{ t('xxt.automatic-after-join') }}</span><input v-model="automatic" role="switch" type="checkbox" aria-describedby="xxt-read-authorization"></label>
        <p id="xxt-read-authorization" class="hint">{{ t('xxt.read-authorization') }}</p>
        <div class="actions">
          <button class="btn-primary" type="button" :disabled="busy || !status.connected || !categories.length || !validInterval" @click="read">{{ t('xxt.read-and-join') }}</button>
        </div>
        <p v-if="readFeedback" class="feedback" :class="{ error: readFeedback.error }" :role="readFeedback.error ? 'alert' : 'status'">{{ readFeedback.message }}</p>
      </fieldset>
      <ul v-if="savedNotes.length" class="merge-notes" :aria-label="t('xxt.merge-notes-label')"><li v-for="note in savedNotes" :key="note">{{ note }}</li></ul>
      <section class="source-section" aria-labelledby="xxt-automation-title">
        <h4 id="xxt-automation-title">{{ t('xxt.automation-title') }}</h4>
        <div class="field interval-field">
          <label for="xxt-interval">{{ t('xxt.interval-input') }}</label>
          <input id="xxt-interval" v-model.number="interval" type="number" min="30" max="1440" step="1" :disabled="busy" :aria-invalid="!validInterval" :aria-describedby="!validInterval ? 'xxt-interval-error' : undefined">
        </div>
        <p v-if="!validInterval" id="xxt-interval-error" class="feedback error" role="alert">{{ t('xxt.invalid-interval') }}</p>
        <div v-if="status.connected" class="actions">
          <button v-if="status.enabled" type="button" :disabled="busy || !validInterval" @click="configure(true)">{{ t('xxt.save-interval') }}</button>
          <button v-if="status.enabled" type="button" :disabled="busy" @click="configure(false)">{{ t('xxt.disable-automatic') }}</button>
          <button v-else-if="status.categories.length" type="button" :disabled="busy || !validInterval" @click="configure(true)">{{ t('xxt.enable-automatic') }}</button>
        </div>
        <template v-if="automation">
          <label class="switch-row"><span>{{ t('xxt.background-enable') }}</span><input type="checkbox" role="switch" :checked="automation.settings.backgroundEnabled" :disabled="busy" aria-describedby="xxt-background-hint" @change="configureAutomation('backgroundEnabled', $event)"></label>
          <p class="hint">{{ t('xxt.background-status', { status: backgroundLabels[automation.backgroundState], last: automation.lastRunAt || t('common.none-yet'), next: automation.nextRunAt || t('common.none-yet') }) }}</p>
          <p id="xxt-background-hint" class="hint">{{ t('xxt.background-hint') }}</p>
          <p class="hint">{{ t(android ? 'xxt.android-background-hint' : 'xxt.desktop-background-hint') }}</p>
          <label v-if="windows" class="switch-row"><span>{{ t('xxt.launch-at-login') }}</span><input type="checkbox" role="switch" :checked="automation.launchAtLogin" :disabled="busy" @change="launch($event)"></label>
          <p v-if="automation.lastError" class="feedback error" role="alert">{{ t('xxt.automation-error', { error: automation.lastError }) }}</p>
        </template>
      </section>
      <div v-if="status.connected" class="actions disconnect-actions">
        <button class="btn-danger" type="button" :disabled="revoking" @click="disconnect">{{ t(busy ? 'xxt.disconnect-cancel' : 'xxt.disconnect-clear') }}</button>
      </div>
    </template>
    <details class="privacy-details">
      <summary>{{ t('xxt.privacy-details') }}</summary>
      <p>{{ t('xxt.limitations') }}</p>
      <p>{{ t('xxt.login-privacy') }}</p>
    </details>
    <p v-if="busy && !loggingIn" class="feedback" role="status">{{ t('common.processing') }}</p>
    <p v-if="notice" class="feedback" role="status">{{ notice }}</p>
  </section>
</template>

<style scoped>
.xxt-source{display:grid;gap:var(--space-2xl);min-width:0;color:var(--color-text-primary)}
.source-header,.source-section,form,.field{display:grid;gap:var(--space-md);min-width:0}
.source-header{gap:var(--space-sm)}
h3,h4,p,ul{margin:0}h3{font-size:var(--font-size-section)}h4,legend{font-size:var(--font-size-subheading);font-weight:var(--font-weight-semibold)}
p,span,label,li{overflow-wrap:anywhere}.hint{color:var(--color-text-secondary);font-size:var(--font-size-note)}
.source-section{padding:var(--space-lg);background:var(--color-background);border:0;border-radius:var(--radius-md)}
.account-status{display:grid;gap:var(--space-xs)}
.login-fields{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:var(--space-lg)}
.field{gap:var(--space-sm)}.field>label{font-weight:var(--font-weight-medium)}
.actions,.scope-options{display:flex;flex-wrap:wrap;gap:var(--space-sm)}
.actions>button{max-width:100%;white-space:normal}
input{box-sizing:border-box;min-width:0;font:inherit}
.field>input{width:100%}.interval-field{max-width:var(--width-school-controls)}
.check{display:flex;align-items:center;gap:var(--space-sm);min-height:var(--height-md)}
.check input{flex:none}
.switch-row{display:flex;align-items:center;justify-content:space-between;gap:var(--space-lg);min-height:var(--height-lg);cursor:pointer}
.switch-row span{flex:1;min-width:0}
.switch-row input{appearance:none;flex:none;width:var(--height-lg);height:var(--space-2xl);min-height:0;margin:0;padding:var(--space-2xs);border:var(--border-width) solid var(--color-control-border);border-radius:var(--radius-lg);background:var(--color-active);cursor:pointer}
.switch-row input::before{content:"";display:block;width:var(--space-lg);height:var(--space-lg);border-radius:var(--radius-md);background:var(--color-text-secondary);transition:transform var(--transition-fast)}
.switch-row input:checked{background:var(--color-text-secondary);border-color:var(--color-text-secondary)}
.switch-row input:checked::before{background:var(--color-surface);transform:translateX(var(--space-xl))}
.switch-row input:disabled{cursor:not-allowed;opacity:1;background:var(--color-divider);border-style:dashed}
.switch-row input:disabled:checked::before{background:var(--color-text-primary)}
.feedback{padding:var(--space-md);border-radius:var(--radius-md);background:var(--color-active);color:var(--color-text-primary)}
.feedback.error{background:var(--color-danger-background);border-inline-start:var(--focus-width) solid var(--color-danger)}
.merge-notes{padding-inline-start:var(--space-xl)}
details{min-width:0}summary{min-height:var(--height-md);align-content:center;cursor:pointer;font-weight:var(--font-weight-medium)}
details p{margin-top:var(--space-sm);color:var(--color-text-secondary);font-size:var(--font-size-note)}
.privacy-details{border-top:var(--border-width) solid var(--color-divider);padding-top:var(--space-sm)}
button:focus-visible,input:focus-visible,summary:focus-visible{outline:var(--focus-width) solid var(--color-focus);outline-offset:var(--focus-offset)}
@media(max-width:640px){.login-fields{grid-template-columns:minmax(0,1fr)}.actions{display:grid;grid-template-columns:minmax(0,1fr)}.actions button{width:100%;min-height:var(--height-lg)}.field>input,summary{min-height:var(--height-lg)}.source-section{padding:var(--space-md)}.interval-field{max-width:none}.check{min-height:var(--height-lg)}}
@media(prefers-reduced-motion:reduce){.switch-row input::before{transition:none}}
</style>
