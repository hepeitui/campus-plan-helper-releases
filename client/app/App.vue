<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, type Directive } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import FullCalendar from '@fullcalendar/vue3'
import timeGridPlugin from '@fullcalendar/timegrid'
import dayGridPlugin from '@fullcalendar/daygrid'
import interactionPlugin from '@fullcalendar/interaction'
import zhCn from '@fullcalendar/core/locales/zh-cn'
import luxonPlugin from '@fullcalendar/luxon3'
import type { CalendarOptions, EventContentArg, EventInput } from '@fullcalendar/core'
import { loadWorkspace, type EntityKind, type Workspace } from '../shared/native'
import { xxtAutomationStatus } from '../features/sync/xxt-native'
import { activeDueEstimate, dueEstimateDetails, projectWorkspace, taskGroups, taskTimeline } from '../shared/domain/workspace'
import { dateDay, shanghaiDate } from '../shared/domain/academic'
import type { CourseOccurrence } from '../shared/domain/academic'
import { refreshSources } from '../features/sync/refresh'
import { calendarTaskRange, cancelCourseOccurrence, type TaskRange } from '../features/calendar/calendar-actions'
import { taskCalendarEvents } from '../features/tasks/task-calendar'
import { scheduleCalendarEvents } from '../features/calendar/schedule-calendar'
import { holidayCalendarEvents } from '../features/calendar/holiday-calendar'
import { observanceCalendarEvents } from '../features/calendar/observance-calendar'
import { acquireHolidayController } from '../features/sync/holiday-controller'
const { controller: holidays, release: releaseHolidays } = acquireHolidayController()
function resumeHolidays() { if (!schoolControlsWindow && document.visibilityState === 'visible') void holidays.refresh() }
onMounted(() => { if (schoolControlsWindow) return; void holidays.refresh(); document.addEventListener('visibilitychange', resumeHolidays); window.addEventListener('focus', resumeHolidays) })
onBeforeUnmount(() => { document.removeEventListener('visibilitychange', resumeHolidays); window.removeEventListener('focus', resumeHolidays); releaseHolidays() })
import { tasksForList } from '../features/tasks/task-recurrence'
import type { TaskOccurrence } from '../shared/domain/workspace'
import { vDialog } from '../shared/directives/dialog'
import { useWorkspace, type Row } from '../shared/state/workspace'
import EntityEditor from '../shared/components/EntityEditor.vue'
import TaskViews from '../features/tasks/TaskViews.vue'
import SettingsView from '../features/settings/SettingsView.vue'
import FileImportDialog from '../features/import/FileImportDialog.vue'
import FirstRunGuide from './FirstRunGuide.vue'
import SchoolImportControls from '../features/import/SchoolImportControls.vue'
import XxtReadProgressDialog from '../features/sync/XxtReadProgressDialog.vue'
import AppUpdateNotice from '../features/updates/AppUpdateNotice.vue'
import { appUpdates } from '../features/updates/update-controller'
const refreshAppUpdates = () => { void appUpdates.refresh() }
onMounted(() => {
 if (schoolControlsWindow) return
 void appUpdates.start()
 window.addEventListener('focus', refreshAppUpdates)
})
onBeforeUnmount(() => {
 window.removeEventListener('focus', refreshAppUpdates)
 if (!schoolControlsWindow) appUpdates.dispose()
})
import './style.css'

const {workspace,rows,conflicts,busy,error,refresh,resolve,save,adopt}=useWorkspace()
const display=ref<Record<string,boolean>>({})
const onboardingVisible=ref(false)
try { display.value=JSON.parse(localStorage.getItem('campus-planner-display')||'{}') } catch {}
const schoolControlsWindow=typeof window!=='undefined' && new URLSearchParams(window.location.search).has('school-import-controls')
function setDisplay(key:string,value:boolean){display.value={...display.value,[key]:value};localStorage.setItem('campus-planner-display',JSON.stringify(display.value))}
const page=ref<'calendar'|'tasks'|'settings'>('calendar')
type OnboardingPage = 'calendar' | 'tasks' | 'settings'
type OnboardingResult = 'completed' | 'dismissed' | 'interrupted'
const onboardingKey = 'campus-planner-onboarding-dismissed'
let onboardingDismissed = false
try { onboardingDismissed = Boolean(localStorage.getItem(onboardingKey)) } catch {}
let autoGuideAttempted = false
let appMounted = false
let returnPage: typeof page.value = 'calendar'
let returnFocus: HTMLElement | undefined
function tryStartOnboarding(): void {
 if (!appMounted || appDisposed || schoolControlsWindow || !workspace.value || busy.value || onboardingDismissed || autoGuideAttempted) return
 autoGuideAttempted = true
 startOnboarding()
}
function startOnboarding(): void {
 if (appDisposed || !workspace.value || schoolControlsWindow || onboardingVisible.value) return
 returnPage = page.value
 returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : undefined
 onboardingVisible.value = true
}
async function prepareOnboardingPage(target: OnboardingPage): Promise<void> {
 if (appDisposed || !workspace.value || schoolControlsWindow || !onboardingVisible.value) throw new Error('Onboarding workspace unavailable')
 page.value = target
 await nextTick()
 if (appDisposed || !workspace.value || !onboardingVisible.value) throw new Error('Onboarding interrupted')
}
function finishOnboarding(reason: OnboardingResult): void {
 onboardingVisible.value = false
 if (reason === 'interrupted') return
 onboardingDismissed = true
 try { localStorage.setItem(onboardingKey, '1') } catch {}
 page.value = reason === 'completed' ? 'calendar' : returnPage
 void nextTick().then(() => {
  if (appDisposed || onboardingVisible.value) return
  const original = returnFocus
  const target = original?.isConnected && original !== document.body
   ? original
   : page.value === 'settings'
    ? document.querySelector<HTMLElement>('[data-onboarding-replay]')
    : document.querySelector<HTMLElement>('nav [aria-current="page"]')
  target?.focus()
 })
}
watch([workspace, busy], tryStartOnboarding, { flush:'post' })
const editor=ref<{kind:EntityKind;row?:Row;resolution?:boolean;taskRange?:TaskRange;scheduleRange?:{start?:string|null;end?:string|null;selectedDate?:string|null};occurrenceKey?:string}>()
const creation=ref<{range?:TaskRange}>()
function chooseCreation(range?:TaskRange) { if(editor.value)return;calendarDetail.value=undefined;creation.value={range} }
function cancelCreation() { creation.value=undefined;calendar.value?.getApi().unselect() }
function createSelected(kind:'task'|'schedule'|'observance') {
 const range=creation.value?.range
 creation.value=undefined
 if(kind==='schedule') {
  page.value='calendar'
  editor.value={kind,scheduleRange:range?{start:range.start,end:range.due,selectedDate:!range.start?range.date:null}:undefined}
 } else editor.value={kind,taskRange:kind==='observance'?range:range?{date:range.start?null:range.date,start:null,due:range.due??range.start??null}:undefined}
}
const importOpen=ref(false)
const syncingNow=ref(false),syncNotice=ref('')
async function manualSync(){if(syncingNow.value)return;syncingNow.value=true;syncNotice.value='正在刷新节假日和学习通…';try{const results=await refreshSources();await refresh();syncNotice.value=results.map(result=>result.message).join('；')}catch{syncNotice.value='刷新未完成，本机数据未改变'}finally{syncingNow.value=false}}
const calendarCoursesOnly=ref(false)
const calendarTasksOnly=ref(false)
const calendarBoundariesOnly=ref(false)
const calendarObservancesOnly=ref(false)
const readonlyObservance=ref<{title:string;date:string}>()
const calendarDetail=ref<{ row:Row; occurrence:CourseOccurrence; exception?:Row }>()
const calendarActionError=ref('')
function newCalendarEvent(start:string,end?:string,allDay=false) {
 if (editor.value) return
 calendarDetail.value=undefined
 chooseCreation(calendarTaskRange(start,end,allDay))
}
function closeEditor() {
 editor.value=undefined
 calendarDetail.value=undefined
 calendar.value?.getApi().unselect()
}
function openCalendarDetail(id:string,occurrence?:CourseOccurrence,occurrenceKey?:string) {
 const row=rows.value.find(r=>r.entity.id===id)
 if (!row) return
 if(row.entity.kind==='task' || row.entity.kind==='schedule' || row.entity.kind==='observance') {edit(row.entity.kind,row,occurrenceKey);return}
 if(!occurrence) return
 calendarActionError.value=''
 calendarDetail.value={row,occurrence,exception:occurrence.exceptionId?rows.value.find(r=>r.entity.id===occurrence.exceptionId):undefined}
}
function editCalendarDetail() {
 const detail=calendarDetail.value
 if (!detail) return
 editor.value={kind:detail.row.entity.kind,row:detail.row}
}
async function deleteCalendarDetail() {
 const detail=calendarDetail.value
 if (!detail) return
 const title=String(detail.row.payload.title)
 const date=detail.occurrence.date
 if (!confirm(`取消 ${date}「${title}」的这一次课？其他课次不变。`)) return
 calendarActionError.value=''
 try {
  const action=cancelCourseOccurrence(detail.occurrence,detail.exception,crypto.randomUUID())
  if(await save(action.command,action.revision)) calendarDetail.value=undefined
 } catch(cause) { calendarActionError.value=String(cause) }
}
const projection=computed(()=>workspace.value?projectWorkspace(workspace.value):null)
const listTasks=computed(()=>tasksForList(projection.value?.tasks ?? [],new Date()).filter(task=>task.status!=='done'))
const todayTasks=computed(()=>taskGroups(listTasks.value,new Date()).today)
const unscheduledTasks=computed(()=>taskTimeline(listTasks.value).unscheduled)
const calendar=ref<InstanceType<typeof FullCalendar>>()
const calendarTitle=ref(''),view=ref(typeof window!=='undefined'&&window.matchMedia('(max-width: 640px)').matches?'timeGridDay':'timeGridWeek')
const calendarHeight = ref(Math.min(560,Math.max(360,window.innerHeight-350)))
const rangeStart = ref(shanghaiDate(new Date()))
const rangeEnd = ref(shanghaiDate(new Date()))
const teachingWeekLabels = computed(() => (projection.value?.semesters ?? []).map(semester => {
  const week = Math.floor((dateDay(rangeStart.value)-dateDay(semester.week1Monday))/7)+1
  if(view.value==='dayGridMonth') {
    const lastWeek = Math.floor((dateDay(rangeEnd.value)-1-dateDay(semester.week1Monday))/7)+1
    const first = Math.max(1,week), last = Math.min(semester.weekCount,lastWeek)
    return `${semester.name} · ${lastWeek < 1 ? '课表尚未开始' : week > semester.weekCount ? '课表已结束' : first===last ? `第 ${first} 教学周` : `第 ${first}–${last} 教学周`}`
  }
  return `${semester.name} · ${week < 1 ? '课表尚未开始' : week > semester.weekCount ? '课表已结束' : `第 ${week} 教学周`}`
}))
function resizeCalendarViewport() {
  calendarHeight.value = Math.min(560,Math.max(360,window.innerHeight-350))
}
onMounted(() => { if (!schoolControlsWindow) window.addEventListener('resize',resizeCalendarViewport) })
let calendarResizeObserver: ResizeObserver | undefined
let resizeFrame = 0
watch(calendar, instance => {
  calendarResizeObserver?.disconnect()
  if (!instance || !(instance.$el instanceof HTMLElement)) return
  let previousWidth = -1
  calendarResizeObserver = new ResizeObserver(entries => {
    const width = entries[0]?.contentRect.width
    if (width === undefined || width === previousWidth) return
    previousWidth = width
    cancelAnimationFrame(resizeFrame)
    resizeFrame = requestAnimationFrame(() => instance.getApi().updateSize())
  })
  calendarResizeObserver.observe(instance.$el)
}, { flush:'post' })
onBeforeUnmount(() => {
  calendarResizeObserver?.disconnect()
  window.removeEventListener('resize',resizeCalendarViewport)
  cancelAnimationFrame(resizeFrame)
})
const nav=[{id:'calendar',label:'日历',path:'M4 5h16v16H4z M8 3v4m8-4v4M4 10h16'},{id:'tasks',label:'任务',path:'m4 6 2 2 4-4m2 3h8M4 14h4m4 0h8M4 20h4m4 0h8'},{id:'settings',label:'设置',path:'M4 7h16M4 17h16M8 4v6m8 4v6'}] as const
const visibleNav=nav
function edit(kind:EntityKind,row?:Row,occurrenceKey?:string){if(!row && (kind==='task'||kind==='schedule'||kind==='observance')){chooseCreation();return}editor.value={kind,row,occurrenceKey}}
function editTask(task:TaskOccurrence){const row=rows.value.find(r=>r.entity.id===task.entityId);if(row)edit('task',row,task.occurrenceKey)}
function openId(id:string){const row=rows.value.find(r=>r.entity.id===id);if(row)edit(row.entity.kind,row)}
function courseMetadata(course:{teacher?:unknown;location?:unknown;importDetails?:unknown}) {
 const text=(value:unknown):value is string=>typeof value==='string' && !!value.trim()
 const normalize=(value:string)=>value.replace(/\s+/g,' ').trim()
 const original=text(course.importDetails)?course.importDetails:''
 const normalized=normalize(original)
 const extra=[course.teacher,course.location].filter(text).filter(value=>!normalized.includes(normalize(value)))
 return [original,...extra.filter((value,index,values)=>values.findIndex(other=>normalize(other)===normalize(value))===index)].filter(Boolean).join(' · ')
}
const courseCalendarEvents=computed(()=> (projection.value?.occurrences??[]).flatMap<EventInput>(o=>{
 const details={entityId:o.courseId,occurrence:o,metadata:courseMetadata(o)}
 if(calendarBoundariesOnly.value) return (['start','end'] as const).filter(boundary=>Date.parse(o[boundary])>=Date.parse(rangeStart.value) && Date.parse(o[boundary])<Date.parse(rangeEnd.value)).map(boundary=>({
  id:`${o.id}/${boundary}`,title:o.title,start:o[boundary],classNames:['course-event','calendar-point'],extendedProps:{...details,boundary,actualTime:`${boundary==='start'?'开始':'结束'} ${o[boundary].slice(11,16)}`}
 }))
 return [{id:o.id,title:o.title,start:o.start,end:o.end,classNames:['course-event'],extendedProps:{...details,actualTime:`${o.start.slice(11,16)}–${o.end.slice(11,16)}`}}]
}))
function updateCalendarEventDetails(el:HTMLElement, info:Pick<EventContentArg,'event'|'timeText'>) {
 const details=[info.event.title,info.event.extendedProps.actualTime || info.timeText,info.event.extendedProps.metadata,info.event.extendedProps.location].filter(Boolean).join(' / ')
 el.title=details
 el.setAttribute('aria-label',details)
}
const vCalendarEventDetails:Directive<HTMLElement,EventContentArg>={
 updated(el,{value}) { const event=el.closest<HTMLElement>('.fc-event');if(event)updateCalendarEventDetails(event,value) },
}
const options=computed<CalendarOptions>(()=>({
 plugins:[timeGridPlugin,dayGridPlugin,interactionPlugin,luxonPlugin],timeZone:'Asia/Shanghai',locale:zhCn,initialView:view.value,views:{dayGridMonth:{dayMaxEvents:2,moreLinkClick:'popover',eventDisplay:'block',dayHeaderFormat:{weekday:'short'}}},headerToolbar:false,firstDay:1,allDaySlot:true,nowIndicator:true,height:calendarHeight.value,handleWindowResize:true,scrollTime:calendarBoundariesOnly.value?'00:00:00':'08:00:00',slotMinTime:'00:00:00',slotMaxTime:'24:00:00',slotDuration:'00:30:00',snapDuration:'00:30:00',slotLabelInterval:'01:00:00',slotLabelFormat:{hour:'2-digit',minute:'2-digit',hour12:false},dayHeaderFormat:{weekday:'short',month:'numeric',day:'numeric'},selectable:true,selectMinDistance:8,editable:false,selectAllow:info=>info.start.getTime()!==info.end.getTime(),
 slotEventOverlap:false,eventMaxStack:2,moreLinkClick:'popover',eventMinHeight:44,eventShortHeight:44,
 // FullCalendar needs a layout span for points; never turn a missing end into an hour-long block.
 defaultTimedEventDuration:'00:00:01',
 eventOrder:'holidayOrder,start,-duration,allDay,title',eventOrderStrict:true,
 events:[...(!calendarTasksOnly.value && !calendarCoursesOnly.value && !calendarBoundariesOnly.value && holidays.state.value.enabled ? holidayCalendarEvents(holidays.state.value.holidays,{start:rangeStart.value,end:rangeEnd.value}) : []),...(!calendarTasksOnly.value && !calendarCoursesOnly.value ? observanceCalendarEvents(projection.value?.observances??[],{range:{start:rangeStart.value,end:rangeEnd.value},boundariesOnly:calendarBoundariesOnly.value}) : []),...(!calendarTasksOnly.value && !calendarObservancesOnly.value ? courseCalendarEvents.value : []),...(!calendarTasksOnly.value && !calendarObservancesOnly.value ? scheduleCalendarEvents(projection.value?.schedules??[],{range:{start:rangeStart.value,end:rangeEnd.value},boundariesOnly:calendarBoundariesOnly.value}) : []),...(!calendarCoursesOnly.value && !calendarObservancesOnly.value ? taskCalendarEvents(projection.value?.tasks??[],{range:{start:rangeStart.value,end:rangeEnd.value},boundariesOnly:calendarBoundariesOnly.value}) : [])],
 dateClick:info=>newCalendarEvent(info.dateStr,undefined,info.allDay),
 select:info=>newCalendarEvent(info.startStr,info.endStr,info.allDay),
 eventClick:info=>{if(info.event.extendedProps.holiday)readonlyObservance.value={title:info.event.title,date:info.event.startStr.slice(0,10)};else openCalendarDetail(String(info.event.extendedProps.entityId),info.event.extendedProps.occurrence,info.event.extendedProps.occurrenceKey)},
 eventDidMount:info=>{
   updateCalendarEventDetails(info.el,info)
   info.el.tabIndex=0
   info.el.setAttribute('role','button')
   info.el.addEventListener('keydown',event=>{if(event.key==='Enter'||event.key===' '){event.preventDefault();if(info.event.extendedProps.holiday)readonlyObservance.value={title:info.event.title,date:info.event.startStr.slice(0,10)};else openCalendarDetail(String(info.event.extendedProps.entityId),info.event.extendedProps.occurrence,info.event.extendedProps.occurrenceKey)}})
 },
 datesSet:info=>{calendarTitle.value=info.view.title;rangeStart.value=shanghaiDate(info.view.activeStart);rangeEnd.value=shanghaiDate(info.view.activeEnd)},
}))
function setView(value:string){view.value=value;calendar.value?.getApi().changeView(value,new Date())}
function move(direction:number){if(direction===0)calendar.value?.getApi().today();else if(direction<0)calendar.value?.getApi().prev();else calendar.value?.getApi().next()}
async function chooseVersion(entity:NonNullable<typeof workspace.value>['entities'][number],index:number){const version=entity.versions[index];if(!version)return;if(confirm('将以这个候选版本解决冲突，其他候选的因果记录会被合并。'))await resolve({id:entity.id,kind:entity.kind,deleted:version.deleted,payload:version.payload},entity.revision)}
function mergeVersion(entity:NonNullable<typeof workspace.value>['entities'][number],index:number) {
 const version=entity.versions[index]
 if(!version || version.deleted || !version.payload)return
 editor.value={kind:entity.kind,row:{entity:{...entity},payload:version.payload},resolution:true}
}
onMounted(async() => {
 if (schoolControlsWindow) return
 appMounted = true
 await refresh()
 if (appDisposed) return
 tryStartOnboarding()
})
let unlistenXxt: UnlistenFn | undefined
let appDisposed = false
let foregroundLoading = false
async function resumeNativeWorkspace() {
 if (schoolControlsWindow || !isTauri() || document.visibilityState !== 'visible' || appDisposed || foregroundLoading) return
 foregroundLoading = true
 const id = workspace.value?.workspaceId
 try {
  const value = await loadWorkspace(id ?? '')
  const current = workspace.value
  if (!appDisposed && (current?.workspaceId === id) && (!current || (value.workspaceId === current.workspaceId && value.workspaceRevision >= current.workspaceRevision))) adopt(value)
  await xxtAutomationStatus(value.workspaceId)
 } catch (cause) { if (!appDisposed) syncNotice.value = `前台恢复读取失败，请重新读取：${String(cause)}` }
 finally { foregroundLoading = false }
}
onMounted(() => {
 if (schoolControlsWindow || !isTauri()) return
 document.addEventListener('visibilitychange', resumeNativeWorkspace)
 window.addEventListener('focus', resumeNativeWorkspace)
 void listen<{workspace:Workspace}>('xxt-sync-updated', ({payload}) => {
  const current = workspace.value
  if (!appDisposed && current && payload.workspace.workspaceId === current.workspaceId && payload.workspace.workspaceRevision >= current.workspaceRevision) adopt(payload.workspace)
 }).then(unlisten => { if (appDisposed) unlisten(); else unlistenXxt = unlisten })
 .catch(() => { syncNotice.value = '学习通自动更新监听不可用，请手动刷新本机数据。' })
})
onBeforeUnmount(() => { document.removeEventListener('visibilitychange', resumeNativeWorkspace); window.removeEventListener('focus', resumeNativeWorkspace); appMounted = false; appDisposed = true; unlistenXxt?.() })
watch(() => workspace.value?.workspaceId, () => { onboardingVisible.value = false; closeEditor(); creation.value=undefined; importOpen.value = false })
</script>

<template>
<SchoolImportControls v-if="schoolControlsWindow"/>
<div v-else class="app-shell">
<aside class="rail"><a class="brand" href="#calendar" aria-label="学程首页" @click.prevent="page='calendar'"><svg viewBox="0 0 32 32" aria-hidden="true"><path d="M5 7h9v19H5zM18 7h9v19h-9M10 3v8M22 3v8M5 16h9M18 16h9"/></svg><span>学程</span></a><nav aria-label="主要导航"><button v-for="item in visibleNav" :key="item.id" :title="item.label" :aria-current="page===item.id?'page':undefined" @click="page=item.id"><svg viewBox="0 0 24 24" aria-hidden="true"><path :d="item.path"/></svg><span>{{item.label}}</span></button></nav><span class="rail-caption">Campus<br>Planner</span></aside>
<main class="canvas"><header class="workspace-bar"><span class="product-name">学程 <small>Campus Planner</small></span><span class="workspace-label">本地工作区 <span v-if="workspace">{{workspace.workspaceId.slice(0,8)}}</span></span><span class="local-state">{{busy?'正在保存 / 读取工作区':'工作区数据保存在本机'}}</span></header>
<div class="title-row"><div><h1>{{nav.find(n=>n.id===page)?.label}}</h1><p class="muted">{{page==='calendar'?'按教学周安排课程，也为自己的时间留一格。':page==='tasks'?'从一件事开始，按自己的节奏推进。':'管理当前工作区，在「导出与导入」迁移完整记录。'}}</p></div></div>
<p v-if="error" class="error-notice" role="alert">{{error}} <button :disabled="busy" @click="refresh">重新读取</button></p>
<AppUpdateNotice/>
<p v-if="!workspace" class="empty-panel" role="status">{{busy?'正在打开本机工作区…':'无法打开本机数据库。请通过原生应用运行，然后重新读取。'}} <button :disabled="busy" @click="refresh">重新读取</button></p>
<template v-else>
<button v-if="(conflicts.length || projection?.missingParents.length || projection?.invalid.length) && page!=='settings'" class="attention-row" @click="page='settings'">数据需要检查：{{conflicts.length}} 项版本冲突。前往设置处理</button>
<template v-if="page==='calendar'">
<div class="calendar-tools">
  <div class="date-nav"><button aria-label="上一时段" @click="move(-1)">‹</button><button @click="move(0)">今天</button><button aria-label="下一时段" @click="move(1)">›</button><h2>{{calendarTitle}}</h2></div>
  <div class="calendar-actions"><div class="segmented" aria-label="日历时段"><button v-for="v in [{id:'timeGridDay',label:'今日'},{id:'timeGridWeek',label:'本周'},{id:'dayGridMonth',label:'本月'}]" :key="v.id" :data-calendar-view="v.id" :aria-pressed="view===v.id" @click="setView(v.id)">{{v.label}}</button></div><div class="segmented" aria-label="日历内容"><button :aria-pressed="!calendarCoursesOnly&&!calendarTasksOnly&&!calendarObservancesOnly" @click="calendarCoursesOnly=false;calendarTasksOnly=false;calendarObservancesOnly=false">全部</button><button v-if="display.calendarCourses!==false" :aria-pressed="calendarCoursesOnly" @click="calendarCoursesOnly=true;calendarTasksOnly=false;calendarObservancesOnly=false">课程与日程</button><button v-if="display.calendarTasks!==false" :aria-pressed="calendarTasksOnly" @click="calendarCoursesOnly=false;calendarTasksOnly=true;calendarObservancesOnly=false">任务</button><button :aria-pressed="calendarObservancesOnly" @click="calendarCoursesOnly=false;calendarTasksOnly=false;calendarObservancesOnly=true">节日与纪念日</button></div><button :aria-pressed="calendarBoundariesOnly" @click="calendarBoundariesOnly=!calendarBoundariesOnly">只看起止</button><button :disabled="syncingNow" @click="manualSync">{{syncingNow?'同步中…':'刷新同步'}}</button><button v-if="display.schoolImport!==false" data-onboarding="import" @click="importOpen=true">导入课表</button><button @click="chooseCreation()">新建安排</button></div>
</div>
<p v-if="syncNotice" class="muted" role="status">{{syncNotice}}</p>
<p class="muted teaching-week" aria-live="polite">{{teachingWeekLabels.length ? teachingWeekLabels.join('；') : '尚未导入课表；导入时设置第一教学周周一即可显示教学周'}}</p>
<p v-if="projection?.courses.length" class="muted teaching-week">课程块空间有限时，点按课程查看完整信息。</p>
<p v-if="calendarBoundariesOnly" class="muted">仅显示课程、日程的开始与结束，以及任务已有的开始与截止；不补造缺失时间，不显示全天日期或节日。</p>
<section class="calendar-sheet" data-onboarding="calendar" aria-label="课程与日程"><FullCalendar ref="calendar" :options="options"><template #eventContent="arg"><strong v-calendar-event-details="arg" class="calendar-event-title">{{arg.event.title}}</strong><span v-if="arg.event.extendedProps.actualTime || arg.timeText" class="calendar-event-time">{{arg.event.extendedProps.actualTime || arg.timeText}}</span><small v-if="!arg.event.extendedProps.estimated && (arg.event.extendedProps.metadata || arg.event.extendedProps.location)" class="calendar-event-meta">{{arg.event.extendedProps.metadata || arg.event.extendedProps.location}}</small></template></FullCalendar></section>
<div v-if="unscheduledTasks.length" class="calendar-unscheduled" aria-label="未安排任务"><strong>未安排任务</strong><button v-for="task in unscheduledTasks" :key="task.id" @click="editTask(task)">{{task.title}}</button></div>
<div class="calendar-bottom">
  <section>
    <header><h2>今天的任务</h2><button @click="chooseCreation()">新建安排</button></header>
    <p v-if="!todayTasks.length" class="empty-row">今天没有已安排任务。</p>
    <button v-for="t in todayTasks.slice(0,4)" :key="t.id" class="settings-row" :title="dueEstimateDetails(t)" @click="editTask(t)">{{t.title}}<small>{{activeDueEstimate(t)?'预计 · ':''}}{{t.due?new Date(t.due).toLocaleString('zh-CN',{timeZone:'Asia/Shanghai'}):t.start?new Date(t.start).toLocaleString('zh-CN',{timeZone:'Asia/Shanghai'}):t.date?`${t.date} 全天`:'未安排截止时间'}}</small></button>
    <button @click="page='tasks'">查看全部任务</button>
  </section>
</div>
</template>
<TaskViews v-else-if="page==='tasks'" :tasks="projection?.tasks ?? []" @edit="(row,key)=>edit('task',row,key)" @create="edit('task')"/>
<SettingsView v-else :display="display" @display-change="setDisplay" @edit="edit" @restart-onboarding="startOnboarding" @import-timetable="importOpen=true"><template #data-check>
<section class="messages" aria-label="数据检查"><h2>待处理冲突 <span class="count">{{conflicts.length}}</span></h2><p v-if="!conflicts.length" class="empty-row">没有版本冲突。</p><article v-for="entity in conflicts" :key="entity.id" class="conflict"><h3>{{entity.kind}} / {{entity.id}}</h3><p class="muted">未选择任何候选。请核对后明确保留一个版本，或选择候选作为草稿，合并编辑后再保存解决冲突。</p><div v-for="(version,i) in entity.versions" :key="version.versionId" class="version"><p>{{version.deleted?'此版本已删除':version.payload?.title || version.payload?.name || '内容版本'}}</p><dl v-if="version.payload"><template v-for="(value,key) in version.payload" :key="key"><dt>{{key}}</dt><dd>{{typeof value==='object'?JSON.stringify(value):value}}</dd></template></dl><button :disabled="busy" @click="chooseVersion(entity,i)">保留此版本{{version.deleted?'（删除）':''}}</button><button v-if="!version.deleted && version.payload" :disabled="busy" @click="mergeVersion(entity,i)">以此版本合并编辑</button></div></article><h2>关联缺失</h2><p v-for="item in projection?.missingParents" :key="item.entity.id" class="attention-row">{{item.entity.kind}}：关联 {{item.parentId}} 不可用（{{item.reason}}），内容已保留，不生成相关课次。<button @click="openId(item.entity.id)">编辑</button></p><p v-if="!projection?.missingParents.length" class="empty-row">没有缺失的关联。</p><p v-for="item in projection?.invalid" :key="item.entity.id" role="alert">{{item.message}}</p></section>
</template></SettingsView>
</template>
</main>
<FirstRunGuide v-if="!schoolControlsWindow && workspace && onboardingVisible" :prepare-page="prepareOnboardingPage" :school-import-enabled="display.schoolImport!==false" @close="finishOnboarding"/>
<div v-if="calendarDetail && !editor" v-dialog class="dialog-backdrop" @click.self="calendarDetail=undefined" @keydown.esc="calendarDetail=undefined">
 <section class="dialog calendar-detail" role="dialog" aria-modal="true" aria-labelledby="calendar-detail-title" data-calendar-detail>
  <header><h2 id="calendar-detail-title">{{calendarDetail.row.payload.title}}</h2><button aria-label="关闭日历详情" @click="calendarDetail=undefined">关闭</button></header>
<p>{{calendarDetail.occurrence.date}}</p>
<p>开始：{{calendarDetail.occurrence.start}} 结束：{{calendarDetail.occurrence.end}}</p>
  <p v-if="calendarDetail.row.payload.location">地点：{{calendarDetail.row.payload.location}}</p>
  <p v-if="calendarDetail.row.payload.teacher">教师：{{calendarDetail.row.payload.teacher}}</p>
  <p v-if="calendarDetail.row.payload.importDetails">{{calendarDetail.row.payload.importDetails}}</p>
  <p v-if="calendarDetail.row.payload.notes">{{calendarDetail.row.payload.notes}}</p>
  <p v-if="error || calendarActionError" role="alert">{{calendarActionError || error}}</p>
<footer><button data-calendar-edit :disabled="busy" @click="editCalendarDetail">编辑课程</button><button data-calendar-delete class="danger" :disabled="busy" @click="deleteCalendarDetail">取消本次课</button></footer>
 </section>
</div>
<div v-if="readonlyObservance" v-dialog class="dialog-backdrop" @click.self="readonlyObservance=undefined" @keydown.esc="readonlyObservance=undefined"><section class="dialog calendar-detail" role="dialog" aria-modal="true" aria-label="节日与纪念日详情"><header><h2>{{readonlyObservance.title}}</h2><button @click="readonlyObservance=undefined">关闭</button></header><p>{{readonlyObservance.date}}</p><p class="muted">来自节假日订阅，只读</p></section></div>
<div v-if="creation" v-dialog class="dialog-backdrop" @click.self="cancelCreation" @keydown.esc="cancelCreation"><section class="dialog" role="dialog" aria-modal="true" aria-labelledby="creation-title"><header><h2 id="creation-title">新建安排</h2><button aria-label="关闭类型选择" @click="cancelCreation">关闭</button></header><div class="editor-form"><button @click="createSelected('task')"><strong>任务</strong><p>截止前完成，不持续占用时间</p></button><button @click="createSelected('schedule')"><strong>日程</strong><p>开始到结束持续占用时间</p></button><button @click="createSelected('observance')"><strong>节日与纪念日</strong><p>只记录名称和日期，不设置时间或完成状态</p></button><footer class="full"><button @click="cancelCreation">取消</button></footer></div></section></div>
<EntityEditor v-if="editor" :key="editor.row?.entity.id ?? editor.kind" :kind="editor.kind" :row="editor.row" :resolution="editor.resolution" :task-range="editor.taskRange" :schedule-range="editor.scheduleRange" :occurrence-key="editor.occurrenceKey" @close="closeEditor"/><FileImportDialog v-if="importOpen" @close="importOpen=false"/>
<XxtReadProgressDialog/>
</div>
</template>

<style scoped>
.calendar-sheet :deep(.fc-event-main) { min-width:0; }
.calendar-sheet :deep(.calendar-event-title),.calendar-sheet :deep(.calendar-event-time),.calendar-sheet :deep(.calendar-event-meta) { display:block; white-space:normal; overflow-wrap:anywhere; line-height:1.25; }
.calendar-sheet :deep(.calendar-event-title) { font-weight:650; }
.calendar-sheet :deep(.calendar-event-time) { font-variant-numeric:tabular-nums; font-size:11px; }
.calendar-sheet :deep(.calendar-event-meta) { font-size:12px; }
.calendar-sheet :deep(.fc-dayGridMonth-view .fc-daygrid-event) { display:block; }
.calendar-sheet :deep(.fc-dayGridMonth-view .fc-daygrid-event .fc-event-main) { display:grid; gap:2px; padding:3px; }
.calendar-sheet :deep(.fc-timegrid-slot) { height:32px; }
.calendar-sheet :deep(.fc-timegrid-event:not(.calendar-point) .fc-event-main) { display:flex; flex-direction:column; height:100%; min-height:0; box-sizing:border-box; padding:2px 3px; }
.calendar-sheet :deep(.fc-timegrid-event:not(.calendar-point) .calendar-event-title) { display:-webkit-box; -webkit-box-orient:vertical; -webkit-line-clamp:2; overflow:hidden; flex:none; }
.calendar-sheet :deep(.fc-timegrid-event:not(.calendar-point) .calendar-event-time) { flex:none; }
.calendar-sheet :deep(.fc-timegrid-event:not(.calendar-point) .calendar-event-meta) { min-height:0; overflow:auto; scrollbar-width:thin; }
.calendar-sheet :deep(.fc-more-popover .fc-popover-body) { max-height: 260px; overflow-y: auto; max-width: min(320px, calc(100vw - 32px)); }
.calendar-detail button { min-height:44px; min-width:44px; }
.calendar-detail footer { display:flex; flex-wrap:wrap; gap:12px; margin-top:24px; }
.calendar-detail p { overflow-wrap:anywhere; }
.calendar-sheet :deep(.fc-event:focus-visible) { outline:3px solid #1d5fbf; outline-offset:2px; }
.calendar-unscheduled { display:flex; align-items:center; flex-wrap:wrap; gap:8px; margin-bottom:12px; }
.calendar-unscheduled button { min-height:44px; }
.calendar-sheet :deep(.fc-event) { min-height:44px; }
.calendar-sheet :deep(.fc-timegrid-event) { min-height:0; overflow:hidden; }
.calendar-sheet :deep(.fc-timegrid-event.calendar-point .fc-event-main) { display:flex; flex-direction:column; gap:2px; padding:2px 3px; }
.calendar-sheet :deep(.fc-timegrid-event.calendar-point strong) { overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
.calendar-sheet :deep(.fc-timegrid-event.calendar-point .calendar-event-time) { flex-shrink:0; white-space:nowrap; }
.calendar-sheet :deep(.fc-timegrid-more-link) { min-height:44px; cursor:pointer; }
.calendar-bottom { grid-template-columns:minmax(0,1fr); }
.calendar-sheet :deep(.fc-highlight) { background:rgba(29,95,191,.24); }
.calendar-sheet :deep(.fc-timegrid .fc-highlight) { background:rgba(29,95,191,.34); }
</style>
