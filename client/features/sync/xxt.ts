// SPDX-License-Identifier: AGPL-3.0-or-later
// 定义学习通记录、连接、预览、保存结果和设备自动化权限的前端契约。
// 保留来源状态及预计截止元信息，并提供不含授权或成功记录的未连接状态。
import type { ImportPreview, Workspace } from '../../shared/domain/contracts'
import type { DueEstimate } from '../../shared/domain/workspace'

export type XxtCategory = 'assignments' | 'exams' | 'notices'
export interface XxtRecord { id: string; title: string; notes: string; start: string | null; due: string | null; date?: string | null; dueEstimate?: DueEstimate | null; category: XxtCategory; url: string; completed?: boolean; sourceCompleted: boolean | null; sourceClosed: boolean }
export interface XxtStatus {
  connected: boolean
  remembered: boolean
  credentialsSaved: boolean
  enabled: boolean
  intervalMinutes: number
  categories: XxtCategory[]
  lastSuccess: string | null
  lastError: string | null
  accountLabel?: string | null
}
export interface XxtPreview { preview: ImportPreview; items: XxtRecord[]; notes: string[] }
export interface XxtSyncResult { workspace: Workspace; status: XxtStatus }
// 新建未登录、未启用同步且没有历史结果的状态，默认间隔为 60 分钟。
export const emptyXxtStatus = (): XxtStatus => ({
  connected: false, remembered: false, credentialsSaved: false, enabled: false, intervalMinutes: 60,
  categories: [], lastSuccess: null, lastError: null,
})
export interface XxtAutomationSettings {
  backgroundEnabled: boolean
  systemNotificationsEnabled: boolean
  exactRemindersEnabled: boolean
}
export type XxtPermission = 'granted' | 'denied' | 'unknown' | 'not_applicable'
export interface XxtAutomationStatus {
  settings: XxtAutomationSettings
  backgroundState: 'disabled' | 'scheduled' | 'running' | 'restricted' | 'needs_login'
  notificationPermission: XxtPermission
  exactAlarmPermission: XxtPermission
  launchAtLogin: boolean
  lastRunAt: string | null
  nextRunAt: string | null
  lastError: string | null
}
