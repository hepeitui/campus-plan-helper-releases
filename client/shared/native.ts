import { invoke } from '@tauri-apps/api/core'
import schoolAdapterCatalog from '../../src-tauri/school-adapters/catalog.json'

export type EntityKind = 'semester' | 'course' | 'course_exception' | 'task' | 'schedule' | 'observance' | 'project' | 'source_binding'
export interface Version { versionId: string; clock: Record<string, number>; deleted: boolean; payload: Record<string, unknown> | null }
export interface Entity { id: string; kind: EntityKind; revision: number; versions: Version[] }
export interface Workspace {
  workspaceId: string
  workspaceRevision: number
  deviceId: string
  entities: Entity[]
  // cloudEnabled is retained only for legacy SQLite/file compatibility.
  settings: { cloudEnabled: boolean; xxtEnabled: boolean }
}
export interface Command { id: string; kind: EntityKind; deleted: boolean; payload: Record<string, unknown> | null }
export interface ImportDraft { workspaceId: string; generation: string; fingerprint: string; commands: Command[] }
export interface ImportPreview {
  previewId: string
  workspaceId: string
  workspaceRevision: number
  inputHash: string
  generation: string
  fingerprint: string
  added: number
  updated: number
  deleted: number
}
let activeWorkspaceId = ''
export const loadWorkspace = async (workspaceId = '') => {
  const value = await invoke<Workspace>('load_workspace', { workspaceId })
  activeWorkspaceId = value.workspaceId
  return value
}
export const setNativeWorkspace = (workspaceId: string) => { activeWorkspaceId = workspaceId }
export const loadGlobalWorkspaceRoot = () => invoke<string | null>('load_global_workspace_root')
export const chooseWorkspaceRoot = () => invoke<string | null>('choose_workspace_root')
export const setGlobalWorkspaceRoot = (path: string) => invoke<string>('set_global_workspace_root', { path })
export const reloadWorkspace = () => invoke<Workspace>('reload_workspace')
export const commit = (command: Command, expectedRevision: number, workspaceId = activeWorkspaceId) => invoke<Workspace>('commit', { command, expectedRevision, workspaceId })
export const previewImport = (draft: ImportDraft) => invoke<ImportPreview>('preview_import', { draft })
export const applyImport = (previewId: string) => invoke<Workspace>('apply_import', { previewId, workspaceId: activeWorkspaceId })
export interface SchoolImportSession {
  status: 'opened' | 'login_required'
  origin: string
}
export interface SchoolCapture {
  status: 'manual_mapping_required'
  origin: string
  tables: string[][][]
  protocol?: 'urp' | 'zhengfang' | 'qiangzhi' | 'kingosoft'
  protocolData?: unknown
  adapterId?: string
  importedSchedule?: unknown
}
export const listSchoolAdapters = () => schoolAdapterCatalog
export const resolveSchoolAdapterInteraction = (requestId: string, value: string | number | boolean | null) => invoke<void>('resolve_school_adapter_interaction', { requestId, value })
export const openSchoolImport = (schoolKey = 'ncst', entryUrl?: string, protocol?: 'auto' | 'urp' | 'zhengfang' | 'qiangzhi' | 'kingosoft', adapterId?: string) => invoke<SchoolImportSession>('open_school_import', { schoolKey, entryUrl, protocol: protocol === 'auto' ? undefined : protocol, adapterId })
export const navigateSchoolImport = () => invoke<void>('navigate_school_import')
export const captureSchool = () => invoke<SchoolCapture>('capture_school')
export const closeSchoolImport = () => invoke<void>('close_school_import')
export const resolveConflict = (command: Command, expectedRevision: number, workspaceId = activeWorkspaceId) => invoke<Workspace>('resolve_conflict', { command, expectedRevision, workspaceId })
