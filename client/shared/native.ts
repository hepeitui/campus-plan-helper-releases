/*
 * 封装工作区读取、命令提交、冲突处理与导入预览等 Tauri IPC 调用。
 * 加载或显式采纳工作区时更新唯一的活动 ID，供未指定工作区的提交使用；
 * 参数和返回值沿用领域契约，持久化与修订校验由原生端执行。
 */
import { invoke } from '@tauri-apps/api/core'
import type { Command, ImportDraft, ImportPreview, Workspace } from './domain/contracts'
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
export const resolveConflict = (command: Command, expectedRevision: number, workspaceId = activeWorkspaceId) => invoke<Workspace>('resolve_conflict', { command, expectedRevision, workspaceId })
