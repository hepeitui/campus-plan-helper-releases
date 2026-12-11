// 管理学习通读取的共享进度、单飞互斥、取消请求与最终结算状态。
// 用操作标识和序号丢弃旧进度，将失败归为安全提示；隐藏弹窗不提前释放正在执行的读取。
import { t } from '../../i18n'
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
// 判断原生错误是否表示用户取消，以区别普通读取失败。
export const isXxtReadCancelled = (error: unknown) => String(error).includes('XXT_READ_CANCELLED')
// 登记本次读取、取消方法和初始进度；已有任务时拒绝并行读取。
export function beginXxtRead(operationId: string, requestCancel: () => Promise<boolean>) {
  if (active) throw new Error(t('xxt.errors.already-reading'))
  active = operationId
  cancel = requestCancel
  state.value = { progress: { operationId, sequence: -1, stage: 'starting', coursesRead: 0, coursesTotal: null, assignmentsRead: 0, examsRead: 0, noticesRead: 0, noticePagesRead: 0, cancellable: true }, startedAt: Date.now(), cancelling: false, error: false, cancelled: false, cancelError: false }
}
// 仅接收当前未结算读取中序号更新的进度消息。
export function receiveXxtReadProgress(progress: XxtReadProgress) {
  const current = state.value
  if (!current || current.settledAt !== undefined || active !== progress.operationId || current.progress.operationId !== progress.operationId || progress.sequence <= current.progress.sequence) return
  state.value = { ...current, progress }
}
// 将原生读取失败细分为本地化提示，不直接展示可能含隐私的错误原文。
function readFailureMessage(cause: unknown): string {
  const text = String(cause)
  if (/XXT_LOGIN_VERIFY|本人验证|验证码/.test(text)) return t('xxt.errors.verification-required')
  if (/XXT_LOGIN_UPDATE/.test(text)) return t('xxt.errors.session-update')
  if (/XXT_AUTH_REQUIRED|XXT_LOGIN_REJECTED|账号已改变|缺少 uid/.test(text)) return t('xxt.errors.auth-required')
  if (/PREVIEW_STALE|预览已失效|授权已改变|工作区已改变|检查点已过期|索引在分片间改变/.test(text)) return t('xxt.errors.stale-read')
  if (/XXT_HTTP_SERVER/.test(text)) return t('xxt.errors.server')
  if (/XXT_HTTP_RATE_LIMIT/.test(text)) return t('xxt.errors.rate-limit')
  if (/XXT_HTTP_ACCESS/.test(text)) return t('xxt.errors.access')
  if (/XXT_NETWORK/.test(text)) return t('xxt.errors.network')
  if (/超时|超过 15 分钟|timeout/i.test(text)) return t('xxt.errors.timeout')
  if (/XXT_LOGIN_NETWORK|XXT_HTTP_REJECTED|请求失败|响应失败|服务器拒绝/.test(text)) return t('xxt.errors.request')
  if (/XXT_LOGIN_UNKNOWN|格式|解析|缺少|编码不受支持|稳定ID重复|安全上限|无法识别|无效|不一致/.test(text)) return t('xxt.errors.format')
  return t('xxt.errors.unknown')
}
// 结束指定读取并解除互斥；成功时关闭弹窗，失败或取消时保留结果。
export function finishXxtRead(operationId: string, failure?: { cause: unknown }) {
  if (active !== operationId) return
  active = undefined
  cancel = undefined
  if (state.value?.progress.operationId !== operationId) return
  if (!failure) state.value = undefined
  else state.value = { ...state.value, settledAt: Date.now(), cancelling: false, error: !isXxtReadCancelled(failure.cause), errorMessage: isXxtReadCancelled(failure.cause) ? undefined : readFailureMessage(failure.cause), cancelled: isXxtReadCancelled(failure.cause) }
}
// 只为当前可取消的读取发请求，并等待原生命令结算才确认取消。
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
// 仅当读取已结算时关闭结果弹窗。
export function closeXxtRead() { if (state.value?.settledAt !== undefined) state.value = undefined }
// 隐藏当前弹窗，但不结束仍在原生端运行的读取。
export function hideXxtRead() { state.value = undefined }
