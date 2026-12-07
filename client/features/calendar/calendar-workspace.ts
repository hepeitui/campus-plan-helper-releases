// 持有日历视图、浏览范围与筛选状态，组合课程、任务、日程和纪念日投影。
// 管理尺寸观察与事件无障碍细节，通过回调交还编辑动作，不直接提交工作区。
import { computed, onBeforeUnmount, onMounted, ref, watch, type ComputedRef, type Directive } from 'vue'
import type FullCalendar from '@fullcalendar/vue3'
import timeGridPlugin from '@fullcalendar/timegrid'
import dayGridPlugin from '@fullcalendar/daygrid'
import interactionPlugin from '@fullcalendar/interaction'
import zhCn from '@fullcalendar/core/locales/zh-cn'
import luxonPlugin from '@fullcalendar/luxon3'
import type { CalendarOptions, EventContentArg, EventInput } from '@fullcalendar/core'
import { taskGroups, taskTimeline, type WorkspaceProjection } from '../../shared/domain/workspace'
import { dateDay, shanghaiDate, type CourseOccurrence } from '../../shared/domain/academic'
import { taskCalendarEvents } from '../tasks/task-calendar'
import { scheduleCalendarEvents } from './schedule-calendar'
import { holidayCalendarEvents } from './holiday-calendar'
import { observanceCalendarEvents } from './observance-calendar'
import { tasksForList } from '../tasks/task-recurrence'
import type { HolidayController } from '../sync/holiday-controller'
import { useI18n } from '../../i18n'

export function useCalendarWorkspace(input: {
  projection: ComputedRef<WorkspaceProjection | null>
  holidays: HolidayController['state']
  schoolControlsWindow: boolean
  onCreate: (start: string, end?: string, allDay?: boolean) => void
  onOpen: (id: string, occurrence?: CourseOccurrence, occurrenceKey?: string) => void
  onReadonlyObservance: (value: { title: string; date: string }) => void
}) {
  const { projection, holidays, schoolControlsWindow } = input
  const { t } = useI18n()
const calendarCoursesOnly=ref(false)
const calendarTasksOnly=ref(false)
const calendarBoundariesOnly=ref(false)
const calendarObservancesOnly=ref(false)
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
    return t('calendar.semester-week',{name:semester.name,week:lastWeek<1?t('calendar.not-started'):week>semester.weekCount?t('calendar.ended'):first===last?t('calendar.week-number',{week:first}):t('calendar.week-range',{first,last})})
  }
  return t('calendar.semester-week',{name:semester.name,week:week<1?t('calendar.not-started'):week>semester.weekCount?t('calendar.ended'):t('calendar.week-number',{week})})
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
function courseMetadata(course:{teacher?:unknown;location?:unknown;importDetails?:unknown}) {
 const text=(value:unknown):value is string=>typeof value==='string' && !!value.trim()
 const normalize=(value:string)=>value.replace(/\s+/g,' ').trim()
 const original=text(course.importDetails)?course.importDetails:''
 const normalized=normalize(original)
 const extra=[course.teacher,course.location].filter(text).filter(value=>!normalized.includes(normalize(value)))
 return [original,...extra.filter((value,index,values)=>values.findIndex(other=>normalize(other)===normalize(value))===index)].filter(Boolean).join(' · ')
}
// Assign the full course set, never the visible occurrences; navigation cannot recolour a course.
const coursePalette=computed(()=>{
 const palette=new Map<string,number>()
 const usage=Array<number>(6).fill(0)
 const courses=[...(projection.value?.courses??[])].sort((a,b)=>a.id<b.id?-1:a.id>b.id?1:0)
 for(const course of courses) {
  let hash=2166136261
  for(let index=0;index<course.id.length;index++) hash=Math.imul(hash^course.id.charCodeAt(index),16777619)
  let slot=(hash>>>0)%usage.length
  for(let offset=1;offset<usage.length;offset++) {
   const candidate=((hash>>>0)+offset)%usage.length
   if(usage[candidate]!<usage[slot]!) slot=candidate
  }
  usage[slot]!++
  palette.set(course.id,slot+1)
 }
 return palette
})
function calendarEventKind(event:EventContentArg['event']) {
 const kind=event.extendedProps.entityKind
 return kind==='course'||kind==='task'||kind==='observance'?kind:'neutral'
}
const courseCalendarEvents=computed(()=> (projection.value?.occurrences??[]).flatMap<EventInput>(o=>{
 const details={entityId:o.courseId,entityKind:'course',courseColor:coursePalette.value.get(o.courseId),occurrence:o,metadata:courseMetadata(o)}
 if(calendarBoundariesOnly.value) return (['start','end'] as const).filter(boundary=>Date.parse(o[boundary])>=Date.parse(rangeStart.value) && Date.parse(o[boundary])<Date.parse(rangeEnd.value)).map(boundary=>({
  id:`${o.id}/${boundary}`,title:o.title,start:o[boundary],classNames:['course-event','calendar-point'],extendedProps:{...details,boundary,actualTime:t(boundary==='start'?'calendar.start-time':'calendar.end-time',{time:o[boundary].slice(11,16)})}
 }))
 return [{id:o.id,title:o.title,start:o.start,end:o.end,classNames:['course-event'],extendedProps:{...details,actualTime:`${o.start.slice(11,16)}–${o.end.slice(11,16)}`}}]
}))
function updateCalendarEventDetails(el:HTMLElement, info:Pick<EventContentArg,'event'|'timeText'>) {
 const kind=calendarEventKind(info.event)
 const palette=kind==='course' && info.event.extendedProps.courseColor
 el.dataset.eventKind=kind
 if(palette) el.dataset.courseColor=String(palette)
 else delete el.dataset.courseColor
 const token=palette?`course-${palette}`:kind==='neutral'?'personal':kind
 // Replace adapter inline colours here too; CSS variables alone cannot override inline fills.
 el.style.backgroundColor=`var(--color-${token}-${kind==='neutral'?'background':'bg'})`
 el.style.borderColor=`var(--color-${token}-border)`
 el.style.color=`var(--color-${token}-${kind==='neutral'?'ink':'text'})`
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
 events:[...(!calendarTasksOnly.value && !calendarCoursesOnly.value && !calendarBoundariesOnly.value && holidays.value.enabled ? holidayCalendarEvents(holidays.value.holidays,{start:rangeStart.value,end:rangeEnd.value}) : []),...(!calendarTasksOnly.value && !calendarCoursesOnly.value ? observanceCalendarEvents(projection.value?.observances??[],{range:{start:rangeStart.value,end:rangeEnd.value},boundariesOnly:calendarBoundariesOnly.value}) : []),...(!calendarTasksOnly.value && !calendarObservancesOnly.value ? courseCalendarEvents.value : []),...(!calendarTasksOnly.value && !calendarObservancesOnly.value ? scheduleCalendarEvents(projection.value?.schedules??[],{range:{start:rangeStart.value,end:rangeEnd.value},boundariesOnly:calendarBoundariesOnly.value}) : []),...(!calendarCoursesOnly.value && !calendarObservancesOnly.value ? taskCalendarEvents(projection.value?.tasks??[],{range:{start:rangeStart.value,end:rangeEnd.value},boundariesOnly:calendarBoundariesOnly.value}) : [])],
 dateClick:info=>input.onCreate(info.dateStr,undefined,info.allDay),
 select:info=>input.onCreate(info.startStr,info.endStr,info.allDay),
 eventClick:info=>{if(info.event.extendedProps.holiday)input.onReadonlyObservance({title:info.event.title,date:info.event.startStr.slice(0,10)});else input.onOpen(String(info.event.extendedProps.entityId),info.event.extendedProps.occurrence,info.event.extendedProps.occurrenceKey)},
 eventDidMount:info=>{
   updateCalendarEventDetails(info.el,info)
   info.el.tabIndex=0
   info.el.setAttribute('role','button')
   info.el.addEventListener('keydown',event=>{if(event.key==='Enter'||event.key===' '){event.preventDefault();if(info.event.extendedProps.holiday)input.onReadonlyObservance({title:info.event.title,date:info.event.startStr.slice(0,10)});else input.onOpen(String(info.event.extendedProps.entityId),info.event.extendedProps.occurrence,info.event.extendedProps.occurrenceKey)}})
 },
 datesSet:info=>{calendarTitle.value=info.view.title;rangeStart.value=shanghaiDate(info.view.activeStart);rangeEnd.value=shanghaiDate(info.view.activeEnd)},
}))
function setView(value:string){view.value=value;calendar.value?.getApi().changeView(value)}
function move(direction:number){if(direction===0)calendar.value?.getApi().today();else if(direction<0)calendar.value?.getApi().prev();else calendar.value?.getApi().next()}
function clearSelection(): void { calendar.value?.getApi().unselect() }
return {
  calendar, calendarTitle, view,
  calendarCoursesOnly, calendarTasksOnly, calendarBoundariesOnly, calendarObservancesOnly,
  teachingWeekLabels, todayTasks, unscheduledTasks,
  options, setView, move, calendarEventKind, vCalendarEventDetails, clearSelection,
}
}
