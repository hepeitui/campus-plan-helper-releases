<script setup lang="ts">
/*
 * 装配日历、任务、设置及教务操作浮窗，协调创建、编辑、导入和冲突处理。
 * 通过工作区投影与各功能控制器连接界面；引导和原生恢复各自管理生命周期，
 * 业务保存仍走工作区命令，切换工作区时清理尚未提交的界面草稿。
 */
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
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
function resumeHolidays() { if (!schoolControlsWindow && document.visibilityState === 'visible') void holidays.refresh() }
onMounted(() => { if (schoolControlsWindow) return; void holidays.refresh(); document.addEventListener('visibilitychange', resumeHolidays); window.addEventListener('focus', resumeHolidays) })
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
import { useI18n } from '../i18n'
const { t, locale } = useI18n()
const nativeShell = isTauri()

const {workspace,rows,conflicts,busy,error,refresh,resolve,save,adopt}=useWorkspace()
const display=ref<Record<string,boolean>>({})
try { display.value=JSON.parse(localStorage.getItem('campus-planner-display')||'{}') } catch {}
const schoolControlsWindow=typeof window!=='undefined' && new URLSearchParams(window.location.search).has('school-import-controls')
function setDisplay(key:string,value:boolean){display.value={...display.value,[key]:value};localStorage.setItem('campus-planner-display',JSON.stringify(display.value))}
const page=ref<OnboardingPage>('calendar')
const editor=ref<{kind:EntityKind;row?:Row;resolution?:boolean;taskRange?:TaskRange;scheduleRange?:{start?:string|null;end?:string|null;selectedDate?:string|null};occurrenceKey?:string}>()
const creation=ref<{range?:TaskRange}>()
function chooseCreation(range?:TaskRange) { if(editor.value)return;calendarDetail.value=undefined;creation.value={range} }
function cancelCreation() { creation.value=undefined;clearSelection() }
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
async function manualSync(){if(syncingNow.value)return;syncingNow.value=true;syncNotice.value=t('refresh.running');try{const results=await refreshSources();await refresh();syncNotice.value=results.map(result=>result.message).join('；')}catch{syncNotice.value=t('refresh.failed')}finally{syncingNow.value=false}}
const { ready }=useNativeWorkspaceLifecycle({schoolControlsWindow,workspace,refresh,adopt,syncNotice})
const { onboardingVisible, startOnboarding, prepareOnboardingPage, finishOnboarding }=useAppOnboarding({
 workspace,busy,page,ready,schoolControlsWindow,
})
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
 clearSelection()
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
 if (!confirm(t('calendar.confirm-cancel-occurrence',{date,title}))) return
 calendarActionError.value=''
 try {
  const action=cancelCourseOccurrence(detail.occurrence,detail.exception,crypto.randomUUID())
  if(await save(action.command,action.revision)) calendarDetail.value=undefined
 } catch(cause) { calendarActionError.value=String(cause) }
}
const projection=computed(()=>workspace.value?projectWorkspace(workspace.value):null)
const {
 calendar, calendarTitle, view,
 calendarCoursesOnly, calendarTasksOnly, calendarBoundariesOnly, calendarObservancesOnly,
 teachingWeekLabels, todayTasks, unscheduledTasks,
 options, setView, move, calendarEventKind, vCalendarEventDetails, clearSelection,
}=useCalendarWorkspace({
 projection,
 holidays:holidays.state,
 schoolControlsWindow,
 onCreate:newCalendarEvent,
 onOpen:openCalendarDetail,
 onReadonlyObservance:value=>{readonlyObservance.value=value},
})
const nav=computed(()=>[{id:'calendar',label:t('nav.calendar'),path:'M4 5h16v16H4z M8 3v4m8-4v4M4 10h16'},{id:'tasks',label:t('nav.tasks'),path:'m4 6 2 2 4-4m2 3h8M4 14h4m4 0h8M4 20h4m4 0h8'},{id:'settings',label:t('nav.settings'),path:'M4 7h16M4 17h16M8 4v6m8 4v6'}] as const)
const visibleNav=nav
function edit(kind:EntityKind,row?:Row,occurrenceKey?:string){if(!row && (kind==='task'||kind==='schedule'||kind==='observance')){chooseCreation();return}editor.value={kind,row,occurrenceKey}}
function editTask(task:TaskOccurrence){const row=rows.value.find(r=>r.entity.id===task.entityId);if(row)edit('task',row,task.occurrenceKey)}
function openId(id:string){const row=rows.value.find(r=>r.entity.id===id);if(row)edit(row.entity.kind,row)}
async function chooseVersion(entity:NonNullable<typeof workspace.value>['entities'][number],index:number){const version=entity.versions[index];if(!version)return;if(confirm(t('workspace.confirm-version')))await resolve({id:entity.id,kind:entity.kind,deleted:version.deleted,payload:version.payload},entity.revision)}
function mergeVersion(entity:NonNullable<typeof workspace.value>['entities'][number],index:number) {
 const version=entity.versions[index]
 if(!version || version.deleted || !version.payload)return
 editor.value={kind:entity.kind,row:{entity:{...entity},payload:version.payload},resolution:true}
}
watch(() => workspace.value?.workspaceId, () => { closeEditor(); creation.value=undefined; importOpen.value = false })
</script>

<template>
<SchoolImportControls v-if="schoolControlsWindow"/>
<div v-else class="app-shell">
<aside class="rail">
 <a class="brand" href="#calendar" :aria-label="t('nav.home-label')" @click.prevent="page='calendar'"><svg viewBox="0 0 32 32" aria-hidden="true"><path d="M5 7h9v19H5zM18 7h9v19h-9M10 3v8M22 3v8M5 16h9M18 16h9"/></svg><span>{{t('nav.app-name')}}</span></a>
 <nav :aria-label="t('nav.main-label')"><button v-for="item in visibleNav" :key="item.id" :title="item.label" :aria-current="page===item.id?'page':undefined" @click="page=item.id"><svg viewBox="0 0 24 24" aria-hidden="true"><path :d="item.path"/></svg><span>{{item.label}}</span></button><button class="mobile-create" :disabled="!workspace || busy" :title="t('calendar.create')" @click="chooseCreation()"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v16M4 12h16"/></svg><span>{{t('calendar.create')}}</span></button></nav>
 <span class="rail-caption">{{t('nav.app-name-english')}}</span>
</aside>
<main class="canvas"><header class="workspace-bar"><span class="product-name">{{t('nav.app-name')}} <small>{{t('nav.app-name-english')}}</small></span><span class="workspace-label">{{t('nav.local-workspace')}} <span v-if="workspace">{{workspace.workspaceId.slice(0,8)}}</span></span><span class="local-state">{{busy?t('workspace.busy'):t('nav.workspace-data-local')}}</span></header>
<div class="title-row"><div><h1>{{nav.find(n=>n.id===page)?.label}}</h1><p class="muted">{{t(page==='calendar'?'calendar.subtitle':page==='tasks'?'tasks.subtitle':'settings.subtitle')}}</p></div><button v-if="workspace && page==='calendar'" class="primary desktop-create" @click="chooseCreation()">{{t('calendar.create')}}</button></div>
<p v-if="error && (nativeShell || workspace)" class="error-notice" role="alert">{{error}} <button :disabled="busy" @click="refresh">{{t('common.reload')}}</button></p>
<AppUpdateNotice/>
<section v-if="!workspace" class="empty-panel workspace-unavailable" role="status"><h2>{{t(nativeShell?'nav.local-workspace':'nav.app-name-english')}}</h2><p>{{!nativeShell?t('workspace.browser-preview'):busy?t('workspace.opening'):t('workspace.native-required')}}</p><button v-if="nativeShell" :disabled="busy" @click="refresh">{{t('common.reload')}}</button></section>
<template v-else>
<button v-if="(conflicts.length || projection?.missingParents.length || projection?.invalid.length) && page!=='settings'" class="attention-row" @click="page='settings'">{{t('workspace.needs-check',{count:conflicts.length})}}</button>
<template v-if="page==='calendar'">
<div class="calendar-tools">
 <div class="date-nav" role="group" :aria-label="calendarTitle"><button :aria-label="t('calendar.previous-period')" @click="move(-1)">‹</button><button @click="move(0)">{{t('calendar.return-today')}}</button><button :aria-label="t('calendar.next-period')" @click="move(1)">›</button><h2 aria-live="polite">{{calendarTitle}}</h2></div>
 <div class="segmented period-control" role="group" :aria-label="t('calendar.period-label')"><button v-for="v in [{id:'timeGridDay',key:'today'},{id:'timeGridWeek',key:'week'},{id:'dayGridMonth',key:'month'}]" :key="v.id" :data-calendar-view="v.id" :aria-pressed="view===v.id" @click="setView(v.id)">{{t(`calendar.${v.key}`)}}</button></div>
</div>
<div class="calendar-filter-row">
 <div class="segmented content-control" role="group" :aria-label="t('calendar.content-label')"><button :aria-pressed="!calendarCoursesOnly&&!calendarTasksOnly&&!calendarObservancesOnly" @click="calendarCoursesOnly=false;calendarTasksOnly=false;calendarObservancesOnly=false">{{t('calendar.view.all')}}</button><button v-if="display.calendarCourses!==false" :aria-pressed="calendarCoursesOnly" @click="calendarCoursesOnly=true;calendarTasksOnly=false;calendarObservancesOnly=false">{{t('calendar.view.courses')}}</button><button v-if="display.calendarTasks!==false" :aria-pressed="calendarTasksOnly" @click="calendarCoursesOnly=false;calendarTasksOnly=true;calendarObservancesOnly=false">{{t('calendar.view.tasks')}}</button><button :aria-pressed="calendarObservancesOnly" @click="calendarCoursesOnly=false;calendarTasksOnly=false;calendarObservancesOnly=true">{{t('calendar.view.holidays')}}</button></div>
 <div class="calendar-actions" role="group" :aria-label="t('nav.calendar')"><button :aria-pressed="calendarBoundariesOnly" @click="calendarBoundariesOnly=!calendarBoundariesOnly">{{t('calendar.filter.time-range')}}</button><button :disabled="syncingNow" @click="manualSync">{{t(syncingNow?'common.syncing':'calendar.refresh')}}</button><button v-if="display.schoolImport!==false" data-onboarding="import" @click="importOpen=true">{{t('calendar.import-schedule')}}</button></div>
</div>
<p v-if="syncNotice" class="muted" role="status">{{syncNotice}}</p>
<div class="calendar-context"><p class="teaching-week" aria-live="polite">{{teachingWeekLabels.length ? teachingWeekLabels.join('；') : t('calendar.empty-hint')}}</p><p v-if="projection?.courses.length" class="muted">{{t('calendar.course-details-hint')}}</p><p v-if="calendarBoundariesOnly" class="muted">{{t('calendar.boundaries-hint')}}</p></div>
<section class="calendar-sheet" data-onboarding="calendar" :aria-label="t('calendar.view.courses')"><FullCalendar ref="calendar" :options="options"><template #eventContent="arg"><strong v-calendar-event-details="arg" :data-event-kind="calendarEventKind(arg.event)" class="calendar-event-title">{{arg.event.title}}</strong><span v-if="arg.event.extendedProps.actualTime || arg.timeText" class="calendar-event-time">{{arg.event.extendedProps.actualTime || arg.timeText}}</span><small v-if="!arg.event.extendedProps.estimated && (arg.event.extendedProps.metadata || arg.event.extendedProps.location)" class="calendar-event-meta">{{arg.event.extendedProps.metadata || arg.event.extendedProps.location}}</small></template></FullCalendar></section>
<div class="calendar-bottom">
 <section class="today-panel" :aria-label="t('calendar.today-tasks')">
  <header><h2>{{t('calendar.today-tasks')}}</h2><button @click="page='tasks'">{{t('calendar.view-all-tasks')}}</button></header>
  <p v-if="!todayTasks.length" class="empty-row">{{t('calendar.no-tasks-today')}}</p>
  <button v-for="task in todayTasks.slice(0,4)" :key="task.id" class="settings-row" :title="dueEstimateDetails(task)" @click="editTask(task)">{{task.title}}<small>{{activeDueEstimate(task)?t('common.estimated-prefix'):''}}{{task.due?new Date(task.due).toLocaleString(locale,{timeZone:'Asia/Shanghai'}):task.start?new Date(task.start).toLocaleString(locale,{timeZone:'Asia/Shanghai'}):task.date?t('common.all-day-date',{date:task.date}):t('calendar.no-deadline')}}</small></button>
 </section>
 <section class="calendar-unscheduled" :aria-label="t('calendar.unscheduled-tasks')">
  <header><h2>{{t('calendar.unscheduled-tasks')}}</h2><span class="count">{{unscheduledTasks.length}}</span></header>
  <p v-if="!unscheduledTasks.length" class="empty-row">{{t('tasks.empty')}}</p>
  <button v-for="task in unscheduledTasks.slice(0,4)" :key="task.id" class="settings-row" @click="editTask(task)">{{task.title}}</button>
  <button v-if="unscheduledTasks.length>4" @click="page='tasks'">{{t('calendar.view-all-tasks')}}</button>
 </section>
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
<div v-if="creation" v-dialog class="dialog-backdrop" @click.self="cancelCreation" @keydown.esc="cancelCreation"><section class="dialog creation-dialog" role="dialog" aria-modal="true" aria-labelledby="creation-title"><header><h2 id="creation-title">{{t('calendar.create')}}</h2><button :aria-label="t('calendar.close-creation')" @click="cancelCreation">{{t('common.close')}}</button></header><div class="editor-form"><button @click="createSelected('task')"><strong>{{t('calendar.create-type-task')}}</strong><p>{{t('calendar.create-type-task-desc')}}</p></button><button @click="createSelected('schedule')"><strong>{{t('calendar.create-type-schedule')}}</strong><p>{{t('calendar.create-type-schedule-desc')}}</p></button><button @click="createSelected('observance')"><strong>{{t('calendar.create-type-holiday')}}</strong><p>{{t('calendar.create-type-holiday-desc')}}</p></button><footer class="full"><button @click="cancelCreation">{{t('common.cancel')}}</button></footer></div></section></div>
<EntityEditor v-if="editor" :key="editor.row?.entity.id ?? editor.kind" :kind="editor.kind" :row="editor.row" :resolution="editor.resolution" :task-range="editor.taskRange" :schedule-range="editor.scheduleRange" :occurrence-key="editor.occurrenceKey" @close="closeEditor"/><FileImportDialog v-if="importOpen" @close="importOpen=false"/>
<XxtReadProgressDialog/>
</div>
</template>

<style scoped>
.rail nav .mobile-create { display:none; }
.rail-caption { max-width:100%; overflow-wrap:normal; font-size:var(--font-size-axis); }
.workspace-unavailable { max-width:var(--width-dialog); padding:var(--space-2xl); border:var(--border-width) solid var(--color-border); border-radius:var(--radius-md); background:var(--color-surface); }
.workspace-unavailable p { margin-bottom:0; }
.calendar-tools { margin-bottom:var(--space-lg); gap:var(--space-lg); }
.date-nav { min-width:0; }
.date-nav h2 { font-size:var(--font-size-dialog); font-variant-numeric:tabular-nums; overflow-wrap:anywhere; }
.date-nav button { min-width:var(--height-lg); min-height:var(--height-lg); }
.calendar-filter-row { display:flex; align-items:center; justify-content:space-between; flex-wrap:wrap; gap:var(--space-md) var(--space-lg); padding-top:var(--space-lg); border-top:var(--border-width) solid var(--color-border); min-width:0; }
.calendar-actions { margin-left:auto; }
.calendar-actions button { min-height:var(--height-lg); }
.segmented { max-width:100%; }
.segmented button { min-height:var(--height-md); white-space:nowrap; color:var(--color-text-secondary); }
.segmented button[aria-pressed=true] { color:var(--color-text-primary); font-weight:var(--font-weight-semibold); }
.calendar-actions button[aria-pressed=true] { background:var(--color-active); border-color:var(--color-control-border); }
.calendar-context { padding-block:var(--space-md); font-size:var(--font-size-small); }
.calendar-context p { margin:0; }
.calendar-context p + p { margin-top:var(--space-xs); }
.calendar-sheet { --fc-event-bg-color:var(--color-personal-background); --fc-event-border-color:var(--color-personal-border); --fc-event-text-color:var(--color-personal-ink); --fc-now-indicator-color:var(--color-accent-primary); --fc-neutral-bg-color:var(--color-hover); }
.calendar-sheet :deep(.fc-event .fc-event-main) { min-width:0; color:inherit; }
.calendar-sheet :deep(.calendar-event-title),.calendar-sheet :deep(.calendar-event-time),.calendar-sheet :deep(.calendar-event-meta) { display:block; white-space:normal; overflow-wrap:anywhere; line-height:var(--line-height-body); color:inherit; }
.calendar-sheet :deep(.calendar-event-title) { font-size:var(--font-size-body); font-weight:var(--font-weight-semibold); }
.calendar-sheet :deep(.calendar-event-time) { font-variant-numeric:tabular-nums; font-size:var(--font-size-note); }
.calendar-sheet :deep(.calendar-event-meta) { font-size:var(--font-size-small); }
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
/* Two equal summary columns + one gap fill the same width as the calendar. */
.calendar-bottom { grid-template-columns:repeat(2,minmax(0,1fr)); gap:var(--space-lg); margin-top:var(--space-lg); align-items:start; }
.calendar-bottom section { padding:var(--space-lg); background:var(--color-surface); border:var(--border-width) solid var(--color-border); border-radius:var(--radius-md); }
.calendar-bottom header { margin-bottom:var(--space-md); }
.calendar-bottom h2 { font-size:var(--font-size-section); }
.calendar-unscheduled { display:block; margin:0; }
.calendar-bottom .settings-row { text-align:left; overflow-wrap:anywhere; }
.calendar-sheet :deep(.fc-highlight) { background:var(--color-active); }
.calendar-sheet :deep(.fc-timegrid .fc-highlight) { background:var(--color-course-background); }
.creation-dialog .editor-form { display:flex; flex-direction:column; }
.creation-dialog .editor-form > button { text-align:left; padding:var(--space-lg); }
.creation-dialog .editor-form p { margin:var(--space-xs) 0 0; color:var(--color-text-secondary); }
@media(max-width:640px) {
 .rail nav svg { width:var(--size-icon); height:var(--size-icon); }
 .rail nav .mobile-create { display:flex; color:var(--color-text-primary); }
 .desktop-create { display:none; }
 .date-nav { flex-wrap:wrap; }
 .date-nav h2 { order:-1; flex-basis:100%; margin:0 0 var(--space-xs); font-size:var(--font-size-dialog); }
 .calendar-tools { flex-direction:column; align-items:stretch; gap:var(--space-sm); }
 .date-nav { width:100%; flex:none; }
 .period-control { display:flex; width:100%; }
 .period-control button { flex:1; }
 .segmented button { padding-inline:var(--space-sm); min-height:var(--height-lg); }
 .calendar-filter-row { display:block; }
 .content-control { display:flex; flex-wrap:nowrap; overflow-x:auto; max-width:100%; min-width:0; width:100%; overscroll-behavior-x:contain; }
 .content-control button { flex:1 0 auto; font-size:var(--font-size-small); }
 .calendar-actions { justify-content:flex-start; gap:var(--space-sm); margin:var(--space-sm) 0 0; max-width:100%; }
 .calendar-actions button { font-size:var(--font-size-small); padding-inline:var(--space-sm); }
 .calendar-context { padding-block:var(--space-sm); }
 .calendar-bottom { grid-template-columns:minmax(0,1fr); }
 .calendar-sheet :deep(.fc-timegrid-slot) { height:var(--height-calendar-slot-mobile); }
 .calendar-sheet :deep(.calendar-event-meta) { display:none; }
 .calendar-sheet :deep(.fc-dayGridMonth-view .calendar-event-time),.calendar-sheet :deep(.fc-timeGridWeek-view .calendar-event-time) { display:none; }
}
</style>
