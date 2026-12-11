// 统一执行已启用的节假日与学习通来源刷新，逐来源返回真实成功或错误提示。
// 手动刷新强制请求，学习通仅在原生保存后且仍属当前工作区时采纳结果。
import { t } from '../../i18n'
import { type HolidaySyncState } from './holidays'
import { createHolidayController, holidayController } from './holiday-controller'
import { syncXxtNow, xxtSyncStatus } from './xxt-native'
import { useWorkspace } from '../../shared/state/workspace'

export type RefreshSource = 'holidays' | 'xxt'
export interface RefreshSourceResult { source: RefreshSource; enabled: boolean; ok: boolean; message: string }
export interface RefreshSourcesOptions {
  holidayState?: HolidaySyncState
  fetcher?: typeof fetch
  storage?: Storage
}

// 并行刷新节假日和学习通，分别返回启用状态与结果；也可传入独立的节假日状态或取数方式。
export async function refreshSources(options: RefreshSourcesOptions = {}): Promise<RefreshSourceResult[]> {
  const controller = options.holidayState || options.storage || options.fetcher ? createHolidayController({ state: options.holidayState, storage: options.storage, fetcher: options.fetcher }) : holidayController()
  const holidayState = controller.state.value
  const jobs: Array<Promise<RefreshSourceResult>> = []
  jobs.push(holidayState.enabled
    ? controller.refresh(true).then(next => ({ source: 'holidays' as const, enabled: true, ok: !next.lastError, message: next.lastError ? t('refresh.holidays-error', { error: next.lastError }) : t('refresh.holidays-complete') }))
    : Promise.resolve({ source: 'holidays', enabled: false, ok: true, message: t('refresh.holidays-disabled') }))
  // 先核对定期同步授权，再从原生端读取并仅采纳仍匹配当前工作区的已保存结果。
  jobs.push((async (): Promise<RefreshSourceResult> => {
    try {
      const state = await xxtSyncStatus()
      if (!state.enabled) return { source: 'xxt', enabled: false, ok: true, message: t('refresh.xxt-disabled') }
      const result = await syncXxtNow()
      const current = useWorkspace()
      if (current.workspace.value?.workspaceId === result.workspace.workspaceId && result.workspace.workspaceRevision >= current.workspace.value.workspaceRevision) current.adopt(result.workspace)
      return { source: 'xxt', enabled: true, ok: true, message: t('refresh.xxt-complete') }
    } catch {
      return { source: 'xxt', enabled: true, ok: false, message: t('refresh.xxt-failed') }
    }
  })())
  return Promise.all(jobs)
}
