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

export async function refreshSources(options: RefreshSourcesOptions = {}): Promise<RefreshSourceResult[]> {
  const controller = options.holidayState || options.storage || options.fetcher ? createHolidayController({ state: options.holidayState, storage: options.storage, fetcher: options.fetcher }) : holidayController()
  const holidayState = controller.state.value
  const jobs: Array<Promise<RefreshSourceResult>> = []
  jobs.push(holidayState.enabled
    ? controller.refresh(true).then(next => ({ source: 'holidays' as const, enabled: true, ok: !next.lastError, message: next.lastError ? `节假日同步：${next.lastError}` : '节假日同步完成' }))
    : Promise.resolve({ source: 'holidays', enabled: false, ok: true, message: '节假日同步未启用' }))
  jobs.push((async (): Promise<RefreshSourceResult> => {
    try {
      const state = await xxtSyncStatus()
      if (!state.enabled) return { source: 'xxt', enabled: false, ok: true, message: '学习通定期同步未启用' }
      const result = await syncXxtNow()
      const current = useWorkspace()
      if (current.workspace.value?.workspaceId === result.workspace.workspaceId && result.workspace.workspaceRevision >= current.workspace.value.workspaceRevision) current.adopt(result.workspace)
      return { source: 'xxt', enabled: true, ok: true, message: '学习通作业与通知已同步保存' }
    } catch {
      return { source: 'xxt', enabled: true, ok: false, message: '学习通同步失败，请检查账号状态；本机数据保持不变' }
    }
  })())
  return Promise.all(jobs)
}
