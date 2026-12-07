// 按年份生成常见公历、农历及浮动纪念日，补充法定假期来源。
// 农历依赖固定库算法而非宿主日历，排除闰月重复；这些日期不代表调休安排。
import { t } from '../../i18n'
import { Lunar } from 'lunar-typescript'
import type { Holiday } from './holidays'

// Explicit common-festival scope, using lunar-typescript instead of host ICU calendars.
// Positive lunar months intentionally exclude leap-month repetitions.
const SOURCE = 'builtin:common-festivals-v1'
const SOLAR: Record<string, string> = {
  '01-01': '元旦', '02-14': '情人节', '03-08': '妇女节', '03-12': '植树节',
  '03-15': '消费者权益日', '04-01': '愚人节', '04-22': '世界地球日',
  '05-01': '劳动节', '05-04': '青年节', '05-12': '护士节', '06-01': '儿童节',
  '07-01': '建党节', '08-01': '建军节', '09-10': '教师节', '10-01': '国庆节',
  '12-24': '平安夜', '12-25': '圣诞节',
}
const LUNAR: Record<string, string> = {
  '1-1': '春节', '1-15': '元宵节', '2-2': '龙抬头', '5-5': '端午节',
  '7-7': '七夕节', '7-15': '中元节', '8-15': '中秋节', '9-9': '重阳节',
  '12-8': '腊八节', '12-23': '北方小年', '12-24': '南方小年',
}

export function commonFestivals(year: number): Holiday[] {
  if (year < 2000 || year > 2099) throw new Error(t('holidays.errors.festival-year-range'))
  const result: Holiday[] = []
  const add = (date: string, name: string) => {
    if (date.startsWith(`${year}-`)) result.push({ date, name, source: SOURCE })
  }
  for (const [date, name] of Object.entries(SOLAR)) add(`${year}-${date}`, name)
  // Gregorian January can still belong to the preceding lunar year.
  for (const lunarYear of [year - 1, year]) {
    for (const [key, name] of Object.entries(LUNAR)) {
      const [month, day] = key.split('-').map(Number)
      add(Lunar.fromYmd(lunarYear, month!, day!).getSolar().toYmd(), name)
    }
  }
  const newYear = Lunar.fromYmd(year, 1, 1)
  add(newYear.getSolar().next(-1).toYmd(), '除夕')
  add(newYear.getJieQiTable()['清明']!.toYmd(), '清明节')
  // The nth weekday is obtained directly, without scanning every day of the year.
  for (const [month, weekday, nth, name] of [
    [5, 0, 2, '母亲节'], [6, 0, 3, '父亲节'], [11, 4, 4, '感恩节'],
  ] as const) {
    const firstWeekday = new Date(Date.UTC(year, month - 1, 1)).getUTCDay()
    const day = 1 + (weekday - firstWeekday + 7) % 7 + (nth - 1) * 7
    add(`${year}-${String(month).padStart(2, '0')}-${String(day).padStart(2, '0')}`, name)
  }
  return result
}
