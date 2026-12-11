/*
 * 管理主窗口初始工作区加载、回到前台时的重读及学习通后台更新监听。
 * 以工作区身份和修订号拦截过期结果，并限制并发恢复读取；教务浮窗不启动此流程。
 * 卸载后不采纳返回值，晚到的原生监听注册也立即注销。
 */
import { onBeforeUnmount, onMounted, readonly, ref, type Ref } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { loadWorkspace } from '../shared/native'
import type { Workspace } from '../shared/domain/contracts'
import { xxtAutomationStatus } from '../features/sync/xxt-native'
import { useI18n } from '../i18n'

// 为主窗口接管原生工作区的初次读取、前台恢复及后台更新，并暴露就绪状态。
export function useNativeWorkspaceLifecycle(input: {
  schoolControlsWindow: boolean
  workspace: Ref<Workspace | undefined>
  refresh: () => Promise<void>
  adopt: (value: Workspace) => void
  syncNotice: Ref<string>
}): { ready: Readonly<Ref<boolean>> } {
const { schoolControlsWindow, workspace, refresh, adopt, syncNotice } = input
const { t } = useI18n()
const ready = ref(false)
// 初次刷新完成后通知主窗口可以尝试首次引导。
onMounted(async() => {
 if (schoolControlsWindow) return
 await refresh()
 if (disposed) return
 ready.value = true
})
let unlistenXxt: UnlistenFn | undefined
let disposed = false
let foregroundLoading = false
// 前台恢复时重读工作区和学习通自动化状态，不接纳过时的工作区快照。
async function resumeNativeWorkspace() {
 if (schoolControlsWindow || !isTauri() || document.visibilityState !== 'visible' || disposed || foregroundLoading) return
 foregroundLoading = true
 const id = workspace.value?.workspaceId
 try {
  const value = await loadWorkspace(id ?? '')
  const current = workspace.value
  if (!disposed && (current?.workspaceId === id) && (!current || (value.workspaceId === current.workspaceId && value.workspaceRevision >= current.workspaceRevision))) adopt(value)
  await xxtAutomationStatus(value.workspaceId)
 } catch (cause) { if (!disposed) syncNotice.value = t('refresh.resume-failed',{error:String(cause)}) }
 finally { foregroundLoading = false }
}
// 仅在原生主窗口监听聚焦、可见性和学习通后台更新。
onMounted(() => {
 if (schoolControlsWindow || !isTauri()) return
 document.addEventListener('visibilitychange', resumeNativeWorkspace)
 window.addEventListener('focus', resumeNativeWorkspace)
 // 后台同步通知只更新同一工作区，且不能让修订号回退。
 void listen<{workspace:Workspace}>('xxt-sync-updated', ({payload}) => {
  const current = workspace.value
  if (!disposed && current && payload.workspace.workspaceId === current.workspaceId && payload.workspace.workspaceRevision >= current.workspaceRevision) adopt(payload.workspace)
 // 保存取消监听的函数；若注册返回时已卸载，则立即注销。
 }).then(unlisten => { if (disposed) unlisten(); else unlistenXxt = unlisten })
 // 监听注册失败时，仅向仍挂载的界面显示提示。
 .catch(() => { if (!disposed) syncNotice.value = t('refresh.xxt-listener-unavailable') })
})
// 卸载时移除前台监听并注销原生订阅，避免接纳后续结果。
onBeforeUnmount(() => { document.removeEventListener('visibilitychange', resumeNativeWorkspace); window.removeEventListener('focus', resumeNativeWorkspace); disposed = true; unlistenXxt?.() })
return { ready: readonly(ready) }
}
