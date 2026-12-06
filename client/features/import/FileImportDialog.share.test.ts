// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App } from 'vue'
import FileImportDialog from './FileImportDialog.vue'
const serializeCalendarShare=(value:Record<string,unknown>)=>JSON.stringify({...value,type:'campus-planner.calendar-share',version:1,createdAt:'2026-11-28T00:00:00Z'})
const ipc=vi.hoisted(()=>({preview:vi.fn(),apply:vi.fn(),adopt:vi.fn()}))
const workspace=ref({workspaceId:'receiver',workspaceRevision:7,deviceId:'phone',entities:[],settings:{xxtEnabled:false}})
vi.mock('../../shared/state/workspace',()=>({useWorkspace:()=>({workspace,adopt:ipc.adopt}),describeError:String}))
vi.mock('../../shared/directives/dialog',()=>({vDialog:{}}))
vi.mock('@tauri-apps/api/event',()=>({listen:async()=>()=>{}}))
vi.mock('../../shared/native',()=>({previewImport:ipc.preview,applyImport:ipc.apply,openSchoolImport:vi.fn(),navigateSchoolImport:vi.fn(),closeSchoolImport:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>true,invoke:vi.fn(async()=>undefined)}))
let app:App|undefined
async function settle(){for(let i=0;i<15;i++)await Promise.resolve();await nextTick()}
beforeEach(()=>{vi.clearAllMocks();workspace.value={workspaceId:'receiver',workspaceRevision:7,deviceId:'phone',entities:[],settings:{xxtEnabled:false}}})
afterEach(()=>{app?.unmount();document.body.innerHTML='';vi.unstubAllGlobals()})
it('consumes legacy course JSON in the actual dialog and requires preview plus explicit confirmation',async()=>{
 vi.stubGlobal('crypto',{subtle:{digest:async()=>new ArrayBuffer(32)}})
 ipc.preview.mockResolvedValue({previewId:'reviewed',workspaceRevision:7,added:1,updated:0,deleted:0})
 ipc.apply.mockResolvedValue({...workspace.value,workspaceRevision:8})
 const text=serializeCalendarShare({workspaceId:'sender',semesters:[{id:'s',name:'春季',timezone:'Asia/Shanghai',week1Monday:'2027-03-01',weekCount:18,sections:[{section:1,start:'08:35',end:'09:20'}]}],courses:[{id:'c',sourceId:'c',semesterId:'s',source:'file',externalId:null,title:'数学',teacher:null,location:null,weekday:1,startSection:1,endSection:1,weeks:[1,2]}],exceptions:[{id:'extra-lesson',courseId:'c',originalDate:'2027-03-01',kind:'extra',date:'2027-03-02',start:'10:00',end:'11:00'}]})
 const host=document.createElement('div');document.body.append(host);app=createApp(FileImportDialog);app.mount(host);await settle()
 ;(host.querySelector('input[value=file]') as HTMLInputElement).click();await settle()
 const file=new File([text],'公开课表.json',{type:'application/json'});Object.defineProperty(file,'text',{value:async()=>text})
 const input=host.querySelector<HTMLInputElement>('input[type=file]')!;expect(input.accept).toContain('.json');Object.defineProperty(input,'files',{value:[file]});input.dispatchEvent(new Event('change',{bubbles:true}));await settle()
 expect(host.querySelector('input[type=date]')).toBeNull()
 host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
 expect(ipc.preview).toHaveBeenCalledWith(expect.objectContaining({workspaceId:'receiver',commands:[expect.objectContaining({kind:'semester',payload:expect.objectContaining({week1Monday:'2027-03-01',sections:[{section:1,start:'08:35',end:'09:20'}]})}),expect.objectContaining({kind:'course',payload:expect.objectContaining({title:'数学',weeks:[1,2]})}),expect.objectContaining({kind:'course_exception',payload:expect.objectContaining({kind:'extra',date:'2027-03-02'})})]}))
 expect(host.textContent).toContain('08:35–09:20')
 expect(host.querySelector('.import-rows')!.textContent).toContain('加课 2027-03-02 10:00–11:00')
 expect(host.textContent).not.toContain('import.exception-extra')
 const save=host.querySelector<HTMLButtonElement>('button.primary')!;expect(save.disabled).toBe(true);expect(ipc.apply).not.toHaveBeenCalled()
 host.querySelector<HTMLInputElement>('input[type=checkbox]:not(form input)')!.click();await settle();expect(save.disabled).toBe(false)
 save.click();await settle();expect(ipc.apply).toHaveBeenCalledWith('reviewed');expect(ipc.adopt).toHaveBeenCalled()
})

async function selectDeferredShare(xxt?:{username:string;password:string},records?:unknown){
 vi.stubGlobal('crypto',{subtle:{digest:async()=>new ArrayBuffer(32)}})
 ipc.preview.mockResolvedValue({previewId:'reviewed',workspaceRevision:7,added:1,updated:0,deleted:0})
 const text=serializeCalendarShare({workspaceId:'sender',semesters:[{id:'s',name:'春季',timezone:'Asia/Shanghai',week1Monday:'2027-03-01',weekCount:18,sections:[{section:1,start:'08:35',end:'09:20'}]}],courses:[],exceptions:[],...(xxt||records?{xxt:{...(xxt?{credentials:xxt}:{}),...(records?{records}:{})}}:{})})
 const host=document.createElement('div');document.body.append(host)
 const close=vi.fn();app=createApp(FileImportDialog,{onClose:close});app.mount(host);await settle()
 ;(host.querySelector('input[value=file]') as HTMLInputElement).click();await settle()
 let finishRead!:(text:string)=>void
 const reading=new Promise<string>(resolve=>{finishRead=resolve})
 const file=new File([text],'公开课表.json',{type:'application/json'});Object.defineProperty(file,'text',{value:()=>reading})
 const input=host.querySelector<HTMLInputElement>('input[type=file]')!;Object.defineProperty(input,'files',{value:[file]});input.dispatchEvent(new Event('change',{bubbles:true}))
 return {host,close,finishRead:()=>finishRead(text)}
}
async function generatePreview(host:HTMLElement){
 host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
}
async function confirmPreview(host:HTMLElement){
 host.querySelector<HTMLInputElement>('input[type=checkbox]:not(form input)')!.click();await settle()
 return host.querySelector<HTMLButtonElement>('button.primary')!
}
it('retains a public file and reviewed native transaction across equal-revision focus refreshes',async()=>{
 const {host,close,finishRead}=await selectDeferredShare()
 workspace.value={...workspace.value};finishRead();await settle()
 expect(host.textContent).toContain('公开课表：1 个学期')
 expect(host.querySelector('input[type=date]')).toBeNull()
 await generatePreview(host)
 expect(ipc.preview).toHaveBeenCalledWith(expect.objectContaining({workspaceId:'receiver',commands:[expect.objectContaining({kind:'semester',payload:expect.objectContaining({week1Monday:'2027-03-01',sections:[{section:1,start:'08:35',end:'09:20'}]})})]}))
 workspace.value={...workspace.value};await settle()
 expect(host.textContent).toContain('08:35–09:20')
 const save=await confirmPreview(host);expect(save.disabled).toBe(false)
 let finishApply!:(value:typeof workspace.value)=>void
 ipc.apply.mockImplementationOnce(()=>new Promise(resolve=>{finishApply=resolve}))
 save.click();await settle()
 workspace.value={...workspace.value};await settle()
 const updated={...workspace.value,workspaceRevision:8};finishApply(updated);await settle()
 expect(ipc.apply).toHaveBeenCalledWith('reviewed')
 expect(ipc.adopt).toHaveBeenCalledWith(updated)
 expect(close).toHaveBeenCalledOnce()
})
it.each([
 {workspaceId:'receiver',workspaceRevision:8},
 {workspaceId:'another-workspace',workspaceRevision:7},
])('discards a pending file when workspace identity changes to $workspaceId revision $workspaceRevision',async change=>{
 const {host,finishRead}=await selectDeferredShare()
 workspace.value={...workspace.value,...change};finishRead();await settle()
 expect(host.textContent).not.toContain('公开课表：')
 expect(host.querySelector('input[type=date]')).not.toBeNull()
 const generate=host.querySelector<HTMLButtonElement>('form footer button')!;expect(generate.disabled).toBe(true)
 await generatePreview(host)
 expect(ipc.preview).not.toHaveBeenCalled()
 expect(ipc.apply).not.toHaveBeenCalled()
})
it.each([
 {workspaceId:'receiver',workspaceRevision:8},
 {workspaceId:'another-workspace',workspaceRevision:7},
])('invalidates a reviewed preview and ignores stale apply completion after $workspaceId revision $workspaceRevision',async change=>{
 const {host,close,finishRead}=await selectDeferredShare();finishRead();await settle();await generatePreview(host)
 const save=await confirmPreview(host);expect(save.disabled).toBe(false)
 let finishApply!:(value:typeof workspace.value)=>void
 ipc.apply.mockImplementationOnce(()=>new Promise(resolve=>{finishApply=resolve}))
 save.click();await settle()
 workspace.value={...workspace.value,...change};await settle()
 expect(host.querySelector('button.primary')).toBeNull()
 expect(host.querySelector<HTMLButtonElement>('form footer button')!.disabled).toBe(true)
 finishApply({...workspace.value,workspaceId:'receiver',workspaceRevision:8});await settle()
 expect(ipc.adopt).not.toHaveBeenCalled()
 expect(close).not.toHaveBeenCalled()
})

it('ignores legacy learning records and credentials while preserving course-only preview and save',async()=>{
 const xxt={username:'private-student',password:'private-password'}
 const {host,finishRead}=await selectDeferredShare(xxt,{format:3,workspaceId:'sender',entities:[{id:'private-task',kind:'task',versions:[]}]});finishRead();await settle()
 expect(host.textContent).toContain('已忽略旧文件中的学习通记录及账号信息')
 expect(host.textContent).not.toContain(xxt.password)
 expect(host.textContent).not.toContain(xxt.username)
 expect(host.querySelector('input[name=learning-records]')).toBeNull()
 expect(host.querySelector('input[name=learning-credentials]')).toBeNull()
 await generatePreview(host)
 expect(ipc.preview.mock.calls[0]![0].commands.map((c:{kind:string})=>c.kind)).toEqual(['semester'])
 expect(JSON.stringify(ipc.preview.mock.calls)).not.toContain(xxt.password)
 expect(JSON.stringify(ipc.preview.mock.calls)).not.toContain('private-task')
 ipc.apply.mockResolvedValue({...workspace.value,workspaceRevision:8})
 const save=await confirmPreview(host);save.click();await settle()
 expect(ipc.apply).toHaveBeenCalledWith('reviewed')
})
it('clears a cancelled pending credential file without creating a preview or saving credentials',async()=>{
 const {host,close,finishRead}=await selectDeferredShare({username:'student',password:'private-password'})
 Array.from(host.querySelectorAll('button')).find(button=>button.textContent==='关闭')!.click()
 await settle();finishRead();await settle()
 expect(close).toHaveBeenCalled()
 expect(host.textContent).not.toContain('此文件含明文学习通账号密码')
 expect(ipc.preview).not.toHaveBeenCalled();expect(ipc.apply).not.toHaveBeenCalled()
})
