import { t } from '../../i18n'
import { invoke } from '@tauri-apps/api/core'
import type { Workspace } from '../../shared/native'

export interface RecoveryPreview { previewId: string; workspaceId: string; currentWorkspaceId: string; workspaceRevision: number; records: number; conflicts: number; differentWorkspace: boolean; inputHash: string; includesXxt: boolean; hasCredentials: boolean }
export const exportBackup = () => invoke<{written: boolean; localOnly: boolean; destination?: string}>('export_backup')
export const previewBackup = () => invoke<RecoveryPreview | null>('preview_backup')
export const restoreBackup = (previewId: string) => invoke<Workspace>('restore_backup', { previewId })
export function recoveryError(cause: unknown): string {
  const text = String(cause).toUpperCase()
  if (text.includes('PREVIEW_STALE')) return t('migration.errors.stale-preview')
  if (text.includes('LEGACY_ENCRYPTED_BACKUP_UNSUPPORTED')) return t('migration.errors.legacy-encrypted')
  if (text.includes('TRANSFER_FORMAT') || text.includes('FORMAT_INVALID')) return t('migration.errors.invalid-format')
  if (text.includes('CANCEL')) return t('migration.errors.cancelled')
  return t('migration.errors.operation-failed')
}
