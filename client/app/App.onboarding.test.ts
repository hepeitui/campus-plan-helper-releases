// @vitest-environment jsdom
/*
 * 覆盖首次引导等待加载、跨页前进返回、退出记忆及从设置重播的用户流程。
 * 挂载真实应用与引导，隔离原生边界并断言不写业务数据；同时检查隐藏入口、
 * 手机布局、教务浮窗分流及前台恢复时不回退工作区修订。
 */
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App, type Ref } from 'vue'
import type { Workspace } from '../shared/domain/contracts'
import type * as Native from '../shared/native'
import type { Row } from '../shared/state/workspace'
import Root from './App.vue'
import FirstRunGuide from './FirstRunGuide.vue'
import { invoke } from '@tauri-apps/api/core'
import { HOLIDAY_SYNC_STORAGE_KEY } from '../features/sync/holidays'
import { buildImportPreview } from '../features/import/import-preview'
import type { Semester } from '../shared/domain/academic'
import { t } from '../i18n'

interface WorkspaceTestState {
  workspace: Ref<Workspace | undefined>
  busy: Ref<boolean>
  error: Ref<string>
  rows: Ref<Row[]>
  conflicts: Ref<Workspace['entities']>
  refresh: () => Promise<void>
  save: (...args: unknown[]) => unknown
  resolve: (...args: unknown[]) => unknown
  adopt: (...args: unknown[]) => unknown
}
// 在模块模拟初始化前创建共享的工作区、原生状态和调用记录。
const mocks = vi.hoisted(() => ({
  state: undefined as WorkspaceTestState | undefined,
  refresh: vi.fn(), save: vi.fn(), resolve: vi.fn(), adopt: vi.fn(), native: false, load: vi.fn(), automation: vi.fn(),
}))
// 替换工作区模块；useWorkspace 返回当前用例注入的响应式状态。
vi.mock('../shared/state/workspace', () => ({ useWorkspace: () => {
  if (!mocks.state) throw new Error('Workspace test state is not initialized')
  return mocks.state
} }))
// 替换 Tauri 边界：isTauri 读取测试开关，invoke 拒绝未预期的原生调用。
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => mocks.native, invoke: vi.fn(() => { throw new Error('Unexpected native IPC') }) }))
// 保留原生模块的其他导出，只让工作区读取使用用例配置的结果。
vi.mock('../shared/native', async importOriginal => {
  const original = await importOriginal<typeof Native>()
  return { ...original, loadWorkspace: mocks.load }
})
// 用可观察的替身读取学习通自动化状态，测试不依赖原生端。
vi.mock('../features/sync/xxt-native', () => ({ xxtAutomationStatus: mocks.automation }))
// 模拟订阅完成；返回的注销函数无需移除真实监听。
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
// 让同步模块的刷新返回空结果，不访问真实数据源。
vi.mock('../features/sync/refresh', () => ({ refreshSources: vi.fn(async () => []) }))
// 用渲染事件插槽的轻量日历替身验证显示，不依赖日历布局。
vi.mock('@fullcalendar/vue3', () => ({ default: {
  props: ['options'],
  template: '<div data-calendar-stub><button v-for="event in options.events" :key="event.id" data-calendar-event @click="options.eventClick({event})"><slot name="eventContent" :event="event" timeText="incorrect fallback" /></button></div>',
  // getApi 提供空实现：unselect 清选区、updateSize 刷布局、changeView 切视图，today、prev、next 分别回今天、上一期和下一期。
  methods: { getApi() { return { unselect() {}, updateSize() {}, changeView() {}, today() {}, prev() {}, next() {} } } },
  // 挂载后用每个事件的 DOM 元素触发日历配置里的 eventDidMount。
  mounted() {
    const component = this as unknown as { $el: HTMLElement; options: { events: unknown[]; eventDidMount: (info: unknown) => void } }
    component.$el.querySelectorAll('[data-calendar-event]').forEach((el,index) => component.options.eventDidMount({ el, event: component.options.events[index], timeText: 'incorrect fallback' }))
  },
} }))
// 用可定位的占位元素代替实体编辑器。
vi.mock('../features/editor/EntityEditor.vue', () => ({ default: { template: '<div data-editor-stub />' } }))
// 导入对话框只提供空结构，避免初始化文件导入流程。
vi.mock('../features/import/FileImportDialog.vue', () => ({ default: { template: '<div />' } }))
// 将连接设置换成空组件，测试聚焦于引导而不依赖平台连接。
vi.mock('../features/sync/IntegrationSettings.vue', () => ({ default: { template: '<div />' } }))
// 省略节日同步操作的内部界面，避免影响引导测试。
vi.mock('../features/sync/HolidaySyncActions.vue', () => ({ default: { template: '<div />' } }))
// 用空组件隔离学习通来源操作，保留引导相关的宿主结构。
vi.mock('../features/sync/XxtSourceActions.vue', () => ({ default: { template: '<div />' } }))
// 不挂载真实路径设置，以免引导测试触发目录相关逻辑。
vi.mock('../features/settings/WorkspacePathSettings.vue', () => ({ default: { template: '<div />' } }))
// 以空组件替代本机提醒设置，不在引导测试里初始化提醒。
vi.mock('../features/settings/LocalReminderSettings.vue', () => ({ default: { template: '<div />' } }))

const dismissedKey = 'campus-planner-onboarding-dismissed'
const displayKey = 'campus-planner-display'
const workspace = ref<Workspace>()
const busy = ref(false)
const error = ref('')
let app: App | undefined
let host: HTMLElement
let originalUrl: string
const animationFrames = new Map<number, FrameRequestCallback>()
let nextFrameId = 0
let frameTime = 0
const originalScrollIntoView = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollIntoView')
// 创建首次引导可读取的空工作区，不需要连接任何数据源。
function fixture(): Workspace {
  return { workspaceId: 'onboarding-test', workspaceRevision: 1, deviceId: 'test', entities: [], settings: { xxtEnabled: false } }
}
// 提供可由用例手动结束的 Promise，用于暂停并放行工作区加载。
function deferred() {
  // 项目的 ES2022 标准库不包含 Promise.withResolvers。
  let resolve!: () => void
  const promise = new Promise<void>(done => { resolve = done })
  return { promise, resolve }
}
// 等待引导弹层的微任务和动画帧完成，再检查界面。
async function settle() {
  // 即使设置了 animate:false，Driver 也只会同步渲染弹窗，遮罩要等到动画帧才创建。
  // 因此除了处理 Vue 更新和微任务，还要执行待处理的浏览器动画帧。
  for (let i = 0; i < 20; i++) {
    await Promise.resolve()
    await nextTick()
    const frameIds = [...animationFrames.keys()]
    frameTime += 16
    for (const id of frameIds) {
      const callback = animationFrames.get(id)
      animationFrames.delete(id)
      callback?.(frameTime)
    }
  }
}
// 查找 Driver 当前显示的引导弹窗。
function popover() { return document.querySelector<HTMLElement>('.driver-popover') }
// 在当前弹窗按完整文字定位按钮，并明确断言它存在。
function tourButton(text: string) {
  const button = Array.from(popover()?.querySelectorAll('button') ?? []).find(item => item.textContent?.trim() === text)
  expect(button, `Tour button ${text}`).toBeTruthy()
  return button as HTMLButtonElement
}
// 点击指定引导按钮，然后等页面切换和动画帧处理完毕。
async function click(text: string) { tourButton(text).click(); await settle() }
// 核对当前引导的标题、进度，以及遮罩只有一层。
function step(title: string, progress: string) {
  expect(popover()?.querySelector('.driver-popover-title')?.textContent).toContain(title)
  expect(popover()?.querySelector('.driver-popover-progress-text')?.textContent).toContain(progress)
  expect(document.querySelectorAll('.driver-overlay')).toHaveLength(1)
}
// 按侧栏当前项检查宿主实际切到了哪个页面。
function page(label: string) {
  expect(host.querySelector('nav [aria-current="page"]')?.textContent).toContain(label)
}
// 用真实侧栏按钮进入指定页面，并等界面更新。
async function navigate(label: string) {
  const button = Array.from(host.querySelectorAll<HTMLButtonElement>('nav button')).find(item => item.textContent?.includes(label))
  expect(button).toBeTruthy()
  button!.click(); await settle()
}
// 卸载应用并移除挂载节点，让下次可以重新启动。
function unmount() { app?.unmount(); app = undefined; host?.remove() }
// 将真实根组件挂到页面，并等初始渲染完成。
async function mount() {
  host = document.createElement('div'); document.body.append(host)
  app = createApp(Root); app.mount(host); await settle()
}
// 启动应用并确认自动引导已到达欢迎步骤。
async function ready() { await mount(); step('欢迎使用学程', '1 / 7') }
// 走完剩余引导步骤，并用最后的「开始使用」结束引导。
async function finish() {
  for (let i = 0; i < 6; i++) await click('下一部分')
  step('按需要调整设置', '7 / 7')
  await click('开始使用')
}
// 确认弹窗、遮罩和页面上的引导标记均已移除。
function noTour() {
  expect(popover()).toBeNull()
  expect(document.querySelector('.driver-overlay')).toBeNull()
  expect(document.body.classList.contains('driver-active')).toBe(false)
}
// 重置用例环境，安装可控的帧队列、工作区读取及浏览器 API 替身。
beforeEach(() => {
  originalUrl = window.location.href
  mocks.native = false
  window.history.replaceState({}, '', '/')
  localStorage.clear()
  localStorage.setItem(HOLIDAY_SYNC_STORAGE_KEY, JSON.stringify({ enabled: false }))
  workspace.value = undefined; busy.value = false; error.value = ''
  animationFrames.clear(); nextFrameId = 0; frameTime = 0
  // 将动画请求放入测试可推进的队列，并返回可用于取消的编号。
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
    const id = ++nextFrameId
    animationFrames.set(id, callback)
    return id
  })
  // 从待处理队列删除被取消的动画帧。
  vi.stubGlobal('cancelAnimationFrame', (id: number) => { animationFrames.delete(id) })
  mocks.state = { workspace, busy, error, rows: ref<Row[]>([]), conflicts: ref([]), refresh: mocks.refresh, save: mocks.save, resolve: mocks.resolve, adopt: mocks.adopt }
  // 默认读取补上一份测试工作区，不用覆盖用例预先设置的快照。
  mocks.refresh.mockImplementation(async () => {
    busy.value = true
    workspace.value ??= fixture()
    error.value = ''
    busy.value = false
  })
  // matchMedia 始终返回未匹配；监听方法不注册回调，dispatchEvent 返回 false。
  vi.stubGlobal('matchMedia', vi.fn(() => ({ matches: false, media: '', onchange: null, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, dispatchEvent: () => false })))
  // 模拟尺寸观察器；observe、unobserve 和 disconnect 分别接受订阅、移除和销毁调用，不产生布局通知。
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
  // 不支持滚动的测试环境先补一个可监听的 scrollIntoView。
  if (!originalScrollIntoView) Object.defineProperty(Element.prototype, 'scrollIntoView', { configurable: true, writable: true, value() {} })
  // 记下请求滚动的调用，但不实际滚动测试页面。
  vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {})
  // jsdom 不执行布局：为页面上的真实引导目标提供一个可见区域，但不检查位置。
  // 矩形固定为同一可见区域，toJSON 仅补齐测试替身的接口。
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(() => ({ x: 20, y: 100, top: 100, left: 20, bottom: 180, right: 340, width: 320, height: 80, toJSON() {} }))
  // 只有已挂到文档的元素才报告可见矩形。
  vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function (this: Element) {
    const rects = this.isConnected ? [this.getBoundingClientRect()] : []
    // item 按索引返回矩形，越界按 DOM 接口返回 null。
    return Object.assign(rects, { item: (index: number) => rects[index] ?? null })
  })
})
// 卸载并检查引导已清理，随后恢复测试替身、存储和原始地址。
afterEach(async () => {
  try {
    unmount(); await settle()
    // 卸载时必须让 Driver 清理自己创建的 DOM，并恢复对 body 的改动。
    noTour()
  } finally {
    document.body.innerHTML = ''
    document.body.classList.remove('driver-active', 'driver-fade', 'driver-simple')
    animationFrames.clear()
    vi.restoreAllMocks(); vi.unstubAllGlobals(); vi.resetAllMocks()
    if (!originalScrollIntoView) Reflect.deleteProperty(Element.prototype, 'scrollIntoView')
    localStorage.clear()
    localStorage.setItem(HOLIDAY_SYNC_STORAGE_KEY, JSON.stringify({ enabled: false }))
    window.history.replaceState({}, '', originalUrl)
  }
})

it('awaits workspace loading, walks real pages forwards and backwards, and completes without writing business data', async () => {
  const pending = deferred()
  const original = fixture()
  const snapshot = JSON.stringify(original)
  // 暂停首次加载，等用例放行后才发布工作区和非忙碌状态。
  mocks.refresh.mockImplementationOnce(async () => {
    busy.value = true; await pending.promise
    workspace.value = original; busy.value = false
  })
  await mount(); noTour()
  pending.resolve(); await settle()
  step('欢迎使用学程', '1 / 7'); page('日历')
  await click('下一部分'); step('导入你的课表', '2 / 7')
  expect(host.querySelector('[data-onboarding="import"]')).not.toBeNull()
  expect(document.querySelector('[data-onboarding="import"].driver-active-element')).not.toBeNull()
  expect(popover()?.querySelectorAll('ol li')).toHaveLength(4)
  await click('下一部分'); step('查看与安排时间', '3 / 7')
  expect(document.querySelector('[data-onboarding="calendar"].driver-active-element')).not.toBeNull()
  await click('下一部分'); step('从一件任务开始', '4 / 7'); page('任务')
  expect(host.querySelector('[data-onboarding="tasks"]')?.textContent).toContain('新建任务')
  expect(document.querySelector('[data-onboarding="tasks"].driver-active-element')).not.toBeNull()
  await click('上一步'); step('查看与安排时间', '3 / 7'); page('日历')
  expect(host.querySelector('[data-onboarding="calendar"]')).not.toBeNull()
  expect(host.querySelector('[data-onboarding="tasks"]')).toBeNull()
  await click('下一部分'); await click('下一部分')
  step('导入学习通作业与考试', '5 / 7'); page('设置')
  expect(popover()?.querySelectorAll('ol li')).toHaveLength(4)
  expect(popover()?.textContent).toContain(t('onboarding.steps.xxt.login'))
  expect(popover()?.textContent).toContain(t('onboarding.steps.xxt.privacy'))
  expect(invoke).not.toHaveBeenCalled()
  await click('下一部分'); step('导出与导入完整记录', '6 / 7'); page('设置')
  expect(popover()?.querySelectorAll('ol li')).toHaveLength(4)
  expect(popover()?.textContent).toContain('设置的「导出与导入」')
  expect(popover()?.textContent).toContain('导入会覆盖当前工作区，不与旧记录合并')
  expect(popover()?.textContent).toContain('不加密')
  expect(popover()?.textContent).toContain('请勿公开分享')
  await click('下一部分'); step('按需要调整设置', '7 / 7')
  expect(host.querySelector('[data-onboarding="settings"]')).not.toBeNull()
  await click('开始使用'); noTour(); page('日历')
  expect(localStorage.getItem(dismissedKey)).toBe('1')
  expect(JSON.stringify(workspace.value)).toBe(snapshot)
  expect(mocks.save).not.toHaveBeenCalled(); expect(mocks.resolve).not.toHaveBeenCalled(); expect(mocks.adopt).not.toHaveBeenCalled()
  expect(invoke).not.toHaveBeenCalled()
})

it('remembers a mid-tour text exit and replays from real settings without clearing the old mark', async () => {
  await ready(); await click('下一部分'); await click('退出引导')
  noTour(); expect(localStorage.getItem(dismissedKey)).toBe('1')
  unmount(); await mount(); noTour()
  await navigate('设置')
  const replay = host.querySelector<HTMLButtonElement>('[data-onboarding-replay]')
  expect(replay?.textContent).toContain('重新查看新手引导')
  replay!.focus(); replay!.click(); await settle()
  step('欢迎使用学程', '1 / 7'); page('日历')
  expect(localStorage.getItem(dismissedKey)).toBe('1')
  await click('退出引导'); page('设置'); noTour()
  expect(document.activeElement).toBe(host.querySelector('[data-onboarding-replay]'))
})

it.each(['close', 'Escape'])('ignores overlay clicks and remembers %s dismissal', async method => {
  await ready()
  document.querySelector('.driver-overlay')!.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  await settle(); step('欢迎使用学程', '1 / 7')
  if (method === 'close') (popover()!.querySelector('.driver-popover-close-btn') as HTMLButtonElement).click()
  else document.dispatchEvent(new KeyboardEvent('keyup', { key: 'Escape', code: 'Escape', keyCode: 27, bubbles: true }))
  await settle(); noTour()
  expect(localStorage.getItem(dismissedKey)).toBe('1')
  unmount(); await mount(); noTour()
})

it('does not guide a failed load, starts after retry, and does not reopen on background refresh', async () => {
  mocks.native = true
  // 首次重读只报告失败，不发布快照，让用例走真实重试入口。
  mocks.refresh.mockImplementationOnce(async () => { error.value = 'Unable to load'; busy.value = false })
  await mount(); noTour()
  const retry = Array.from(host.querySelectorAll<HTMLButtonElement>('button')).find(button => button.textContent === '重新读取')
  expect(retry).toBeTruthy(); retry!.click(); await settle()
  step('欢迎使用学程', '1 / 7')
  await mocks.refresh(); await settle(); step('欢迎使用学程', '1 / 7')
  await click('退出引导'); await mocks.refresh(); await settle(); noTour()
})

it('explains a hidden import entry, preserves its preference, and still completes all seven parts', async () => {
  localStorage.setItem(displayKey, JSON.stringify({ schoolImport: false }))
  await ready(); await click('下一部分')
  step('导入你的课表', '2 / 7')
  expect(popover()?.textContent).toContain(t('onboarding.hidden-import'))
  expect(host.querySelector('[data-onboarding="import"]')).toBeNull()
  expect(document.querySelector('[data-onboarding="import"].driver-active-element')).toBeNull()
  for (let i = 0; i < 5; i++) await click('下一部分')
  step('按需要调整设置', '7 / 7')
  const label = Array.from(host.querySelectorAll('label')).find(item => item.textContent?.includes('学校文件导入'))
  expect((label?.querySelector('input') as HTMLInputElement).checked).toBe(false)
  await click('开始使用'); noTour()
  expect(localStorage.getItem(displayKey)).toBe('{"schoolImport":false}')
})

it.each(['workspace switch', 'unmount'])('does not revive or persist a tour when %s interrupts a pending page preparation', async interruption => {
  await ready(); await click('下一部分'); await click('下一部分')
  // 处理函数同步切换页面，再等待 Vue 的 nextTick。要在同一轮中断，
  // 此时待处理的 DOM 更新和引导的后续步骤都还未执行。
  tourButton('下一部分').click()
  if (interruption === 'workspace switch') workspace.value = { ...fixture(), workspaceId: 'another-workspace' }
  else unmount()
  await settle(); noTour()
  expect(localStorage.getItem(dismissedKey)).toBeNull()
  unmount(); workspace.value = undefined
  await mount(); step('欢迎使用学程', '1 / 7')
})

it('renders only import operations in the small school-import controls window', async () => {
  window.history.replaceState({}, '', '/?school-import-controls')
  vi.stubGlobal('innerWidth',360)
  vi.stubGlobal('innerHeight',220)
  await mount(); noTour()
  expect(host.querySelector('[aria-label="课表导入操作"]')).not.toBeNull()
  expect(host.textContent).toContain('手动读取当前页')
  expect(host.textContent).toContain('关闭导入窗口')
  expect(mocks.refresh).not.toHaveBeenCalled()
  for(const selector of ['.app-shell','nav','.canvas','[data-calendar-stub]','[data-onboarding="calendar"]','[data-onboarding="tasks"]','.calendar-tools','.calendar-bottom']) expect(host.querySelector(selector),selector).toBeNull()
  await mocks.refresh(); await settle(); noTour()
  expect(host.querySelector('.app-shell')).toBeNull()
  expect(host.querySelector('[data-calendar-stub]')).toBeNull()
  expect(localStorage.getItem(dismissedKey)).toBeNull()
})

it.each(['read', 'write', 'both'])('keeps progression and session dismissal working when storage fails on %s', async failure => {
  // 读失败场景模拟访问本地存储被浏览器拒绝。
  if (failure !== 'write') vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => { throw new Error('Storage blocked') })
  // 写失败场景模拟无法持久化退出标记。
  if (failure !== 'read') vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('Storage blocked') })
  await ready(); await click('下一部分'); step('导入你的课表', '2 / 7')
  await click('退出引导'); noTour()
  await mocks.refresh(); await settle(); noTour()
  await navigate('设置')
  host.querySelector<HTMLButtonElement>('[data-onboarding-replay]')!.click(); await settle()
  step('欢迎使用学程', '1 / 7')
  await finish(); noTour(); page('日历')
})
it('reveals nested feature disclosures without clicking controls or writing native data', async () => {
  host = document.createElement('div')
  host.innerHTML = '<details data-outer><summary>连接与传输</summary><details data-inner><summary>学习通</summary><section data-onboarding="xxt"><button>登录连接</button></section></details><section data-onboarding="file-transfer"><button>导出记录包</button></section></details>'
  document.body.append(host)
  const action = vi.fn()
  host.querySelectorAll('button').forEach(button => button.addEventListener('click', action))
  // 记录引导请求了哪一页，保留已经手动挂好的折叠区。
  const preparePage = vi.fn(async () => {})
  const close = vi.fn()
  const root = document.createElement('div'); host.append(root)
  app = createApp(FirstRunGuide, { preparePage, schoolImportEnabled: true, onClose: close })
  app.mount(root); await settle()
  for (let i = 0; i < 4; i++) await click('下一部分')
  step('导入学习通作业与考试', '5 / 7')
  expect(preparePage).toHaveBeenLastCalledWith('settings')
  expect(host.querySelector<HTMLDetailsElement>('[data-outer]')?.open).toBe(true)
  expect(host.querySelector<HTMLDetailsElement>('[data-inner]')?.open).toBe(true)
  expect(document.querySelector('[data-onboarding="xxt"].driver-active-element')).not.toBeNull()
  await click('下一部分')
  step('导出与导入完整记录', '6 / 7')
  expect(document.querySelector('[data-onboarding="file-transfer"].driver-active-element')).not.toBeNull()
  await click('上一步')
  expect(document.querySelector('[data-onboarding="xxt"].driver-active-element')).not.toBeNull()
  await click('下一部分'); await click('下一部分'); await click('开始使用')
  expect(close).toHaveBeenCalledExactlyOnceWith('completed')
  expect(action).not.toHaveBeenCalled()
  expect(invoke).not.toHaveBeenCalled()
  expect(mocks.save).not.toHaveBeenCalled()
  expect(mocks.adopt).not.toHaveBeenCalled()
  noTour()
})

it('docks the phone guide away from its target and keeps missing steps navigable', async () => {
  vi.stubGlobal('visualViewport', Object.assign(new EventTarget(), { width: 360, height: 640, offsetLeft: 0, offsetTop: 0 }))
  host = document.createElement('div'); document.body.append(host)
  const calendar = document.createElement('div')
  calendar.dataset.onboarding = 'calendar'
  host.append(calendar)
  vi.spyOn(calendar, 'getBoundingClientRect').mockReturnValue(new DOMRect(20, 470, 320, 80))
  const root = document.createElement('div'); host.append(root)
  const preparePage = vi.fn(async () => {})
  const close = vi.fn()
  app = createApp(FirstRunGuide, { preparePage, schoolImportEnabled: true, onClose: close })
  app.mount(root); await settle()
  expect(popover()?.style.top).toBe('auto')
  await click('下一部分')
  await click('下一部分'); step('查看与安排时间', '3 / 7')
  expect(popover()?.style.bottom).toBe('auto')
  expect(popover()?.style.top).not.toMatch(/^(auto)?$/)
  await click('下一部分'); await click('下一部分')
  step('导入学习通作业与考试', '5 / 7')
  expect(popover()?.textContent).toContain('当前入口暂不可见')
  expect(popover()?.style.top).toBe('auto')
  expect(popover()?.style.bottom).not.toMatch(/^(auto)?$/)
  const description = document.getElementById(popover()!.getAttribute('aria-describedby')!)
  expect(description?.tabIndex).toBe(0)
  await click('下一部分'); step('导出与导入完整记录', '6 / 7')
  expect(popover()?.textContent).toContain('当前入口暂不可见')
  await click('上一步'); step('导入学习通作业与考试', '5 / 7')
  expect(popover()?.style.top).toBe('auto')
  await click('退出引导'); noTour()
  expect(close).toHaveBeenCalledExactlyOnceWith('dismissed')
  expect(invoke).not.toHaveBeenCalled()
})

it('reloads authoritative workspace and automation state on native foreground return without rolling revision back', async () => {
  mocks.native = true
  localStorage.setItem(dismissedKey, '1')
  mocks.automation.mockResolvedValue({})
  await mount()
  workspace.value = { ...fixture(), workspaceRevision: 3 }
  mocks.load.mockResolvedValue({ ...fixture(), workspaceRevision: 2 })
  window.dispatchEvent(new Event('focus'))
  await settle()
  expect(mocks.load).toHaveBeenCalledWith('onboarding-test')
  expect(mocks.adopt).not.toHaveBeenCalled()
  expect(mocks.automation).toHaveBeenCalled()
  const updated = { ...fixture(), workspaceRevision: 4 }
  mocks.load.mockResolvedValue(updated)
  window.dispatchEvent(new Event('focus'))
  await settle()
  expect(mocks.adopt).toHaveBeenCalledWith(updated)
})

it.each([false,true])('renders imported original details through workspace occurrence projection without duplicate metadata (included: %s)', async included => {
  localStorage.setItem(dismissedKey, 'true')
  const state = fixture()
  const semester: Semester = { id: 'semester', name: '秋季', timezone: 'Asia/Shanghai', week1Monday: '2026-09-07', weekCount: 20, sections: [{ section: 1, start: '08:30', end: '10:05' }] }
  const original = included ? '张三 李四\n王老师\n主校区教学楼 B-302（实验分组）' : '张三 李四\n主校区教学楼 A-201（实验分组）'
  const preview = await buildImportPreview({
    headers: ['课程名称','星期','开始节次','结束节次','周次','教师','地点'],
    rows: [['高等数学','1','1','1','1','王老师','B-302']],
    errors: [], rowMetadata: [{ details: original }],
  }, { title: 0, weekday: 1, startSection: 2, endSection: 3, weeks: 4, teacher: 5, location: 6 }, semester, state, { sourceKey: '课程内容消费测试' })
  expect(preview.errors).toEqual([])
  const imported = preview.rows[0]!
  expect(imported.payload.importDetails).toBe(original)
  const coursePayload = { ...imported.payload, notes: '我自己的笔记' }
  state.entities = [
    { id: semester.id, kind: 'semester', revision: 1, versions: [{ versionId: 'semester-v1', clock: { test: 1 }, deleted: false, payload: { ...semester } }] },
    { id: imported.entityId, kind: 'course', revision: 1, versions: [{ versionId: 'course-v1', clock: { test: 1 }, deleted: false, payload: coursePayload }] },
  ]
  workspace.value = state
  mocks.state!.rows.value = state.entities.map(entity => ({ entity, payload: entity.versions[0]!.payload! }))
  await mount()
  const event = host.querySelector<HTMLElement>('[data-calendar-event]')!
  expect(event.querySelector('.calendar-event-title')?.textContent).toBe('高等数学')
  expect(event.querySelector('.calendar-event-time')?.textContent).toBe('08:30–10:05')
  expect(event.querySelector('.calendar-event-meta')?.textContent).toContain(original)
  expect(event.textContent).toContain('王老师')
  expect(event.textContent).toContain('B-302')
  expect(event.querySelector('.calendar-event-meta')?.textContent?.match(/王老师/g)).toHaveLength(1)
  expect(event.querySelector('.calendar-event-meta')?.textContent?.match(/B-302/g)).toHaveLength(1)
  expect(event.textContent).not.toContain('第 1')
  expect(event.title).toContain(original)
  expect(event.title).toContain('08:30–10:05')
  event.click(); await settle()
  const detail = host.querySelector('[data-calendar-detail]')!
  expect(detail.textContent).toContain(original)
  expect(detail.textContent).toContain('我自己的笔记')
})

it('explains browser-only preview without presenting unavailable native IPC as database damage', async () => {
  // 模拟浏览器缺少原生 IPC 时的读取错误，供用例检查预览提示。
  mocks.refresh.mockImplementationOnce(async () => { error.value = "TypeError: Cannot read properties of undefined (reading 'invoke')"; busy.value = false })
  await mount(); noTour()
  expect(host.querySelector('[role="status"]')?.textContent).toContain('浏览器仅可预览界面')
  expect(host.textContent).not.toContain('TypeError')
  expect(host.textContent).not.toContain('无法打开本机数据库')
  expect(host.querySelector('.mobile-create')).toBeNull()
})
