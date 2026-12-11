/*
 * 封装工作区读取、命令提交、冲突处理与导入预览等 Tauri IPC 调用。
 * 加载或显式采纳工作区时更新唯一的活动 ID，供未指定工作区的提交使用；
 * 参数和返回值沿用领域契约，持久化与修订校验由原生端执行。
 */
import { invoke } from '@tauri-apps/api/core'
import type { Command, ImportDraft, ImportPreview, Workspace } from './domain/contracts'
let activeWorkspaceId = ''
// 读取指定或默认工作区，并记住原生端返回的活动工作区 ID。
export const loadWorkspace = async (workspaceId = '') => {
  const value = await invoke<Workspace>('load_workspace', { workspaceId })
  activeWorkspaceId = value.workspaceId
  return value
}
// 将已由界面采纳的工作区设为后续原生命令的默认目标。
export const setNativeWorkspace = (workspaceId: string) => { activeWorkspaceId = workspaceId }
// 读取全局工作区根目录配置；未配置时返回空值。
export const loadGlobalWorkspaceRoot = () => invoke<string | null>('load_global_workspace_root')
// 向原生端请求目录选择，用户取消时返回空值。
export const chooseWorkspaceRoot = () => invoke<string | null>('choose_workspace_root')
// 请求原生端保存新的全局工作区根目录，并返回实际设置的路径。
export const setGlobalWorkspaceRoot = (path: string) => invoke<string>('set_global_workspace_root', { path })
// 让原生端重新加载工作区，并返回新的快照。
export const reloadWorkspace = () => invoke<Workspace>('reload_workspace')
// 向指定或当前活动工作区提交命令，由原生端检查实体修订。
export const commit = (command: Command, expectedRevision: number, workspaceId = activeWorkspaceId) => invoke<Workspace>('commit', { command, expectedRevision, workspaceId })
// 将导入草稿交给原生端预览，获取预览标识和变更统计。
export const previewImport = (draft: ImportDraft) => invoke<ImportPreview>('preview_import', { draft })
// 使用预览标识向当前活动工作区应用已确认的导入。
export const applyImport = (previewId: string) => invoke<Workspace>('apply_import', { previewId, workspaceId: activeWorkspaceId })
// 按实体修订提交冲突处理结果，成功后返回工作区快照。
export const resolveConflict = (command: Command, expectedRevision: number, workspaceId = activeWorkspaceId) => invoke<Workspace>('resolve_conflict', { command, expectedRevision, workspaceId })
