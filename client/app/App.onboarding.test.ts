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
const mocks = vi.hoisted(() => ({
  state: undefined as WorkspaceTestState | undefined,
  refresh: vi.fn(), save: vi.fn(), resolve: vi.fn(), adopt: vi.fn(), native: false, load: vi.fn(), automation: vi.fn(),
}))
vi.mock('../shared/state/workspace', () => ({ useWorkspace: () => {
  if (!mocks.state) throw new Error('Workspace test state is not initialized')
  return mocks.state
} }))
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => mocks.native, invoke: vi.fn(() => { throw new Error('Unexpected native IPC') }) }))
vi.mock('../shared/native', async importOriginal => {
  const original = await importOriginal<typeof Native>()
  return { ...original, loadWorkspace: mocks.load }
})
vi.mock('../features/sync/xxt-native', () => ({ xxtAutomationStatus: mocks.automation }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('../features/sync/refresh', () => ({ refreshSources: vi.fn(async () => []) }))
vi.mock('@fullcalendar/vue3', () => ({ default: {
  props: ['options'],
  template: '<div data-calendar-stub><button v-for="event in options.events" :key="event.id" data-calendar-event @click="options.eventClick({event})"><slot name="eventContent" :event="event" timeText="incorrect fallback" /></button></div>',
  methods: { getApi() { return { unselect() {}, updateSize() {}, changeView() {}, today() {}, prev() {}, next() {} } } },
  mounted() {
    const component = this as unknown as { $el: HTMLElement; options: { events: unknown[]; eventDidMount: (info: unknown) => void } }
    component.$el.querySelectorAll('[data-calendar-event]').forEach((el,index) => component.options.eventDidMount({ el, event: component.options.events[index], timeText: 'incorrect fallback' }))
  },
} }))
vi.mock('../features/editor/EntityEditor.vue', () => ({ default: { template: '<div data-editor-stub />' } }))
vi.mock('../features/import/FileImportDialog.vue', () => ({ default: { template: '<div />' } }))
vi.mock('../features/sync/IntegrationSettings.vue', () => ({ default: { template: '<div />' } }))
vi.mock('../features/sync/HolidaySyncActions.vue', () => ({ default: { template: '<div />' } }))
vi.mock('../features/sync/XxtSourceActions.vue', () => ({ default: { template: '<div />' } }))
vi.mock('../features/settings/WorkspacePathSettings.vue', () => ({ default: { template: '<div />' } }))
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
function fixture(): Workspace {
  return { workspaceId: 'onboarding-test', workspaceRevision: 1, deviceId: 'test', entities: [], settings: { cloudEnabled: false, xxtEnabled: false } }
}
function deferred() {
  // The project's ES2022 library target does not include Promise.withResolvers.
  let resolve!: () => void
  const promise = new Promise<void>(done => { resolve = done })
  return { promise, resolve }
}
async function settle() {
  // Driver renders the popover synchronously but creates its overlay in RAF,
  // even with animate:false. Drain browser frames as well as Vue/microtasks.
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
function popover() { return document.querySelector<HTMLElement>('.driver-popover') }
function tourButton(text: string) {
  const button = Array.from(popover()?.querySelectorAll('button') ?? []).find(item => item.textContent?.trim() === text)
  expect(button, `Tour button ${text}`).toBeTruthy()
  return button as HTMLButtonElement
}
async function click(text: string) { tourButton(text).click(); await settle() }
function step(title: string, progress: string) {
  expect(popover()?.querySelector('.driver-popover-title')?.textContent).toContain(title)
  expect(popover()?.querySelector('.driver-popover-progress-text')?.textContent).toContain(progress)
  expect(document.querySelectorAll('.driver-overlay')).toHaveLength(1)
}
function page(label: string) {
  expect(host.querySelector('nav [aria-current="page"]')?.textContent).toContain(label)
}
async function navigate(label: string) {
  const button = Array.from(host.querySelectorAll<HTMLButtonElement>('nav button')).find(item => item.textContent?.includes(label))
  expect(button).toBeTruthy()
  button!.click(); await settle()
}
function unmount() { app?.unmount(); app = undefined; host?.remove() }
async function mount() {
  host = document.createElement('div'); document.body.append(host)
  app = createApp(Root); app.mount(host); await settle()
}
async function ready() { await mount(); step('欢迎使用学程', '1 / 7') }
async function finish() {
  for (let i = 0; i < 6; i++) await click('下一部分')
  step('按需要调整设置', '7 / 7')
  await click('开始使用')
}
function noTour() {
  expect(popover()).toBeNull()
  expect(document.querySelector('.driver-overlay')).toBeNull()
  expect(document.body.classList.contains('driver-active')).toBe(false)
}
beforeEach(() => {
  originalUrl = window.location.href
  mocks.native = false
  window.history.replaceState({}, '', '/')
  localStorage.clear()
  localStorage.setItem(HOLIDAY_SYNC_STORAGE_KEY, JSON.stringify({ enabled: false }))
  workspace.value = undefined; busy.value = false; error.value = ''
  animationFrames.clear(); nextFrameId = 0; frameTime = 0
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => {
    const id = ++nextFrameId
    animationFrames.set(id, callback)
    return id
  })
  vi.stubGlobal('cancelAnimationFrame', (id: number) => { animationFrames.delete(id) })
  mocks.state = { workspace, busy, error, rows: ref<Row[]>([]), conflicts: ref([]), refresh: mocks.refresh, save: mocks.save, resolve: mocks.resolve, adopt: mocks.adopt }
  mocks.refresh.mockImplementation(async () => {
    busy.value = true
    workspace.value ??= fixture()
    error.value = ''
    busy.value = false
  })
  vi.stubGlobal('matchMedia', vi.fn(() => ({ matches: false, media: '', onchange: null, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, dispatchEvent: () => false })))
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
  if (!originalScrollIntoView) Object.defineProperty(Element.prototype, 'scrollIntoView', { configurable: true, writable: true, value() {} })
  vi.spyOn(Element.prototype, 'scrollIntoView').mockImplementation(() => {})
  // jsdom has no layout: real page anchors get a visible box, without asserting positions.
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(() => ({ x: 20, y: 100, top: 100, left: 20, bottom: 180, right: 340, width: 320, height: 80, toJSON() {} }))
  vi.spyOn(Element.prototype, 'getClientRects').mockImplementation(function (this: Element) {
    const rects = this.isConnected ? [this.getBoundingClientRect()] : []
    return Object.assign(rects, { item: (index: number) => rects[index] ?? null })
  })
})
afterEach(async () => {
  try {
    unmount(); await settle()
    // Unmount must make Driver release its own DOM and body state.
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
  // The handler changes page synchronously, then awaits Vue's nextTick. Interrupt
  // in that same turn, before the pending DOM update/drive continuation can run.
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
  if (failure !== 'write') vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => { throw new Error('Storage blocked') })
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

it('keeps missing feature targets usable on a phone and permits returning or exiting', async () => {
  vi.stubGlobal('visualViewport', { width: 360, height: 640, offsetLeft: 0, offsetTop: 0 })
  host = document.createElement('div'); document.body.append(host)
  const preparePage = vi.fn(async () => {})
  const close = vi.fn()
  app = createApp(FirstRunGuide, { preparePage, schoolImportEnabled: true, onClose: close })
  app.mount(host); await settle()
  for (let i = 0; i < 4; i++) await click('下一部分')
  step('导入学习通作业与考试', '5 / 7')
  expect(popover()?.textContent).toContain('当前入口暂不可见')
  expect(popover()?.classList.contains('campus-onboarding-centered')).toBe(true)
  expect(popover()?.style.maxWidth).toBe('328px')
  expect(popover()?.style.maxHeight).toBe('608px')
  expect(popover()?.style.left).toBe('20px')
  expect(popover()?.style.top).toBe('280px')
  await click('下一部分'); step('导出与导入完整记录', '6 / 7')
  expect(popover()?.textContent).toContain('当前入口暂不可见')
  await click('上一步'); step('导入学习通作业与考试', '5 / 7')
  expect(popover()?.classList.contains('campus-onboarding-centered')).toBe(true)
  expect(popover()?.style.top).toBe('280px')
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
  mocks.refresh.mockImplementationOnce(async () => { error.value = "TypeError: Cannot read properties of undefined (reading 'invoke')"; busy.value = false })
  await mount(); noTour()
  expect(host.querySelector('[role="status"]')?.textContent).toContain('浏览器仅可预览界面')
  expect(host.textContent).not.toContain('TypeError')
  expect(host.textContent).not.toContain('无法打开本机数据库')
  expect(host.querySelector<HTMLButtonElement>('.mobile-create')?.disabled).toBe(true)
})
