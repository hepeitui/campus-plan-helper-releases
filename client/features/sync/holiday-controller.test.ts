// @vitest-environment jsdom
// 验证节假日控制器启动加载、并发刷新合并和显式停用偏好。
// 检查停用、换源、重置及释放后迟到响应失效，防止旧请求重新写入缓存。
import { beforeEach, expect, it, vi } from 'vitest'
import { acquireHolidayController, createHolidayController } from './holiday-controller'
import { emptyHolidaySyncState, loadHolidaySyncState } from './holidays'
const sourceUrl = 'https://example.edu/holidays.json'
// 每次创建可单独消费的国庆节 JSON 响应。
const response = () => new Response('[{"date":"2026-10-01","name":"国庆节"}]')
// 清除上一个用例写入的本机节假日偏好和缓存。
beforeEach(() => localStorage.clear())
it('automatically loads on startup without settings and shares concurrent manual refresh', async () => {
  const fetcher = vi.fn<typeof fetch>().mockResolvedValue(response())
  const controller = createHolidayController({ state: { ...emptyHolidaySyncState(), sourceUrl }, fetcher })
  await Promise.all([controller.refresh(), controller.refresh(true), controller.refresh()])
  expect(fetcher).toHaveBeenCalledOnce()
  expect(controller.state.value.holidays[0]?.name).toBe('国庆节')
  await controller.refresh()
  expect(fetcher).toHaveBeenCalledOnce()
  fetcher.mockResolvedValue(response())
  await controller.refresh(true)
  expect(fetcher).toHaveBeenCalledTimes(2)
})
it.each(['disable', 'source', 'reset', 'dispose'])('invalidates a late response on %s', async action => {
  let resolve!: (value: Response) => void
  // 首次请求由用例稍后完成，后续请求保持等待，以单独观察迟到响应。
  const fetcher = vi.fn<typeof fetch>().mockImplementationOnce(() => new Promise(done => { resolve = done })).mockImplementation(() => new Promise(() => {}))
  const controller = createHolidayController({ state: { ...emptyHolidaySyncState(), sourceUrl }, fetcher })
  const pending = controller.refresh()
  if (action === 'disable') controller.setEnabled(false)
  if (action === 'source') controller.setSourceUrl('https://example.edu/new.json')
  if (action === 'reset') controller.reset()
  if (action === 'dispose') controller.invalidate()
  const saved = localStorage.getItem('campus-planner.holiday-sync.v1')
  resolve(response()); await pending
  expect(controller.state.value.holidays).toEqual([])
  expect(localStorage.getItem('campus-planner.holiday-sync.v1')).toBe(saved)
})
it('enables new installations but preserves explicit opt-out and clears to disabled', () => {
  expect(loadHolidaySyncState().enabled).toBe(true)
  const { controller, release } = acquireHolidayController()
  controller.reset()
  expect(loadHolidaySyncState().enabled).toBe(false)
  release()
  const next = acquireHolidayController()
  expect(next.controller.state.value.enabled).toBe(false)
  next.release()
})
