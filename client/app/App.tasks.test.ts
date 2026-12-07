// @vitest-environment jsdom
/*
 * 挂载真实日历与编辑器，覆盖选区创建、重复任务单次完成及列表与日历联动。
 * 以内存工作区模拟 IPC 保存和修订，检查任务截止点、日程区间、纪念日与只读节日
 * 不混淆，并验证取消不写入、冲突保留草稿以及切换工作区清理编辑状态。
 */
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, type App } from 'vue'
import type { Calendar, CalendarOptions, DateSelectArg } from '@fullcalendar/core'
import type { DateClickArg } from '@fullcalendar/interaction'
import type { Command, Workspace } from '../shared/domain/contracts'
import Root from './App.vue'
import { adopt, refresh } from '../shared/state/workspace'
import { holidayController } from '../features/sync/holiday-controller'
import { emptyHolidaySyncState } from '../features/sync/holidays'
import { previewXxtSync } from '../features/sync/xxt-native'
import type * as TauriCore from '@tauri-apps/api/core'
import { t } from '../i18n'

const boundary = vi.hoisted(() => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/core', async importOriginal => {
 const original = await importOriginal<typeof TauriCore>()
 return { ...original, isTauri: () => false, invoke: boundary.invoke }
})
vi.mock('../features/sync/refresh', () => ({ refreshSources: async () => [] }))
vi.mock('../features/import/FileImportDialog.vue', () => ({default:{template:'<div />'}}))
vi.mock('../features/import/SchoolImportControls.vue', () => ({default:{template:'<div />'}}))

let app:App, host:HTMLElement, calendar:Calendar, data:Workspace
async function settle(){for(let i=0;i<8;i++){await Promise.resolve();await nextTick()}}
async function button(text:string){const scope=host.querySelector('[aria-labelledby="creation-title"]')??host;const found=[...scope.querySelectorAll<HTMLButtonElement>('button')].find(b=>b.textContent?.trim()===text || (scope!==host && b.querySelector('strong')?.textContent===text));expect(found, text).toBeTruthy();found!.click();await settle()}
async function field(label:string,value:string|boolean){const row=[...host.querySelectorAll('label')].find(l=>l.textContent?.startsWith(label));expect(row,label).toBeTruthy();const control=row!.querySelector<HTMLInputElement|HTMLSelectElement>('input,select')!;if(typeof value==='boolean') (control as HTMLInputElement).checked=value;else control.value=value;control.dispatchEvent(new Event('input',{bubbles:true}));control.dispatchEvent(new Event('change',{bubbles:true}));await settle()}
async function save(){host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle();expect(host.querySelector('.editor-form[role="dialog"]')).toBeNull();expect(host.querySelector('[aria-label="任务编辑"],[aria-label="日程编辑"]')).toBeNull()}
function callback<K extends 'dateClick'|'select'>(name:K){return calendar.getOption(name) as NonNullable<CalendarOptions[K]>}
beforeEach(async()=>{
 localStorage.setItem('campus-planner.holiday-sync.v1', JSON.stringify({ enabled: false }))
 data={workspaceId:'schedule-component-test',workspaceRevision:0,deviceId:'synthetic',entities:[],settings:{cloudEnabled:false,xxtEnabled:false}}
 vi.useFakeTimers({toFake:['Date']});vi.setSystemTime(new Date('2026-11-25T00:00:00+08:00'))
 boundary.invoke.mockReset();boundary.invoke.mockImplementation(async(name:string,args?:{command:Command;expectedRevision:number})=>{
  if(name==='load_workspace')return structuredClone(data)
  if(name==='commit' && args){
   // Tauri serializes invoke arguments before Rust receives them. In particular,
   // nested Vue payload proxies are JSON data, not structuredClone inputs.
   const c:Command=JSON.parse(JSON.stringify(args.command))
   expect(['task','schedule','observance']).toContain(c.kind);expect(c.id).not.toContain('/')
   if(c.payload){expect(c.payload).not.toHaveProperty('entityId');expect(c.payload).not.toHaveProperty('occurrenceKey')}
   const old=data.entities.find(e=>e.id===c.id);expect(args.expectedRevision).toBe(old?.revision??0)
   data.entities=data.entities.filter(e=>e.id!==c.id)
   data.entities.push({id:c.id,kind:c.kind,revision:(old?.revision??0)+1,versions:[{versionId:crypto.randomUUID(),clock:{synthetic:1},deleted:c.deleted,payload:c.payload}]})
   data.workspaceRevision++;return structuredClone(data)
  }
  throw new Error('Unexpected IPC '+name)
 })
 localStorage.setItem('campus-planner-onboarding-dismissed','1')
 vi.stubGlobal('matchMedia',()=>({matches:false,addEventListener(){},removeEventListener(){}}))
 vi.stubGlobal('ResizeObserver',class{observe(){} disconnect(){}})
 vi.stubGlobal('requestAnimationFrame',()=>1);vi.stubGlobal('cancelAnimationFrame',()=>{})
 host=document.createElement('div');document.body.append(host);app=createApp(Root)
 // Global mixin mounted hooks precede FullCalendar's own mounted hook, where
 // its Calendar instance is created. Read the public API only after that hook.
 app.mixin({async mounted(){const component=this as unknown as {getApi?:()=>Calendar};if(component.getApi){await nextTick();calendar=component.getApi()}}})
 app.mount(host);await settle();expect(calendar,'mounted FullCalendar public API').toBeDefined();calendar.gotoDate('2026-11-25');await settle()
})
afterEach(()=>{app?.unmount();host?.remove();vi.useRealTimers();vi.unstubAllGlobals();vi.restoreAllMocks();localStorage.removeItem('campus-planner-onboarding-dismissed')})

it('saves a real calendar selection through EntityEditor, completes only its selected occurrence, and renders due-only points',async()=>{
 // Invoke the callbacks installed on the actual mounted FullCalendar, not a calendar/editor stub.
 const selection={startStr:'2026-11-25T09:00:00+08:00',endStr:'2026-11-25T10:00:00+08:00',allDay:false} as DateSelectArg
 callback('select')(selection)
 await settle();await button('任务');await field('名称','重复日程');await field('重复任务',true);await field('每隔','2');await field('重复单位','day');await field('重复结束日期','2026-12-01');await field('地点','图书馆');await save()
 expect(data.entities[0].versions[0].payload).toMatchObject({title:'重复日程',location:'图书馆',recurrence:{unit:'day',interval:2,until:'2026-12-01'}})
 let events=calendar.getEvents().filter(e=>e.title==='重复日程');expect(events.length).toBeGreaterThan(1)
 const first=events[0], key=String(first.extendedProps.occurrenceKey)
 const eventClick=calendar.getOption('eventClick')!;eventClick({event:first,el:document.createElement('div'),jsEvent:new MouseEvent('click'),view:calendar.view})
 await settle();await field('状态','done');await save()
 const payload=data.entities[0].versions[0].payload!;expect(payload.occurrenceStatuses).toMatchObject({[key]:'done'});expect(payload.status).toBe('todo')
 events=calendar.getEvents().filter(e=>e.title==='重复日程');expect(events.some(e=>e.extendedProps.occurrenceKey===key)).toBe(false);expect(events.some(e=>e.extendedProps.occurrenceKey!==key && e.extendedProps.status==='todo')).toBe(true)
 await button('只看起止');events=calendar.getEvents();expect(events.length).toBeGreaterThan(0);for(const event of events){expect(event.startStr).toContain('10:00:00');expect(event.end).toBeNull()}
 const endTile=[...host.querySelectorAll<HTMLElement>('.fc-event')].find(el=>el.querySelector('.calendar-event-title')?.textContent==='重复日程')!
 expect(endTile.title).toContain('截止 10:00');expect(endTile.title).not.toContain('开始')
 expect(endTile.getAttribute('aria-label')).toBe(endTile.title)
 await button('任务');expect(host.querySelector('.task-list')?.textContent).toContain('重复日程');expect(host.querySelector('.task-list input:checked')).not.toBeNull()
 const pending=host.querySelector<HTMLInputElement>('.task-list input:not(:checked)')!;expect(pending).toBeTruthy();pending.click();await settle()
 expect(Object.values(data.entities[0].versions[0].payload!.occurrenceStatuses as Record<string,string>).filter(s=>s==='done')).toHaveLength(2)
 expect(host.querySelector('[role="alert"]')?.textContent ?? '').toBe('')
 await button('日历');const remaining=calendar.getEvents().find(e=>e.title==='重复日程')!;eventClick({event:remaining,el:document.createElement('div'),jsEvent:new MouseEvent('click'),view:calendar.view});await settle()
 vi.spyOn(window,'confirm').mockReturnValue(true);await button('删除');expect(window.confirm).toHaveBeenCalledWith('删除整组重复任务？所有次数都会删除。');expect(data.entities[0].versions[0].deleted).toBe(true);expect(calendar.getEvents()).toHaveLength(0)
})

it('keeps all-day and single-sided boundaries honest in the start/end filter',async()=>{
 callback('dateClick')({dateStr:'2026-11-25',allDay:true} as DateClickArg);await settle();await button('任务');await field('名称','全天日程');await save()
 expect(data.entities[0].versions[0].payload).toMatchObject({date:'2026-11-25',start:null,due:null})
 await button('新建安排');await button('任务');await field('名称','仅开始');await field('开始','2026-11-25T11:00');await save()
 expect(data.entities[1].versions[0].payload?.due).toBeNull()
 expect(calendar.getEvents().map(e=>e.title)).toEqual(expect.arrayContaining(['全天日程','仅开始']))
 await button('只看起止');expect(calendar.getEvents().map(e=>e.title)).toEqual(['仅开始']);expect(calendar.getEvents()[0].extendedProps.boundary).toBe('start')
 await button('新建安排');await button('任务');await field('名称','仅结束');await field('截止','2026-11-25T12:30');await save()
 expect(data.entities[2].versions[0].payload?.start).toBeNull();expect(data.entities[2].versions[0].payload?.date).toBeNull()
 expect(calendar.getEvents()).toHaveLength(2);const due=calendar.getEvents().find(e=>e.title==='仅结束')!;expect(due.startStr).toContain('12:30:00');expect(due.end).toBeNull()
 await button('任务');expect(host.querySelector('.task-list .task-name')?.textContent).toContain('全天日程')
})

it('keeps completion, restoration and deletion consistent between the task list and calendar',async()=>{
 callback('select')({startStr:'2026-11-25T09:00:00+08:00',endStr:'2026-11-25T10:00:00+08:00',allDay:false} as DateSelectArg)
 await settle();await button('任务');await field('名称','双视图任务');await save()
 const id=data.entities[0].id
 expect(calendar.getEvents().some(event=>event.extendedProps.entityId===id)).toBe(true)
 await button('任务')
 host.querySelector<HTMLInputElement>('.task-list input:not(:checked)')!.click();await settle()
 expect(data.entities[0].versions[0].payload?.status).toBe('done')
 expect(host.querySelector('.task-list input:checked')).not.toBeNull()
 await button('日历');expect(calendar.getEvents().some(event=>event.extendedProps.entityId===id)).toBe(false)
 expect(host.querySelector('.calendar-unscheduled')?.textContent ?? '').not.toContain('双视图任务')
 await button('任务')
 host.querySelector<HTMLInputElement>('.task-list input:checked')!.click();await settle()
 await button('日历')
 const restored=calendar.getEvents().find(event=>event.extendedProps.entityId===id)!
 expect(restored).toBeDefined()
 calendar.getOption('eventClick')!({event:restored,el:document.createElement('div'),jsEvent:new MouseEvent('click'),view:calendar.view})
 await settle();await field('状态','done');await save()
 expect(calendar.getEvents().some(event=>event.extendedProps.entityId===id)).toBe(false)
 await button('任务')
 expect(host.querySelector('.task-list input:checked')).not.toBeNull()
 vi.spyOn(window,'confirm').mockReturnValue(true)
 host.querySelector<HTMLButtonElement>('[aria-label="'+t('tasks.delete-label',{title:'双视图任务'})+'"]')!.click();await settle()
 expect(data.entities[0].versions[0].deleted).toBe(true)
 expect(host.querySelector('.task-view')!.textContent).not.toContain('双视图任务')
 await button('日历');expect(calendar.getEvents().some(event=>event.extendedProps.entityId===id)).toBe(false)
})

it.each(['minute','second'] as const)('preserves %s estimate provenance for title edits and clears it when the real editor changes due or date',async precision=>{
 const due=precision==='second'?'2026-11-25T12:30:37+08:00':'2026-11-25T12:30:00+08:00'
 const estimate={value:due,observedAt:'2026-11-23T10:40:00+08:00',precision,basis:'server',remaining:'剩余49小时50分钟'}
 data.entities.push({id:'estimate',kind:'task',revision:1,versions:[{versionId:'estimate:1',clock:{synthetic:1},deleted:false,payload:{title:'估算作业',status:'todo',due,dueEstimate:estimate}}]})
 adopt(structuredClone(data));await settle()
 const open=async()=>{
  const event=calendar.getEvents().find(e=>e.id==='task/estimate')!
  calendar.getOption('eventClick')!({event,el:document.createElement('div'),jsEvent:new MouseEvent('click'),view:calendar.view})
  await settle()
 }
 expect(calendar.getEvents().find(e=>e.id==='task/estimate')?.title).toBe('预计 · 估算作业')
 const tile=[...host.querySelectorAll<HTMLElement>('.fc-event')].find(el=>el.querySelector('.calendar-event-title')?.textContent==='预计 · 估算作业')
 expect(tile?.getAttribute('title')).toContain('剩余49小时50分钟')
 expect(tile?.textContent).not.toContain('剩余49小时50分钟')
 await open();expect(host.querySelector('[aria-label="任务编辑"]')?.textContent).toContain('剩余49小时50分钟')
 await field('名称','改名作业');await save()
 expect(data.entities[0].versions[0].payload?.dueEstimate).toEqual(estimate)
 expect(data.entities[0].versions[0].payload?.due).toBe(due)
 await open();await field('截止','2026-11-25T12:30');await save()
 expect(data.entities[0].versions[0].payload?.dueEstimate).toEqual(estimate)
 expect(data.entities[0].versions[0].payload?.due).toBe(due)
 await open();await field('截止','2026-11-25T13:30');await save()
 expect(data.entities[0].versions[0].payload).not.toHaveProperty('dueEstimate')
 expect(calendar.getEvents().find(e=>e.id==='task/estimate')?.title).toBe('改名作业')
 data.entities[0].versions[0].payload={title:'日期估算',status:'todo',date:'2026-11-25',dueEstimate:{...estimate,value:'2026-11-25',precision:'day',remaining:'剩余2天'}}
 adopt(structuredClone(data));await settle()
 expect(calendar.getEvents().find(e=>e.id==='task/estimate')?.allDay).toBe(true)
 await open();await field('名称','全天改名');await save()
 expect(data.entities[0].versions[0].payload?.dueEstimate).toMatchObject({precision:'day'})
 await open();await field('全天日期','2026-11-26');await save()
 expect(data.entities[0].versions[0].payload).not.toHaveProperty('dueEstimate')
})

it('requires a type at all three entry points and cancels without writing',async()=>{
 const entries=[...host.querySelectorAll<HTMLButtonElement>('button')].filter(b=>b.textContent==='新建安排')
 for(const entry of entries){entry.click();await settle();expect(host.querySelector('[aria-labelledby="creation-title"]')).not.toBeNull();await button('取消')}
 await button('任务');await button('新建安排');await button('取消')
 expect(data.entities).toEqual([]);expect(host.querySelector('form')).toBeNull()
})

it('maps timed clicks to task due-only and schedule start-only without inventing an end',async()=>{
 callback('dateClick')({dateStr:'2026-11-25T14:00:00+08:00',allDay:false} as DateClickArg);await settle();await button('任务');await field('名称','截止任务');await save()
 expect(data.entities[0].versions[0].payload).toMatchObject({start:null,due:'2026-11-25T14:00:00.000+08:00',date:null})
 callback('dateClick')({dateStr:'2026-11-25T14:00:00+08:00',allDay:false} as DateClickArg);await settle();await button('日程');await field('名称','占用')
 expect(host.querySelector('[aria-label="日程编辑"] select')).toBeNull()
 host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
 expect(host.querySelector('[role="alert"]')?.textContent).toContain('请填写日程开始和结束时间');expect(data.entities).toHaveLength(1)
 await field('结束时间','2026-11-25T15:30');await field('开始前提醒','0')
 host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle();expect(host.querySelector('[role="alert"]')?.textContent).toContain(t('entity.validation.reminder-minutes'))
 await field('开始前提醒','10');await save()
 expect(data.entities[1].versions[0].payload).toMatchObject({reminders:[{minutesBefore:10}]})
 const events=calendar.getEvents();expect(events.find(e=>e.title==='截止任务')?.end).toBeNull();expect(events.find(e=>e.title==='占用')?.endStr).toContain('15:30')
 await button('只看起止');await button('课程与日程');expect(calendar.getEvents().map(e=>[e.title,e.extendedProps.boundary,e.startStr.slice(11,16)])).toEqual([['占用','start','14:00'],['占用','end','15:30']]);expect(calendar.getEvents().every(e=>e.end===null)).toBe(true)
 const taskFilter=[...host.querySelectorAll<HTMLButtonElement>('[aria-label="日历内容"] button')].find(b=>b.textContent==='任务')!;taskFilter.click();await settle();expect(calendar.getEvents().map(e=>e.title)).toEqual(['截止任务'])
})

it('keeps all-day schedule selection as a hint, switches task-page schedules to calendar and clears drafts on workspace change',async()=>{
 callback('dateClick')({dateStr:'2026-11-25',allDay:true} as DateClickArg);await settle();await button('日程')
 expect(host.querySelector('[aria-label="日程编辑"]')?.textContent).toContain('选中日期：2026-11-25')
 expect([...host.querySelectorAll<HTMLInputElement>('input[type="datetime-local"]')].every(i=>!i.value)).toBe(true)
 await button('取消');await button('任务');await button('新建安排');await button('日程')
 expect(host.querySelector('nav [aria-current="page"]')?.textContent).toContain('日历')
 adopt({...structuredClone(data),workspaceId:'different'});await settle()
 expect(host.querySelector('form')).toBeNull();expect(host.querySelector('[aria-labelledby="creation-title"]')).toBeNull()
})

it('edits and deletes persisted schedules without task state or course exceptions',async()=>{
 callback('select')({startStr:'2026-11-25T14:00:00+08:00',endStr:'2026-11-25T15:30:00+08:00',allDay:false} as DateSelectArg);await settle();await button('日程');await field('名称','完整日程');await save()
 expect(data.entities[0].kind).toBe('schedule');expect(data.entities[0].versions[0].payload).not.toHaveProperty('status')
 const event=calendar.getEvents()[0];expect(event.startStr).toContain('14:00');expect(event.endStr).toContain('15:30')
 calendar.getOption('eventClick')!({event,el:document.createElement('div'),jsEvent:new MouseEvent('click'),view:calendar.view});await settle();await field('名称','改名日程');await save()
 await button('任务');expect(host.querySelector('.task-list')?.textContent??'').not.toContain('改名日程')
 await button('日历');const updated=calendar.getEvents()[0];calendar.getOption('eventClick')!({event:updated,el:document.createElement('div'),jsEvent:new MouseEvent('click'),view:calendar.view});await settle()
 vi.spyOn(window,'confirm').mockReturnValue(true);await button('删除');expect(data.entities).toHaveLength(1);expect(data.entities[0].versions[0].deleted).toBe(true)
})

it('keeps the schedule draft after a revision failure and rejects reversed intervals before IPC',async()=>{
 await button('新建安排');await button('日程');await field('名称','保留草稿');await field('开始时间','2026-11-24T14:00');await field('结束时间','2026-11-24T13:00')
 const commits=()=>boundary.invoke.mock.calls.filter(([name])=>name==='commit').length
 host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
 expect(commits()).toBe(0);expect(host.querySelector('[role="alert"]')?.textContent).toContain('结束时间须晚于开始时间')
 await field('结束时间','2026-11-24T15:00')
 boundary.invoke.mockRejectedValueOnce(new Error('REVISION_MISMATCH'))
 host.querySelector('form')!.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await settle()
 expect(host.querySelector('[aria-label="日程编辑"]')).not.toBeNull();expect(host.querySelector<HTMLInputElement>('input[autofocus]')?.value).toBe('保留草稿')
 await save();expect(data.entities[0].versions[0].payload).toMatchObject({start:'2026-11-24T14:00:00.000+08:00',end:'2026-11-24T15:00:00.000+08:00'})
 expect(calendar.getEvents().some(e=>e.title==='保留草稿')).toBe(true)
})

it('preserves optional task start/date when more settings is closed',async()=>{
 await button('新建安排');await button('任务');await field('名称','可选设置');await field('开始时间','2026-11-25T09:00');await field('全天日期','2026-11-25');await field('截止','2026-11-25T15:30')
 const advanced=host.querySelector('details')!;advanced.open=true;advanced.open=false;await save()
 expect(data.entities[0].versions[0].payload).toMatchObject({start:'2026-11-25T09:00:00.000+08:00',date:'2026-11-25'})
 expect(calendar.getEvents()[0].startStr).toContain('15:30');expect(calendar.getEvents()[0].end).toBeNull()
})

it('reactively renders cached holidays above timed events without turning them into editable tasks', async () => {
 holidayController().replace({ ...emptyHolidaySyncState(), holidays: [{date:'2026-11-25',name:'节日示例',source:'cache'}] })
 await settle()
 const event=calendar.getEvents().find(item=>item.title==='节日示例')!
 expect(event).toBeDefined();expect(event.allDay).toBe(true);expect(event.startStr).toBe('2026-11-25');expect(event.end).toBeNull()
 const tile=host.querySelector<HTMLElement>('.holiday-event')!
 expect(tile.getAttribute('role')).toBe('button')
 calendar.getOption('eventClick')!({event,el:tile,jsEvent:new MouseEvent('click'),view:calendar.view})
 tile.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',bubbles:true}));await settle()
 expect(host.querySelector('.editor-form')).toBeNull();expect(data.entities).toEqual([])
 expect(host.querySelector('[aria-label="节日与纪念日详情"]')?.textContent).toContain('2026-11-25')
 await button('关闭')
 await button('课程与日程');expect(calendar.getEvents().some(item=>item.id===event.id)).toBe(false)
 await button('节日与纪念日');expect(calendar.getEvents().some(item=>item.id===event.id)).toBe(true)
 holidayController().setEnabled(false);await settle()
 expect(calendar.getEvents().some(item=>item.id===event.id)).toBe(false)
})

it('creates, edits and deletes date-only observances without creating todos or invented hours',async()=>{
 callback('dateClick')({dateStr:'2026-11-25',allDay:true} as Parameters<NonNullable<CalendarOptions['dateClick']>>[0]);await settle()
 await button('节日与纪念日');await field('名称','纪念日');await save()
 const entity=data.entities[0]!
 expect(entity.kind).toBe('observance');expect(entity.versions[0]!.payload).toEqual({title:'纪念日',date:'2026-11-25'})
 let event=calendar.getEvents().find(e=>e.extendedProps.entityKind==='observance')!
 expect(event.allDay).toBe(true);expect(event.end).toBeNull()
 await button('只看起止');expect(calendar.getEvents().find(e=>e.id===event.id)).toBeUndefined()
 await button('只看起止')
 event=calendar.getEvents().find(e=>e.extendedProps.entityKind==='observance')!
 calendar.getOption('eventClick')!({event,el:document.createElement('div'),jsEvent:new MouseEvent('click'),view:calendar.view});await settle()
 expect(host.querySelector('input[type="datetime-local"]')).toBeNull()
 expect(host.querySelector('select')).toBeNull()
 await field('名称','修改纪念日');await field('日期','2026-11-26');await save()
 expect(data.entities[0]!.versions[0]!.payload).toEqual({title:'修改纪念日',date:'2026-11-26'})
 event=calendar.getEvents().find(e=>e.extendedProps.entityKind==='observance')!
 calendar.getOption('eventClick')!({event,el:document.createElement('div'),jsEvent:new MouseEvent('click'),view:calendar.view});await settle()
 vi.spyOn(window,'confirm').mockReturnValue(true);await button('删除')
 expect(data.entities[0]!.versions[0]!.deleted).toBe(true)
 expect(calendar.getEvents().find(e=>e.extendedProps.entityKind==='observance')).toBeUndefined()
 await button('任务')
 expect(host.textContent).not.toContain('修改纪念日')
})

it('shows course start/end points, removes homepage export, and exposes export/import in settings', async () => {
 data.entities=[
  {id:'semester',kind:'semester',revision:1,versions:[{versionId:'s:1',clock:{synthetic:1},deleted:false,payload:{id:'semester',name:'合成课表',timezone:'Asia/Shanghai',week1Monday:'2026-11-23',weekCount:1,sections:[{section:1,start:'08:30',end:'09:20'}]}}]},
  {id:'course',kind:'course',revision:1,versions:[{versionId:'c:1',clock:{synthetic:1},deleted:false,payload:{id:'course',semesterId:'semester',sourceId:'course',source:'file',externalId:null,title:'合成课程',teacher:null,location:'教室',weekday:3,startSection:1,endSection:1,weeks:[1]}}]},
 ]
 data.workspaceRevision++
 expect([...host.querySelectorAll('button')].some(button=>/导出|分享/.test(button.textContent??''))).toBe(false)
 await refresh();await settle();await button('设置')
 expect([...host.querySelectorAll('summary')].map(summary=>summary.textContent?.trim())).toContain('导出与导入')
 expect(host.textContent).not.toContain('文件交换')
 expect(host.textContent).not.toContain('课表分享在日历页')
 expect(host.querySelector('[data-onboarding="file-transfer"]')?.textContent).toContain('导入会覆盖当前工作区')
 expect([...host.querySelectorAll('button')].some(button=>/导出公开课表|分享课表/.test(button.textContent??''))).toBe(false)
 await button('日历');await button('只看起止')
 const points=calendar.getEvents().filter(event=>event.title==='合成课程')
 expect(points.map(event=>[event.extendedProps.boundary,event.startStr.slice(11,16)])).toEqual([['start','08:30'],['end','09:20']])
 expect(points.every(event=>event.end===null)).toBe(true)
 calendar.getOption('eventClick')!({event:points[0],el:document.createElement('div'),jsEvent:new MouseEvent('click'),view:calendar.view});await settle()
 expect(host.querySelector('[data-calendar-detail]')?.textContent).toContain('合成课程')
 await button('关闭');const taskFilter=[...host.querySelectorAll<HTMLButtonElement>('[aria-label="日历内容"] button')].find(button=>button.textContent==='任务')!;taskFilter.click();await settle();expect(calendar.getEvents()).toHaveLength(0)
})

it('keeps six course colours distinct across a full semester, repeated dates, views and boundary points without recolouring other kinds',async()=>{
 const courseIds=Array.from({length:6},(_,index)=>`semester-course-${index}`)
 const titles=courseIds.map((_,index)=>`学期课程 ${index+1}`)
 const entity=(id:string,kind:Workspace['entities'][number]['kind'],payload:Record<string,unknown>):Workspace['entities'][number]=>({
  id,kind,revision:1,versions:[{versionId:`${id}:1`,clock:{synthetic:1},deleted:false,payload}],
 })
 data.entities=[
  entity('colour-semester','semester',{id:'colour-semester',name:'完整学期',timezone:'Asia/Shanghai',week1Monday:'2026-11-23',weekCount:16,sections:[{section:1,start:'08:30',end:'09:20'}]}),
  ...courseIds.map((id,index)=>entity(id,'course',{
   id,semesterId:'colour-semester',sourceId:id,source:'file',externalId:null,title:titles[index],teacher:null,location:`教室 ${index+1}`,
   weekday:index+1,startSection:1,endSection:1,
   // Every course repeats through the semester, but weeks 2–7 each expose
   // only one: assigning colours from the visible range would recolour it.
   weeks:[1,index+2,...Array.from({length:9},(_,week)=>week+8)],
  })),
  entity('colour-task','task',{title:'配色任务',status:'todo',due:'2026-11-25T12:30:00+08:00'}),
  entity('colour-observance','observance',{title:'配色纪念日',date:'2026-11-26'}),
 ]
 data.workspaceRevision++
 adopt(structuredClone(data));await settle()
 const tiles=(title:string)=>[...host.querySelectorAll<HTMLElement>('.fc-event')].filter(el=>el.querySelector('.calendar-event-title')?.textContent===title)
 const courseColours=new Map<string,string>()
 const assertCourse=(index:number)=>{
  const rendered=tiles(titles[index]!)
  expect(rendered.length,`${titles[index]} renders in ${calendar.view.type}`).toBeGreaterThan(0)
  for(const tile of rendered){
   expect(tile.dataset.eventKind).toBe('course')
   const colour=tile.dataset.courseColor!
   expect(colour).toMatch(/^[1-6]$/)
   expect(colour).toBe(courseColours.get(courseIds[index]!))
   // These are the outer event's actual fills, not jsdom computed styles
   // or metadata that could remain correct while every block looks alike.
   expect(tile.style.backgroundColor).toBe(`var(--color-course-${colour}-bg)`)
   expect(tile.style.borderColor).toBe(`var(--color-course-${colour}-border)`)
   expect(tile.style.color).toBe(`var(--color-course-${colour}-text)`)
  }
 }
 for(const [index,id] of courseIds.entries()){
  const rendered=tiles(titles[index]!)
  expect(rendered).toHaveLength(1)
  courseColours.set(id,rendered[0]!.dataset.courseColor!)
 }
 expect(new Set(courseColours.values()).size).toBe(6)
 expect(new Set(titles.map(title=>tiles(title)[0]!.style.backgroundColor)).size).toBe(6)
 courseIds.forEach((_,index)=>assertCourse(index))
 const assertOtherKinds=()=>{
  for(const [title,kind] of [['配色任务','task'],['配色纪念日','observance']] as const){
   const rendered=tiles(title)
   expect(rendered).toHaveLength(1)
   const tile=rendered[0]!
   expect(tile.dataset.eventKind).toBe(kind)
   expect(tile.hasAttribute('data-course-color')).toBe(false)
   expect(tile.style.backgroundColor).toBe(`var(--color-${kind}-bg)`)
   expect(tile.style.borderColor).toBe(`var(--color-${kind}-border)`)
   expect(tile.style.color).toBe(`var(--color-${kind}-text)`)
  }
 }
 assertOtherKinds()
 host.querySelector<HTMLButtonElement>('[data-calendar-view="dayGridMonth"]')!.click();await settle()
 expect(tiles(titles[0]!)).toHaveLength(2)
 courseIds.forEach((_,index)=>assertCourse(index))
 assertOtherKinds()
 host.querySelector<HTMLButtonElement>('[data-calendar-view="timeGridWeek"]')!.click();await settle()
 for(const [index,date] of ['2026-11-30','2026-12-07','2026-12-14','2026-12-21','2026-12-28','2027-01-04'].entries()){
  calendar.gotoDate(date);await settle()
  expect([...host.querySelectorAll<HTMLElement>('.fc-event[data-event-kind="course"]')].map(tile=>tile.querySelector('.calendar-event-title')?.textContent)).toEqual([titles[index]])
  assertCourse(index)
 }
 // The final teaching week still uses the original identities, including
 // when the same occurrence becomes separate start/end event elements.
 calendar.gotoDate('2027-03-08');await settle()
 courseIds.forEach((_,index)=>assertCourse(index))
 await button('只看起止')
 for(const [index,id] of courseIds.entries()){
  const points=calendar.getEvents().filter(event=>event.extendedProps.entityId===id)
  expect(points.map(event=>event.extendedProps.boundary)).toEqual(['start','end'])
  expect(tiles(titles[index]!)).toHaveLength(2)
  assertCourse(index)
 }
 calendar.gotoDate('2026-11-25');await settle()
 await button('只看起止')
 host.querySelector<HTMLButtonElement>('[data-calendar-view="timeGridDay"]')!.click();await settle()
 assertCourse(2)
 host.querySelector<HTMLButtonElement>('[data-calendar-view="timeGridWeek"]')!.click();await settle()
 assertOtherKinds()
})

it.each(['日历', '设置'])('mounts the global read popup on %s and exposes native unavailability as failure', async page => {
 await button(page)
 const pending = previewXxtSync(['assignments'], false)
 await expect(pending).rejects.toThrow('需要原生应用')
 await settle()
 expect(document.body.querySelector('[aria-labelledby="xxt-read-title"]')).not.toBeNull()
 expect(document.body.querySelector('#xxt-read-status')?.getAttribute('role')).toBe('alert')
 document.body.querySelector<HTMLButtonElement>('.xxt-read-dialog button')!.click()
 await settle()
 expect(document.body.querySelector('.xxt-read-dialog')).toBeNull()
})

it('keeps the browsed date when switching calendar views and returns today only on request',async()=>{
 calendar.gotoDate('2027-03-17');await settle()
 for(const view of ['dayGridMonth','timeGridWeek','timeGridDay']){
  host.querySelector<HTMLButtonElement>(`[data-calendar-view="${view}"]`)!.click();await settle()
  expect(calendar.view.type).toBe(view)
  expect(calendar.getDate().toLocaleDateString('en-CA',{timeZone:'Asia/Shanghai'})).toBe('2027-03-17')
 }
 await button('返回今日')
 expect(calendar.getDate().toLocaleDateString('en-CA',{timeZone:'Asia/Shanghai'})).toBe('2026-11-25')
})

it('opens the actual type chooser from the fourth mobile navigation action without changing page',async()=>{
 await button('任务')
 host.querySelector<HTMLButtonElement>('nav .mobile-create')!.click();await settle()
 expect(host.querySelector('nav [aria-current="page"]')?.textContent).toBe('任务')
 await button('日程')
 expect(host.querySelector('[aria-label="日程编辑"]')).not.toBeNull()
 expect(host.querySelector('nav [aria-current="page"]')?.textContent).toBe('日历')
 expect(data.entities).toEqual([])
})
