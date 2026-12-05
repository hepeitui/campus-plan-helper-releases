import { computed, ref } from 'vue'
import { commit, loadWorkspace, resolveConflict, setNativeWorkspace, type Command, type Entity, type Workspace } from '../native'
import { activeDueEstimate, projectWorkspace } from '../domain/workspace'

function canonical(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value) ?? ''
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`
  return `{${Object.entries(value).sort(([a],[b])=>a.localeCompare(b)).map(([k,v])=>`${JSON.stringify(k)}:${canonical(v)}`).join(',')}}`
}
export function describeError(cause: unknown) {
  const text = String(cause)
  const messages: Record<string,string> = {LOCAL_EDIT_CONFLICT:'内容已在其他操作中修改，请重新读取并核对，当前草稿不会丢失',DEPENDENCY_CONFLICT:'关联的学期或来源存在冲突，请先处理关联版本',IMPORT_CONFLICT:'导入目标存在多个版本，请先处理冲突',PREVIEW_STALE:'数据已变化，旧预览未应用，请重新生成预览',INVALID_PAYLOAD:'填写内容不符合数据格式，请检查日期、节次、周次与提醒规则',SCHOOL_LOGIN_PAGE:'教务窗口仍在登录页，请完成登录和验证码后再提取',SCHOOL_TABLE_NOT_FOUND:'当前页面没有找到可导入的课程表，请先打开课表结果页',SCHOOL_CAPTURE_TIMEOUT:'提取课表超时，请确认课表页面已加载后重试',SCHOOL_CAPTURE_INVALID:'教务页面返回的数据无法识别，原有数据未改变'}
  messages.SCHOOL_CACHE_SETUP_FAILED = '无法刷新教务网页资源，请关闭教务窗口后重新打开；登录会话和原有课程未被清除'
  return Object.entries(messages).find(([code])=>text.includes(code))?.[1] ?? text
}

const workspace = ref<Workspace>()
const busy = ref(false)
const error = ref('')
export function resolvedPayload(entity: Entity): Record<string, unknown> | null {
  const first = entity.versions[0]
  if (!first || first.deleted || !first.payload) return null
  return entity.versions.every(v => v.deleted === first.deleted && canonical(v.payload) === canonical(first.payload)) ? first.payload : null
}
export const rows = computed(() => (workspace.value?.entities ?? []).flatMap(entity => {
  const payload = resolvedPayload(entity)
  return payload ? [{ entity, payload }] : []
}))
export type Row = (typeof rows.value)[number]
export const conflicts = computed(() => workspace.value ? projectWorkspace(workspace.value).conflicts : [])
export async function refresh() {
  busy.value = true
  try { workspace.value = await loadWorkspace(workspace.value?.workspaceId ?? ''); error.value = '' }
  catch (cause) { error.value = String(cause) }
  finally { busy.value = false }
}
async function mutate(action: () => Promise<Workspace>) {
  busy.value = true; error.value = ''
  try { workspace.value = await action(); return true }
  catch (cause) { error.value = `${describeError(cause)}。草稿已保留。`; return false }
  finally { busy.value = false }
}
export async function save(command: Command, revision: number) {
  command = cleanTaskEstimate(command)
  const workspaceId = workspace.value?.workspaceId ?? ''
  return mutate(() => commit(command, revision, workspaceId))
}
export async function resolve(command: Command, revision: number) {
  command = cleanTaskEstimate(command)
  const workspaceId = workspace.value?.workspaceId ?? ''
  return mutate(() => resolveConflict(command, revision, workspaceId))
}
function cleanTaskEstimate(command: Command): Command {
  if (command.kind !== 'task' || !command.payload?.dueEstimate) return command
  const payload = { ...command.payload }
  const previous = rows.value.find(row => row.entity.id === command.id)?.payload
  if (!activeDueEstimate(payload) || (previous && ((previous.due ?? null) !== (payload.due ?? null) || (previous.date ?? null) !== (payload.date ?? null)))) delete payload.dueEstimate
  return { ...command, payload }
}
export function adopt(value: Workspace) { setNativeWorkspace(value.workspaceId); workspace.value = value }
export function useWorkspace() { return { workspace, busy, error, rows, conflicts, refresh, save, resolve, adopt } }
