import { invoke } from '@tauri-apps/api/core'
import type { Workspace } from '../../shared/native'

export interface RecoveryPreview { previewId: string; workspaceId: string; currentWorkspaceId: string; workspaceRevision: number; records: number; conflicts: number; differentWorkspace: boolean; inputHash: string; includesXxt: boolean; hasCredentials: boolean }
export const exportBackup = () => invoke<{written: boolean; localOnly: boolean; destination?: string}>('export_backup')
export const previewBackup = () => invoke<RecoveryPreview | null>('preview_backup')
export const restoreBackup = (previewId: string) => invoke<Workspace>('restore_backup', { previewId })
export function recoveryError(cause: unknown): string {
  const text = String(cause).toUpperCase()
  if (text.includes('PREVIEW_STALE')) return '数据或工作区已变化，旧预览未应用，请重新预览。'
  if (text.includes('LEGACY_ENCRYPTED_BACKUP_UNSUPPORTED')) return '不支持旧版加密记录包。请在原设备重新导出无口令记录包；当前数据未改变。'
  if (text.includes('TRANSFER_FORMAT') || text.includes('FORMAT_INVALID')) return '记录包格式无效或超过大小限制，当前数据未改变。'
  if (text.includes('CANCEL')) return '操作已取消，当前数据未改变。'
  return '文件操作未完成，现有数据保留。请检查文件与权限后重试。'
}
