/*
 * 定义前端消费的工作区、因果版本、实体命令及导入草稿与预览的数据契约。
 * 领域投影、功能模块和 IPC 包装均以类型导入复用这些结构，不在此执行原生调用；
 * 实体修订与工作区修订分别服务编辑和预览校验，遗留字段保留文件兼容性。
 */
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
