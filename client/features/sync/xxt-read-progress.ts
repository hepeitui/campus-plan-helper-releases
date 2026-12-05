import { readonly, shallowRef } from 'vue'

export interface XxtReadProgress {
  operationId: string
  sequence: number
  stage: 'starting' | 'authenticating' | 'courses' | 'assignments' | 'exams' | 'notices' | 'preparing' | 'saving'
  coursesRead: number
  coursesTotal: number | null
  assignmentsRead: number
  examsRead: number
  noticesRead: number
  noticePagesRead: number
  cancellable: boolean
}
interface ReadState {
  progress: XxtReadProgress
  startedAt: number
  settledAt?: number
  cancelling: boolean
  error: boolean
  errorMessage?: string
  cancelled: boolean
  cancelError: boolean
}
const state = shallowRef<ReadState>()
export const xxtReadState = readonly(state)
let active: string | undefined
let cancel: (() => Promise<boolean>) | undefined
export const isXxtReadCancelled = (error: unknown) => String(error).includes('XXT_READ_CANCELLED')
export function beginXxtRead(operationId: string, requestCancel: () => Promise<boolean>) {
  if (active) throw new Error('已有学习通读取正在进行，请等待本次操作完成')
  active = operationId
  cancel = requestCancel
  state.value = { progress: { operationId, sequence: -1, stage: 'starting', coursesRead: 0, coursesTotal: null, assignmentsRead: 0, examsRead: 0, noticesRead: 0, noticePagesRead: 0, cancellable: true }, startedAt: Date.now(), cancelling: false, error: false, cancelled: false, cancelError: false }
}
export function receiveXxtReadProgress(progress: XxtReadProgress) {
  const current = state.value
  if (!current || current.settledAt !== undefined || active !== progress.operationId || current.progress.operationId !== progress.operationId || progress.sequence <= current.progress.sequence) return
  state.value = { ...current, progress }
}
function readFailureMessage(cause: unknown): string {
  const text = String(cause)
  if (/XXT_LOGIN_VERIFY|本人验证|验证码/.test(text)) return '学习通要求本人验证。请通过官方 App 完成验证后，再重新登录并读取。'
  if (/XXT_LOGIN_UPDATE/.test(text)) return '学习通会话无法续登。请通过官方 App 检查账号要求，再更新本机登录信息。'
  if (/XXT_AUTH_REQUIRED|XXT_LOGIN_REJECTED|账号已改变|缺少 uid/.test(text)) return '学习通登录已失效或被拒绝。请在本机重新登录后读取。'
  if (/PREVIEW_STALE|预览已失效|授权已改变|工作区已改变|检查点已过期|索引在分片间改变/.test(text)) return '读取期间工作区、授权或来源内容已变化。请关闭后重新完整读取。'
  if (/XXT_HTTP_SERVER/.test(text)) return '学习通服务器暂时异常，未能完成读取。这不代表密码错误，请稍后重试。'
  if (/XXT_HTTP_RATE_LIMIT/.test(text)) return '学习通请求过于频繁，已停止读取。请稍后重试，不要连续登录。'
  if (/XXT_HTTP_ACCESS/.test(text)) return '学习通接口访问受限，无法确认登录是否失效。请通过官方 App 检查账号状态后再试。'
  if (/XXT_NETWORK/.test(text)) return '无法连接学习通。请检查网络或代理后重新读取，无需因此重新输入密码。'
  if (/超时|超过 15 分钟|timeout/i.test(text)) return '学习通读取超时。请稍后检查网络并重新读取。'
  if (/XXT_LOGIN_NETWORK|XXT_HTTP_REJECTED|请求失败|响应失败|服务器拒绝/.test(text)) return '学习通网络或服务器暂时异常。请稍后重新读取。'
  if (/XXT_LOGIN_UNKNOWN|格式|解析|缺少|编码不受支持|稳定ID重复|安全上限|无法识别|无效|不一致/.test(text)) return '学习通返回的内容无法安全识别或不完整。请稍后重试；若持续失败，请更新应用。'
  return '学习通读取失败。请关闭后查看读取操作旁的提示，再决定是否重试。'
}
export function finishXxtRead(operationId: string, failure?: { cause: unknown }) {
  if (active !== operationId) return
  active = undefined
  cancel = undefined
  if (state.value?.progress.operationId !== operationId) return
  if (!failure) state.value = undefined
  else state.value = { ...state.value, settledAt: Date.now(), cancelling: false, error: !isXxtReadCancelled(failure.cause), errorMessage: isXxtReadCancelled(failure.cause) ? undefined : readFailureMessage(failure.cause), cancelled: isXxtReadCancelled(failure.cause) }
}
export async function cancelXxtRead() {
  const current = state.value
  if (!current || !active || !cancel || current.cancelling || !current.progress.cancellable || current.settledAt !== undefined) return
  const operationId = active
  const request = cancel
  state.value = { ...current, cancelling: true, cancelError: false }
  try {
    const accepted = await request()
    if (state.value?.progress.operationId === operationId && active === operationId && !accepted) state.value = { ...state.value, cancelling: false, cancelError: true }
  } catch {
    if (state.value?.progress.operationId === operationId && active === operationId) state.value = { ...state.value, cancelling: false, cancelError: true }
  }
}
export function closeXxtRead() { if (state.value?.settledAt !== undefined) state.value = undefined }
export function hideXxtRead() { state.value = undefined }
