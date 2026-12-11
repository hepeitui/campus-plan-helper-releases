// 管理节假日响应式缓存、启停与来源配置，并共享正在执行的刷新请求。
// 通过代次使旧请求失效，以引用计数维护共享生命周期，设置变化按原格式持久化。
import { readonly, ref, type DeepReadonly, type Ref } from 'vue'
import { emptyHolidaySyncState, loadHolidaySyncState, saveHolidaySyncState, syncHolidaySources, validateHolidaySourceUrl, type HolidaySyncState } from './holidays'

export interface HolidayController {
  state: DeepReadonly<Ref<HolidaySyncState>>
  syncing: DeepReadonly<Ref<boolean>>
  // 刷新当前节假日来源；传入 true 时跳过缓存时效检查。
  refresh(force?: boolean): Promise<HolidaySyncState>
  // 用外部状态替换当前设置和缓存。
  replace(next: HolidaySyncState): void
  // 控制是否同步节假日。
  setEnabled(enabled: boolean): void
  // 切换节假日数据地址，并放弃旧来源的缓存。
  setSourceUrl(sourceUrl: string): void
  // 清除本机缓存并关闭同步。
  reset(): void
  // 禁止当前在途请求写回过期结果。
  invalidate(): void
}
// 从传入状态或本机缓存创建控制器，公开只读的状态和同步进度。
export function createHolidayController(options: { state?: HolidaySyncState; storage?: Storage; fetcher?: typeof fetch } = {}): HolidayController {
  const state = ref(options.state ?? loadHolidaySyncState(options.storage))
  const syncing = ref(false)
  let generation = 0
  let pending: Promise<HolidaySyncState> | undefined
  // 增加请求代次并解除等待，使旧响应不能再修改状态。
  function invalidate() { generation++; pending = undefined; syncing.value = false }
  // 使在途请求失效，然后持久化并应用传入状态。
  function replace(next: HolidaySyncState) { invalidate(); state.value = next; saveHolidaySyncState(next, options.storage) }
  // 仅在已启用且地址有效时刷新，同一时段的调用共用正在执行的请求。
  function refresh(force = false): Promise<HolidaySyncState> {
    if (!state.value.enabled || !validateHolidaySourceUrl(state.value.sourceUrl)) return Promise.resolve(state.value)
    if (pending) return pending
    const request = generation
    syncing.value = true
    // 检查函数限定本代请求的写入权，响应也仅在代次未变化时更新界面状态。
    const job = syncHolidaySources(state.value, options.fetcher, options.storage, { force, isCurrent: () => generation === request }).then(next => {
      if (generation === request) state.value = next
      return state.value
    // 只清理这次请求自己的同步标记，不影响其他代次的请求。
    }).finally(() => { if (generation === request) { pending = undefined; syncing.value = false } })
    pending = job
    return job
  }
  // 保存启停偏好，启用时立即尝试按缓存规则刷新。
  function setEnabled(enabled: boolean) { replace({ ...state.value, enabled }); if (enabled) void refresh() }
  // 保存新地址、清空旧假日与同步时间，再尝试获取新来源。
  function setSourceUrl(sourceUrl: string) {
    replace({ ...state.value, sourceUrl, holidays: [], lastSuccess: null, lastError: null, lastCheckedAt: null, checkedSourceUrl: null })
    void refresh()
  }
  // 还原默认来源与空缓存，并把同步设为停用。
  function reset() { replace({ ...emptyHolidaySyncState(), enabled: false }) }
  return { state: readonly(state), syncing: readonly(syncing), refresh, replace, setEnabled, setSourceUrl, reset, invalidate }
}

let shared: HolidayController | undefined
let users = 0
// 按需创建并返回整个应用共用的节假日控制器。
export function holidayController() { return shared ??= createHolidayController() }
// 为一个使用者取得共享控制器，并用可选初始状态初始化或更新它。
export function acquireHolidayController(initial?: HolidaySyncState) {
  if (!users) { shared?.invalidate(); shared = createHolidayController({ state: initial }) }
  else if (initial) shared!.replace(initial)
  users++
  const controller = holidayController()
  // 释放此使用者的引用；最后一个使用者离开时让在途请求失效。
  return { controller, release() { if (--users === 0) controller.invalidate() } }
}
