<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useWorkspace } from '../../shared/state/workspace'
import type { XxtAutomationStatus, XxtAutomationSettings } from '../sync/xxt'
import { xxtNativeAvailable, xxtAutomationStatus, configureXxtAutomation, requestXxtNotificationPermission, openXxtAutomationSettings } from '../sync/xxt-native'
const { workspace } = useWorkspace()
const available = xxtNativeAvailable()
const android = /Android/i.test(navigator.userAgent)
const windows = /Windows/i.test(navigator.userAgent)
const automation = ref<XxtAutomationStatus | null>(null)
const busy = ref(false)
const notice = ref('')
const permissionLabels = { granted: '已允许', denied: '已拒绝', unknown: '由系统设置控制', not_applicable: '不适用' }
let epoch = 0
let disposed = false
async function run(action: (id: string) => Promise<XxtAutomationStatus | void>) {
  const id = workspace.value?.workspaceId
  if (!available || !id || busy.value || disposed) return
  const token = epoch
  const current = () => !disposed && token === epoch && workspace.value?.workspaceId === id
  busy.value = true; notice.value = ''
  try { const value = await action(id); if (current() && value) automation.value = value }
  catch (error) { if (current()) notice.value = `操作失败，现有设置保持不变：${String(error)}` }
  finally { if (current()) busy.value = false }
}
function reload() { return run(id => xxtAutomationStatus(id)) }
function configure(key: keyof Pick<XxtAutomationSettings, 'systemNotificationsEnabled' | 'exactRemindersEnabled'>, event: Event) {
  const input = event.currentTarget as HTMLInputElement
  const desired = input.checked
  input.checked = automation.value?.settings[key] ?? false
  return run(id => configureXxtAutomation({ [key]: desired }, id))
}
function resume() { if (document.visibilityState === 'visible') void reload() }
watch(() => workspace.value?.workspaceId, () => {
  ++epoch; busy.value = false; automation.value = null; notice.value = ''; void reload()
}, { flush: 'sync' })
onMounted(() => { void reload(); window.addEventListener('focus', resume); document.addEventListener('visibilitychange', resume) })
onBeforeUnmount(() => { disposed = true; ++epoch; window.removeEventListener('focus', resume); document.removeEventListener('visibilitychange', resume) })
</script>
<template>
  <section class="local-reminders" aria-labelledby="local-reminders-title">
    <h3 id="local-reminders-title">本机提醒</h3>
    <p>无需学习通登录或后台联网，按已保存的任务与日程提醒规则执行。保存规则不会自动开启通知权限。</p>
    <p v-if="!available" role="status">本机提醒需要原生应用；浏览器无法配置本机通知或申请设备权限。</p>
    <template v-else>
      <template v-if="automation">
        <label class="check"><input type="checkbox" :checked="automation.settings.systemNotificationsEnabled" :disabled="busy" @change="configure('systemNotificationsEnabled', $event)">开启系统通知</label>
        <p>通知权限：{{ permissionLabels[automation.notificationPermission] }}。关闭通知只停系统展示，应用内消息保留。停用同步或断开来源不删除离线提醒。</p>
        <p v-if="windows">Windows 需要应用进程运行，退出后不能提醒；系统显示仍受 Windows 通知／专注模式控制。</p>
        <div class="actions"><button type="button" :disabled="busy" @click="run(() => requestXxtNotificationPermission())">申请通知权限</button><button type="button" :disabled="busy" @click="run(() => openXxtAutomationSettings('notifications'))">打开系统通知设置</button></div>
        <template v-if="android">
          <label class="check"><input type="checkbox" :checked="automation.settings.exactRemindersEnabled" :disabled="busy" @change="configure('exactRemindersEnabled', $event)">开启精确提醒</label>
          <p>精确提醒权限：{{ permissionLabels[automation.exactAlarmPermission] }}；未授权时使用非精确提醒，系统可能延迟。Android 提醒受通知权限、精确提醒权限及系统电池限制；强行停止后请重新打开应用。</p>
          <div class="actions"><button type="button" :disabled="busy" @click="run(() => openXxtAutomationSettings('exact_alarm'))">申请精确提醒权限</button><button type="button" :disabled="busy" @click="run(() => openXxtAutomationSettings('battery'))">查看后台与电池设置</button></div>
        </template>
        <p v-if="automation.lastError" role="alert">提醒状态：{{ automation.lastError }}</p>
      </template>
      <button type="button" :disabled="busy" @click="reload">刷新提醒状态</button>
    </template>
    <p v-if="busy" role="status">正在读取或保存本机设置…</p>
    <p v-if="notice" role="alert">{{ notice }}</p>
  </section>
</template>
<style scoped>
.local-reminders{display:grid;gap:12px;min-width:0;padding:16px;background:var(--ground,#f7f8fa)}h3,p{margin:0}p{overflow-wrap:anywhere}.check{display:flex;align-items:center;gap:8px}.check input{flex:none}.actions{display:flex;flex-wrap:wrap;gap:8px}button,input{min-height:44px}button:focus-visible,input:focus-visible{outline:2px solid currentColor;outline-offset:3px}@media(max-width:640px){.actions{display:grid}.actions button{width:100%}}
</style>
