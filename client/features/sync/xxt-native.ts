// 封装学习通认证、预览保存、自动化授权和系统设置的原生调用。
// 读取经独立进度通道与单飞状态管理，普通浏览器不发起缺失的原生命令。
import { t } from '../../i18n'
import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import { beginXxtRead, finishXxtRead, receiveXxtReadProgress, type XxtReadProgress } from './xxt-read-progress'
import { emptyXxtStatus, type XxtCategory, type XxtPreview, type XxtStatus, type XxtSyncResult, type XxtAutomationSettings, type XxtAutomationStatus } from './xxt'

export const xxtNativeAvailable = () => isTauri()
function native<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!xxtNativeAvailable()) return Promise.reject(new Error(t('xxt.native-sync-required')))
  return invoke<T>(command, args)
}
async function readNative<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  const operationId = crypto.randomUUID()
  beginXxtRead(operationId, () => native<boolean>('cancel_xxt_read', { operationId }))
  try {
    if (!xxtNativeAvailable()) throw new Error(t('xxt.native-sync-required'))
    const onProgress = new Channel<XxtReadProgress>()
    onProgress.onmessage = progress => { if (progress.operationId === operationId) receiveXxtReadProgress(progress) }
    const result = await native<T>(command, { ...args, operationId, onProgress })
    finishXxtRead(operationId)
    return result
  } catch (cause) {
    finishXxtRead(operationId, { cause })
    throw cause
  }
}
export const cancelXxtLogin = () => native<void>('cancel_xxt_login')
export const xxtSyncStatus = () => xxtNativeAvailable() ? native<XxtStatus>('xxt_sync_status') : Promise.resolve(emptyXxtStatus())
export const connectXxtSync = (account: string, password: string, remember: boolean) => native<XxtStatus>('connect_xxt_sync', { account, password, remember })
export const previewXxtSync = (categories: XxtCategory[], withDefaultReminders: boolean) => readNative<XxtPreview>('preview_xxt_sync', { categories, withDefaultReminders })
export const applyXxtSync = (previewId: string, enableAutomatic: boolean, intervalMinutes: number) => native<XxtSyncResult>('apply_xxt_sync', { previewId, enableAutomatic, intervalMinutes })
export const configureXxtSync = (enabled: boolean, intervalMinutes: number) => native<XxtStatus>('configure_xxt_sync', { enabled, intervalMinutes })
export const syncXxtNow = () => readNative<XxtSyncResult>('sync_xxt_now')
export const disconnectXxtSync = () => native<XxtStatus>('disconnect_xxt_sync')
export const xxtAutomationStatus = (workspaceId: string) => native<XxtAutomationStatus>('xxt_automation_status', { workspaceId })
export const configureXxtAutomation = (patch: Partial<XxtAutomationSettings>, workspaceId: string) => native<XxtAutomationStatus>('configure_xxt_automation', { patch, workspaceId })
export const requestXxtNotificationPermission = () => native<XxtAutomationStatus>('request_xxt_notification_permission')
export const openXxtAutomationSettings = (target: 'notifications' | 'battery' | 'exact_alarm') => native<void>('open_xxt_automation_settings', { target })
export const setXxtLaunchAtLogin = (enabled: boolean) => native<XxtAutomationStatus>('set_xxt_launch_at_login', { enabled })
