// 将个人纪念日投影为全天日历事件并附带可编辑实体身份。
// 通过领域对象筛选可见日期与边界模式，不补造时间或任务完成状态。
import type { EventInput } from '@fullcalendar/core'
import type { Observance } from '../../shared/domain/workspace'
import { ObservanceItem } from '../../shared/domain/planning'

// 为可见的纪念日生成日历条目，保留原实体标识以供点击打开。
export function observanceCalendarEvents(observances: readonly Observance[], options: { range: { start: string; end: string }; boundariesOnly?: boolean }): EventInput[] {
  return observances.flatMap(data => {
    const item = new ObservanceItem(data)
    return item.visibleIn(options.range, options.boundariesOnly) ? [{
      id: `observance/${item.id}`, title: item.title, start: data.date, allDay: true,
      editable: false, classNames: ['holiday-event'],
      extendedProps: { entityId: item.id, entityKind: item.kind, actualTime: data.date },
    }] : []
  })
}
