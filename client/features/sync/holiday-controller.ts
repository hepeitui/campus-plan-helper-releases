// 管理节假日响应式缓存、启停与来源配置，并共享正在执行的刷新请求。
// 通过代次使旧请求失效，以引用计数维护共享生命周期，设置变化按原格式持久化。
import { readonly, ref, type DeepReadonly, type Ref } from 'vue'
import { emptyHolidaySyncState, loadHolidaySyncState, saveHolidaySyncState, syncHolidaySources, validateHolidaySourceUrl, type HolidaySyncState } from './holidays'

export interface HolidayController {
  state: DeepReadonly<Ref<HolidaySyncState>>
  syncing: DeepReadonly<Ref<boolean>>
  refresh(force?: boolean): Promise<HolidaySyncState>
  replace(next: HolidaySyncState): void
  setEnabled(enabled: boolean): void
  setSourceUrl(sourceUrl: string): void
  reset(): void
  invalidate(): void
}
export function createHolidayController(options: { state?: HolidaySyncState; storage?: Storage; fetcher?: typeof fetch } = {}): HolidayController {
  const state = ref(options.state ?? loadHolidaySyncState(options.storage))
  const syncing = ref(false)
  let generation = 0
  let pending: Promise<HolidaySyncState> | undefined
  function invalidate() { generation++; pending = undefined; syncing.value = false }
  function replace(next: HolidaySyncState) { invalidate(); state.value = next; saveHolidaySyncState(next, options.storage) }
  function refresh(force = false): Promise<HolidaySyncState> {
    if (!state.value.enabled || !validateHolidaySourceUrl(state.value.sourceUrl)) return Promise.resolve(state.value)
    if (pending) return pending
    const request = generation
    syncing.value = true
    const job = syncHolidaySources(state.value, options.fetcher, options.storage, { force, isCurrent: () => generation === request }).then(next => {
      if (generation === request) state.value = next
      return state.value
    }).finally(() => { if (generation === request) { pending = undefined; syncing.value = false } })
    pending = job
    return job
  }
  function setEnabled(enabled: boolean) { replace({ ...state.value, enabled }); if (enabled) void refresh() }
  function setSourceUrl(sourceUrl: string) {
    replace({ ...state.value, sourceUrl, holidays: [], lastSuccess: null, lastError: null, lastCheckedAt: null, checkedSourceUrl: null })
    void refresh()
  }
  function reset() { replace({ ...emptyHolidaySyncState(), enabled: false }) }
  return { state: readonly(state), syncing: readonly(syncing), refresh, replace, setEnabled, setSourceUrl, reset, invalidate }
}

let shared: HolidayController | undefined
let users = 0
export function holidayController() { return shared ??= createHolidayController() }
export function acquireHolidayController(initial?: HolidaySyncState) {
  if (!users) { shared?.invalidate(); shared = createHolidayController({ state: initial }) }
  else if (initial) shared!.replace(initial)
  users++
  const controller = holidayController()
  return { controller, release() { if (--users === 0) controller.invalidate() } }
}
