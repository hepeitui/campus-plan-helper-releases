// 验证日程保留真实占用区间、地点与实体身份，而不携带任务完成状态。
// 覆盖跨午夜边界、半开范围及无效或非正时长区间的拒绝。
import { expect, it } from 'vitest'
import { scheduleCalendarEvents } from './schedule-calendar'
import type { Schedule } from '../../shared/domain/workspace'
const schedule: Schedule = { id:'meeting', title:'讨论', start:'2026-12-01T14:00:00+08:00', end:'2026-12-01T15:30:00+08:00', location:'图书馆' }
it('preserves precise occupancy and identity without task completion state',()=>{
 const [event]=scheduleCalendarEvents([schedule])
 expect(event).toMatchObject({id:'schedule/meeting',start:schedule.start,end:schedule.end,allDay:false,classNames:['personal-event'],extendedProps:{entityId:'meeting',entityKind:'schedule',boundary:'range',location:'图书馆',actualTime:'开始 2026-12-01 14:00 / 结束 2026-12-01 15:30',compactTime:'14:00–15:30'}})
 expect(event.extendedProps).not.toHaveProperty('status')
})
it('uses half-open points for both real boundaries across midnight',()=>{
 const overnight={...schedule,start:'2026-12-01T23:30:00+08:00',end:'2026-12-02T00:30:00+08:00'}
 expect(scheduleCalendarEvents([overnight])[0]?.extendedProps?.compactTime).toBeUndefined()
 for(const range of [{start:'2026-12-01',end:'2026-12-02'},{start:'2026-12-02',end:'2026-12-03'}]) expect(scheduleCalendarEvents([overnight],{range})).toHaveLength(1)
 const range={start:overnight.end,end:'2026-12-03'}
 expect(scheduleCalendarEvents([overnight],{range})).toEqual([])
 const [point]=scheduleCalendarEvents([overnight],{range,boundariesOnly:true})
 expect(point).toMatchObject({start:overnight.end,extendedProps:{boundary:'end'}});expect(point).not.toHaveProperty('end')
 expect(scheduleCalendarEvents([overnight],{range:{start:'2026-12-01',end:overnight.end},boundariesOnly:true})).toMatchObject([{start:overnight.start,extendedProps:{boundary:'start'}}])
 const points=scheduleCalendarEvents([schedule],{boundariesOnly:true})
 expect(points.map(point=>point.start)).toEqual([schedule.start,schedule.end])
 expect(points.every(point=>!('end' in point))).toBe(true)
 expect(new Set(points.map(point=>point.id)).size).toBe(2)
})
it.each([['','2026-12-01T15:30:00+08:00'],['2026-12-01T14:00:00','2026-12-01T15:30:00+08:00'],['2026-02-30T14:00:00+08:00','2026-12-01T15:30:00+08:00'],[schedule.start,schedule.start],[schedule.end,schedule.start]])('rejects invalid or nonpositive intervals %s %s',(start,end)=>{
 expect(scheduleCalendarEvents([{...schedule,start,end}])).toEqual([])
 expect(scheduleCalendarEvents([{...schedule,start,end}],{boundariesOnly:true})).toEqual([])
})
