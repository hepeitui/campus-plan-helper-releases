/*
 * 维护界面共享的工作区快照、忙碌状态、错误提示及已解析记录。
 * 通过原生提交返回的新快照更新界面，等值版本可显示而分歧版本交给冲突投影；
 * 保存失败保留草稿，任务时间被手动改动时移除不再有效的预计截止来源。
 */
import { computed, ref } from 'vue'
import { t } from '../../i18n'
import { commit, loadWorkspace, resolveConflict, setNativeWorkspace } from '../native'
import type { Command, Entity, Workspace } from '../domain/contracts'
import { activeDueEstimate, projectWorkspace } from '../domain/workspace'

// 把嵌套载荷按固定字段顺序转成字符串，用于判断编辑行的各版本是否等值。
function canonical(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value) ?? ''
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`
  return `{${Object.entries(value).sort(([a],[b])=>a.localeCompare(b)).map(([k,v])=>`${JSON.stringify(k)}:${canonical(v)}`).join(',')}}`
}
// 将识别到的原生错误码转换成界面提示，未知错误保留原文。
export function describeError(cause: unknown) {
  const text = String(cause)
  const messages: Record<string, string> = {
    LOCAL_EDIT_CONFLICT: 'workspace.errors.local-edit-conflict',
    DEPENDENCY_CONFLICT: 'workspace.errors.dependency-conflict',
    IMPORT_CONFLICT: 'workspace.errors.import-conflict',
    PREVIEW_STALE: 'workspace.errors.preview-stale',
    INVALID_PAYLOAD: 'workspace.errors.invalid-payload',
    SCHOOL_LOGIN_PAGE: 'workspace.errors.school-login-page',
    SCHOOL_TABLE_NOT_FOUND: 'workspace.errors.school-table-not-found',
    SCHOOL_CAPTURE_TIMEOUT: 'workspace.errors.school-capture-timeout',
    SCHOOL_CAPTURE_INVALID: 'workspace.errors.school-capture-invalid',
    SCHOOL_CACHE_SETUP_FAILED: 'workspace.errors.school-cache-setup-failed',
  }
  const key = Object.entries(messages).find(([code]) => text.includes(code))?.[1]
  return key ? t(key) : text
}

const workspace = ref<Workspace>()
const busy = ref(false)
const error = ref('')
// 只有所有版本内容一致，且未被删除，才提供可编辑载荷。
export function resolvedPayload(entity: Entity): Record<string, unknown> | null {
  const first = entity.versions[0]
  if (!first || first.deleted || !first.payload) return null
  return entity.versions.every(v => v.deleted === first.deleted && canonical(v.payload) === canonical(first.payload)) ? first.payload : null
}
// 从当前快照提取能确定唯一内容的实体，供编辑器和列表使用。
export const rows = computed(() => (workspace.value?.entities ?? []).flatMap(entity => {
  const payload = resolvedPayload(entity)
  return payload ? [{ entity, payload }] : []
}))
export type Row = (typeof rows.value)[number]
// 从工作区投影读取冲突列表，没有快照时返回空列表。
export const conflicts = computed(() => workspace.value ? projectWorkspace(workspace.value).conflicts : [])
// 重读当前或默认工作区，用忙碌状态和错误提示反馈结果。
export async function refresh() {
  busy.value = true
  try { workspace.value = await loadWorkspace(workspace.value?.workspaceId ?? ''); error.value = '' }
  catch (cause) { error.value = describeError(cause) }
  finally { busy.value = false }
}
// 执行一次原生写入：成功时换成新快照，失败时提示草稿仍保留。
async function mutate(action: () => Promise<Workspace>) {
  busy.value = true; error.value = ''
  try { workspace.value = await action(); return true }
  catch (cause) { error.value = t('workspace.draft-retained', { error: describeError(cause) }); return false }
  finally { busy.value = false }
}
// 清理失效的截止估算后，按当前工作区和预期修订保存编辑结果。
export async function save(command: Command, revision: number) {
  command = cleanTaskEstimate(command)
  const workspaceId = workspace.value?.workspaceId ?? ''
  return mutate(() => commit(command, revision, workspaceId))
}
// 清理失效的截止估算后，把选定或合并的冲突内容提交给原生端。
export async function resolve(command: Command, revision: number) {
  command = cleanTaskEstimate(command)
  const workspaceId = workspace.value?.workspaceId ?? ''
  return mutate(() => resolveConflict(command, revision, workspaceId))
}
// 任务的截止或全天日期被手动改动时，移除不再适用的预计截止来源。
function cleanTaskEstimate(command: Command): Command {
  if (command.kind !== 'task' || !command.payload?.dueEstimate) return command
  const payload = { ...command.payload }
  const previous = rows.value.find(row => row.entity.id === command.id)?.payload
  if (!activeDueEstimate(payload) || (previous && ((previous.due ?? null) !== (payload.due ?? null) || (previous.date ?? null) !== (payload.date ?? null)))) delete payload.dueEstimate
  return { ...command, payload }
}
// 用外部返回的快照替换界面状态，同时更新原生命令的默认工作区。
export function adopt(value: Workspace) { setNativeWorkspace(value.workspaceId); workspace.value = value }
// 让各界面共享同一份工作区状态和工作区操作。
export function useWorkspace() { return { workspace, busy, error, rows, conflicts, refresh, save, resolve, adopt } }
