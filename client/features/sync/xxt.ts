// SPDX-License-Identifier: AGPL-3.0-or-later
import type { ImportPreview, Workspace } from '../../shared/native'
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
export const XXT_SOURCE_COPY = {
  name: '学习通自动同步',
  status: '本人登录后读取作业、考试与通知；点击读取并加入直接保存，可选择定期同步',
  limitations: '只读来源及必要的课程索引，不签到、不答题、不提交、不下载，不生成课表。登录会话仅由原生端保管。',
} as const
