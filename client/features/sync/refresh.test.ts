// 验证统一刷新入口尊重学习通授权，仅在保存成功后采纳当前工作区。
// 检查登录失效、节假日失败及手动强刷，避免缓存存在就误报本次刷新成功。
import { beforeEach, expect, it, vi } from 'vitest'
import { refreshSources } from './refresh'
import { emptyHolidaySyncState } from './holidays'
import { holidayController } from './holiday-controller'
// 为每个用例提供可控的学习通状态、同步结果和当前工作区替身。
const mocks = vi.hoisted(() => ({ status: vi.fn(), sync: vi.fn(), adopt: vi.fn(), current: { value: { workspaceId: 'current', workspaceRevision: 2 } } }))
// 替换原生学习通模块，分别观察状态检查与实际同步调用。
vi.mock('./xxt-native', () => ({ xxtSyncStatus: mocks.status, syncXxtNow: mocks.sync }))
// 替换工作区模块；获取函数返回测试工作区和可观察的采纳函数。
vi.mock('../../shared/state/workspace', () => ({ useWorkspace: () => ({ workspace: mocks.current, adopt: mocks.adopt }) }))
// 各用例默认从两个来源都停用的状态开始，再按需要启用。
beforeEach(() => { vi.resetAllMocks(); holidayController().replace({ ...emptyHolidaySyncState(), enabled: false }); mocks.status.mockResolvedValue({ enabled: false }) })
it('does not read an account when native periodic sync is disabled', async () => {
  const result = await refreshSources()
  expect(result.find(item => item.source === 'xxt')).toMatchObject({ enabled: false, ok: true })
  expect(mocks.sync).not.toHaveBeenCalled()
})
it('reports success only after persistence and adopts only the current workspace', async () => {
  mocks.status.mockResolvedValue({ enabled: true })
  mocks.sync.mockResolvedValueOnce({ workspace: { workspaceId: 'other', workspaceRevision: 3 } }).mockResolvedValueOnce({ workspace: { workspaceId: 'current', workspaceRevision: 3 } })
  const result = await refreshSources()
  expect(result.find(item => item.source === 'xxt')).toMatchObject({ enabled: true, ok: true })
  expect(mocks.adopt).not.toHaveBeenCalled()
  await refreshSources()
  expect(mocks.adopt).toHaveBeenCalledWith({ workspaceId: 'current', workspaceRevision: 3 })
})
it('surfaces expired login without claiming successful synchronization', async () => {
  mocks.status.mockResolvedValue({ enabled: true })
  mocks.sync.mockRejectedValue(new Error('expired login'))
  const result = await refreshSources()
  expect(result.find(item => item.source === 'xxt')).toMatchObject({ enabled: true, ok: false })
  expect(mocks.adopt).not.toHaveBeenCalled()
})
it('reports holiday transport failure despite previously cached holidays and preserves the saved success', async () => {
  const previous = { ...emptyHolidaySyncState(), enabled: true, sourceUrl: 'https://example.edu/holidays.json', holidays: [{ date: '2026-01-01', name: '元旦', source: 'old' }], lastSuccess: '2026-01-01T00:00:00Z', lastCheckedAt: new Date().toISOString(), checkedSourceUrl: 'https://example.edu/holidays.json' }
  const fetcher = vi.fn<typeof fetch>().mockRejectedValue(new Error('offline'))
  const result = await refreshSources({ holidayState: previous, fetcher })
  expect(result.find(item => item.source === 'holidays')).toMatchObject({ enabled: true, ok: false, message: '节假日同步：offline' })
  expect(fetcher).toHaveBeenCalledOnce()
  expect(previous.lastSuccess).toBe('2026-01-01T00:00:00Z')
})
it('forces each explicit source refresh even inside the successful automatic cache window', async () => {
  const state = { ...emptyHolidaySyncState(), enabled: true, sourceUrl: 'https://example.edu/holidays.json', lastCheckedAt: new Date().toISOString(), checkedSourceUrl: 'https://example.edu/holidays.json' }
  // 每次手动刷新都提供一个新的元旦响应，避免重复读取同一响应正文。
  const fetcher = vi.fn<typeof fetch>().mockImplementation(async () => new Response('[{"date":"2026-01-01","name":"元旦"}]'))
  const first = await refreshSources({ holidayState: state, fetcher })
  const second = await refreshSources({ holidayState: state, fetcher })
  expect(first.find(item => item.source === 'holidays')?.ok).toBe(true)
  expect(second.find(item => item.source === 'holidays')?.ok).toBe(true)
  expect(fetcher).toHaveBeenCalledTimes(2)
})
