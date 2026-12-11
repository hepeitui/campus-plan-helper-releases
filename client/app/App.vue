<script setup lang="ts">
/*
 * 装配日历、任务、设置及教务操作浮窗，协调创建、编辑、导入和冲突处理。
 * 通过工作区投影与各功能控制器连接界面；引导和原生恢复各自管理生命周期，
 * 业务保存仍走工作区命令，切换工作区时清理尚未提交的界面草稿。
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import FullCalendar from '@fullcalendar/vue3'
import type { EntityKind } from '../shared/domain/contracts'
import { activeDueEstimate, dueEstimateDetails, projectWorkspace } from '../shared/domain/workspace'
import type { CourseOccurrence } from '../shared/domain/academic'
import { refreshSources } from '../features/sync/refresh'
import { calendarTaskRange, cancelCourseOccurrence, type TaskRange } from '../features/calendar/calendar-actions'
import { acquireHolidayController } from '../features/sync/holiday-controller'
import { useCalendarWorkspace } from '../features/calendar/calendar-workspace'
import { useNativeWorkspaceLifecycle } from './workspace-lifecycle'
import { useAppOnboarding, type OnboardingPage } from './onboarding'
const { controller: holidays, release: releaseHolidays } = acquireHolidayController()
// 主窗口回到前台且页面可见时，刷新节日数据。
function resumeHolidays() { if (!schoolControlsWindow && document.visibilityState === 'visible') void holidays.refresh() }
// 主窗口挂载时读取节日，并监听文档可见性与窗口焦点。
onMounted(() => { if (schoolControlsWindow) return; void holidays.refresh(); document.addEventListener('visibilitychange', resumeHolidays); window.addEventListener('focus', resumeHolidays) })
// 卸载时取消节日刷新监听，并归还共享控制器的使用权。
onBeforeUnmount(() => { document.removeEventListener('visibilitychange', resumeHolidays); window.removeEventListener('focus', resumeHolidays); releaseHolidays() })
import type { TaskOccurrence } from '../shared/domain/workspace'
import { vDialog } from '../shared/directives/dialog'
import { useWorkspace, type Row } from '../shared/state/workspace'
import EntityEditor from '../features/editor/EntityEditor.vue'
import TaskViews from '../features/tasks/TaskViews.vue'
import SettingsView from '../features/settings/SettingsView.vue'
import FileImportDialog from '../features/import/FileImportDialog.vue'
import FirstRunGuide from './FirstRunGuide.vue'
import SchoolImportControls from '../features/import/SchoolImportControls.vue'
import XxtReadProgressDialog from '../features/sync/XxtReadProgressDialog.vue'
import AppUpdateNotice from '../features/updates/AppUpdateNotice.vue'
import AppUpdateSettings from '../features/updates/AppUpdateSettings.vue'
import { appUpdates } from '../features/updates/update-controller'
// 窗口重新获得焦点时，查询应用更新。
const refreshAppUpdates = () => { void appUpdates.refresh() }
// 在主窗口启动更新检查，并监听之后的窗口聚焦。
onMounted(() => {
 if (schoolControlsWindow) return
 void appUpdates.start()
 window.addEventListener('focus', refreshAppUpdates)
})
// 移除聚焦检查，并在主窗口卸载时释放应用更新控制器。
onBeforeUnmount(() => {
 window.removeEventListener('focus', refreshAppUpdates)
 if (!schoolControlsWindow) appUpdates.dispose()
})
import './style.css'
import { useI18n } from '../i18n'
const { t, locale } = useI18n()
const nativeShell = isTauri()

const {workspace,rows,conflicts,busy,error,refresh,resolve,save,adopt}=useWorkspace()
const display=ref<Record<string,boolean>>({})
try { display.value=JSON.parse(localStorage.getItem('campus-planner-display')||'{}') } catch {}
const schoolControlsWindow=typeof window!=='undefined' && new URLSearchParams(window.location.search).has('school-import-controls')
// 更新指定的显示开关，并把整组偏好记到本机。
function setDisplay(key:string,value:boolean){display.value={...display.value,[key]:value};localStorage.setItem('campus-planner-display',JSON.stringify(display.value))}
const page=ref<OnboardingPage>('calendar')
const editor=ref<{kind:EntityKind;row?:Row;resolution?:boolean;taskRange?:TaskRange;scheduleRange?:{start?:string|null;end?:string|null;selectedDate?:string|null};occurrenceKey?:string}>()
const creation=ref<{range?:TaskRange}>()
// 没有打开的编辑器时，保留日历选区并让用户选择创建类型。
function chooseCreation(range?:TaskRange) { if(editor.value)return;calendarDetail.value=undefined;creation.value={range} }
// 关闭类型选择框，同时清空日历选区。
function cancelCreation() { creation.value=undefined;clearSelection() }
// 按所选类型打开编辑器，并把选区转成该类型接受的日期或时间字段。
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
// 防止重复发起手动同步；刷新数据源后重读工作区并显示同步结果。
async function manualSync(){if(syncingNow.value)return;syncingNow.value=true;syncNotice.value=t('refresh.running');try{const results=await refreshSources();await refresh();syncNotice.value=results.map(result=>result.message).join('；')}catch{syncNotice.value=t('refresh.failed')}finally{syncingNow.value=false}}
const { ready }=useNativeWorkspaceLifecycle({schoolControlsWindow,workspace,refresh,adopt,syncNotice})
const { onboardingVisible, startOnboarding, prepareOnboardingPage, finishOnboarding }=useAppOnboarding({
 workspace,busy,page,ready,schoolControlsWindow,
})
const readonlyObservance=ref<{title:string;date:string}>()
const calendarDetail=ref<{ row:Row; occurrence:CourseOccurrence; exception?:Row }>()
const calendarActionError=ref('')
// 把日历点选或拖选转换为创建弹窗可用的日期范围。
function newCalendarEvent(start:string,end?:string,allDay=false) {
 if (editor.value) return
 calendarDetail.value=undefined
 chooseCreation(calendarTaskRange(start,end,allDay))
}
// 关闭编辑器和课程详情，并取消当前日历选区。
function closeEditor() {
 editor.value=undefined
 calendarDetail.value=undefined
 clearSelection()
}
// 根据事件关联的实体打开编辑器或课程课次详情，保留已有的调停课记录。
function openCalendarDetail(id:string,occurrence?:CourseOccurrence,occurrenceKey?:string) {
 const row=rows.value.find(r=>r.entity.id===id)
 if (!row) return
 if(row.entity.kind==='task' || row.entity.kind==='schedule' || row.entity.kind==='observance') {edit(row.entity.kind,row,occurrenceKey);return}
 if(!occurrence) return
 calendarActionError.value=''
 calendarDetail.value={row,occurrence,exception:occurrence.exceptionId?rows.value.find(r=>r.entity.id===occurrence.exceptionId):undefined}
}
// 从课次详情打开所属课程的编辑器，而不是只编辑本次课。
function editCalendarDetail() {
 const detail=calendarDetail.value
 if (!detail) return
 editor.value={kind:detail.row.entity.kind,row:detail.row}
}
// 经用户确认后保存本次停课例外，写入成功才关闭详情。
async function deleteCalendarDetail() {
 const detail=calendarDetail.value
 if (!detail) return
 const title=String(detail.row.payload.title)
 const date=detail.occurrence.date
 if (!confirm(t('calendar.confirm-cancel-occurrence',{date,title}))) return
 calendarActionError.value=''
 try {
  const action=cancelCourseOccurrence(detail.occurrence,detail.exception,crypto.randomUUID())
  if(await save(action.command,action.revision)) calendarDetail.value=undefined
 } catch(cause) { calendarActionError.value=String(cause) }
}
// 把当前工作区转换为日历和任务页可用的数据，没有快照时返回空值。
const projection=computed(()=>workspace.value?projectWorkspace(workspace.value):null)
const consumedCalendarTouches = new WeakSet<Event>()
const {
 calendar, calendarTitle, view,
 calendarCoursesOnly, calendarTasksOnly, calendarBoundariesOnly, calendarObservancesOnly,
 teachingWeekLabels, todayTasks, unscheduledTasks,
 options, setView, move, calendarEventKind, vCalendarEventDetails, clearSelection,
}=useCalendarWorkspace({
 projection,
 holidays:holidays.state,
 ignoreInteraction:event=>event != null && consumedCalendarTouches.has(event),
 schoolControlsWindow,
 onCreate:newCalendarEvent,
 onOpen:openCalendarDetail,
 // 把不可编辑的节日信息交给只读详情弹窗。
 onReadonlyObservance:value=>{readonlyObservance.value=value},
})
const calendarPeriods = [
 { id:'timeGridDay', key:'today' },
 { id:'timeGridWeek', key:'week' },
 { id:'dayGridMonth', key:'month' },
] as const
type CalendarPanel = 'period' | 'display'
const phoneLayout = window.matchMedia('(max-width: 640px)')
const isPhone = ref(phoneLayout.matches)
const mobilePanel = ref<CalendarPanel>()
let panelTrigger: HTMLButtonElement | undefined
function closeCalendarPanel(restoreFocus = false) {
 if (restoreFocus) panelTrigger?.focus()
 mobilePanel.value = undefined
 panelTrigger = undefined
}
function toggleCalendarPanel(panel: CalendarPanel, event: MouseEvent) {
 if (mobilePanel.value === panel) { closeCalendarPanel(); return }
 mobilePanel.value = panel
 panelTrigger = event.currentTarget as HTMLButtonElement
 const panelId = panelTrigger.getAttribute('aria-controls')!
 void nextTick(() => {
  if (mobilePanel.value === panel) document.getElementById(panelId)?.querySelector('button')?.focus()
 })
}
function closeCalendarPanelOutside(event: PointerEvent) {
 if (mobilePanel.value && event.target instanceof Element && !event.target.closest('[data-calendar-panel]')) closeCalendarPanel()
}
function selectCalendarPeriod(value: string) {
 const fromDate = mobilePanel.value === 'period'
 setView(value, fromDate)
 if (fromDate) closeCalendarPanel(true)
}
function moveFromDate(direction: number) {
 move(direction)
 closeCalendarPanel(true)
}
function updatePhoneLayout() {
 isPhone.value = phoneLayout.matches
 closeCalendarPanel()
}
onMounted(() => {
 if (schoolControlsWindow) return
 window.addEventListener('pointerdown', closeCalendarPanelOutside)
 phoneLayout.addEventListener('change', updatePhoneLayout)
})
onBeforeUnmount(() => {
 window.removeEventListener('pointerdown', closeCalendarPanelOutside)
 phoneLayout.removeEventListener('change', updatePhoneLayout)
})
watch(page, () => closeCalendarPanel())

let calendarTouch: { id: number; x: number; y: number; axis?: 'x' | 'y' } | undefined
function startCalendarTouch(event: TouchEvent) {
 const touch = event.touches[0]
 const overControl = event.target instanceof Element && event.target.closest('.fc-popover,.fc-more-link')
 calendarTouch = isPhone.value && !overControl && event.touches.length === 1 && touch
  ? { id: touch.identifier, x: touch.clientX, y: touch.clientY }
  : undefined
}
function trackCalendarTouch(event: TouchEvent) {
 const touch = event.touches[0]
 if (!calendarTouch || calendarTouch.axis || touch?.identifier !== calendarTouch.id) return
 const x = Math.abs(touch.clientX - calendarTouch.x), y = Math.abs(touch.clientY - calendarTouch.y)
 if (Math.max(x, y) >= 12) calendarTouch.axis = x > y * 1.25 ? 'x' : 'y'
}
function endCalendarTouch(event: TouchEvent) {
 const start = calendarTouch, touch = event.changedTouches[0]
 calendarTouch = undefined
 if (!start || start.axis === 'y' || touch?.identifier !== start.id) return
 const x = touch.clientX - start.x, y = touch.clientY - start.y
 if (Math.abs(x) < 48 || Math.abs(x) <= Math.abs(y) * 1.25) return
 // 先让 FullCalendar 完成触摸清理，再切换日期；同一次滑动不触发点选。
 consumedCalendarTouches.add(event)
 event.preventDefault()
 void nextTick(() => move(x < 0 ? 1 : -1))
}
function cancelCalendarTouch(event: TouchEvent) {
 if (calendarTouch) consumedCalendarTouches.add(event)
 calendarTouch = undefined
}
// 根据当前语言生成侧栏三个页面的名称及图标。
const nav=computed(()=>[{id:'calendar',label:t('nav.calendar'),path:'M4 5h16v16H4z M8 3v4m8-4v4M4 10h16'},{id:'tasks',label:t('nav.tasks'),path:'m4 6 2 2 4-4m2 3h8M4 14h4m4 0h8M4 20h4m4 0h8'},{id:'settings',label:t('nav.settings'),path:'M4 7h16M4 17h16M8 4v6m8 4v6'}] as const)
const creationTypes = [
 { kind:'task', key:'task' },
 { kind:'schedule', key:'schedule' },
 { kind:'observance', key:'holiday' },
] as const
// 打开对应实体的编辑器；没有现有记录的常见安排先进入类型选择。
function edit(kind:EntityKind,row?:Row,occurrenceKey?:string){if(!row && (kind==='task'||kind==='schedule'||kind==='observance')){chooseCreation();return}editor.value={kind,row,occurrenceKey}}
// 找到任务的原始记录，并把单次标识传给编辑器。
function editTask(task:TaskOccurrence){const row=rows.value.find(r=>r.entity.id===task.entityId);if(row)edit('task',row,task.occurrenceKey)}
// 从设置页引用的实体 ID 定位并打开对应编辑器。
function openId(id:string){const row=rows.value.find(r=>r.entity.id===id);if(row)edit(row.entity.kind,row)}
// 经确认后按当前修订提交选中的冲突版本，包括已删除的版本。
async function chooseVersion(entity:NonNullable<typeof workspace.value>['entities'][number],index:number){const version=entity.versions[index];if(!version)return;if(confirm(t('workspace.confirm-version')))await resolve({id:entity.id,kind:entity.kind,deleted:version.deleted,payload:version.payload},entity.revision)}
// 以选中且未删除的冲突版本为底稿，打开可编辑的合并界面。
function mergeVersion(entity:NonNullable<typeof workspace.value>['entities'][number],index:number) {
 const version=entity.versions[index]
 if(!version || version.deleted || !version.payload)return
 editor.value={kind:entity.kind,row:{entity:{...entity},payload:version.payload},resolution:true}
}
// 监视工作区 ID；切换工作区时关闭旧工作区的编辑、创建和导入弹窗。
watch(() => workspace.value?.workspaceId, () => { closeEditor(); closeCalendarPanel(); creation.value=undefined; importOpen.value = false })
</script>

<template>
<SchoolImportControls v-if="schoolControlsWindow"/>
<div v-else class="app-shell">
<aside class="rail">
 <a class="brand" href="#calendar" :aria-label="t('nav.home-label')" @click.prevent="page='calendar'"><svg viewBox="0 0 32 32" aria-hidden="true"><path d="M5 7h9v19H5zM18 7h9v19h-9M10 3v8M22 3v8M5 16h9M18 16h9"/></svg><span>{{t('nav.app-name')}}</span></a>
 <nav :aria-label="t('nav.main-label')"><button v-for="item in nav" :key="item.id" :title="item.label" :aria-current="page===item.id?'page':undefined" @click="page=item.id"><svg viewBox="0 0 24 24" aria-hidden="true"><path :d="item.path"/></svg><span>{{item.label}}</span></button></nav>
 <span class="rail-caption">{{t('nav.app-name-english')}}</span>
</aside>
<main class="canvas" :class="{ 'calendar-layout': page==='calendar' && workspace }"><header class="workspace-bar"><span class="product-name">{{t('nav.app-name')}} <small>{{t('nav.app-name-english')}}</small></span><span class="workspace-label">{{t('nav.local-workspace')}} <span v-if="workspace">{{workspace.workspaceId.slice(0,8)}}</span></span><span class="local-state">{{busy?t('workspace.busy'):t('nav.workspace-data-local')}}</span></header>
<div v-if="!isPhone || page!=='calendar' || !workspace" class="title-row"><div><h1>{{nav.find(n=>n.id===page)?.label}}</h1><p class="muted">{{t(page==='calendar'?'calendar.subtitle':page==='tasks'?'tasks.subtitle':'settings.subtitle')}}</p></div><button v-if="workspace && page==='calendar'" class="primary desktop-create" @click="chooseCreation()">{{t('calendar.create')}}</button></div>
<p v-if="error && (nativeShell || workspace)" class="error-notice" role="alert">{{error}} <button :disabled="busy" @click="refresh">{{t('common.reload')}}</button></p>
<AppUpdateNotice class="canvas-update"/>
<template v-if="!workspace">
 <section class="empty-panel workspace-unavailable" role="status"><h2>{{t(nativeShell?'nav.local-workspace':'nav.app-name-english')}}</h2><p>{{!nativeShell?t('workspace.browser-preview'):busy?t('workspace.opening'):t('workspace.native-required')}}</p><button v-if="nativeShell" :disabled="busy" @click="refresh">{{t('common.reload')}}</button></section>
 <AppUpdateSettings v-if="page==='settings' && nativeShell" class="standalone-update-settings"/>
</template>
<template v-else>
<button v-if="(conflicts.length || projection?.missingParents.length || projection?.invalid.length) && page!=='settings'" class="attention-row" @click="page='settings'">{{t('workspace.needs-check',{count:conflicts.length})}}</button>
<template v-if="page==='calendar'">
<div class="calendar-heading" :data-open-panel="mobilePanel" @keydown.esc="closeCalendarPanel(true)">
 <div class="calendar-tools">
  <div v-if="!isPhone" class="date-nav" role="group" :aria-label="calendarTitle"><button :aria-label="t('calendar.previous-period')" @click="move(-1)">‹</button><button @click="move(0)">{{t('calendar.return-today')}}</button><button :aria-label="t('calendar.next-period')" @click="move(1)">›</button><h2 aria-live="polite">{{calendarTitle}}</h2></div>
  <div v-else class="mobile-calendar-bar">
   <h1 class="mobile-date-heading">
    <button class="mobile-date" data-calendar-panel type="button" aria-controls="calendar-period-panel" :aria-expanded="mobilePanel==='period'" @click="toggleCalendarPanel('period', $event)">
     <span aria-live="polite">{{calendarTitle || t('calendar.period-label')}}</span><svg viewBox="0 0 24 24" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
    </button>
   </h1>
   <button class="mobile-display" data-calendar-panel type="button" aria-controls="calendar-display-panel" :aria-expanded="mobilePanel==='display'" @click="toggleCalendarPanel('display', $event)">
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M4 17h16M9 4v6m6 4v6"/></svg>{{t('calendar.display-options')}}
   </button>
   <button class="mobile-create primary" type="button" :disabled="busy" :aria-label="t('calendar.create')" :title="t('calendar.create')" @click="closeCalendarPanel();chooseCreation()">
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5v14M5 12h14"/></svg>
   </button>
  </div>
  <div id="calendar-period-panel" class="segmented period-control" data-calendar-panel role="group" :aria-label="t('calendar.period-label')">
   <button v-for="period in calendarPeriods" :key="period.id" :data-calendar-view="period.id" :aria-pressed="view===period.id" @click="selectCalendarPeriod(period.id)">{{t(`calendar.${period.key}`)}}</button>
   <div class="mobile-period-navigation">
    <button :aria-label="t('calendar.previous-period')" @click="moveFromDate(-1)">‹</button>
    <button :aria-label="t('calendar.next-period')" @click="moveFromDate(1)">›</button>
   </div>
  </div>
 </div>
 <div class="calendar-filter-row">
  <div id="calendar-display-panel" class="display-control" data-calendar-panel>
   <div class="segmented content-control" role="group" :aria-label="t('calendar.content-label')"><button :aria-pressed="!calendarCoursesOnly&&!calendarTasksOnly&&!calendarObservancesOnly" @click="calendarCoursesOnly=false;calendarTasksOnly=false;calendarObservancesOnly=false">{{t('calendar.view.all')}}</button><button v-if="display.calendarCourses!==false" :aria-pressed="calendarCoursesOnly" @click="calendarCoursesOnly=true;calendarTasksOnly=false;calendarObservancesOnly=false">{{t('calendar.view.courses')}}</button><button v-if="display.calendarTasks!==false" :aria-pressed="calendarTasksOnly" @click="calendarCoursesOnly=false;calendarTasksOnly=true;calendarObservancesOnly=false">{{t('calendar.view.tasks')}}</button><button :aria-pressed="calendarObservancesOnly" @click="calendarCoursesOnly=false;calendarTasksOnly=false;calendarObservancesOnly=true">{{t('calendar.view.holidays')}}</button></div>
   <button class="boundary-control" :aria-pressed="calendarBoundariesOnly" @click="calendarBoundariesOnly=!calendarBoundariesOnly">{{t('calendar.filter.time-range')}}</button>
  </div>
  <div class="calendar-actions" role="group" :aria-label="t('nav.calendar')"><button :disabled="syncingNow" @click="manualSync">{{t(syncingNow?'common.syncing':'calendar.refresh')}}</button><button v-if="display.schoolImport!==false" data-onboarding="import" @click="importOpen=true">{{t('calendar.import-schedule')}}</button></div>
 </div>
</div>
<p v-if="syncNotice" class="muted" role="status">{{syncNotice}}</p>
<div class="calendar-context"><p class="teaching-week" aria-live="polite">{{teachingWeekLabels.length ? teachingWeekLabels.join('；') : t('calendar.empty-hint')}}</p><p v-if="projection?.courses.length" class="muted">{{t('calendar.course-details-hint')}}</p><p v-if="calendarBoundariesOnly" class="muted">{{t('calendar.boundaries-hint')}}</p></div>
<section class="calendar-sheet" data-onboarding="calendar" :aria-label="t('nav.calendar')" @touchstart.capture.passive="startCalendarTouch" @touchmove.capture.passive="trackCalendarTouch" @touchend.capture="endCalendarTouch" @touchcancel.capture="cancelCalendarTouch">
 <FullCalendar ref="calendar" :options="options">
  <template #eventContent="arg">
   <strong v-calendar-event-details="arg" :data-event-kind="calendarEventKind(arg.event)" class="calendar-event-title">{{arg.event.title}}</strong>
   <span v-if="arg.event.extendedProps.actualTime || arg.timeText" class="calendar-event-time" :class="{ 'has-compact-time':arg.event.extendedProps.compactTime }">{{arg.event.extendedProps.actualTime || arg.timeText}}</span>
   <span v-if="arg.event.extendedProps.compactTime" class="calendar-event-time compact-time" aria-hidden="true">{{arg.event.extendedProps.compactTime}}</span>
   <small v-if="!arg.event.extendedProps.estimated && (arg.event.extendedProps.metadata || arg.event.extendedProps.location)" class="calendar-event-meta">{{arg.event.extendedProps.metadata || arg.event.extendedProps.location}}</small>
  </template>
 </FullCalendar>
</section>
<div class="calendar-bottom">
 <section class="today-panel" :aria-label="t('calendar.today-tasks')">
  <header><h2>{{t('calendar.today-tasks')}}</h2><button class="desktop-task-link" @click="page='tasks'">{{t('calendar.view-all-tasks')}}</button></header>
  <p v-if="!todayTasks.length" class="empty-row">{{t('calendar.no-tasks-today')}}</p>
  <button v-for="task in todayTasks.slice(0,4)" :key="task.id" class="settings-row" :title="dueEstimateDetails(task)" @click="editTask(task)">{{task.title}}<small>{{activeDueEstimate(task)?t('common.estimated-prefix'):''}}{{task.due?new Date(task.due).toLocaleString(locale,{timeZone:'Asia/Shanghai'}):task.start?new Date(task.start).toLocaleString(locale,{timeZone:'Asia/Shanghai'}):task.date?t('common.all-day-date',{date:task.date}):t('calendar.no-deadline')}}</small></button>
 </section>
 <section class="calendar-unscheduled" :aria-label="t('calendar.unscheduled-tasks')">
  <header><h2>{{t('calendar.unscheduled-tasks')}}</h2><span class="count">{{unscheduledTasks.length}}</span></header>
  <p v-if="!unscheduledTasks.length" class="empty-row">{{t('tasks.empty')}}</p>
  <button v-for="task in unscheduledTasks.slice(0,4)" :key="task.id" class="settings-row" @click="editTask(task)">{{task.title}}</button>
  <button v-if="unscheduledTasks.length>4" class="desktop-task-link" @click="page='tasks'">{{t('calendar.view-all-tasks')}}</button>
 </section>
 <button class="mobile-task-link" @click="page='tasks'">{{t('calendar.view-all-tasks')}}</button>
</div>
</template>
<TaskViews v-else-if="page==='tasks'" :tasks="projection?.tasks ?? []" @edit="(row,key)=>edit('task',row,key)" @create="edit('task')"/>
<SettingsView v-else :display="display" @display-change="setDisplay" @edit="edit" @restart-onboarding="startOnboarding" @import-timetable="importOpen=true"><template #data-check>
<section class="messages" :aria-label="t('settings.data-check')"><h2>{{t('workspace.conflicts')}} <span class="count">{{conflicts.length}}</span></h2><p v-if="!conflicts.length" class="empty-row">{{t('workspace.no-conflicts')}}</p><article v-for="entity in conflicts" :key="entity.id" class="conflict"><h3>{{t(`entity.kind.${entity.kind}`)}} / {{entity.id}}</h3><p class="muted">{{t('workspace.conflict-hint')}}</p><div v-for="(version,i) in entity.versions" :key="version.versionId" class="version"><p>{{version.deleted?t('workspace.deleted-version'):version.payload?.title || version.payload?.name || t('workspace.content-version')}}</p><dl v-if="version.payload"><template v-for="(value,key) in version.payload" :key="key"><dt>{{key}}</dt><dd>{{typeof value==='object'?JSON.stringify(value):value}}</dd></template></dl><button :disabled="busy" @click="chooseVersion(entity,i)">{{t(version.deleted?'workspace.keep-deleted-version':'workspace.keep-version')}}</button><button v-if="!version.deleted && version.payload" :disabled="busy" @click="mergeVersion(entity,i)">{{t('workspace.merge-version')}}</button></div></article><h2>{{t('workspace.missing-relations')}}</h2><p v-for="item in projection?.missingParents" :key="item.entity.id" class="attention-row">{{t('workspace.missing-relation',{kind:t(`entity.kind.${item.entity.kind}`),parentId:item.parentId,reason:t(`workspace.relation-reason.${item.reason}`)})}}<button @click="openId(item.entity.id)">{{t('common.edit')}}</button></p><p v-if="!projection?.missingParents.length" class="empty-row">{{t('workspace.no-missing-relations')}}</p><p v-for="item in projection?.invalid" :key="item.entity.id" role="alert">{{item.message}}</p></section>
</template></SettingsView>
</template>
</main>
<FirstRunGuide v-if="!schoolControlsWindow && workspace && onboardingVisible" :prepare-page="prepareOnboardingPage" :school-import-enabled="display.schoolImport!==false" @close="finishOnboarding"/>
<div v-if="calendarDetail && !editor" v-dialog class="dialog-backdrop" @click.self="calendarDetail=undefined" @keydown.esc="calendarDetail=undefined">
 <section class="dialog calendar-detail" role="dialog" aria-modal="true" aria-labelledby="calendar-detail-title" data-calendar-detail>
  <header><h2 id="calendar-detail-title">{{calendarDetail.row.payload.title}}</h2><button :aria-label="t('calendar.close-detail')" @click="calendarDetail=undefined">{{t('common.close')}}</button></header>
<p>{{calendarDetail.occurrence.date}}</p>
<p>{{t('calendar.time-range',{start:calendarDetail.occurrence.start,end:calendarDetail.occurrence.end})}}</p>
  <p v-if="calendarDetail.row.payload.location">{{t('calendar.location',{location:calendarDetail.row.payload.location})}}</p>
  <p v-if="calendarDetail.row.payload.teacher">{{t('calendar.teacher',{teacher:calendarDetail.row.payload.teacher})}}</p>
  <p v-if="calendarDetail.row.payload.importDetails">{{calendarDetail.row.payload.importDetails}}</p>
  <p v-if="calendarDetail.row.payload.notes">{{calendarDetail.row.payload.notes}}</p>
  <p v-if="error || calendarActionError" role="alert">{{calendarActionError || error}}</p>
<footer><button data-calendar-edit :disabled="busy" @click="editCalendarDetail">{{t('calendar.edit-course')}}</button><button data-calendar-delete class="danger" :disabled="busy" @click="deleteCalendarDetail">{{t('calendar.cancel-occurrence')}}</button></footer>
 </section>
</div>
<div v-if="readonlyObservance" v-dialog class="dialog-backdrop" @click.self="readonlyObservance=undefined" @keydown.esc="readonlyObservance=undefined"><section class="dialog calendar-detail" role="dialog" aria-modal="true" :aria-label="t('calendar.observance-detail')"><header><h2>{{readonlyObservance.title}}</h2><button @click="readonlyObservance=undefined">{{t('common.close')}}</button></header><p>{{readonlyObservance.date}}</p><p class="muted">{{t('calendar.readonly-observance')}}</p></section></div>
<div v-if="creation" v-dialog class="dialog-backdrop" @click.self="cancelCreation" @keydown.esc="cancelCreation">
 <section class="dialog creation-dialog" role="dialog" aria-modal="true" aria-labelledby="creation-title">
  <header><h2 id="creation-title">{{t('calendar.create')}}</h2><button :aria-label="t('calendar.close-creation')" @click="cancelCreation">{{t('common.close')}}</button></header>
  <div class="creation-types">
   <button v-for="type in creationTypes" :key="type.kind" @click="createSelected(type.kind)">
    <span><strong>{{t(`calendar.create-type-${type.key}`)}}</strong><small>{{t(`calendar.create-type-${type.key}-desc`)}}</small></span>
    <svg class="creation-chevron" viewBox="0 0 24 24" aria-hidden="true"><path d="m9 6 6 6-6 6"/></svg>
   </button>
  </div>
  <footer><button @click="cancelCreation">{{t('common.cancel')}}</button></footer>
 </section>
</div>
<EntityEditor v-if="editor" :key="editor.row?.entity.id ?? editor.kind" :kind="editor.kind" :row="editor.row" :resolution="editor.resolution" :task-range="editor.taskRange" :schedule-range="editor.scheduleRange" :occurrence-key="editor.occurrenceKey" @close="closeEditor"/><FileImportDialog v-if="importOpen" @close="importOpen=false"/>
<XxtReadProgressDialog/>
</div>
</template>

<style scoped>
.mobile-period-navigation,.mobile-task-link,.creation-chevron { display:none; }
.rail-caption { max-width:100%; overflow-wrap:normal; font-size:var(--font-size-axis); }
.workspace-unavailable { max-width:var(--width-dialog); padding:var(--space-2xl); border:var(--border-width) solid var(--color-border); border-radius:var(--radius-md); background:var(--color-surface); }
.standalone-update-settings { margin-top:var(--space-xl); }
.workspace-unavailable p { margin-bottom:0; }
.calendar-tools { margin-bottom:var(--space-lg); gap:var(--space-lg); }
.date-nav { min-width:0; }
.date-nav h2 { font-size:var(--font-size-dialog); font-variant-numeric:tabular-nums; overflow-wrap:anywhere; }
.date-nav button { min-width:var(--height-lg); min-height:var(--height-lg); }
.calendar-filter-row { display:flex; align-items:center; flex-wrap:wrap; gap:var(--space-sm); padding-top:var(--space-lg); border-top:var(--border-width) solid var(--color-border); min-width:0; }
.display-control { display:contents; }
.content-control { margin-right:auto; }
.calendar-actions button,.boundary-control { min-height:var(--height-lg); }
.segmented { max-width:100%; }
.segmented button { min-height:var(--height-md); white-space:nowrap; color:var(--color-text-secondary); }
.segmented button[aria-pressed=true] { color:var(--color-text-primary); font-weight:var(--font-weight-semibold); }
.boundary-control[aria-pressed=true] { background:var(--color-active); border-color:var(--color-control-border); }
.calendar-context { padding-block:var(--space-md); font-size:var(--font-size-small); }
.calendar-context p { margin:0; }
.calendar-context p + p { margin-top:var(--space-xs); }
.calendar-sheet { --fc-event-bg-color:var(--color-personal-background); --fc-event-border-color:var(--color-personal-border); --fc-event-text-color:var(--color-personal-ink); --fc-now-indicator-color:var(--color-accent-primary); --fc-neutral-bg-color:var(--color-hover); }
.calendar-sheet :deep(.fc-event .fc-event-main) { min-width:0; color:inherit; }
.calendar-sheet :deep(.calendar-event-title),.calendar-sheet :deep(.calendar-event-time),.calendar-sheet :deep(.calendar-event-meta) { display:block; white-space:normal; overflow-wrap:anywhere; line-height:var(--line-height-body); color:inherit; }
.calendar-sheet :deep(.calendar-event-title) { font-size:var(--font-size-body); font-weight:var(--font-weight-semibold); }
.calendar-sheet :deep(.calendar-event-time) { font-variant-numeric:tabular-nums; font-size:var(--font-size-note); }
.calendar-sheet :deep(.calendar-event-meta) { font-size:var(--font-size-small); }
.calendar-sheet :deep(.compact-time) { display:none; }
.calendar-sheet :deep(.fc-timegrid .calendar-event-title) { font-size:var(--font-size-subheading); }
.calendar-sheet :deep(.fc-timegrid .calendar-event-time) { font-size:var(--font-size-body); }
.calendar-sheet :deep(.fc-dayGridMonth-view .fc-daygrid-event) { display:block; }
.calendar-sheet :deep(.fc-dayGridMonth-view .fc-daygrid-event .fc-event-main) { display:grid; gap:var(--space-xs); padding:var(--space-md); }
.calendar-sheet :deep(.fc-dayGridMonth-view .fc-daygrid-event-harness) { margin-block:var(--space-xs); }
.calendar-sheet :deep(.fc-daygrid-day-number),.calendar-sheet :deep(.fc-col-header-cell-cushion),.calendar-sheet :deep(.fc-more-link) { color:var(--color-text-primary); }
.calendar-sheet :deep(.fc-timegrid-axis-cushion),.calendar-sheet :deep(.fc-timegrid-slot-label-cushion) { color:var(--color-text-secondary); font-size:var(--font-size-note); }
.calendar-sheet :deep(.fc-timegrid-slot) { height:var(--height-sm); }
.calendar-sheet :deep(.fc-timegrid-event:not(.calendar-point) .fc-event-main) { display:flex; flex-direction:column; height:100%; min-height:0; box-sizing:border-box; padding:var(--space-2xs) var(--space-segment); }
.calendar-sheet :deep(.fc-timegrid-event:not(.calendar-point) .calendar-event-title) { display:-webkit-box; -webkit-box-orient:vertical; -webkit-line-clamp:2; overflow:hidden; flex:none; }
.calendar-sheet :deep(.fc-timegrid-event:not(.calendar-point) .calendar-event-time) { flex:none; }
.calendar-sheet :deep(.fc-timegrid-event:not(.calendar-point) .calendar-event-meta) { min-height:0; overflow:auto; scrollbar-width:thin; }
.calendar-sheet :deep(.fc-more-popover .fc-popover-body) { max-height:var(--height-import-preview); overflow-y:auto; max-width:min(var(--width-tour),calc(100vw - var(--space-3xl))); }
.calendar-detail button { min-height:var(--height-lg); min-width:var(--height-lg); }
.calendar-detail footer { display:flex; flex-wrap:wrap; gap:var(--space-md); margin-top:var(--space-2xl); }
.calendar-detail p { overflow-wrap:anywhere; color:var(--color-text-primary); }
.calendar-sheet :deep(.fc-event:focus-visible) { outline:var(--focus-width) solid var(--color-focus); outline-offset:var(--focus-offset); }
.calendar-sheet :deep(.fc-event) { min-height:var(--height-lg); }
.calendar-sheet :deep(.fc-timegrid-event) { min-height:0; overflow:hidden; }
.calendar-sheet :deep(.fc-timegrid-event.calendar-point .fc-event-main) { display:flex; flex-direction:column; gap:var(--space-2xs); padding:var(--space-2xs) var(--space-segment); }
.calendar-sheet :deep(.fc-timegrid-event.calendar-point strong) { overflow:hidden; white-space:nowrap; text-overflow:ellipsis; }
.calendar-sheet :deep(.fc-timegrid-event.calendar-point .calendar-event-time) { flex-shrink:0; white-space:nowrap; }
.calendar-sheet :deep(.fc-timegrid-more-link) { min-height:var(--height-lg); cursor:pointer; }
/* 两个等宽的摘要栏加上中间的间距，正好与日历同宽。 */
.calendar-bottom { grid-template-columns:repeat(2,minmax(0,1fr)); gap:var(--space-lg); margin-top:var(--space-lg); align-items:start; }
.calendar-bottom section { padding:var(--space-lg); background:var(--color-surface); border:var(--border-width) solid var(--color-border); border-radius:var(--radius-md); }
.calendar-bottom header { margin-bottom:var(--space-md); }
.calendar-bottom h2 { font-size:var(--font-size-section); }
.calendar-unscheduled { display:block; margin:0; }
.calendar-bottom .settings-row { text-align:left; overflow-wrap:anywhere; }
.calendar-sheet :deep(.fc-highlight) { background:var(--color-active); }
.calendar-sheet :deep(.fc-timegrid .fc-highlight) { background:var(--color-course-background); }
.creation-types { display:grid; gap:var(--space-md); }
.creation-types > button { text-align:left; padding:var(--space-lg); }
.creation-types small { display:block; margin-top:var(--space-xs); color:var(--color-text-secondary); }
.creation-dialog footer { margin-top:var(--space-lg); }
@media(max-width:640px) {
 .workspace-bar { display:none; }
 .calendar-layout { display:flex; flex-direction:column; padding-top:max(var(--space-sm),env(safe-area-inset-top)); }
 .calendar-heading { order:-1; position:relative; z-index:1; }
 .canvas-update { order:1; margin-top:var(--space-lg); }
 .rail nav svg,.mobile-calendar-bar svg,.creation-chevron { width:var(--size-icon); height:var(--size-icon); }
 .mobile-calendar-bar svg,.creation-chevron { fill:none; stroke:currentColor; stroke-width:1.8; flex:none; }
 .calendar-tools { display:block; margin:0; }
 .mobile-calendar-bar { display:grid; grid-template-columns:minmax(0,1fr) auto auto; align-items:center; gap:var(--space-xs); }
 .mobile-calendar-bar button { display:inline-flex; align-items:center; justify-content:center; gap:var(--space-xs); padding:0 var(--space-sm); }
 .mobile-date-heading { margin:0; min-width:0; font-size:18px; }
 .mobile-calendar-bar .mobile-date { justify-content:flex-start; border-color:transparent; background:transparent; padding-inline:0 var(--space-xs); text-align:left; width:100%; font-size:inherit; font-weight:var(--font-weight-semibold); line-height:1.2; font-variant-numeric:tabular-nums; }
 .mobile-date span { min-width:0; overflow-wrap:anywhere; }
 .mobile-calendar-bar .mobile-create { width:var(--height-lg); padding:0; }
 .mobile-display[aria-expanded=true],.mobile-date[aria-expanded=true] { background:var(--color-active); }
 .calendar-filter-row { justify-content:flex-end; padding:0; border:0; }
 .calendar-actions { width:auto; justify-content:flex-end; gap:var(--space-xs); }
 .calendar-actions > button { padding:0 var(--space-sm); border:0; background:transparent; color:var(--color-text-secondary); font-size:var(--font-size-small); }
 .period-control,.display-control { display:none; position:absolute; top:var(--height-lg); z-index:1; padding:var(--space-sm); border:var(--border-width) solid var(--color-control-border); border-radius:var(--radius-control); background:var(--color-surface); }
 [data-open-panel=period] .period-control { display:flex; left:0; }
 [data-open-panel=display] .display-control { display:grid; right:0; gap:var(--space-sm); width:min(100%,17rem); }
 .period-control button,.content-control button { min-height:var(--height-lg); padding:0 var(--space-sm); }
 .period-control button[aria-pressed=true],.content-control button[aria-pressed=true] { background:var(--color-active); }
 .mobile-period-navigation { display:flex; margin-left:var(--space-xs); padding-left:var(--space-xs); border-left:var(--border-width) solid var(--color-border); }
 .mobile-period-navigation button { min-width:36px; font-size:var(--font-size-date-arrow); }
 .content-control { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); margin:0; background:transparent; }
 .content-control button { white-space:normal; }
 .calendar-context { padding-block:0 var(--space-sm); }
 .calendar-context .muted { margin-top:var(--space-xs); }
 .calendar-bottom { gap:var(--space-sm); margin-top:var(--space-sm); }
 .calendar-bottom section { padding:var(--space-sm); }
 .calendar-bottom header { min-height:var(--height-md); margin-bottom:0; gap:0 var(--space-xs); }
 .calendar-bottom h2 { font-size:var(--font-size-body); }
 .calendar-bottom button { margin-left:0; max-width:100%; }
 .calendar-bottom button:not(.settings-row) { border:0; padding-inline:0; background:transparent; }
 .calendar-bottom .desktop-task-link { display:none; }
 .calendar-bottom .mobile-task-link { display:block; grid-column:1 / -1; justify-self:start; color:var(--color-text-secondary); font-size:var(--font-size-small); }
 .calendar-bottom .settings-row { padding:var(--space-xs) 0; }
 .calendar-bottom .empty-row { margin:0; padding:var(--space-sm) 0; }
 .calendar-sheet { touch-action:pan-y pinch-zoom; isolation:isolate; }
 .calendar-sheet :deep(.fc-scroller) { touch-action:pan-y pinch-zoom; }
 .calendar-sheet :deep(.fc-timegrid-slot) { height:var(--height-calendar-slot-mobile); }
 .calendar-sheet :deep(.calendar-event-meta) { display:none; }
 .calendar-sheet :deep(.has-compact-time) { display:none; }
 .calendar-sheet :deep(.compact-time) { display:block; }
 .calendar-sheet :deep(.fc-dayGridMonth-view .calendar-event-time),.calendar-sheet :deep(.fc-timeGridWeek-view .calendar-event-time) { display:none; }
 .calendar-sheet :deep(.fc-dayGridMonth-view .fc-event) { min-height:0; }
 .calendar-sheet :deep(.fc-dayGridMonth-view .fc-daygrid-event .fc-event-main) { padding:var(--space-2xs); }
 .calendar-sheet :deep(.fc-dayGridMonth-view .calendar-event-title) { overflow:hidden; white-space:nowrap; text-overflow:ellipsis; font-size:var(--font-size-axis); }
 .creation-types { gap:0; }
 .creation-types > button { display:flex; align-items:center; justify-content:space-between; gap:var(--space-md); padding:var(--space-md) 0; border:0; border-bottom:var(--border-width) solid var(--color-border); border-radius:0; background:transparent; }
 .creation-chevron { display:block; color:var(--color-text-secondary); }
 .creation-dialog header button { display:none; }
 .creation-dialog footer { display:flex; justify-content:flex-end; margin-top:var(--space-sm); }
}
</style>
