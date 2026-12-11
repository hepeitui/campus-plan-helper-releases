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

// 为日历页面提供可响应的事件、筛选和导航状态，并将创建与打开操作交给调用方。
export function useCalendarWorkspace(input: {
  projection: ComputedRef<WorkspaceProjection | null>
  holidays: HolidayController['state']
  schoolControlsWindow: boolean
  ignoreInteraction: (event?: Event | null) => boolean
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
// 为日历侧栏展开重复任务，并从列表中排除已完成的实例。
const listTasks=computed(()=>tasksForList(projection.value?.tasks ?? [],new Date()).filter(task=>task.status!=='done'))
// 从待办列表中取出应显示在今日栏的任务。
const todayTasks=computed(()=>taskGroups(listTasks.value,new Date()).today)
// 从待办列表中取出没有可用日期或时间的任务，单独展示。
const unscheduledTasks=computed(()=>taskTimeline(listTasks.value).unscheduled)
const calendar=ref<InstanceType<typeof FullCalendar>>()
const calendarTitle=ref(''),view=ref(typeof window!=='undefined'&&window.matchMedia('(max-width: 640px)').matches?'timeGridDay':'timeGridWeek')
const calendarHeight = ref(Math.min(560,Math.max(360,window.innerHeight-350)))
const rangeStart = ref(shanghaiDate(new Date()))
const rangeEnd = ref(shanghaiDate(new Date()))
// 按视图的可见日期计算各学期的教学周标签；月视图可显示多周范围。
const teachingWeekLabels = computed(() => (projection.value?.semesters ?? []).map(semester => {
  const week = Math.floor((dateDay(rangeStart.value)-dateDay(semester.week1Monday))/7)+1
  if(view.value==='dayGridMonth') {
    const lastWeek = Math.floor((dateDay(rangeEnd.value)-1-dateDay(semester.week1Monday))/7)+1
    const first = Math.max(1,week), last = Math.min(semester.weekCount,lastWeek)
    return t('calendar.semester-week',{name:semester.name,week:lastWeek<1?t('calendar.not-started'):week>semester.weekCount?t('calendar.ended'):first===last?t('calendar.week-number',{week:first}):t('calendar.week-range',{first,last})})
  }
  return t('calendar.semester-week',{name:semester.name,week:week<1?t('calendar.not-started'):week>semester.weekCount?t('calendar.ended'):t('calendar.week-number',{week})})
}))
// 随窗口高度调整日历，限制最大和最小高度。
function resizeCalendarViewport() {
  calendarHeight.value = Math.min(560,Math.max(360,window.innerHeight-350))
}
// 挂载时仅在学校视图不接管窗口的情况下监听窗口尺寸变化。
onMounted(() => { if (!schoolControlsWindow) window.addEventListener('resize',resizeCalendarViewport) })
let calendarResizeObserver: ResizeObserver | undefined
let resizeFrame = 0
// 等日历组件更新完后，解除上一实例的尺寸观察并开始观察当前实例。
watch(calendar, instance => {
  calendarResizeObserver?.disconnect()
  if (!instance || !(instance.$el instanceof HTMLElement)) return
  let previousWidth = -1
  // 仅在日历宽度变化时安排下一帧重新布局，合并连续的尺寸通知。
  calendarResizeObserver = new ResizeObserver(entries => {
    const width = entries[0]?.contentRect.width
    if (width === undefined || width === previousWidth) return
    previousWidth = width
    cancelAnimationFrame(resizeFrame)
    // 在下一帧让 FullCalendar 按新尺寸重排。
    resizeFrame = requestAnimationFrame(() => instance.getApi().updateSize())
  })
  calendarResizeObserver.observe(instance.$el)
}, { flush:'post' })
// 卸载前释放尺寸观察和窗口监听，并取消尚未执行的重排。
onBeforeUnmount(() => {
  calendarResizeObserver?.disconnect()
  window.removeEventListener('resize',resizeCalendarViewport)
  cancelAnimationFrame(resizeFrame)
})
// 合并原始导入详情、教师与地点，避免重复显示已有的文字。
function courseMetadata(course:{teacher?:unknown;location?:unknown;importDetails?:unknown}) {
 // 只接受去除空白后仍有内容的字符串，并将其类型缩小为字符串。
 const text=(value:unknown):value is string=>typeof value==='string' && !!value.trim()
 // 折叠空白以便比较，不改变最终展示的原文。
 const normalize=(value:string)=>value.replace(/\s+/g,' ').trim()
 const original=text(course.importDetails)?course.importDetails:''
 const normalized=normalize(original)
 const extra=[course.teacher,course.location].filter(text).filter(value=>!normalized.includes(normalize(value)))
 return [original,...extra.filter((value,index,values)=>values.findIndex(other=>normalize(other)===normalize(value))===index)].filter(Boolean).join(' · ')
}
// 按全部课程分配颜色，而不是只看当前可见的上课实例；切换日历范围不会改变课程颜色。
// 按课程标识分配主题色，并在六个色位间尽量均匀分布。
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
// 识别有专属样式的事件类型，其余类型统一使用个人日程样式。
function calendarEventKind(event:EventContentArg['event']) {
 const kind=event.extendedProps.entityKind
 return kind==='course'||kind==='task'||kind==='observance'?kind:'neutral'
}
// 将课程实例显示为时间段，或在边界模式下只显示可见的开始和结束时刻。
const courseCalendarEvents=computed(()=> (projection.value?.occurrences??[]).flatMap<EventInput>(o=>{
 const details={entityId:o.courseId,entityKind:'course',courseColor:coursePalette.value.get(o.courseId),occurrence:o,metadata:courseMetadata(o)}
 if(calendarBoundariesOnly.value) return (['start','end'] as const).filter(boundary=>Date.parse(o[boundary])>=Date.parse(rangeStart.value) && Date.parse(o[boundary])<Date.parse(rangeEnd.value)).map(boundary=>({
  id:`${o.id}/${boundary}`,title:o.title,start:o[boundary],classNames:['course-event','calendar-point'],extendedProps:{...details,boundary,actualTime:t(boundary==='start'?'calendar.start-time':'calendar.end-time',{time:o[boundary].slice(11,16)})}
 }))
 return [{id:o.id,title:o.title,start:o.start,end:o.end,classNames:['course-event'],extendedProps:{...details,actualTime:`${o.start.slice(11,16)}–${o.end.slice(11,16)}`}}]
}))
// 刷新事件元素的主题颜色、悬浮提示和读屏标签。
function updateCalendarEventDetails(el:HTMLElement, info:Pick<EventContentArg,'event'|'timeText'>) {
 const kind=calendarEventKind(info.event)
 const palette=kind==='course' && info.event.extendedProps.courseColor
 el.dataset.eventKind=kind
 if(palette) el.dataset.courseColor=String(palette)
 else delete el.dataset.courseColor
 const token=palette?`course-${palette}`:kind==='neutral'?'personal':kind
 // 这里也要替换适配器设置的内联颜色，仅设置 CSS 变量无法覆盖内联填充色。
 el.style.backgroundColor=`var(--color-${token}-${kind==='neutral'?'background':'bg'})`
 el.style.borderColor=`var(--color-${token}-border)`
 el.style.color=`var(--color-${token}-${kind==='neutral'?'ink':'text'})`
 const details=[info.event.title,info.event.extendedProps.actualTime || info.timeText,info.event.extendedProps.metadata,info.event.extendedProps.location].filter(Boolean).join(' / ')
 el.title=details
 el.setAttribute('aria-label',details)
}
const vCalendarEventDetails:Directive<HTMLElement,EventContentArg>={
 // 在事件内容更新后同步外层事件元素的样式和说明。
 updated(el,{value}) { const event=el.closest<HTMLElement>('.fc-event');if(event)updateCalendarEventDetails(event,value) },
}
// 按当前可见范围和筛选状态组合日历事件与交互配置。
const options=computed<CalendarOptions>(()=>({
 // 选区校验仅接受起止不是同一时刻的选择。
 plugins:[timeGridPlugin,dayGridPlugin,interactionPlugin,luxonPlugin],timeZone:'Asia/Shanghai',locale:zhCn,initialView:view.value,views:{dayGridMonth:{dayMaxEvents:2,moreLinkClick:'popover',eventDisplay:'block',dayHeaderFormat:{weekday:'short'}}},headerToolbar:false,firstDay:1,allDaySlot:true,nowIndicator:true,height:calendarHeight.value,handleWindowResize:true,scrollTime:calendarBoundariesOnly.value?'00:00:00':'08:00:00',slotMinTime:'00:00:00',slotMaxTime:'24:00:00',slotDuration:'00:30:00',snapDuration:'00:30:00',slotLabelInterval:'01:00:00',slotLabelFormat:{hour:'2-digit',minute:'2-digit',hour12:false},dayHeaderFormat:{weekday:'short',month:'numeric',day:'numeric'},selectable:true,selectMinDistance:8,editable:false,selectAllow:info=>info.start.getTime()!==info.end.getTime(),
 slotEventOverlap:false,eventMaxStack:2,moreLinkClick:'popover',eventMinHeight:44,eventShortHeight:44,
 // FullCalendar 需要给时间点留出布局空间，但不能把没有结束时间的事件画成一小时的时间块。
 defaultTimedEventDuration:'00:00:01',
 eventOrder:'holidayOrder,start,-duration,allDay,title',eventOrderStrict:true,
 events:[...(!calendarTasksOnly.value && !calendarCoursesOnly.value && !calendarBoundariesOnly.value && holidays.value.enabled ? holidayCalendarEvents(holidays.value.holidays,{start:rangeStart.value,end:rangeEnd.value}) : []),...(!calendarTasksOnly.value && !calendarCoursesOnly.value ? observanceCalendarEvents(projection.value?.observances??[],{range:{start:rangeStart.value,end:rangeEnd.value},boundariesOnly:calendarBoundariesOnly.value}) : []),...(!calendarTasksOnly.value && !calendarObservancesOnly.value ? courseCalendarEvents.value : []),...(!calendarTasksOnly.value && !calendarObservancesOnly.value ? scheduleCalendarEvents(projection.value?.schedules??[],{range:{start:rangeStart.value,end:rangeEnd.value},boundariesOnly:calendarBoundariesOnly.value}) : []),...(!calendarCoursesOnly.value && !calendarObservancesOnly.value ? taskCalendarEvents(projection.value?.tasks??[],{range:{start:rangeStart.value,end:rangeEnd.value},boundariesOnly:calendarBoundariesOnly.value}) : [])],
 // 点击日历空白处时，用该日或时刻作为创建起点。
 dateClick:info=>{if(!input.ignoreInteraction(info.jsEvent))input.onCreate(info.dateStr,undefined,info.allDay)},
 // 拖选完成后，将完整选区和全天标记交给创建入口。
 select:info=>{if(!input.ignoreInteraction(info.jsEvent))input.onCreate(info.startStr,info.endStr,info.allDay)},
 // 点击事件时，区分只读节日与可打开的实体，并传递具体实例身份。
 eventClick:info=>{if(info.event.extendedProps.holiday)input.onReadonlyObservance({title:info.event.title,date:info.event.startStr.slice(0,10)});else input.onOpen(String(info.event.extendedProps.entityId),info.event.extendedProps.occurrence,info.event.extendedProps.occurrenceKey)},
 // 事件挂载后设置样式及读屏说明，并让键盘用户可以聚焦和打开事件。
 eventDidMount:info=>{
   updateCalendarEventDetails(info.el,info)
   info.el.tabIndex=0
   info.el.setAttribute('role','button')
   // 回车和空格触发与鼠标点击相同的打开操作，并阻止默认行为。
   info.el.addEventListener('keydown',event=>{if(event.key==='Enter'||event.key===' '){event.preventDefault();if(info.event.extendedProps.holiday)input.onReadonlyObservance({title:info.event.title,date:info.event.startStr.slice(0,10)});else input.onOpen(String(info.event.extendedProps.entityId),info.event.extendedProps.occurrence,info.event.extendedProps.occurrenceKey)}})
 },
 // 导航或切换视图后，同步标题及上海时区的可见日期范围。
 datesSet:info=>{calendarTitle.value=info.view.title;rangeStart.value=shanghaiDate(info.view.activeStart);rangeEnd.value=shanghaiDate(info.view.activeEnd)},
}))
// 切换日历视图，同时更新用于计算教学周标签的视图状态。
function setView(value:string, returnToday = false){
 view.value=value
 calendar.value?.getApi().changeView(value, returnToday ? new Date() : undefined)
}
// 按方向翻到上一页、下一页，或回到今天。
function move(direction:number){if(direction===0)calendar.value?.getApi().today();else if(direction<0)calendar.value?.getApi().prev();else calendar.value?.getApi().next()}
// 清除 FullCalendar 中当前选中的时间范围。
function clearSelection(): void { calendar.value?.getApi().unselect() }
return {
  calendar, calendarTitle, view,
  calendarCoursesOnly, calendarTasksOnly, calendarBoundariesOnly, calendarObservancesOnly,
  teachingWeekLabels, todayTasks, unscheduledTasks,
  options, setView, move, calendarEventKind, vCalendarEventDetails, clearSelection,
}
}
