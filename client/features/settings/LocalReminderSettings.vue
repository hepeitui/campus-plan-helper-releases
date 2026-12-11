<script setup lang="ts">
// 展示并配置当前工作区的本地通知与精确提醒，区分平台能力和系统授权。
// 保存后才展示确认状态，前台恢复重新读取权限，并忽略切换工作区或卸载后的旧响应。
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useWorkspace } from '../../shared/state/workspace'
import type { XxtAutomationStatus, XxtAutomationSettings } from '../sync/xxt'
import { xxtNativeAvailable, xxtAutomationStatus, configureXxtAutomation, requestXxtNotificationPermission, openXxtAutomationSettings } from '../sync/xxt-native'
import { useI18n } from '../../i18n'
const { t } = useI18n()
const { workspace } = useWorkspace()
const available = xxtNativeAvailable()
const android = /Android/i.test(navigator.userAgent)
const windows = /Windows/i.test(navigator.userAgent)
const automation = ref<XxtAutomationStatus | null>(null)
const busy = ref(false)
const notice = ref('')
const permissionKeys = { granted: 'granted', denied: 'denied', unknown: 'unknown', not_applicable: 'not-applicable' } as const
let epoch = 0
let disposed = false
// 在当前工作区串行处理提醒操作，只接受仍对这个工作区有效的结果。
async function run(action: (id: string) => Promise<XxtAutomationStatus | void>) {
  const id = workspace.value?.workspaceId
  if (!available || !id || busy.value || disposed) return
  const token = epoch
  // 确认操作期间组件没有卸载、工作区没有切换。
  const current = () => !disposed && token === epoch && workspace.value?.workspaceId === id
  busy.value = true; notice.value = ''
  try { const value = await action(id); if (current() && value) automation.value = value }
  catch (error) { if (current()) notice.value = t('reminder.operation-failed', { error: String(error) }) }
  finally { if (current()) busy.value = false }
}
// 重新读取当前工作区的提醒设置和设备权限。
function reload() { return run(id => xxtAutomationStatus(id)) }
// 提交单个提醒开关，保存成功前让复选框继续显示已确认的值。
function configure(key: keyof Pick<XxtAutomationSettings, 'systemNotificationsEnabled' | 'exactRemindersEnabled'>, event: Event) {
  const input = event.currentTarget as HTMLInputElement
  const desired = input.checked
  input.checked = automation.value?.settings[key] ?? false
  return run(id => configureXxtAutomation({ [key]: desired }, id))
}
// 返回可见页面时刷新权限，反映用户在系统设置中的更改。
function resume() { if (document.visibilityState === 'visible') void reload() }
// 监听工作区标识；切换时清空旧状态，让未完成的操作失效并读取新状态。
watch(() => workspace.value?.workspaceId, () => {
  ++epoch; busy.value = false; automation.value = null; notice.value = ''; void reload()
}, { flush: 'sync' })
// 挂载后读取初始状态，并监听窗口聚焦和页面可见性变化。
onMounted(() => { void reload(); window.addEventListener('focus', resume); document.addEventListener('visibilitychange', resume) })
// 卸载前移除监听，让尚未返回的请求不再更新组件。
onBeforeUnmount(() => { disposed = true; ++epoch; window.removeEventListener('focus', resume); document.removeEventListener('visibilitychange', resume) })
</script>
<template>
  <section class="local-reminders" aria-labelledby="local-reminders-title">
    <h3 id="local-reminders-title">{{ t('reminder.title') }}</h3>
    <p>{{ t('reminder.description') }}</p>
    <p v-if="!available" class="reminder-status" role="status">{{ t('reminder.native-required') }}</p>
    <template v-else>
      <template v-if="automation">
        <label class="check"><input type="checkbox" :checked="automation.settings.systemNotificationsEnabled" :disabled="busy" @change="configure('systemNotificationsEnabled', $event)">{{ t('reminder.enable-notifications') }}</label>
        <p role="status">{{ t('reminder.notification-status', { permission: t(`reminder.permission.${permissionKeys[automation.notificationPermission]}`) }) }}</p>
        <p v-if="windows">{{ t('reminder.windows-hint') }}</p>
        <div class="actions"><button type="button" :disabled="busy" @click="run(() => requestXxtNotificationPermission())">{{ t('reminder.request-permission') }}</button><button type="button" :disabled="busy" @click="run(() => openXxtAutomationSettings('notifications'))">{{ t('reminder.open-notification-settings') }}</button></div>
        <template v-if="android">
          <label class="check"><input type="checkbox" :checked="automation.settings.exactRemindersEnabled" :disabled="busy" @change="configure('exactRemindersEnabled', $event)">{{ t('reminder.enable-precise') }}</label>
          <p role="status">{{ t('reminder.exact-status', { permission: t(`reminder.permission.${permissionKeys[automation.exactAlarmPermission]}`) }) }}</p>
          <div class="actions"><button type="button" :disabled="busy" @click="run(() => openXxtAutomationSettings('exact_alarm'))">{{ t('reminder.request-exact') }}</button><button type="button" :disabled="busy" @click="run(() => openXxtAutomationSettings('battery'))">{{ t('reminder.open-battery-settings') }}</button></div>
        </template>
        <p v-if="automation.lastError" role="alert">{{ t('reminder.status-error', { error: automation.lastError }) }}</p>
      </template>
      <button type="button" :disabled="busy" @click="reload">{{ t('reminder.refresh') }}</button>
    </template>
    <p v-if="busy" role="status">{{ t('reminder.processing') }}</p>
    <p v-if="notice" role="alert">{{ notice }}</p>
  </section>
</template>
<style scoped>
.local-reminders { display:grid; gap:var(--space-lg); min-width:0; padding:var(--space-xl); }
h3,p { margin:0; }
h3 { font-size:var(--font-size-section); }
p { overflow-wrap:anywhere; color:var(--color-text-secondary); }
.check { display:flex; align-items:center; gap:var(--space-sm); min-height:var(--height-lg); }
.check input { flex:none; }
.actions { display:flex; flex-wrap:wrap; gap:var(--space-sm); }
button { justify-self:start; }
.reminder-status,[role=alert] { padding:var(--space-md); border-radius:var(--radius-md); background:var(--color-background); color:var(--color-text-primary); }
[role=alert] { background:var(--color-danger-background); }
@media(max-width:640px) { .local-reminders { padding:var(--space-lg); } .actions { display:grid; } .actions button { width:100%; } }
</style>
