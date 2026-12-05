<script setup lang="ts">
import { reactive, ref } from 'vue'
import { DateTime } from 'luxon'
import type { EntityKind } from '../native'
import { useWorkspace, type Row } from '../state/workspace'
import { vDialog } from '../directives/dialog'
import type { TaskRange } from '../../features/calendar/calendar-actions'
import { taskStatusPayload } from '../../features/tasks/task-recurrence'
import { activeDueEstimate, dueEstimateDetails, type TaskStatus } from '../domain/workspace'
import { validInstant } from '../domain/instant'
import { ObservanceItem, TaskItem, ScheduleItem } from '../domain/planning'
import type { Task, Schedule } from '../domain/workspace'
const props = defineProps<{ kind: EntityKind; row?: Row; resolution?: boolean; taskRange?: TaskRange; scheduleRange?: {start?:string|null;end?:string|null;selectedDate?:string|null}; occurrenceKey?: string }>()
const emit = defineEmits<{ close: [] }>()
const { rows, save, resolve, busy, error } = useWorkspace()
const labels: Record<string,string> = {task:'任务',schedule:'日程',observance:'节日与纪念日',project:'任务组',semester:'课表设置',course:'课程',course_exception:'停调补课'}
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
 project:{name:'',notes:'',color:'#1d5fbf'},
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
function local(value:unknown) { return value ? DateTime.fromISO(String(value), { zone: 'Asia/Shanghai' }).toFormat("yyyy-MM-dd'T'HH:mm") : '' }
function timestamp(key:string,event:Event) { const value = (event.target as HTMLInputElement).value; if (value === local(form[key])) return; const next = value ? DateTime.fromISO(value, { zone:'Asia/Shanghai' }).toISO() : null; if (next && form[key] && Date.parse(next) === Date.parse(String(form[key]))) return; form[key] = next }
async function submit() {
 localError.value=''
 try {
 let payload: Record<string,unknown> = JSON.parse(JSON.stringify(form))
 if(props.kind==='schedule') {
  if(!payload.start || !payload.end) throw new Error('请填写日程开始和结束时间')
  if(!validInstant(String(payload.start)) || !validInstant(String(payload.end)) || Date.parse(String(payload.end)) <= Date.parse(String(payload.start))) throw new Error('结束时间须晚于开始时间')
  const minutes=reminder.value.trim() ? reminder.value.split(',').map(v=>v.trim()) : []
  if(minutes.some(v=>! /^\d+$/.test(v) || !Number.isInteger(Number(v)) || Number(v)<1 || Number(v)>525600)) throw new Error('提醒提前分钟须为 1 至 525600 的整数')
 }
 if(props.kind==='task') {
  payload.date = payload.date || null
  if ((payload.due ?? null) !== (props.row?.payload.due ?? null) || (payload.date ?? null) !== (props.row?.payload.date ?? null) || !activeDueEstimate(payload)) delete payload.dueEstimate
  if(payload.start && payload.due && Date.parse(String(payload.due)) <= Date.parse(String(payload.start))) throw new Error('截止时间须晚于开始时间')
  payload.recurrence = repeating.value ? {...recurrence,until:recurrence.until || null} : null
  if(repeating.value) {
   const anchor = String(payload.start || payload.due || payload.date || '')
   if(!anchor) throw new Error('重复任务需要日期、开始或截止时间')
   if(!Number.isInteger(recurrence.interval) || recurrence.interval < 1 || recurrence.interval > 1000) throw new Error('重复间隔须为 1 至 1000 的整数')
   const anchorDate = /^\d{4}-\d{2}-\d{2}$/.test(anchor) ? anchor : DateTime.fromISO(anchor,{zone:'Asia/Shanghai'}).toISODate()
   if(recurrence.until && anchorDate && recurrence.until < anchorDate) throw new Error('重复结束日期不能早于首次日期')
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
async function remove() {
 if (!confirm(form.recurrence ? '删除整组重复任务？所有次数都会删除。' : '删除此内容？关联内容会保留。')) return
 const item = props.kind === 'task' ? new TaskItem({ ...form, id } as Task)
  : props.kind === 'schedule' ? new ScheduleItem({ ...form, id } as Schedule)
  : props.kind === 'observance' ? new ObservanceItem({id,title:String(form.title ?? ''),date:String(form.date ?? '')}) : undefined
 const command = item?.deleteCommand() ?? {id,kind:props.kind,deleted:true,payload:null}
 if (await save(command,props.row?.entity.revision ?? 0)) emit('close')
}
</script>
<template>
<div v-dialog class="dialog-backdrop" @click.self="emit('close')"><section class="dialog" role="dialog" aria-modal="true" :aria-label="labels[kind]+'编辑'" @keydown.esc="emit('close')">
<header><h2>{{ resolution ? '合并编辑' : row ? '编辑' : '新建' }}{{ labels[kind] }}</h2><button aria-label="关闭编辑" @click="emit('close')">关闭</button></header>
<form @submit.prevent="submit" class="editor-form">
<p v-if="resolution" class="full muted">以所选候选版本为草稿，可参考其他候选合并内容。保存会解决打开草稿时已观察到的全部冲突版本；若版本已变化，保存将被拒绝，当前草稿仍会保留。取消不会更改工作区。</p>
<label v-if="'title' in form">名称<input v-model="form.title" required autofocus></label>
<label v-if="'name' in form">名称<input v-model="form.name" required autofocus></label>
<label v-if="kind==='task'">状态<select v-model="selectedStatus"><option value="todo">待办</option><option value="in_progress">进行中</option><option value="done">已完成</option></select></label>
<template v-if="kind==='task'"><label>截止时间（可选）<input type="datetime-local" :value="local(form.due)" @input="timestamp('due',$event)"></label><details class="full"><summary>更多设置</summary><label>开始时间（可选）<input type="datetime-local" :value="local(form.start)" @input="timestamp('start',$event)"></label><label>全天日期（可选）<input type="date" v-model="form.date"><small>没有截止与开始时间时，按此日期显示全天任务；也可全部留空。</small></label></details></template>
<template v-if="kind==='schedule'"><p v-if="scheduleRange?.selectedDate" class="full muted">选中日期：{{scheduleRange.selectedDate}}。请填写完整开始和结束时间。</p><label>开始时间<input type="datetime-local" :value="local(form.start)" @input="timestamp('start',$event)" required></label><label>结束时间<input type="datetime-local" :value="local(form.end)" @input="timestamp('end',$event)" required></label></template>
<label v-if="kind==='observance'">日期<input type="date" v-model="form.date" required><small>仅记录这一天，不设置时间或完成状态。</small></label>
<p v-if="kind==='task' && activeDueEstimate(form)" class="full muted">{{ dueEstimateDetails(form) }}</p>
<template v-if="kind==='task'"><label><span>重复任务</span><input type="checkbox" v-model="repeating"></label><template v-if="repeating"><label>每隔<input type="number" min="1" max="1000" required v-model.number="recurrence.interval"></label><label>重复单位<select v-model="recurrence.unit"><option value="day">天</option><option value="week">周</option><option value="month">月</option></select></label><label>重复结束日期（可选）<input type="date" v-model="recurrence.until"></label><p class="full muted">每次独立完成。状态仅修改当前选中次；名称、时间、地点、备注和重复规则修改整组任务。删除会删除整组。</p></template></template>
<template v-if="kind==='semester'"><label>第一教学周周一<input type="date" v-model="form.week1Monday" required></label><label>教学周数<input type="number" min="1" max="60" v-model.number="form.weekCount" required></label><label class="full">节次表（每行：节次 开始 结束）<textarea v-model="sections" placeholder="1 08:00 08:50" required rows="6"/></label><p class="full muted">学校时区：Asia/Shanghai。请按学校实际作息填写。</p></template>
<template v-if="kind==='course'"><label>课表 / 周次设置<select v-model="form.semesterId" required><option value="" disabled>选择课表</option><option v-for="s in rows.filter(r=>r.entity.kind==='semester')" :value="s.entity.id" :key="s.entity.id">{{ s.payload.name }} · 第一周 {{ s.payload.week1Monday }}</option></select><small v-if="!rows.some(r=>r.entity.kind==='semester')">请先导入课表并设置第一教学周。</small></label><label>星期<select v-model.number="form.weekday"><option v-for="(day,i) in ['一','二','三','四','五','六','日']" :key="i" :value="i+1">星期{{ day }}</option></select></label><label>开始节次<input type="number" min="1" max="100" v-model.number="form.startSection" required></label><label>结束节次<input type="number" :min="form.startSection" max="100" v-model.number="form.endSection" required></label><label class="full">教学周（逗号分隔）<input v-model="weeks" required placeholder="1,3,5,7"></label><label>教师<input v-model="form.teacher"></label></template>
<template v-if="kind==='course_exception'"><label class="full">课程<select v-model="form.courseId" required><option value="" disabled>选择课程</option><option v-for="c in rows.filter(r=>r.entity.kind==='course')" :key="c.entity.id" :value="c.entity.id">{{ c.payload.title }}</option></select></label><label>原课次日期<input type="date" v-model="form.originalDate" required></label><label>例外类型<select v-model="form.kind"><option value="cancel">停课</option><option value="move">调课</option><option value="extra">补课</option></select></label><template v-if="form.kind!=='cancel'"><label>新日期<input type="date" v-model="form.date" required></label><label>开始时间<input type="time" v-model="form.start" required></label><label>结束时间<input type="time" v-model="form.end" required></label></template></template>
<label v-if="kind==='task' || 'location' in form">地点<input v-model="form.location"></label>
<label v-if="'notes' in form" class="full">备注<textarea v-model="form.notes" rows="3"/></label>
<label v-if="'reminders' in form" class="full">{{kind==='schedule'?'开始前提醒（分钟，逗号分隔，留空不提醒）':'提醒提前分钟（逗号分隔，留空不提醒）'}}<input v-model="reminder" placeholder="10,30"><small>保存规则不代表系统通知已获授权。</small></label>
<p v-if="error || localError" role="alert" class="full">{{ localError || error }}</p>
<footer class="full"><button v-if="row && !resolution" type="button" class="danger" :disabled="busy" @click="remove">删除</button><button type="button" @click="emit('close')">取消</button><button class="primary" :disabled="busy">{{ busy?'保存中…':resolution?'保存并解决冲突':'保存到本机' }}</button></footer>
</form></section></div>
</template>
