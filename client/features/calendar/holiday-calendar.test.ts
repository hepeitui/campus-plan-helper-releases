// 验证同日不同节日可共存、重复来源只显示一次。
// 使用本地日期的半开范围，检查结束日期不被错误纳入日历。
import { expect, it } from 'vitest'
import { holidayCalendarEvents } from './holiday-calendar'
it('keeps multiple same-day festivals, collapses duplicates and uses exclusive local date boundaries', () => {
  const events = holidayCalendarEvents([
    { date: '2026-09-30', name: '范围前', source: 'a' },
    { date: '2026-10-01', name: '国庆节', source: 'a' },
    { date: '2026-10-01', name: '国庆节', source: 'b' },
    { date: '2026-10-01', name: '中秋节', source: 'a' },
    { date: '2026-10-02', name: '范围后', source: 'a' },
  ], { start: '2026-10-01', end: '2026-10-02' })
  expect(events).toEqual([
    expect.objectContaining({ id: 'holiday:2026-10-01:国庆节', title: '国庆节', start: '2026-10-01', allDay: true, editable: false, interactive: false }),
    expect.objectContaining({ id: 'holiday:2026-10-01:中秋节', title: '中秋节', start: '2026-10-01', allDay: true }),
  ])
  expect(events[0]).not.toHaveProperty('end')
  expect(events[0].extendedProps).not.toHaveProperty('entityId')
})
