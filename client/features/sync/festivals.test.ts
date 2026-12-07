// 验证公历、农历及按星期计算的常见纪念日日期。
// 使用已发布日期检查跨年计算，确保闰月不重复并拒绝超出计算范围的年份。
import { expect, it } from 'vitest'
import { commonFestivals } from './festivals'

it('calculates common non-leave solar and lunar festivals and movable observances', () => {
  const days = commonFestivals(2026)
  for (const [date, name] of [
    ['2026-09-10', '教师节'], ['2026-08-19', '七夕节'], ['2026-10-18', '重阳节'],
    ['2026-05-10', '母亲节'], ['2026-06-21', '父亲节'], ['2026-11-26', '感恩节'],
    ['2026-02-16', '除夕'], ['2026-02-17', '春节'],
  ]) expect(days).toContainEqual(expect.objectContaining({ date, name }))
})

it('uses published 2027 lunar dates rather than host ICU conversion', () => {
  const days = commonFestivals(2027)
  expect(days).toContainEqual(expect.objectContaining({ date: '2027-02-06', name: '春节' }))
  expect(days).toContainEqual(expect.objectContaining({ date: '2027-02-20', name: '元宵节' }))
  expect(days).toContainEqual(expect.objectContaining({ date: '2027-04-05', name: '清明节' }))
})

it('does not repeat festivals in a leap lunar month', () => {
  const days = commonFestivals(2025)
  expect(days.filter(day => day.name === '七夕节').map(day => day.date)).toEqual(['2025-08-29'])
  expect(days.filter(day => day.name === '端午节').map(day => day.date)).toEqual(['2025-05-31'])
  expect(commonFestivals(2023).filter(day => day.name === '龙抬头').map(day => day.date)).toEqual(['2023-02-21'])
})

it('rejects years outside the documented calculation range', () => {
  expect(() => commonFestivals(1999)).toThrow('2000—2099')
  expect(() => commonFestivals(2100)).toThrow('2000—2099')
})
