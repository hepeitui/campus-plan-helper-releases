// 封装本地记录包导出、预览与覆盖命令，定义覆盖预览返回契约。
// 将原生错误码映射为面向用户的安全提示，不直接回显可能夹带隐私的原始细节。
import { t } from '../../i18n'
import { invoke } from '@tauri-apps/api/core'
import type { Workspace } from '../../shared/domain/contracts'

export interface RecoveryPreview { previewId: string; workspaceId: string; currentWorkspaceId: string; workspaceRevision: number; records: number; conflicts: number; differentWorkspace: boolean; inputHash: string; includesXxt: boolean; hasCredentials: boolean }
// 打开原生保存流程并返回记录包是否写入以及保存位置等信息。
export const exportBackup = () => invoke<{written: boolean; localOnly: boolean; destination?: string}>('export_backup')
// 打开原生文件选择器获取覆盖预览，取消选择时返回空值。
export const previewBackup = () => invoke<RecoveryPreview | null>('preview_backup')
// 提交已经确认的预览标识，并返回覆盖后的工作区。
export const restoreBackup = (previewId: string) => invoke<Workspace>('restore_backup', { previewId })
// 将原生迁移错误转换为本地化提示，不回显可能包含隐私的原文。
export function recoveryError(cause: unknown): string {
  const text = String(cause).toUpperCase()
  if (text.includes('PREVIEW_STALE')) return t('migration.errors.stale-preview')
  if (text.includes('LEGACY_ENCRYPTED_BACKUP_UNSUPPORTED')) return t('migration.errors.legacy-encrypted')
  if (text.includes('TRANSFER_FORMAT') || text.includes('FORMAT_INVALID')) return t('migration.errors.invalid-format')
  if (text.includes('CANCEL')) return t('migration.errors.cancelled')
  return t('migration.errors.operation-failed')
}
