<script setup lang="ts">
// 统一编辑任务、日程、课程等实体，并处理冲突合并与单次重复任务状态。
// 从已有载荷建立表单，校验日期、周次和提醒后经工作区接口保存，不直接操作数据库。
import { reactive, ref } from 'vue'
import { DateTime } from 'luxon'
import type { EntityKind } from '../../shared/domain/contracts'
import { useWorkspace, type Row } from '../../shared/state/workspace'
import { vDialog } from '../../shared/directives/dialog'
import type { TaskRange } from '../calendar/calendar-actions'
import { taskStatusPayload } from '../tasks/task-recurrence'
import { activeDueEstimate, dueEstimateDetails, type TaskStatus } from '../../shared/domain/workspace'
import { validInstant } from '../../shared/domain/instant'
import { ObservanceItem, TaskItem, ScheduleItem } from '../../shared/domain/planning'
import type { Task, Schedule } from '../../shared/domain/workspace'
import { useI18n } from '../../i18n'
const { t } = useI18n()
const props = defineProps<{ kind: EntityKind; row?: Row; resolution?: boolean; taskRange?: TaskRange; scheduleRange?: {start?:string|null;end?:string|null;selectedDate?:string|null}; occurrenceKey?: string }>()
const emit = defineEmits<{ close: [] }>()
const { rows, save, resolve, busy, error } = useWorkspace()
// 将实体类型转换为编辑器标题使用的本地化名称。
const kindLabel = () => t(`entity.kind.${props.kind.replace('_', '-')}`)
const weekdays = ['monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday', 'sunday']
interface EditorForm {
  title?: string; name?: string; status?: string; projectId?: string | null; notes?: string | null
  start?: string | null; due?: string | null; end?: string | null; location?: string | null
  timezone?: string; week1Monday?: string; weekCount?: number
  sections?: Array<{section:number;start:string;end:string}>
  semesterId?: string; sourceId?: string; source?: string; externalId?: string | null
  teacher?: string | null; weekday?: number; startSection?: number; endSection?: number; weeks?: number[]
  courseId?: string; originalDate?: string; kind?: string; date?: string | null
  recurrence?: {unit:'day'|'week'|'month';interval:number;until?:string|null}|null; color?: string; reminders?: Array<{minutesBefore:number}>
  [key:string]: unknown
}
const id = props.row?.entity.id ?? crypto.randomUUID()
const defaults: Record<string,Record<string,unknown>> = {
 task:{title:'',status:'todo',projectId:null,notes:'',date:null,location:'',start:null,due:null,reminders:[],sourceId:null,sourceStatus:null},
 schedule:{title:'',start:null,end:null,notes:'',location:'',reminders:[{minutesBefore:10}]},
 observance:{title:'',date:''},
 project:{name:'',notes:'',color: props.kind === 'project' && !props.row ? getComputedStyle(document.documentElement).getPropertyValue('--color-task-1').trim() : ''},
 semester:{name:'',timezone:'Asia/Shanghai',week1Monday:'',weekCount:20,sections:[]},
 course:{title:'',semesterId:'',sourceId:crypto.randomUUID(),source:'file',externalId:null,teacher:'',location:'',weekday:1,startSection:1,endSection:2,weeks:[],notes:'',reminders:[]},
 course_exception:{courseId:'',originalDate:'',kind:'cancel',date:null,start:null,end:null,notes:'',reminders:[]},
}
const form = reactive<EditorForm>(JSON.parse(JSON.stringify(props.row?.payload ?? defaults[props.kind] ?? {})))
if (props.kind === 'task' && !props.row && props.taskRange) Object.assign(form, props.taskRange)
if (props.kind === 'schedule' && !props.row && props.scheduleRange) { form.start=props.scheduleRange.start??null;form.end=props.scheduleRange.end??null }
if (props.kind === 'observance' && !props.row) form.date = props.taskRange?.date ?? props.taskRange?.start?.slice(0,10) ?? ''
if (props.kind === 'schedule' && !Array.isArray(form.reminders)) form.reminders=[]
const selectedStatus = ref<TaskStatus>((props.occurrenceKey ? (form.occurrenceStatuses as Record<string,TaskStatus> | undefined)?.[props.occurrenceKey] ?? 'todo' : form.status ?? 'todo') as TaskStatus)
const repeating = ref(Boolean(form.recurrence))
const recurrence = reactive({unit:form.recurrence?.unit ?? 'week',interval:form.recurrence?.interval ?? 1,until:form.recurrence?.until ?? ''})
const weeks = ref((form.weeks ?? []).join(','))
const sections = ref((form.sections ?? []).map(s => `${s.section} ${s.start} ${s.end}`).join('\n'))
const reminder = ref((form.reminders ?? []).map(r=>r.minutesBefore).join(','))
const initialWeeks = weeks.value
const initialSections = sections.value
const initialReminder = reminder.value
const localError = ref('')
// 将保存的时间显示为上海时区的表单日期时间值，空值留空。
function local(value:unknown) { return value ? DateTime.fromISO(String(value), { zone: 'Asia/Shanghai' }).toFormat("yyyy-MM-dd'T'HH:mm") : '' }
// 将用户输入按上海时区写回表单；时间不变时保留原值。
function timestamp(key:string,event:Event) { const value = (event.target as HTMLInputElement).value; if (value === local(form[key])) return; const next = value ? DateTime.fromISO(value, { zone:'Asia/Shanghai' }).toISO() : null; if (next && form[key] && Date.parse(next) === Date.parse(String(form[key]))) return; form[key] = next }
// 校验并整理当前实体的字段，执行保存或冲突解决，成功后关闭编辑器。
async function submit() {
 localError.value=''
 try {
 let payload: Record<string,unknown> = JSON.parse(JSON.stringify(form))
 if(props.kind==='schedule') {
  if(!payload.start || !payload.end) throw new Error(t('entity.validation.schedule-times-required'))
  if(!validInstant(String(payload.start)) || !validInstant(String(payload.end)) || Date.parse(String(payload.end)) <= Date.parse(String(payload.start))) throw new Error(t('entity.validation.end-after-start'))
  const minutes=reminder.value.trim() ? reminder.value.split(',').map(v=>v.trim()) : []
  if(minutes.some(v=>! /^\d+$/.test(v) || !Number.isInteger(Number(v)) || Number(v)<1 || Number(v)>525600)) throw new Error(t('entity.validation.reminder-minutes'))
 }
 if(props.kind==='task') {
  payload.date = payload.date || null
  if ((payload.due ?? null) !== (props.row?.payload.due ?? null) || (payload.date ?? null) !== (props.row?.payload.date ?? null) || !activeDueEstimate(payload)) delete payload.dueEstimate
  if(payload.start && payload.due && Date.parse(String(payload.due)) <= Date.parse(String(payload.start))) throw new Error(t('entity.validation.due-after-start'))
  payload.recurrence = repeating.value ? {...recurrence,until:recurrence.until || null} : null
  if(repeating.value) {
   const anchor = String(payload.start || payload.due || payload.date || '')
   if(!anchor) throw new Error(t('entity.validation.repeat-anchor'))
   if(!Number.isInteger(recurrence.interval) || recurrence.interval < 1 || recurrence.interval > 1000) throw new Error(t('entity.validation.repeat-interval'))
   const anchorDate = /^\d{4}-\d{2}-\d{2}$/.test(anchor) ? anchor : DateTime.fromISO(anchor,{zone:'Asia/Shanghai'}).toISODate()
   if(recurrence.until && anchorDate && recurrence.until < anchorDate) throw new Error(t('entity.validation.repeat-until'))
   const key = props.occurrenceKey ?? anchor
   payload = taskStatusPayload(payload,selectedStatus.value,key)
  } else payload = taskStatusPayload(payload,selectedStatus.value)
 }
 if ('reminders' in payload && (!props.resolution || reminder.value !== initialReminder)) payload.reminders = reminder.value.trim() ? reminder.value.split(',').map(v=>({minutesBefore:Number(v.trim())})) : []
 if(props.kind==='course' && (!props.resolution || weeks.value !== initialWeeks)) payload.weeks = [...new Set(weeks.value.split(/[,，\s]+/).filter(Boolean).map(Number))].sort((a,b)=>a-b)
 if(props.kind==='semester' && (!props.resolution || sections.value !== initialSections)) payload.sections = sections.value.trim().split('\n').map(line=>{const [section,start,end]=line.trim().split(/\s+/);return {section:Number(section),start,end}})
 if(props.kind==='course_exception' && payload.kind==='cancel') {payload.date=null;payload.start=null;payload.end=null}
 const command = props.kind === 'observance' ? new ObservanceItem({id,title:String(payload.title ?? ''),date:String(payload.date ?? '')}).saveCommand()
  : props.kind === 'task' ? new TaskItem({ ...payload, id } as Task).saveCommand()
  : props.kind === 'schedule' ? new ScheduleItem({ ...payload, id } as Schedule).saveCommand()
  : {id,kind:props.kind,deleted:false,payload}
 if(await (props.resolution ? resolve : save)(command,props.row?.entity.revision ?? 0)) emit('close')
 } catch(cause) {localError.value=String(cause)}
}
// 确认后以当前修订号删除实体；重复任务删除的是整组而非单次实例。
async function remove() {
 if (!confirm(t(form.recurrence ? 'tasks.confirm-delete-series' : 'entity.confirm-delete'))) return
 const item = props.kind === 'task' ? new TaskItem({ ...form, id } as Task)
  : props.kind === 'schedule' ? new ScheduleItem({ ...form, id } as Schedule)
  : props.kind === 'observance' ? new ObservanceItem({id,title:String(form.title ?? ''),date:String(form.date ?? '')}) : undefined
 const command = item?.deleteCommand() ?? {id,kind:props.kind,deleted:true,payload:null}
 if (await save(command,props.row?.entity.revision ?? 0)) emit('close')
}
</script>
<template>
<div v-dialog class="dialog-backdrop" @click.self="emit('close')">
<section class="dialog entity-editor" role="dialog" aria-modal="true" :aria-label="t('entity.editor-label', {kind: kindLabel()})" @keydown.esc="emit('close')">
<header>
  <h2>{{ t(resolution ? 'entity.merge-title' : row ? 'entity.edit-title' : 'entity.create-title', {kind: kindLabel()}) }}</h2>
  <button type="button" :aria-label="t('entity.close-editor')" @click="emit('close')">{{ t('common.close') }}</button>
</header>
<form @submit.prevent="submit" class="editor-form">
<p v-if="resolution" class="full muted">{{ t('entity.merge-hint') }}</p>
<label v-if="'title' in form">{{ t('entity.name') }}<input v-model="form.title" :placeholder="t('entity.name-placeholder')" required autofocus></label>
<label v-if="'name' in form">{{ t('entity.name') }}<input v-model="form.name" :placeholder="t('entity.name-placeholder')" required autofocus></label>
<label v-if="kind==='task'">{{ t('entity.status') }}<select v-model="selectedStatus"><option value="todo">{{ t('tasks.status.todo') }}</option><option value="in_progress">{{ t('tasks.status.in-progress') }}</option><option value="done">{{ t('tasks.status.completed') }}</option></select></label>
<template v-if="kind==='task'">
  <label>{{ t('entity.optional-deadline') }}<input type="datetime-local" :value="local(form.due)" @input="timestamp('due',$event)"></label>
  <details class="full editor-more"><summary>{{ t('entity.more-settings') }}</summary><div class="editor-more-fields">
    <label>{{ t('entity.optional-start') }}<input type="datetime-local" :value="local(form.start)" @input="timestamp('start',$event)"></label>
    <label>{{ t('entity.optional-date') }}<input type="date" v-model="form.date"><small>{{ t('entity.date-hint') }}</small></label>
  </div></details>
</template>
<template v-if="kind==='schedule'">
  <p v-if="scheduleRange?.selectedDate" class="full muted">{{ t('entity.selected-date', {date: scheduleRange.selectedDate}) }}</p>
  <label>{{ t('entity.start-time') }}<input type="datetime-local" :value="local(form.start)" @input="timestamp('start',$event)" required></label>
  <label>{{ t('entity.end-time') }}<input type="datetime-local" :value="local(form.end)" @input="timestamp('end',$event)" required></label>
</template>
<label v-if="kind==='observance'">{{ t('entity.date') }}<input type="date" v-model="form.date" required><small>{{ t('entity.observance-hint') }}</small></label>
<p v-if="kind==='task' && activeDueEstimate(form)" class="full muted">{{ dueEstimateDetails(form) }}</p>
<template v-if="kind==='task'">
  <label class="full editor-check"><input type="checkbox" v-model="repeating"><span>{{ t('entity.repeating-task') }}</span></label>
  <template v-if="repeating">
    <label>{{ t('entity.repeat-interval') }}<input type="number" min="1" max="1000" required v-model.number="recurrence.interval"></label>
    <label>{{ t('entity.repeat-unit') }}<select v-model="recurrence.unit"><option value="day">{{ t('common.day') }}</option><option value="week">{{ t('common.week') }}</option><option value="month">{{ t('common.month') }}</option></select></label>
    <label>{{ t('entity.repeat-until') }}<input type="date" v-model="recurrence.until"></label>
    <p class="full muted">{{ t('entity.repeat-hint') }}</p>
  </template>
</template>
<template v-if="kind==='semester'">
  <label>{{ t('course.first-week-monday') }}<input type="date" v-model="form.week1Monday" required></label>
  <label>{{ t('course.week-count') }}<input type="number" min="1" max="60" v-model.number="form.weekCount" required></label>
  <label class="full">{{ t('course.sections-table') }}<textarea v-model="sections" :placeholder="t('course.sections-placeholder')" required rows="6"/></label>
  <p class="full muted">{{ t('course.timezone-hint') }}</p>
</template>
<template v-if="kind==='course'">
  <label>{{ t('course.semester') }}<select v-model="form.semesterId" required><option value="" disabled>{{ t('course.choose-semester') }}</option><option v-for="s in rows.filter(r=>r.entity.kind==='semester')" :value="s.entity.id" :key="s.entity.id">{{ t('course.semester-option', {name: s.payload.name, date: s.payload.week1Monday}) }}</option></select><small v-if="!rows.some(r=>r.entity.kind==='semester')">{{ t('course.semester-required') }}</small></label>
  <label>{{ t('course.day-of-week') }}<select v-model.number="form.weekday"><option v-for="(day,i) in weekdays" :key="day" :value="i+1">{{ t(`common.weekday.${day}`) }}</option></select></label>
  <label>{{ t('course.start-section') }}<input type="number" min="1" max="100" v-model.number="form.startSection" required></label>
  <label>{{ t('course.end-section') }}<input type="number" :min="form.startSection" max="100" v-model.number="form.endSection" required></label>
  <label class="full">{{ t('course.weeks-input') }}<input v-model="weeks" required :placeholder="t('course.weeks-placeholder')"></label>
  <label>{{ t('course.teacher') }}<input v-model="form.teacher"></label>
</template>
<template v-if="kind==='course_exception'">
  <label class="full">{{ t('entity.kind.course') }}<select v-model="form.courseId" required><option value="" disabled>{{ t('course.choose-course') }}</option><option v-for="c in rows.filter(r=>r.entity.kind==='course')" :key="c.entity.id" :value="c.entity.id">{{ c.payload.title }}</option></select></label>
  <label>{{ t('course.original-date') }}<input type="date" v-model="form.originalDate" required></label>
  <label>{{ t('course.exception-type') }}<select v-model="form.kind"><option value="cancel">{{ t('course.exception.cancel') }}</option><option value="move">{{ t('course.exception.move') }}</option><option value="extra">{{ t('course.exception.extra') }}</option></select></label>
  <template v-if="form.kind!=='cancel'">
    <label>{{ t('course.new-date') }}<input type="date" v-model="form.date" required></label>
    <label>{{ t('entity.start-time') }}<input type="time" v-model="form.start" required></label>
    <label>{{ t('entity.end-time') }}<input type="time" v-model="form.end" required></label>
  </template>
</template>
<label v-if="kind==='task' || 'location' in form">{{ t('entity.location') }}<input v-model="form.location"></label>
<label v-if="'notes' in form" class="full">{{ t('entity.notes') }}<textarea v-model="form.notes" rows="3"/></label>
<label v-if="'reminders' in form" class="full">{{ t(kind==='schedule'?'entity.schedule-reminder-minutes':'entity.reminder-minutes') }}<input v-model="reminder" :placeholder="t('entity.reminder-placeholder')"><small>{{ t('entity.reminder-hint') }}</small></label>
<p v-if="error || localError" role="alert" class="full error">{{ localError || error }}</p>
<footer class="full"><button v-if="row && !resolution" type="button" class="danger" :disabled="busy" @click="remove">{{ t('common.delete') }}</button><button type="button" @click="emit('close')">{{ t('common.cancel') }}</button><button class="primary" :disabled="busy">{{ t(busy?'common.saving':resolution?'entity.save-resolve':'entity.save-local') }}</button></footer>
</form>
</section>
</div>
</template>

<style scoped>
.editor-more-fields {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: var(--space-lg);
  padding-top: var(--space-lg);
}
.editor-more summary {
  min-height: var(--height-md);
  padding-block: var(--space-sm);
  cursor: pointer;
  color: var(--color-text-primary);
}
.entity-editor .editor-check {
  display: flex;
  flex-direction: row;
  align-items: center;
  gap: var(--space-md);
  min-height: var(--height-md);
}
.editor-form label,
.editor-more-fields > label {
  min-width: 0;
}
.editor-form input,
.editor-form select,
.editor-form textarea {
  min-width: 0;
  max-width: 100%;
}
@media (max-width: 640px) {
  .editor-more-fields { grid-template-columns: minmax(0, 1fr); }
  .editor-more summary, .entity-editor .editor-check { min-height: var(--height-lg); }
}
</style>
