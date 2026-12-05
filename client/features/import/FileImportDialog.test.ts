// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App } from 'vue'
import FileImportDialog from './FileImportDialog.vue'
import { ADAPTER_SCHOOLS } from './adapter-catalog'
const mocks=vi.hoisted(()=>({listen:vi.fn(),build:vi.fn(),preview:vi.fn(),apply:vi.fn(),open:vi.fn(),adopt:vi.fn(),prepare:vi.fn()}))
const workspace=ref({workspaceId:'one',workspaceRevision:1})
vi.mock('../../shared/state/workspace',()=>({useWorkspace:()=>({workspace,adopt:mocks.adopt}),describeError:String}))
vi.mock('../../shared/domain/workspace',()=>({projectWorkspace:()=>({semesters:[]})}))
vi.mock('../../shared/directives/dialog',()=>({vDialog:{}}))
vi.mock('@tauri-apps/api/event',()=>({listen:mocks.listen}))
vi.mock('../../shared/native',()=>({previewImport:mocks.preview,applyImport:mocks.apply,openSchoolImport:mocks.open,navigateSchoolImport:vi.fn(),closeSchoolImport:vi.fn(),captureSchool:vi.fn()}))
vi.mock('./index',()=>({readImportFile:async()=>({headers:[],rows:[],errors:[]}),readSchoolTable:()=>({headers:[],rows:[],errors:[]}),buildImportPreview:mocks.build}))
vi.mock('./shiguang-import',()=>({prepareShiguangImport:mocks.prepare}))
let app:App|undefined
async function settle(){for(let i=0;i<12;i++)await Promise.resolve();await nextTick()}
async function mount(){const host=document.createElement('div');document.body.append(host);app=createApp(FileImportDialog);app.mount(host);await settle();return host}
async function change(element:HTMLInputElement|HTMLSelectElement,value:string){element.value=value;element.dispatchEvent(new Event(element instanceof HTMLSelectElement?'change':'input',{bubbles:true}));await settle()}
async function fileSource(host:HTMLElement){await change(host.querySelector('select')!,'file');const input=host.querySelector('input[type=file]')!;Object.defineProperty(input,'files',{value:[new File(['x'],'courses.csv')]});input.dispatchEvent(new Event('change',{bubbles:true}));await settle();await change(host.querySelector('input[type=date]')!,'2026-09-07')}
async function generate(host:HTMLElement){(host.querySelector('form footer button') as HTMLButtonElement).click();await settle()}
function save(host:HTMLElement){return host.querySelector('button.primary') as HTMLButtonElement}
beforeEach(()=>{mocks.listen.mockResolvedValue(()=>{});mocks.preview.mockResolvedValue({previewId:'preview',added:0,updated:0,deleted:0});mocks.build.mockResolvedValue({rows:[],errors:[],candidates:[],draft:{commands:[]}});mocks.apply.mockResolvedValue({workspaceId:'one',workspaceRevision:2})})
afterEach(()=>{app?.unmount();document.body.innerHTML='';vi.resetAllMocks()})
it('renders the fixed catalog without IPC and prevents opening empty adapter schools',async()=>{mocks.listen.mockRejectedValue(new Error('no IPC'));const host=await mount();const selects=host.querySelectorAll('select');expect(selects[1]!.options.length).toBe(ADAPTER_SCHOOLS.length+1);const empty=ADAPTER_SCHOOLS.find(s=>!s.adapters.length)!;selects[1]!.selectedIndex=ADAPTER_SCHOOLS.indexOf(empty)+1;selects[1]!.dispatchEvent(new Event('change',{bubbles:true}));await settle();expect((host.querySelector('button:not(header button)') as HTMLButtonElement).disabled).toBe(true);expect(mocks.open).not.toHaveBeenCalled()})
it('requires explicit review consent and invalidates it when settings change',async()=>{const host=await mount();await fileSource(host);await generate(host);expect(save(host).disabled).toBe(true);(host.querySelector('input[type=checkbox]:not(form input)') as HTMLInputElement).click();await settle();expect(save(host).disabled).toBe(false);await change(host.querySelector('input[type=date]')!,'2026-09-14');expect(host.querySelector('button.primary')).toBeNull();expect(mocks.apply).not.toHaveBeenCalled()})
it('does not enable a late native preview after source changes',async()=>{let finish!:(value:unknown)=>void;mocks.preview.mockImplementation(()=>new Promise(resolve=>{finish=resolve}));const host=await mount();await fileSource(host);host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle();await change(host.querySelector('select')!,'generic');finish({previewId:'stale'});await settle();expect(host.querySelector('button.primary')).toBeNull();expect(mocks.apply).not.toHaveBeenCalled()})
it('invalidates a pending preview when workspace revision changes',async()=>{let finish!:(value:unknown)=>void;mocks.build.mockImplementation(()=>new Promise(resolve=>{finish=resolve}));const host=await mount();await fileSource(host);host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle();workspace.value={workspaceId:'two',workspaceRevision:2};finish({rows:[],errors:[],candidates:[],draft:{commands:[]}});await settle();expect(mocks.preview).not.toHaveBeenCalled();expect(host.querySelector('button.primary')).toBeNull()})
it('uses hand-checked times only after opt-in without changing the captured candidate',async()=>{
  const host=await mount()
  const schools=host.querySelectorAll('select')[1]!
  schools.selectedIndex=1;schools.dispatchEvent(new Event('change',{bubbles:true}));await settle()
  await change(host.querySelector('input[type=url]')!,'https://example.edu.cn')
  ;(host.querySelector('button:not(header button)') as HTMLButtonElement).click();await settle()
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
