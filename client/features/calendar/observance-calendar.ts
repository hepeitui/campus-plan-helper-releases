import type { EventInput } from '@fullcalendar/core'
import type { Observance } from '../../shared/domain/workspace'
import { ObservanceItem } from '../../shared/domain/planning'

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
