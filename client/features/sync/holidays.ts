// 读取、校验并缓存节假日来源，兼容 JSON 与 ICS 并合并常见纪念日。
// 默认原生传输绕开 WebView 限制，按年份回退及节流；失败保留既有成功缓存。
import { t } from '../../i18n'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { commonFestivals } from './festivals'

export type Holiday = { date: string; name: string; source: string }

export type HolidaySyncState = {
  enabled: boolean
  sourceUrl: string
  holidays: Holiday[]
  lastSuccess: string | null
  lastError: string | null
  lastCheckedAt: string | null
  checkedSourceUrl?: string | null
}

export const HOLIDAY_SYNC_STORAGE_KEY = 'campus-planner.holiday-sync.v1'
// 生成指定年份的默认节假日地址，省略年份时取当前公历年。
const defaultSource = (year = new Date().getFullYear()) => `https://cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master/${year}.json`
// 识别当前和历史使用的内置地址，以区分默认来源与自定义来源。
function isDefaultSource(source: string): boolean {
  return /^https:\/\/(?:raw\.githubusercontent\.com\/NateScarlet\/holiday-cn\/master|cdn\.jsdelivr\.net\/gh\/NateScarlet\/holiday-cn@master)\/\d{4}\.json$/.test(source)
    || source === 'https://raw.githubusercontent.com/lanceliao/china-holiday-calender/master/holidayAPI.json'
}
// 提供当前年和下一年的默认节假日地址。
export function holidaySourceUrls() {
  const year = new Date().getFullYear()
  return [defaultSource(year), defaultSource(year + 1)]
}
const MAX_BYTES = 2 * 1024 * 1024
const MAX_HOLIDAYS = 500
const DATE = /^\d{4}-\d{2}-\d{2}$/

// 规范化来源地址，仅接受不含凭据、查询参数或片段的 HTTPS URL。
export function validateHolidaySourceUrl(value: string): string | null {
  try {
    const url = new URL(value.trim())
    if (url.protocol !== 'https:' || url.username || url.password || url.search || url.hash) return null
    return url.toString()
  } catch { return null }
}

// 提供首次使用的同步状态：启用默认来源，但尚无缓存或请求记录。
export function emptyHolidaySyncState(): HolidaySyncState {
  return { enabled: true, sourceUrl: defaultSource(), holidays: [], lastSuccess: null, lastError: null, lastCheckedAt: null }
}

// 从存储恢复节假日设置和有效缓存，将旧版默认来源更新为当年地址。
export function loadHolidaySyncState(storage: Storage | undefined = typeof localStorage === 'undefined' ? undefined : localStorage): HolidaySyncState {
  if (!storage) return emptyHolidaySyncState()
  try {
    const value = JSON.parse(storage.getItem(HOLIDAY_SYNC_STORAGE_KEY) ?? 'null')
    if (!value || typeof value !== 'object') return emptyHolidaySyncState()
    return {
      enabled: value.enabled === true,
      sourceUrl: typeof value.sourceUrl === 'string' && value.sourceUrl.trim() && !isDefaultSource(value.sourceUrl) ? value.sourceUrl : defaultSource(),
      holidays: Array.isArray(value.holidays) ? value.holidays.filter(isHoliday).slice(0, MAX_HOLIDAYS) : [],
      lastSuccess: typeof value.lastSuccess === 'string' ? value.lastSuccess : null,
      lastError: typeof value.lastError === 'string' ? value.lastError : null,
      lastCheckedAt: typeof value.lastCheckedAt === 'string' ? value.lastCheckedAt : null,
      checkedSourceUrl: typeof value.checkedSourceUrl === 'string' ? value.checkedSourceUrl : null,
    }
  } catch { return emptyHolidaySyncState() }
}

// 将当前设置和缓存写入指定存储；没有可用存储时不写入。
export function saveHolidaySyncState(state: HolidaySyncState, storage: Storage | undefined = typeof localStorage === 'undefined' ? undefined : localStorage): void {
  storage?.setItem(HOLIDAY_SYNC_STORAGE_KEY, JSON.stringify(state))
}

// 确认字符串既符合年月日格式，也确实是日历中的有效日期。
function validDate(value: string): boolean {
  if (!DATE.test(value)) return false
  const date = new Date(`${value}T00:00:00Z`)
  return Number.isFinite(date.getTime()) && date.toISOString().slice(0, 10) === value
}

// 检查缓存条目是否包含有效日期以及字符串类型的名称和来源。
function isHoliday(value: unknown): value is Holiday {
  if (!value || typeof value !== 'object' || !('date' in value) || !('name' in value) || !('source' in value)) return false
  return typeof value.date === 'string' && validDate(value.date) && typeof value.name === 'string' && typeof value.source === 'string'
}

// 统一不同 JSON 来源的字段，将休假日期区间展开为逐日记录，并排除补班。
function parseJson(value: unknown, source: string): Holiday[] {
  const rows = Array.isArray(value)
    ? value
    : value && typeof value === 'object' && 'days' in value && Array.isArray(value.days)
      ? value.days
    : value && typeof value === 'object' && 'holidays' in value && Array.isArray(value.holidays)
      ? value.holidays
      : value && typeof value === 'object' && 'dates' in value && Array.isArray(value.dates)
        ? value.dates
        : value && typeof value === 'object' && 'Years' in value && value.Years && typeof value.Years === 'object'
          ? Object.values(value.Years as Record<string, unknown>).flatMap(item => Array.isArray(item) ? item : [])
          : []
  return rows.slice(0, MAX_HOLIDAYS).flatMap(item => {
    if (!item || typeof item !== 'object') return []
    const row = item as Record<string, unknown>
    const date = typeof row.date === 'string' ? row.date.slice(0, 10) : typeof row.StartDate === 'string' ? row.StartDate.slice(0, 10) : ''
    const end = typeof row.EndDate === 'string' ? row.EndDate.slice(0, 10) : date
    const name = typeof row.name === 'string' ? row.name.trim() : typeof row.Name === 'string' ? row.Name.trim() : ''
    if (!validDate(date) || !validDate(end) || !name || row.isOffDay === false || String(row.type ?? '').toLowerCase().includes('workday')) return []
    const result: Holiday[] = []
    for (let cursor = new Date(`${date}T00:00:00Z`); cursor <= new Date(`${end}T00:00:00Z`) && result.length < MAX_HOLIDAYS; cursor = new Date(cursor.getTime() + 86400000)) {
      result.push({ date: cursor.toISOString().slice(0, 10), name: name.slice(0, 200), source })
    }
    return result
  })
}

// 展开 ICS 折行，读取每个日历事件的开始日期和标题。
function parseIcs(text: string, source: string): Holiday[] {
  const rows: Holiday[] = []
  const unfolded = text.replace(/\r?\n[ \t]/g, '').split(/\r?\n/)
  let date = '', name = ''
  // 在事件结束时收录有效条目并清空字段，避免带入下一事件。
  const flush = () => { if (validDate(date) && name && rows.length < MAX_HOLIDAYS) rows.push({ date, name: name.slice(0, 200), source }); date = ''; name = '' }
  for (const line of unfolded) {
    if (line === 'BEGIN:VEVENT') { date = ''; name = '' }
    else if (line === 'END:VEVENT') flush()
    else if (line.startsWith('DTSTART')) { const raw = line.split(':').slice(1).join(':').slice(0, 8); if (/^\d{8}$/.test(raw)) date = `${raw.slice(0, 4)}-${raw.slice(4, 6)}-${raw.slice(6, 8)}` }
    else if (line.startsWith('SUMMARY:')) name = line.slice(8).trim()
  }
  return rows
}

// 在大小限制内按内容类型或正文识别 JSON 与 ICS，无有效日期时返回错误。
export function parseHolidayPayload(text: string, source: string, contentType = ''): Holiday[] {
  if (text.length > MAX_BYTES) throw new Error(t('holidays.errors.too-large'))
  const likelyJson = contentType.includes('json') || /^[\s]*[\[{]/.test(text)
  const result = likelyJson ? parseJson(JSON.parse(text), source) : parseIcs(text, source)
  if (!result.length) throw new Error(t('holidays.errors.no-valid-dates'))
  return result
}

const SEVEN_DAYS_MS = 7 * 24 * 60 * 60 * 1000
type SyncOptions = { force?: boolean; isCurrent?: () => boolean }

// 获取并解析节假日正文；原生环境默认走本机接口，也支持传入取数函数。
async function readSource(source: string, fetcher?: typeof fetch): Promise<Holiday[]> {
  if (!fetcher && isTauri()) {
    const response = await invoke<{ body: string; contentType: string }>('fetch_holiday_source', { url: source })
    return parseHolidayPayload(response.body, source, response.contentType)
  }
  const response = await (fetcher ?? fetch)(source, { headers: { Accept: 'application/json, text/calendar' } })
  if (!response.ok) throw new Error(t('holidays.errors.http', { status: response.status }))
  return parseHolidayPayload(await response.text(), source, response.headers.get('content-type') ?? '')
}

// 发起手动节假日刷新，跳过自动缓存的时间限制。
export async function syncHolidayCache(state: HolidaySyncState, fetcher?: typeof fetch, storage?: Storage, options: SyncOptions = {}): Promise<HolidaySyncState> {
  return syncHolidaySources(state, fetcher, storage, { ...options, force: true })
}

// 刷新启用的来源，合并默认节日与法定假日；当前年份请求失败时保留旧缓存。
export async function syncHolidaySources(state: HolidaySyncState, fetcher?: typeof fetch, storage?: Storage, options: SyncOptions = {}): Promise<HolidaySyncState> {
  if (!state.enabled) return state
  const sourceUrl = isDefaultSource(state.sourceUrl) ? defaultSource() : state.sourceUrl
  // 默认缓存除了按年份区分，还标记版本，以便只有法定节假日的旧缓存立即刷新。
  const checkedSourceUrl = isDefaultSource(sourceUrl) ? `${sourceUrl}#common-festivals-v1` : sourceUrl
  const age = state.lastCheckedAt ? Date.now() - Date.parse(state.lastCheckedAt) : NaN
  if (!options.force && !state.lastError && state.checkedSourceUrl === checkedSourceUrl && age >= 0 && age < SEVEN_DAYS_MS) return state
  // 让调用方撤销尚未结束的刷新，撤销后不再尝试来源或写入缓存。
  const current = () => options.isCurrent?.() !== false
  const merged: Holiday[] = []
  let failure: string | null = null
  const defaults = isDefaultSource(sourceUrl)
  if (defaults) {
    try {
      const year = new Date().getFullYear()
      merged.push(...commonFestivals(year), ...commonFestivals(year + 1))
    } catch (error) {
      const next = { ...state, lastError: error instanceof Error ? error.message : String(error) }
      if (current()) saveHolidaySyncState(next, storage)
      return current() ? next : state
    }
  }
  const groups = defaults ? holidaySourceUrls().map(url => [url, url.replace('cdn.jsdelivr.net/gh/NateScarlet/holiday-cn@master', 'raw.githubusercontent.com/NateScarlet/holiday-cn/master')]) : [[sourceUrl]]
  for (const [index, candidates] of groups.entries()) {
    let errorMessage = ''
    let loaded = false
    for (const candidate of candidates) {
      if (!current()) return state
      try {
        const source = validateHolidaySourceUrl(candidate)
        if (!source) throw new Error(t('holidays.errors.invalid-url'))
        const rows = await readSource(source, fetcher)
        const expectedYear = defaults ? candidate.slice(-9, -5) : null
        const holidays = expectedYear ? rows.filter(row => row.date.startsWith(`${expectedYear}-`)) : rows
        if (!holidays.length) throw new Error(t('holidays.errors.no-year-dates'))
        merged.push(...holidays)
        loaded = true
        break
      } catch (error) {
        errorMessage = error instanceof Error ? error.message : String(error)
      }
    }
    // 下一年的官方放假安排可能尚未公布。
    if (!loaded && index === 0) { failure = errorMessage; break }
  }
  if (!current()) return state
  const now = new Date().toISOString()
  const holidays = [...new Map(merged.map(item => [`${item.date}:${item.name}`, item])).values()].slice(0, MAX_HOLIDAYS)
  const next: HolidaySyncState = failure || !holidays.length
    ? { ...state, sourceUrl, lastError: failure || t('holidays.errors.no-data'), lastCheckedAt: now, checkedSourceUrl }
    : { ...state, sourceUrl, holidays, lastSuccess: now, lastError: null, lastCheckedAt: now, checkedSourceUrl }
  saveHolidaySyncState(next, storage)
  return next
}
