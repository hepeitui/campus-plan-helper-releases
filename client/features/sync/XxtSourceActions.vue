<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type { Workspace } from '../../shared/native'
import { useWorkspace } from '../../shared/state/workspace'
import { emptyXxtStatus, XXT_SOURCE_COPY, type XxtCategory, type XxtSyncResult, type XxtAutomationStatus, type XxtAutomationSettings } from './xxt'
import { applyXxtSync, cancelXxtLogin, configureXxtSync, connectXxtSync, disconnectXxtSync, previewXxtSync, xxtNativeAvailable, xxtSyncStatus, xxtAutomationStatus, configureXxtAutomation, setXxtLaunchAtLogin } from './xxt-native'
import { isXxtReadCancelled } from './xxt-read-progress'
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
const backgroundLabels = { disabled: '已关闭', scheduled: '已安排（实际时间由系统决定）', running: '正在读取', restricted: '受系统限制', needs_login: '需要重新登录' }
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
const validInterval = computed(() => Number.isInteger(interval.value) && interval.value >= 30 && interval.value <= 1440)
let readVersion = 0
function invalidate() { ++readVersion; automatic.value = false; readFeedback.value = null; savedNotes.value = [] }
let statusVersion = 0
let activeRefresh: { workspaceId: string; manual: boolean } | undefined
watch([categories, withDefaultReminders], invalidate, { deep: true, flush: 'sync' })
watch(() => workspace.value?.workspaceRevision, invalidate, { flush: 'sync' })
watch(() => workspace.value?.workspaceId, () => {
  ++epoch
  activeRefresh = undefined; refreshPending.value = false; refreshFeedback.value = null
  password.value = ''; account.value = ''
  loginFeedback.value = null
  if (loggingIn.value) { loggingIn.value = false; void cancelXxtLogin().catch(() => {}) }
  invalidate(); status.value = emptyXxtStatus(); automation.value = null; notice.value = ''; busy.value = revoking.value
  void reloadStatus()
}, { flush: 'sync' })
async function run(action: (current: () => boolean) => Promise<void>) {
  if (busy.value || !available) return
  ++statusVersion
  activeRefresh = undefined; refreshPending.value = false; refreshFeedback.value = null
  busy.value = true; notice.value = ''
  const token = epoch
  const workspaceId = workspace.value?.workspaceId
  const current = () => !disposed && token === epoch && workspace.value?.workspaceId === workspaceId
  try { await action(current) }
  catch (error) { if (current()) notice.value = isXxtReadCancelled(error) ? '已取消读取，现有数据保持不变。' : `操作失败，现有数据保持不变：${String(error)}` }
  finally { if (current()) busy.value = false }
}
function persisted(result: XxtSyncResult) {
  if (disposed || !workspace.value || result.workspace.workspaceId !== workspace.value.workspaceId || result.workspace.workspaceRevision < workspace.value.workspaceRevision) return false
  status.value = result.status
  emit('imported', result.workspace)
  return true
}
async function connect(event: Event) {
  if (busy.value || !available) return
  // Autofill can update controls without emitting Vue's input event.
  const form = event.currentTarget as HTMLFormElement
  const accountInput = form.elements.namedItem('account') as HTMLInputElement
  const passwordInput = form.elements.namedItem('password') as HTMLInputElement
  const username = accountInput.value.trim()
  const secret = passwordInput.value
  if (!username || !secret) { loginFeedback.value = { message: '请输入学习通手机号／超星号和密码。', error: true }; return }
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
          ? { message: '登录成功，账号已验证并连接。可选择范围后读取并加入。', error: false }
          : { message: `登录未连接账号：${value.lastError || '未获得有效会话，请检查账号状态后重试。'}`, error: true }
      } catch (error) {
        if (current()) loginFeedback.value = { message: `本次登录失败：${String(error)}。${status.value.connected ? '原有账号连接状态保留，本次登录未成功。' : '尚未连接账号。'}`, error: true }
      }
    })
  } finally { if (token === epoch) { if (!remember.value) password.value = ''; loggingIn.value = false } }
}
async function cancelLogin() {
  if (!loggingIn.value || revoking.value) return
  const token = ++epoch; if (!remember.value) password.value = ''; loggingIn.value = false
  revoking.value = true; busy.value = true
  try {
    await cancelXxtLogin()
    if (!disposed && token === epoch) loginFeedback.value = { message: '已取消登录，现有账号与任务保持不变。', error: false }
  } catch {
    if (!disposed && token === epoch) loginFeedback.value = { message: '取消登录未完成，请刷新账号状态后重试。', error: true }
  } finally { if (!disposed) { revoking.value = false; busy.value = false } }
}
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
    const currentRead = () => current() && version === readVersion && workspace.value?.workspaceId === workspaceId && workspace.value?.workspaceRevision === revision && selected.join(',') === categories.value.join(',') && reminders === withDefaultReminders.value
    let applying = false
    readFeedback.value = { message: '正在读取…尚未保存，请稍候。', error: false }
    try {
      const value = await previewXxtSync(selected, reminders)
      if (!currentRead()) return
      applying = true
      readFeedback.value = { message: '读取完成，正在加入当前工作区…', error: false }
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
      savedNotes.value = [...(value.notes ?? []), ...value.items.filter(item => item.category === 'exams' && !item.start).map(item => `${item.title}：开考时间未确认，未安排考试提醒。`)]
      readFeedback.value = { message: `已加入当前工作区：新增 ${added} 个任务，更新 ${updated} 个任务，删除 ${deleted} 个任务。${result.status.lastError ? `保存后警告：${result.status.lastError}` : result.status.enabled ? '已授权定期同步所选范围。' : '定期同步未启用。'}`, error: !!result.status.lastError }
    } catch (error) {
      if (currentRead()) readFeedback.value = isXxtReadCancelled(error)
        ? { message: '已取消读取，未保存来源内容。', error: false }
        : { message: `${applying ? '加入失败' : status.value.connected ? '账号已连接，但读取失败' : '读取失败，当前账号未连接'}，未保存来源内容：${String(error)}`, error: true }
    }
  })
}
async function configure(enabled: boolean) {
  await run(async current => {
    const value = await configureXxtSync(enabled, interval.value)
    if (!current()) return
    status.value = value
    notice.value = enabled ? '定期同步设置已保存。' : '定期同步已停用；已保存的数据保持不变。'
  })
}
async function disconnect() {
  if (!available || revoking.value || disposed) return
  const token = ++epoch
  revoking.value = true; busy.value = true; invalidate()
  loggingIn.value = false
  if (!remember.value) password.value = ''
  activeRefresh = undefined; refreshPending.value = false; refreshFeedback.value = null
  notice.value = ''
  loginFeedback.value = { message: '正在断开账号并取消读取…', error: false }
  try {
    const value = await disconnectXxtSync()
    if (disposed || token !== epoch) return
    status.value = value
    if (!value.connected) { account.value = ''; password.value = '' }
    loginFeedback.value = value.connected
      ? { message: '断开后账号仍显示已连接，请刷新账号状态后重试。', error: true }
      : { message: '已断开并取消读取，已清除本机登录信息（账号密码与会话）；已导入任务保留。', error: false }
  } catch (error) {
    if (!disposed && token === epoch) loginFeedback.value = { message: `断开账号失败，请刷新账号状态后重试：${String(error)}`, error: true }
  } finally {
    if (!disposed) {
      revoking.value = false; busy.value = false
      if (token !== epoch) void reloadStatus()
    }
  }
}
async function reloadStatus(manual = false) {
  const workspaceId = workspace.value?.workspaceId
  if (!available || busy.value || !workspaceId || (activeRefresh?.workspaceId === workspaceId && (!manual || activeRefresh.manual))) return
  const request = { workspaceId, manual }
  activeRefresh = request
  if (manual) { refreshPending.value = true; refreshFeedback.value = null }
  const version = ++statusVersion
  const token = epoch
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
    if (manual) refreshFeedback.value = { message: '已刷新本机账号状态；未重新登录，也未联网验证会话。', error: false }
  } catch (error) {
    if (current()) {
      if (manual) refreshFeedback.value = { message: `刷新本机账号状态失败；未重新登录或联网验证：${String(error)}`, error: true }
      else notice.value = `刷新本机账号状态失败：${String(error)}`
    }
  } finally {
    if (activeRefresh === request) { activeRefresh = undefined; refreshPending.value = false }
  }
}
async function configureAutomation(key: keyof XxtAutomationSettings, event: Event) {
  const workspaceId = workspace.value?.workspaceId
  const enabled = requestedChecked(event, automation.value?.settings[key] ?? false)
  await run(async current => {
    if (!automation.value || !workspaceId) return
    if (key === 'backgroundEnabled' && enabled && (!status.value.enabled || !status.value.categories.length || !status.value.connected || !status.value.remembered)) {
      notice.value = '请先记住登录、加入并授权定期同步范围，再启用后台读取；后台读取不会替你保存会话。'
      return
    }
    const value = await configureXxtAutomation({ [key]: enabled }, workspaceId)
    if (current()) automation.value = value
  })
}
async function launch(event: Event) {
  const enabled = requestedChecked(event, automation.value?.launchAtLogin ?? false)
  await run(async current => { const value = await setXxtLaunchAtLogin(enabled); if (current()) automation.value = value })
}
function requestedChecked(event: Event, authoritative: boolean) {
  const input = event.currentTarget as HTMLInputElement
  const desired = input.checked
  input.checked = authoritative
  return desired
}
function resume() { if (document.visibilityState === 'visible') void reloadStatus() }
onMounted(() => {
  void reloadStatus()
  document.addEventListener('visibilitychange', resume)
  window.addEventListener('focus', resume)
  if (available) void listen<XxtSyncResult>('xxt-sync-updated', event => {
    const value = event.payload
    if (!disposed && !revoking.value && workspace.value?.workspaceId === value.workspace.workspaceId && value.workspace.workspaceRevision >= workspace.value.workspaceRevision) status.value = value.status
  }).then(stop => { if (disposed) stop(); else unlisten = stop }).catch(error => {
    if (!disposed) notice.value = `无法接收后台同步状态，请手动刷新状态：${String(error)}`
  })
})
onBeforeUnmount(() => { document.removeEventListener('visibilitychange', resume); window.removeEventListener('focus', resume); account.value = ''; password.value = ''; if (loggingIn.value) void cancelXxtLogin().catch(() => {}); disposed = true; ++epoch; unlisten?.() })
</script>

<template>
  <section class="xxt-source" aria-labelledby="xxt-source-title">
    <h3 id="xxt-source-title">{{ XXT_SOURCE_COPY.name }}</h3>
    <p>{{ XXT_SOURCE_COPY.status }}。{{ XXT_SOURCE_COPY.limitations }}</p>
    <p v-if="!available" role="status">请通过原生应用连接学习通。浏览器无法登录或读取本机来源；外部浏览器登录不会连接本应用。</p>
    <template v-else>
      <h4>本人账号登录</h4>
      <p role="status">{{ status.connected ? `已连接：${status.accountLabel || '学习通账号'}` : '尚未连接账号' }} · {{ status.enabled ? '定期同步已启用' : '定期同步未启用' }}</p>
      <p>最近同步成功保存：{{ status.lastSuccess || '尚无' }}</p>
      <p>本机登录信息：{{ status.credentialsSaved ? '已加密保存账号密码，可在会话过期时自动续登' : status.remembered ? '仅已保存会话；没有可自动续登的账号密码，过期后需重新登录' : '未保存账号密码；退出应用后需重新登录' }}</p>
      <p v-if="status.lastError" role="alert">最近同步错误：{{ status.lastError }}</p>
      <form @submit.prevent="connect">
        <label>学习通手机号／超星号<input v-model="account" name="account" autocomplete="username" :disabled="busy" required></label>
        <p class="muted">请输入学习通手机号或超星号，不是教务学号。</p>
        <label>学习通密码<input v-model="password" name="password" type="password" autocomplete="current-password" :disabled="busy" required></label>
        <label class="check"><input v-model="remember" type="checkbox" :disabled="busy">记住登录，在本机加密保存账号密码以自动续登</label>
        <p class="muted">仅向学习通官方 HTTPS 发送登录信息。记住登录使用 Windows DPAPI／Android Keystore 在本机加密保存账号密码；不记住则仅本次进程保留。登录不会自动授权读取范围、开启定期同步或后台运行。验证码或风险验证会停止登录，不绕过验证。</p>
        <div class="actions">
          <button type="submit" :disabled="busy">{{ loggingIn ? '正在登录…' : '登录并连接' }}</button>
          <button v-if="loggingIn" type="button" :disabled="revoking" @click="cancelLogin">取消登录</button>
          <button type="button" :disabled="busy || refreshPending" @click="reloadStatus(true)">{{ refreshPending ? '正在刷新账号状态…' : '刷新账号状态' }}</button>
        </div>
        <p v-if="loggingIn" role="status">正在验证学习通账号，请稍候；尚未确认本次登录成功。</p>
        <p v-else-if="loginFeedback" :role="loginFeedback.error ? 'alert' : 'status'">{{ loginFeedback.message }}</p>
        <p class="muted">刷新仅查看本机保存的账号与同步状态，不会重新登录或联网验证会话。</p>
        <p v-if="refreshPending" role="status">正在读取本机账号状态…</p>
        <p v-else-if="refreshFeedback" :role="refreshFeedback.error ? 'alert' : 'status'">{{ refreshFeedback.message }}</p>
      </form>
      <fieldset :disabled="busy || !status.connected">
        <legend>读取范围</legend>
        <label class="check"><input v-model="categories" type="checkbox" value="assignments">作业</label>
        <label class="check"><input v-model="categories" type="checkbox" value="notices">通知</label>
        <label class="check"><input v-model="categories" type="checkbox" value="exams">考试</label>
        <label class="check"><input v-model="withDefaultReminders" type="checkbox">为本次及以后获授权新建的作业／考试添加默认提醒</label>
        <p>提前 3 天、1 天、4 小时、1 小时提醒；点击读取并加入即授权按当前选项保存。预计日期／截止不自动添加来源默认提醒。已有任务的提醒不变（包括空规则），可在任务编辑器设置提前分钟；通知不添加提醒。</p>
        <label class="check"><input v-model="automatic" type="checkbox">加入后定期自动同步所选范围（后台运行需另行开启）</label>
        <button type="button" :disabled="busy || !status.connected || !categories.length || !validInterval" @click="read">读取并加入</button>
        <p v-if="readFeedback" :role="readFeedback.error ? 'alert' : 'status'">{{ readFeedback.message }}</p>
      </fieldset>
      <ul v-if="savedNotes.length" aria-label="来源合并说明"><li v-for="note in savedNotes" :key="note">{{ note }}</li></ul>
      <h4>自动读取与后台运行</h4>
      <label>同步间隔（分钟，30–1440）<input v-model.number="interval" type="number" min="30" max="1440" step="1" :disabled="busy"></label>
      <p v-if="!validInterval" role="alert">请输入 30–1440 之间的整数分钟。</p>
      <div v-if="status.connected" class="actions">
        <button v-if="status.enabled" type="button" :disabled="busy || !validInterval" @click="configure(true)">保存同步间隔</button>
        <button v-if="status.enabled" type="button" :disabled="busy" @click="configure(false)">停用定期同步</button>
        <button v-else-if="status.categories.length" type="button" :disabled="busy || !validInterval" @click="configure(true)">启用定期同步（使用已保存范围）</button>
        <button type="button" :disabled="revoking" @click="disconnect">{{ busy ? '断开账号并取消读取' : '断开账号并清除本机登录信息' }}</button>
      </div>
      <template v-if="automation">
        <label class="check"><input type="checkbox" :checked="automation.settings.backgroundEnabled" :disabled="busy" @change="configureAutomation('backgroundEnabled', $event)">关闭界面后后台运行</label>
        <p>后台状态：{{ backgroundLabels[automation.backgroundState] }}。最近运行：{{ automation.lastRunAt || '尚无' }}；下次目标时间：{{ automation.nextRunAt || '尚无' }}（不是执行承诺）。</p>
        <p>后台读取需要已确认保存范围、启用自动同步并记住登录，会消耗电量与流量。关闭后台仅停止网络读取，不删除任务、会话或提醒规则。</p>
        <p v-if="android">系统可能延迟后台工作；强行停止应用后无法自动恢复，请重新打开。关闭后台不影响已安排的离线本地提醒。</p>
        <p v-else>后台开启时关闭主窗留在托盘；这仅控制学习通后台读取。本机提醒请到“本机提醒”设置。</p>
        <label v-if="windows" class="check"><input type="checkbox" :checked="automation.launchAtLogin" :disabled="busy" @change="launch($event)">Windows 登录时启动学程</label>
        <p v-if="automation.lastError" role="alert">后台／提醒状态：{{ automation.lastError }}</p>
      </template>
    </template>
    <p v-if="busy && !loggingIn" role="status">正在处理，请稍候…</p>
    <p v-if="notice" role="status">{{ notice }}</p>
  </section>
</template>

<style scoped>
form{display:grid;gap:12px}
.xxt-source{display:grid;gap:12px;min-width:0;padding:16px;border:1px solid var(--line,#d9dee7);background:var(--ground,#f7f8fa)}h3,h4,p{margin:0}p{overflow-wrap:anywhere}.muted{color:var(--muted,#687385)}.actions{display:flex;flex-wrap:wrap;gap:8px}label{display:grid;gap:6px}.check{display:flex;align-items:center;gap:8px}.check input{width:auto}input{box-sizing:border-box;width:100%;min-width:0;font:inherit}button,input{min-height:44px}fieldset{display:flex;flex-wrap:wrap;gap:12px;align-items:center;min-width:0}button:focus-visible,input:focus-visible{outline:2px solid currentColor;outline-offset:3px}@media(max-width:640px){.actions{display:grid}.actions button{width:100%}}
</style>
