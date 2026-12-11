// @vitest-environment jsdom
// 在真实导入对话框中验证公开课表的预览、明确确认及原生保存流程。
// 覆盖同修订刷新、过期结果和旧学习数据剥离，确保凭据不随课表保存。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App } from 'vue'
import FileImportDialog from './FileImportDialog.vue'
// 给传入的样本加上固定的共享格式、版本和生成时间，再转成文件内容。
const serializeCalendarShare=(value:Record<string,unknown>)=>JSON.stringify({...value,type:'campus-planner.calendar-share',version:1,createdAt:'2026-11-28T00:00:00Z'})
// 在模块替换之前准备预览、保存和采纳工作区的调用记录。
const ipc=vi.hoisted(()=>({preview:vi.fn(),apply:vi.fn(),adopt:vi.fn()}))
const workspace=ref({workspaceId:'receiver',workspaceRevision:7,deviceId:'phone',entities:[],settings:{xxtEnabled:false}})
// 用响应式测试工作区和可观测的采纳操作替换真实工作区状态。
vi.mock('../../shared/state/workspace',()=>({useWorkspace:()=>({workspace,adopt:ipc.adopt}),describeError:String}))
// 用空指令隔离对话框的焦点管理，不影响公开课表流程的测试。
vi.mock('../../shared/directives/dialog',()=>({vDialog:{}}))
// 模拟原生事件订阅成功，并提供一个无需清理外部监听的注销函数。
vi.mock('@tauri-apps/api/event',()=>({listen:async()=>()=>{}}))
// 将原生预览和应用请求接到测试控制的替身。
vi.mock('../../shared/native',()=>({previewImport:ipc.preview,applyImport:ipc.apply}))
// 模拟处于 Tauri 环境，且不向真实原生端调用命令。
vi.mock('@tauri-apps/api/core',()=>({isTauri:()=>true,invoke:vi.fn(async()=>undefined)}))
let app:App|undefined
// 等待文件和预览相关的 Promise 回调以及 Vue 的 DOM 更新。
async function settle(){for(let i=0;i<15;i++)await Promise.resolve();await nextTick()}
// 每例恢复相同的接收工作区并清空调用记录。
beforeEach(()=>{vi.clearAllMocks();workspace.value={workspaceId:'receiver',workspaceRevision:7,deviceId:'phone',entities:[],settings:{xxtEnabled:false}}})
// 卸载对话框并清除 DOM 和临时全局替换，隔离下一用例。
afterEach(()=>{app?.unmount();document.body.innerHTML='';vi.unstubAllGlobals()})
it('consumes legacy course JSON in the actual dialog and requires preview plus explicit confirmation',async()=>{
 // 用固定摘要隔离加密接口，让此用例只检查课表导入流程。
 vi.stubGlobal('crypto',{subtle:{digest:async()=>new ArrayBuffer(32)}})
 ipc.preview.mockResolvedValue({previewId:'reviewed',workspaceRevision:7,added:1,updated:0,deleted:0})
 ipc.apply.mockResolvedValue({...workspace.value,workspaceRevision:8})
 const text=serializeCalendarShare({workspaceId:'sender',semesters:[{id:'s',name:'春季',timezone:'Asia/Shanghai',week1Monday:'2027-03-01',weekCount:18,sections:[{section:1,start:'08:35',end:'09:20'}]}],courses:[{id:'c',sourceId:'c',semesterId:'s',source:'file',externalId:null,title:'数学',teacher:null,location:null,weekday:1,startSection:1,endSection:1,weeks:[1,2]}],exceptions:[{id:'extra-lesson',courseId:'c',originalDate:'2027-03-01',kind:'extra',date:'2027-03-02',start:'10:00',end:'11:00'}]})
 const host=document.createElement('div');document.body.append(host);app=createApp(FileImportDialog);app.mount(host);await settle()
 ;(host.querySelector('input[value=file]') as HTMLInputElement).click();await settle()
 // 模拟立即读到课表文本，使对话框可以进入预览。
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

// 在对话框选中一份可延后读完的公开课表，可选附带旧学习通样本。
async function selectDeferredShare(xxt?:{username:string;password:string},records?:unknown){
 // 用固定摘要替代测试环境的加密接口。
 vi.stubGlobal('crypto',{subtle:{digest:async()=>new ArrayBuffer(32)}})
 ipc.preview.mockResolvedValue({previewId:'reviewed',workspaceRevision:7,added:1,updated:0,deleted:0})
 const text=serializeCalendarShare({workspaceId:'sender',semesters:[{id:'s',name:'春季',timezone:'Asia/Shanghai',week1Monday:'2027-03-01',weekCount:18,sections:[{section:1,start:'08:35',end:'09:20'}]}],courses:[],exceptions:[],...(xxt||records?{xxt:{...(xxt?{credentials:xxt}:{}),...(records?{records}:{})}}:{})})
 const host=document.createElement('div');document.body.append(host)
 const close=vi.fn();app=createApp(FileImportDialog,{onClose:close});app.mount(host);await settle()
 ;(host.querySelector('input[value=file]') as HTMLInputElement).click();await settle()
 let finishRead!:(text:string)=>void
 const reading=new Promise<string>(resolve=>{finishRead=resolve})
 // 让文件读取等待测试放行，以便模拟切换工作区等竞态。
 const file=new File([text],'公开课表.json',{type:'application/json'});Object.defineProperty(file,'text',{value:()=>reading})
 const input=host.querySelector<HTMLInputElement>('input[type=file]')!;Object.defineProperty(input,'files',{value:[file]});input.dispatchEvent(new Event('change',{bubbles:true}))
 // 提供由测试控制的读完操作，让文件内容在指定时机才交给对话框。
 return {host,close,finishRead:()=>finishRead(text)}
}
// 提交导入表单生成预览，并等待界面同步。
async function generatePreview(host:HTMLElement){
 host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
}
// 勾选确认框后取出保存按钮，供用例检查或点击。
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
