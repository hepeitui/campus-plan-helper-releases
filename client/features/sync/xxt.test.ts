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
