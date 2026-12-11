// 封装学习通认证、预览保存、自动化授权和系统设置的原生调用。
// 读取经独立进度通道与单飞状态管理，普通浏览器不发起缺失的原生命令。
import { t } from '../../i18n'
import { Channel, invoke, isTauri } from '@tauri-apps/api/core'
import { beginXxtRead, finishXxtRead, receiveXxtReadProgress, type XxtReadProgress } from './xxt-read-progress'
import { emptyXxtStatus, type XxtCategory, type XxtPreview, type XxtStatus, type XxtSyncResult, type XxtAutomationSettings, type XxtAutomationStatus } from './xxt'

// 根据 Tauri 能力判断是否可以调用学习通原生接口。
export const xxtNativeAvailable = () => isTauri()
// 在原生环境转发命令；普通浏览器直接返回本地化错误。
function native<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!xxtNativeAvailable()) return Promise.reject(new Error(t('xxt.native-sync-required')))
  return invoke<T>(command, args)
}
// 为一次原生读取绑定进度与取消通道，并在命令成功或失败后结算状态。
async function readNative<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  const operationId = crypto.randomUUID()
  // 为这次读取登记与其操作标识绑定的原生取消命令。
  beginXxtRead(operationId, () => native<boolean>('cancel_xxt_read', { operationId }))
  try {
    if (!xxtNativeAvailable()) throw new Error(t('xxt.native-sync-required'))
    const onProgress = new Channel<XxtReadProgress>()
    // 只将属于本次读取操作的通道消息交给进度状态管理。
    onProgress.onmessage = progress => { if (progress.operationId === operationId) receiveXxtReadProgress(progress) }
    const result = await native<T>(command, { ...args, operationId, onProgress })
    finishXxtRead(operationId)
    return result
  } catch (cause) {
    finishXxtRead(operationId, { cause })
    throw cause
  }
}
// 请原生端取消正在等待结果的学习通登录。
export const cancelXxtLogin = () => native<void>('cancel_xxt_login')
// 查询本机学习通连接状态；没有原生接口时返回未连接的初始状态。
export const xxtSyncStatus = () => xxtNativeAvailable() ? native<XxtStatus>('xxt_sync_status') : Promise.resolve(emptyXxtStatus())
// 将表单凭据和记住登录的选择交给原生端，获取连接结果。
export const connectXxtSync = (account: string, password: string, remember: boolean) => native<XxtStatus>('connect_xxt_sync', { account, password, remember })
// 按所选类别和提醒设置从学习通读取记录，返回尚未加入工作区的预览。
export const previewXxtSync = (categories: XxtCategory[], withDefaultReminders: boolean) => readNative<XxtPreview>('preview_xxt_sync', { categories, withDefaultReminders })
// 让原生端保存指定预览，并一并处理用户选择的定期读取设置。
export const applyXxtSync = (previewId: string, enableAutomatic: boolean, intervalMinutes: number) => native<XxtSyncResult>('apply_xxt_sync', { previewId, enableAutomatic, intervalMinutes })
// 修改已有学习通定期同步的开关和读取间隔。
export const configureXxtSync = (enabled: boolean, intervalMinutes: number) => native<XxtStatus>('configure_xxt_sync', { enabled, intervalMinutes })
// 立即运行一次原生学习通同步，并通过读取通道报告进度。
export const syncXxtNow = () => readNative<XxtSyncResult>('sync_xxt_now')
// 断开本机学习通账户连接，并返回断开后的状态。
export const disconnectXxtSync = () => native<XxtStatus>('disconnect_xxt_sync')
// 查询指定工作区的设备自动化设置、权限与运行状态。
export const xxtAutomationStatus = (workspaceId: string) => native<XxtAutomationStatus>('xxt_automation_status', { workspaceId })
// 向原生端提交指定工作区中有变动的自动化选项。
export const configureXxtAutomation = (patch: Partial<XxtAutomationSettings>, workspaceId: string) => native<XxtAutomationStatus>('configure_xxt_automation', { patch, workspaceId })
// 请求系统通知权限并读取申请后的自动化状态。
export const requestXxtNotificationPermission = () => native<XxtAutomationStatus>('request_xxt_notification_permission')
// 打开设备上对应的通知、电池或精确提醒设置页面。
export const openXxtAutomationSettings = (target: 'notifications' | 'battery' | 'exact_alarm') => native<void>('open_xxt_automation_settings', { target })
// 修改系统登录时自动启动应用的开关，并返回更新后的自动化状态。
export const setXxtLaunchAtLogin = (enabled: boolean) => native<XxtAutomationStatus>('set_xxt_launch_at_login', { enabled })
