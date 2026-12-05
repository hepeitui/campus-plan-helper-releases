import { dateDay } from './academic'

/** Accept only explicit RFC3339 instants, never browser-local dates or times. */
export function validInstant(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}T(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d(?:\.\d+)?(?:Z|[+-](?:[01]\d|2[0-3]):[0-5]\d)$/i.test(value)) return false
  try {
    dateDay(value.slice(0, 10))
    return Number.isFinite(Date.parse(value))
  } catch {
    return false
  }
}
