// 验证学习通未连接状态不会携带读取范围、周期授权或历史保存成功信息。
// 直接检查空状态契约，避免未登录界面误呈现已授权或已同步。
import { expect, it } from 'vitest'
import { emptyXxtStatus } from './xxt'

it('starts disconnected without periodic permission or a previous successful save', () => {
  const state = emptyXxtStatus()
  expect(state.connected).toBe(false)
  expect(state.enabled).toBe(false)
  expect(state.categories).toEqual([])
  expect(state.lastSuccess).toBeNull()
  expect(state.intervalMinutes).toBe(60)
  state.categories.push('assignments')
  expect(emptyXxtStatus().categories).toEqual([])
})
