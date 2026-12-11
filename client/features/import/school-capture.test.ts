// @vitest-environment jsdom
// 联合主导入窗口与浮窗验证当前页优先、必要时等待导航后再读取的流程。
// 覆盖捕获失败、跨窗口候选和预览保存，确保失败不误报成功或过早关闭教务窗口。
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App } from 'vue'
import { webcrypto } from 'node:crypto'
import FileImportDialog from './FileImportDialog.vue'
import SchoolImportControls from './SchoolImportControls.vue'
import type { SchoolCapture } from './school-native'
import type { Workspace } from '../../shared/domain/contracts'
import { adapterSourceKey } from './adapter-catalog'

// 提前准备教务命令、事件和工作区替身，使主窗口和浮窗共享测试状态。
const mocks = vi.hoisted(() => ({
  capture: vi.fn(), navigate: vi.fn(), open: vi.fn(), emit: vi.fn(),
  receive: undefined as ((event: { payload: SchoolCapture }) => void) | undefined,
  workspace: undefined as Workspace | undefined,
  preview: vi.fn(), apply: vi.fn(), close: vi.fn(), dialogClosed: vi.fn(), adopt: vi.fn(),
}))
// 拦截预览与应用命令，观察课程草稿是否经过确认后才保存。
vi.mock('../../shared/native', () => ({ previewImport: mocks.preview, applyImport: mocks.apply }))
// 由用例控制当前页捕获、课表导航和教务窗口打开或关闭的结果。
vi.mock('./school-native', () => ({
  captureSchool: mocks.capture, navigateSchoolImport: mocks.navigate, openSchoolImport: mocks.open,
  closeSchoolImport: mocks.close, resolveSchoolAdapterInteraction:vi.fn(),
}))
// 用测试状态替换工作区模块，让真实组件保留响应式更新流程。
vi.mock('../../shared/state/workspace', () => ({
  // 为组件提供由用例当前设置初始化的响应式工作区。
  useWorkspace: () => {
    const workspace = ref(mocks.workspace)
    // 采纳操作同时记录收到的工作区并更新组件读取的状态。
    return { workspace, adopt: (updated: Workspace) => { mocks.adopt(updated); workspace.value = updated } }
  }, describeError: String,
}))
// 将对话框指令替换为空实现，只观察导入流程。
vi.mock('../../shared/directives/dialog', () => ({ vDialog: {} }))
// 提供带模拟关闭方法的当前窗口，不操作实际窗口。
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ close: vi.fn() }) }))
// 模拟原生事件模块，使两个组件能在同一测试中交换捕获候选。
vi.mock('@tauri-apps/api/event', () => ({
  // 注册时保存课表捕获监听，其他事件无需转发；注销函数不操作外部资源。
  listen: vi.fn(async (name, receive) => { if(name==='school-capture-ready')mocks.receive = receive; return () => {} }),
  // 将浮窗发出的事件和载荷原样交给可记录的测试替身。
  emit: (...args: unknown[]) => mocks.emit(...args),
}))
Object.defineProperty(globalThis, 'crypto', { value: webcrypto, configurable: true })
const apps: App[] = []
let dialog: HTMLDivElement
let floating: HTMLDivElement
const payload: SchoolCapture = {
  status: 'manual_mapping_required', origin: 'https://xjw1.ncst.edu.cn',
  tables: [[['课程', '教师'], ...Array.from({ length: 12 }, (_, i) => [`课程${i}`, '教师'])]],
}
// 等待主窗口、浮窗的 Promise 回调与 Vue 更新逐步完成。
async function settle() { for (let i = 0; i < 12; i++) { await Promise.resolve(); await nextTick() } }
// 挂载主导入窗口和教务浮窗，并通过通用入口打开教务会话。
async function mount() {
  dialog = document.createElement('div'); floating = document.createElement('div')
  document.body.append(dialog, floating)
  for (const [component, host] of [[FileImportDialog, dialog], [SchoolImportControls, floating]] as const) {
    const app = createApp(component, { onClose: mocks.dialogClosed }); apps.push(app); app.mount(host)
  }
  await settle()
  ;(dialog.querySelector('input[value=generic]') as HTMLInputElement).click();await settle()
  const url=dialog.querySelector<HTMLInputElement>('input[type="url"]')!
  url.value='https://xjw1.ncst.edu.cn';url.dispatchEvent(new Event('input'));await settle()
  ;(dialog.querySelector('.import-actions button') as HTMLButtonElement).click();await settle()
}
// 恢复每例的课表候选、窗口操作和预览默认结果。
beforeEach(() => {
  vi.clearAllMocks(); mocks.receive = undefined
  mocks.workspace = undefined
  mocks.capture.mockResolvedValue(payload); mocks.navigate.mockResolvedValue(undefined)
  mocks.preview.mockResolvedValue({ previewId: 'preview-test', added: 2, updated: 0, deleted: 0 })
  mocks.close.mockResolvedValue(undefined)
  // 模拟跨窗口投递，将浮窗发出的候选交给主窗口监听器。
  mocks.emit.mockImplementation(async (_name, value) => mocks.receive?.({ payload: value }))
})
// 每例结束后卸载主窗口与浮窗并清空页面。
afterEach(() => { apps.splice(0).forEach(app => app.unmount()); document.body.replaceChildren() })

describe('school capture consumer orchestration', () => {
  it.each(['floating', 'main'])('%s reads the displayed 13-row timetable without navigation and shows preview', async entry => {
    await mount()
    ;(entry==='floating'?floating:dialog).querySelectorAll<HTMLButtonElement>('button')[entry==='floating'?0:2]!.click()
    await settle()
    expect(mocks.capture).toHaveBeenCalledTimes(1)
    expect(mocks.navigate).not.toHaveBeenCalled()
    expect(dialog.querySelector('form')).not.toBeNull()
    const advanced=Array.from(dialog.querySelectorAll('details')).find(details=>details.querySelector('summary')?.textContent==='高级识别 / 纠错')!
    expect(advanced.open).toBe(false)
    expect(advanced.querySelector('select')).toBeNull()
    advanced.querySelector('summary')!.click()
    await vi.waitFor(()=>expect(advanced.querySelector('select option[value="0"]')).not.toBeNull())
    expect(advanced.open).toBe(true)
    expect(advanced.querySelector('label')?.textContent).toContain('网页内部表格')
    expect(advanced.querySelector<HTMLSelectElement>('select')?.value).toBe('-1')
    expect(advanced.querySelector('option[value="0"]')?.textContent).not.toContain('13 行')
    expect(mocks.preview).not.toHaveBeenCalled()
  })

  it.each(['floating', 'main'])('%s does not capture again before navigation readiness resolves', async entry => {
    await mount()
    mocks.capture.mockRejectedValueOnce('SCHOOL_TABLE_NOT_FOUND')
    let ready!: () => void
    // 目标版本 ES2022 不支持 Promise.withResolvers。
    mocks.navigate.mockReturnValueOnce(new Promise<void>(resolve => { ready = resolve }))
    ;(entry==='floating'?floating:dialog).querySelectorAll<HTMLButtonElement>('button')[entry==='floating'?0:2]!.click()
    await settle()
    expect(mocks.navigate).toHaveBeenCalledTimes(1)
    expect(mocks.capture).toHaveBeenCalledTimes(1)
    expect(dialog.querySelector('form')).toBeNull()
    ready(); await settle()
    expect(mocks.capture).toHaveBeenCalledTimes(2)
    expect(dialog.querySelector('form')).not.toBeNull()
  })

  it.each(['floating', 'main'])('%s preserves navigation readiness failures without another capture', async entry => {
    await mount()
    mocks.capture.mockRejectedValueOnce('SCHOOL_TABLE_NOT_FOUND')
    mocks.navigate.mockRejectedValueOnce('SCHOOL_NAVIGATION_TIMEOUT')
    ;(entry==='floating'?floating:dialog).querySelectorAll<HTMLButtonElement>('button')[entry==='floating'?0:2]!.click()
    await settle()
    expect(mocks.capture).toHaveBeenCalledTimes(1)
    expect(mocks.emit).not.toHaveBeenCalled()
    expect((entry === 'floating' ? floating : dialog).querySelector('[role="alert"]')?.textContent).toContain('SCHOOL_NAVIGATION_TIMEOUT')
    expect(dialog.querySelector('form')).toBeNull()
  })

  it.each(['SCHOOL_LOGIN_PAGE', 'SCHOOL_CAPTURE_TOO_LARGE', 'SCHOOL_CAPTURE_TIMEOUT'])('fails closed for %s without navigation or preview', async error => {
    await mount(); mocks.capture.mockRejectedValueOnce(error)
    floating.querySelector<HTMLButtonElement>('button')!.click();await settle()
    expect(mocks.navigate).not.toHaveBeenCalled()
    expect(mocks.emit).not.toHaveBeenCalled()
    expect(floating.querySelector('[role="alert"]')?.textContent).toContain(error)
  })

  it('automatically selects recognized course rows and requires review before saving', async () => {
    mocks.workspace = { workspaceId: '8d477aad-54c9-41d4-9709-30274853b469', workspaceRevision: 0, deviceId: 'test', entities: [], settings: { xxtEnabled: false } }
    const course = '数据库原理与应用C_03\n曹如梅*\n1-4,6-16周\n1-2节\n曹妃甸校区HE座 HE-401'
    mocks.capture.mockResolvedValue({
      ...payload, tables: [
        [['学生', '学号'], ['示例', '000000']],
        [['本学期课程表'], ['时间', '时间', '星期一', '星期二'], ['上午', '第1节(08:30-09:15)', course, ''], ['上午', '第2节(09:20-10:05)', course, '']],
      ],
    })
    await mount()
    dialog.querySelectorAll<HTMLButtonElement>('button')[2]!.click();await settle()
    const date = dialog.querySelector<HTMLInputElement>('input[type="date"]')!
    date.value = '2026-09-07'; date.dispatchEvent(new Event('input')); await settle()
    ;(dialog.querySelector('form footer button') as HTMLButtonElement).click()
    await vi.waitFor(() => expect(mocks.preview).toHaveBeenCalledOnce()); await settle()
    expect(dialog.textContent).toContain('数据库原理与应用C_03')
    expect(dialog.textContent).toContain('1 新增')
    expect(dialog.textContent).toContain('曹妃甸校区HE座 HE-401')
    expect(dialog.textContent).toContain('08:30–10:05')
    const advanced=Array.from(dialog.querySelectorAll('details')).find(details=>details.querySelector('summary')?.textContent==='高级识别 / 纠错')!
    expect(advanced.open).toBe(false)
    expect(advanced.querySelector('select')).toBeNull()
    expect(dialog.querySelectorAll('input[type=time]')).toHaveLength(0)
    expect(dialog.querySelector('.import-rows')?.textContent).not.toMatch(/第\s*\d+\s*行|未填写/)
    const save=dialog.querySelector<HTMLButtonElement>('button.primary')!
    expect(save.disabled).toBe(true)
    ;(Array.from(dialog.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')).at(-1)!).click();await settle()
    expect(save.disabled).toBe(false)
    expect(mocks.apply).not.toHaveBeenCalled()
    expect(mocks.workspace.entities).toEqual([])
  })
  it.each(['saved', 'failed', 'stale', 'close failed'] as const)('only closes after a confirmed save: %s', async outcome => {
    mocks.workspace = { workspaceId: '8d477aad-54c9-41d4-9709-30274853b469', workspaceRevision: 0, deviceId: 'test', entities: [], settings: { xxtEnabled: false } }
    const updated: Workspace = { ...mocks.workspace, workspaceRevision: 1 }
    mocks.capture.mockResolvedValue({ ...payload, tables: [
      [['时间', '星期一', '星期二'], ['第1节(08:30-09:15)', '数学\n1-16周\n1节', '']],
    ] })
    let resolveSave!: (workspace: Workspace) => void
    let rejectSave!: (error: Error) => void
    // 目标版本 ES2022 不支持 Promise.withResolvers。
    mocks.apply.mockReturnValueOnce(new Promise<Workspace>((resolve, reject) => { resolveSave = resolve; rejectSave = reject }))
    if (outcome === 'close failed') mocks.close.mockRejectedValueOnce(new Error('WINDOW_CLOSE_FAILED'))
    await mount()
    dialog.querySelectorAll<HTMLButtonElement>('button')[2]!.click(); await settle()
    const date = dialog.querySelector<HTMLInputElement>('input[type=date]')!
    date.value = '2026-09-07'; date.dispatchEvent(new Event('input')); await settle()
    ;(dialog.querySelector('form footer button') as HTMLButtonElement).click()
    await vi.waitFor(() => expect(mocks.preview).toHaveBeenCalledOnce()); await settle()
    expect(dialog.querySelector('.import-preview-row')?.textContent).toContain('08:30–09:15')
    Array.from(dialog.querySelectorAll<HTMLInputElement>('input[type=checkbox]')).at(-1)!.click(); await settle()
    dialog.querySelector<HTMLButtonElement>('button.primary')!.click(); await settle()
    expect(mocks.apply).toHaveBeenCalledWith('preview-test')
    expect(mocks.close).not.toHaveBeenCalled()
    expect(mocks.dialogClosed).not.toHaveBeenCalled()
    expect(mocks.adopt).not.toHaveBeenCalled()
    if (outcome === 'stale') mocks.receive?.({ payload })
    if (outcome === 'failed') rejectSave(new Error('TRANSACTION_FAILED'))
    else resolveSave(updated)
    await settle()
    if (outcome === 'stale') {
      expect(mocks.close).not.toHaveBeenCalled()
      expect(mocks.dialogClosed).not.toHaveBeenCalled()
      expect(mocks.adopt).not.toHaveBeenCalled()
    } else if (outcome === 'failed') {
      expect(mocks.close).not.toHaveBeenCalled()
      expect(mocks.dialogClosed).not.toHaveBeenCalled()
      expect(mocks.adopt).not.toHaveBeenCalled()
      expect(dialog.querySelector('[role=alert]')?.textContent).toContain('TRANSACTION_FAILED')
      expect(dialog.querySelector('.import-preview-row')?.textContent).toContain('08:30–09:15')
    } else {
      expect(mocks.adopt).toHaveBeenCalledWith(updated)
      expect(mocks.close).toHaveBeenCalledOnce()
      expect(mocks.dialogClosed).toHaveBeenCalledOnce()
      expect(dialog.querySelector('[role=alert]')).toBeNull()
    }
  })
  it('shows actionable Chinese diagnostics instead of raw field names for unsupported captures', async () => {
    mocks.workspace = { workspaceId: '8d477aad-54c9-41d4-9709-30274853b469', workspaceRevision: 0, deviceId: 'test', entities: [], settings: { xxtEnabled: false } }
    await mount()
    dialog.querySelectorAll<HTMLButtonElement>('button')[2]!.click();await settle()
    const date = dialog.querySelector<HTMLInputElement>('input[type="date"]')!
    date.value = '2026-09-07'; date.dispatchEvent(new Event('input')); await settle()
    ;(dialog.querySelector('form footer button') as HTMLButtonElement).click();await settle()
    const alerts = Array.from(dialog.querySelectorAll('[role="alert"]')).map(item => item.textContent).join('\n')
    expect(alerts).toMatch(/[\u4e00-\u9fff]/)
    expect(alerts).not.toMatch(/title|weekday|startSection|endSection|weeks/)
    expect(alerts).not.toMatch(/第\s*\d+\s*行/)
    expect(dialog.querySelector<HTMLButtonElement>('button.primary')?.disabled).toBe(true)
    expect(mocks.preview).not.toHaveBeenCalled()
  })
  it('asks once for missing school times and never submits unconfirmed manual times',async()=>{
    mocks.workspace={workspaceId:'8d477aad-54c9-41d4-9709-30274853b469',workspaceRevision:0,deviceId:'test',entities:[],settings:{xxtEnabled:false}}
    mocks.capture.mockResolvedValue({...payload,tables:[[['时间','星期一','星期二'],['第1节','数学\n1-16周\n1-2节',''],['第2节','数学\n1-16周\n1-2节','']]]})
    await mount();dialog.querySelectorAll<HTMLButtonElement>('button')[2]!.click();await settle()
    const date=dialog.querySelector<HTMLInputElement>('input[type=date]')!;date.value='2026-09-07';date.dispatchEvent(new Event('input'));await settle()
    ;(dialog.querySelector('form footer button') as HTMLButtonElement).click();await settle()
    expect(dialog.querySelectorAll('.import-rows [role=alert]')).toHaveLength(1)
    expect(dialog.querySelector('.import-rows')?.textContent).not.toMatch(/第\s*\d+\s*行/)
    expect(mocks.preview).not.toHaveBeenCalled()
    ;(Array.from(dialog.querySelectorAll('button')).find(button=>button.textContent==='添加缺失节次')!).click();await settle()
    const times=dialog.querySelectorAll<HTMLInputElement>('input[type=time]')
    expect(times[0]!.value).toBe('')
    times[0]!.value='08:35';times[0]!.dispatchEvent(new Event('input'))
    times[1]!.value='09:20';times[1]!.dispatchEvent(new Event('input'));await settle()
    ;(dialog.querySelector('form footer button') as HTMLButtonElement).click();await settle()
    expect(mocks.preview).not.toHaveBeenCalled()
    expect(mocks.apply).not.toHaveBeenCalled()
  })
  it('requires opt-in and corrected physical periods before reusing a saved merged timetable',async()=>{
    mocks.workspace={workspaceId:'8d477aad-54c9-41d4-9709-30274853b469',workspaceRevision:0,deviceId:'test',entities:[{
      id:'saved-semester',kind:'semester',revision:1,versions:[{versionId:'test:1',clock:{test:1},deleted:false,payload:{
        name:'已导入课表',timezone:'Asia/Shanghai',week1Monday:'2026-09-07',weekCount:16,
        importSourceKey:adapterSourceKey('generic','generic-auto'),
        sections:[{section:1,start:'08:30',end:'10:05'},{section:2,start:'19:10',end:'20:50'}],
      }}],
    }],settings:{xxtEnabled:false}}
    mocks.capture.mockResolvedValue({...payload,tables:[[['时间','星期一','星期二'],['第1节','新数学\n1-16周\n1-2节',''],['第2节','新数学\n1-16周\n1-2节','']]]})
    await mount();dialog.querySelectorAll<HTMLButtonElement>('button')[2]!.click();await settle()
    expect(dialog.querySelector<HTMLInputElement>('input[type=date]')!.value).toBe('2026-09-07')
    expect(dialog.textContent).toContain('未勾选不会用于补全')
    ;(dialog.querySelector('form footer button') as HTMLButtonElement).click();await settle()
    expect(dialog.querySelectorAll('.import-rows [role=alert]')).toHaveLength(1)
    expect(dialog.querySelectorAll('.import-preview-row')).toHaveLength(0)
    expect(dialog.querySelector<HTMLButtonElement>('button.primary')?.disabled).toBe(true)
    expect(dialog.querySelector('.import-rows')?.textContent).not.toContain('08:30–20:50')
    expect(mocks.preview).not.toHaveBeenCalled()
    const times=dialog.querySelectorAll<HTMLInputElement>('input[type=time]')
    expect(Array.from(times).map(input=>input.value)).toEqual(['08:30','10:05','19:10','20:50'])
    for(const [index,value] of ['08:30','09:15','09:20','10:05'].entries()){
      times[index]!.value=value;times[index]!.dispatchEvent(new Event('input'))
    }
    await settle()
    ;(dialog.querySelector('form footer button') as HTMLButtonElement).click();await settle()
    expect(mocks.preview).not.toHaveBeenCalled()
    dialog.querySelector<HTMLInputElement>('form input[type=checkbox]')!.click();await settle()
    ;(dialog.querySelector('form footer button') as HTMLButtonElement).click()
    await vi.waitFor(()=>expect(mocks.preview).toHaveBeenCalledOnce());await settle()
    expect(dialog.querySelector('.import-preview-row')?.textContent).toContain('08:30–10:05')
    expect(dialog.querySelector<HTMLButtonElement>('button.primary')?.disabled).toBe(true)
    expect(mocks.apply).not.toHaveBeenCalled()
  })
})
