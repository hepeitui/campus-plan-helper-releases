// @vitest-environment jsdom
// 验证文件与教务入口的选校、时间校对、进度反馈和明确保存同意。
// 用可控异步预览覆盖来源或工作区变化，防止旧结果恢复保存按钮。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App } from 'vue'
import FileImportDialog from './FileImportDialog.vue'
import { ADAPTER_SCHOOLS } from './adapter-catalog'
import type * as AdapterCatalogModule from './adapter-catalog'
// 在模块替换前准备已适配和未适配学校，以及可控制的导入操作。
const mocks=vi.hoisted(()=>{
  const schools:AdapterCatalogModule.AdapterSchool[]=[
    {id:'supported-fixture',name:'合成已适配学校',initial:'H',adapters:[{id:'fixture-adapter',name:'合成适配项',category:'BACHELOR_AND_ASSOCIATE',script:'resources/fixture/school.js',entryUrl:'https://example.edu.cn',maintainer:'fixture',description:'合成数据'}]},
    {id:'unsupported-fixture',name:'合成未适配学校',initial:'H',adapters:[]},
  ]
  return{schools,find:vi.fn(),listen:vi.fn(),build:vi.fn(),preview:vi.fn(),apply:vi.fn(),open:vi.fn(),adopt:vi.fn(),prepare:vi.fn()}
})
const workspace=ref({workspaceId:'one',workspaceRevision:1})
// 让对话框读取测试工作区并记录对更新后状态的采纳。
vi.mock('../../shared/state/workspace',()=>({useWorkspace:()=>({workspace,adopt:mocks.adopt}),describeError:String}))
// 固定学期投影为空，使界面走新学期的导入流程。
vi.mock('../../shared/domain/workspace',()=>({projectWorkspace:()=>({semesters:[]})}))
// 替换真实对话框指令，让测试集中检查导入界面状态。
vi.mock('../../shared/directives/dialog',()=>({vDialog:{}}))
// 捕获原生事件订阅，供用例模拟事件或订阅失败。
vi.mock('@tauri-apps/api/event',()=>({listen:mocks.listen}))
// 用可单独控制的原生预览和保存替身隔离持久化。
vi.mock('../../shared/native',()=>({previewImport:mocks.preview,applyImport:mocks.apply}))
// 让教务窗口命令留在测试内，并单独记录打开请求。
vi.mock('./school-native',()=>({openSchoolImport:mocks.open,navigateSchoolImport:vi.fn(),closeSchoolImport:vi.fn(),captureSchool:vi.fn()}))
// 文件读取返回空解析样本，教务表格读取返回同结构的同步样本。
vi.mock('./file-table',()=>({readImportFile:async()=>({headers:[],rows:[],errors:[]}),readSchoolTable:()=>({headers:[],rows:[],errors:[]})}))
// 让用例直接指定表格预览的内容或完成时机。
vi.mock('./import-preview',()=>({buildImportPreview:mocks.build}))
// 记录适配器候选在归一时实际收到的设置和作息。
vi.mock('./shiguang-import',()=>({prepareShiguangImport:mocks.prepare}))
// 只替换目录学校和搜索结果，保留真实来源键的生成逻辑。
vi.mock('./adapter-catalog',async importOriginal=>{
  const actual=await importOriginal<typeof AdapterCatalogModule>()
  return{...actual,ADAPTER_SCHOOLS:mocks.schools,findAdapterSchools:mocks.find}
})
let app:App|undefined
// 等待预览等异步操作结束并刷新 Vue DOM。
async function settle(){for(let i=0;i<12;i++)await Promise.resolve();await nextTick()}
// 挂载真实导入对话框并返回渲染容器。
async function mount(){const host=document.createElement('div');document.body.append(host);app=createApp(FileImportDialog);app.mount(host);await settle();return host}
// 写入表单控件值，发出其对应的输入或变更事件。
async function change(element:HTMLInputElement|HTMLSelectElement,value:string){element.value=value;element.dispatchEvent(new Event(element instanceof HTMLSelectElement?'change':'input',{bubbles:true}));await settle()}
// 切到文件导入、选择合成 CSV 并填写首周周一。
async function fileSource(host:HTMLElement){(host.querySelector('input[value=file]') as HTMLInputElement).click();await settle();const input=host.querySelector('input[type=file]')!;Object.defineProperty(input,'files',{value:[new File(['x'],'courses.csv')]});input.dispatchEvent(new Event('change',{bubbles:true}));await settle();await change(host.querySelector('input[type=date]')!,'2026-09-07')}
// 点击表单的预览按钮并等待结果刷新。
async function generate(host:HTMLElement){(host.querySelector('form footer button') as HTMLButtonElement).click();await settle()}
// 获取对话框的主保存按钮，供断言其启用状态。
function save(host:HTMLElement){return host.querySelector('button.primary') as HTMLButtonElement}
// 在每个用例前恢复学校目录与导入操作的默认成功结果。
beforeEach(()=>{mocks.find.mockReturnValue(mocks.schools);mocks.listen.mockResolvedValue(()=>{});mocks.preview.mockResolvedValue({previewId:'preview',added:0,updated:0,deleted:0});mocks.build.mockResolvedValue({rows:[],errors:[],candidates:[],draft:{commands:[]}});mocks.apply.mockResolvedValue({workspaceId:'one',workspaceRevision:2})})
// 每例后卸载应用、清空页面，并重置模块替身。
afterEach(()=>{app?.unmount();document.body.innerHTML='';vi.resetAllMocks()})
it('renders the catalog without IPC and prevents opening an explicitly unsupported fixture',async()=>{mocks.listen.mockRejectedValue(new Error('no IPC'));const host=await mount();const schools=host.querySelectorAll<HTMLButtonElement>('.school-result');expect(schools.length).toBe(ADAPTER_SCHOOLS.length);schools[ADAPTER_SCHOOLS.findIndex(s=>!s.adapters.length)]!.click();await settle();expect((host.querySelector('.import-actions button') as HTMLButtonElement).disabled).toBe(true);expect(mocks.open).not.toHaveBeenCalled()})
it('requires explicit review consent and invalidates it when settings change',async()=>{const host=await mount();await fileSource(host);await generate(host);expect(save(host).disabled).toBe(true);(host.querySelector('input[type=checkbox]:not(form input)') as HTMLInputElement).click();await settle();expect(save(host).disabled).toBe(false);await change(host.querySelector('input[type=date]')!,'2026-09-14');expect(host.querySelector('button.primary')).toBeNull();expect(mocks.apply).not.toHaveBeenCalled()})
it('does not enable a late native preview after source changes',async()=>{let finish!:(value:unknown)=>void;mocks.preview.mockImplementation(()=>new Promise(resolve=>{finish=resolve}));const host=await mount();await fileSource(host);host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle();(host.querySelector('input[value=generic]') as HTMLInputElement).click();await settle();finish({previewId:'stale'});await settle();expect(host.querySelector('button.primary')).toBeNull();expect(mocks.apply).not.toHaveBeenCalled()})
it('invalidates a pending preview when workspace revision changes',async()=>{let finish!:(value:unknown)=>void;mocks.build.mockImplementation(()=>new Promise(resolve=>{finish=resolve}));const host=await mount();await fileSource(host);host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle();workspace.value={workspaceId:'two',workspaceRevision:2};finish({rows:[],errors:[],candidates:[],draft:{commands:[]}});await settle();expect(mocks.preview).not.toHaveBeenCalled();expect(host.querySelector('button.primary')).toBeNull()})
it('uses hand-checked times only after opt-in without changing the captured candidate',async()=>{
  const host=await mount()
  ;(host.querySelector('.school-result') as HTMLButtonElement).click();await settle()
  await change(host.querySelector('input[type=url]')!,'https://example.edu.cn')
  ;(host.querySelector('.import-actions button') as HTMLButtonElement).click();await settle()
  const raw={courses:[],timeSlots:[]}
  mocks.listen.mock.calls[0]![1]({payload:{tables:[],importedSchedule:raw}})
  await settle()
  await change(host.querySelector('input[type=date]')!,'2026-09-07')
  mocks.prepare.mockImplementation((payload,semester)=>({table:{headers:[],rows:[],errors:[]},semester}))
  await generate(host)
  expect(mocks.prepare.mock.calls[0]![0]).toEqual(raw)
  ;(Array.from(host.querySelectorAll('button')).find(button=>button.textContent==='添加缺失节次')!).click();await settle()
  const times=host.querySelectorAll<HTMLInputElement>('input[type=time]')
  expect(times[0]!.value).toBe('')
  await change(times[0]!,'08:35');await change(times[1]!,'09:20')
  ;(host.querySelector('form input[type=checkbox]') as HTMLInputElement).click();await settle()
  expect(host.querySelector('button.primary')).toBeNull()
  await generate(host)
  expect(mocks.prepare.mock.calls[1]![0].timeSlots).toContainEqual({number:1,startTime:'08:35',endTime:'09:20'})
  expect(raw.timeSlots).toEqual([])
})
it('rejects an HTTP school entry without silently upgrading it',async()=>{
  const host=await mount()
  ;(host.querySelector('.school-result') as HTMLButtonElement).click();await settle()
  const entry=host.querySelector<HTMLInputElement>('input[type=url]')!
  await change(entry,'http://example.edu.cn')
  ;(host.querySelector('.import-actions button') as HTMLButtonElement).click();await settle()
  expect(entry.value).toBe('http://example.edu.cn')
  expect(host.textContent).toContain('仅可打开不含账号密码的学校实际 HTTPS 入口')
  expect(mocks.open).not.toHaveBeenCalled()
})
it('derives progress from source content, preview issues and native review, resetting consent after edits',async()=>{
  const host=await mount()
  expect(host.querySelector('.progress-caption')!.textContent).toContain('1/4')
  await fileSource(host)
  expect(host.querySelector('.progress-caption')!.textContent).toContain('2/4')
  mocks.build.mockResolvedValueOnce({rows:[],errors:[{row:1,field:'weeks',message:'缺少周次'}],candidates:[]})
  await generate(host)
  expect(host.querySelector('.progress-caption')!.textContent).toContain('3/4')
  expect(save(host).disabled).toBe(true)
  await generate(host)
  expect(host.querySelector('.progress-caption')!.textContent).toContain('4/4')
  await change(host.querySelector('input[type=date]')!,'2026-09-14')
  expect(host.querySelector('.progress-caption')!.textContent).toContain('2/4')
})
it.each([['timeSlots','节次时间'],['comboSchedule','组合时间表'],['course','课程'],['future-field','课表内容']])('localizes the %s error field without exposing resource keys',async(field,label)=>{
  mocks.build.mockResolvedValueOnce({rows:[],errors:[{row:1,field,message:'合成校验错误'}],candidates:[]})
  const host=await mount()
  await fileSource(host)
  await generate(host)
  const alert=host.querySelector('.import-rows [role=alert]')!
  expect(alert.textContent).toBe(`${label}：合成校验错误`)
  expect(save(host).disabled).toBe(true)
  expect(mocks.preview).not.toHaveBeenCalled()
})
