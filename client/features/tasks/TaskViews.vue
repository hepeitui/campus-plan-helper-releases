<script setup lang="ts">
import { computed } from 'vue'
import { DateTime } from 'luxon'
import { activeDueEstimate, dueEstimateDetails } from '../../shared/domain/workspace'
import type { Task, TaskOccurrence, TaskStatus } from '../../shared/domain/workspace'
import { tasksForList, taskStatusPayload } from './task-recurrence'
import { useWorkspace, type Row } from '../../shared/state/workspace'
import { taskColor } from './task-color'
const props=defineProps<{tasks:Task[]}>()
const emit=defineEmits<{edit:[row:Row,occurrenceKey?:string];create:[]}>()
const {rows,save,busy}=useWorkspace()
const states=[{id:'todo',label:'待办'},{id:'in_progress',label:'进行中'},{id:'done',label:'已完成'}]
const filtered=computed(()=>{
  const time=(task:Task)=>{
    for(const value of [task.due,task.start,task.date]){
      if(!value)continue
      const date=DateTime.fromISO(value,{zone:'Asia/Shanghai'})
      if(date.isValid)return date.toMillis()
    }
    return Infinity
  }
  return tasksForList(props.tasks,new Date()).map(task=>({task,time:time(task)}))
    .sort((a,b)=>Number(a.task.status==='done')-Number(b.task.status==='done')||(a.time===b.time?0:a.time<b.time?-1:1)||a.task.id.localeCompare(b.task.id))
    .map(item=>item.task)
})
function row(task:TaskOccurrence){return rows.value.find(r=>r.entity.id===task.entityId)}
function edit(task:TaskOccurrence){const found=row(task);if(found)emit('edit',found,task.occurrenceKey)}
async function status(task:TaskOccurrence,value:string){if(busy.value)return;const found=row(task);if(found)await save({id:found.entity.id,kind:'task',deleted:false,payload:taskStatusPayload(found.payload,value as TaskStatus,task.occurrenceKey)},found.entity.revision)}
async function remove(task:TaskOccurrence){
  if(busy.value)return
  const found=row(task)
  if(!found || !confirm(found.payload.recurrence ? '删除整组重复任务？所有次数都会删除。' : `删除「${task.title}」？`))return
  await save({id:found.entity.id,kind:'task',deleted:true,payload:null},found.entity.revision)
}
const format=(v:string|null|undefined)=>!v?'未安排':/^\d{4}-\d{2}-\d{2}$/.test(v)?`${v} 全天`:new Intl.DateTimeFormat('zh-CN',{month:'numeric',day:'numeric',hour:'2-digit',minute:'2-digit',timeZone:'Asia/Shanghai'}).format(new Date(v))
const estimateLabel=(task:Task)=>activeDueEstimate(task)?'预计 · ':''
</script>
<template>
<div class="task-tools" data-onboarding="tasks"><p class="muted">未完成任务在前，已完成任务在后；各组按时间先后排列，无日期的任务在组内最后。</p><button class="primary" @click="emit('create')">新建安排</button></div>
<div class="task-list" aria-label="任务列表">
    <div v-for="task in filtered" :key="task.id" class="task-row">
      <input type="checkbox" :aria-label="'完成'+task.title" :checked="task.status==='done'" :disabled="busy" @change="status(task,task.status==='done'?'todo':'done')">
      <button class="task-name" :title="dueEstimateDetails(task)" @click="edit(task)"><span class="identity-dot" :style="{backgroundColor:taskColor(task.entityId)}" aria-hidden="true"></span>{{task.title}}<small>{{estimateLabel(task)}}{{activeDueEstimate(task) ? format(task.due || task.date) : task.notes || format(task.due || task.start || task.date)}}</small></button>
      <select :aria-label="task.title+'状态'" :value="task.status" :disabled="busy" @change="status(task,($event.target as HTMLSelectElement).value)"><option v-for="s in states" :key="s.id" :value="s.id">{{s.label}}</option></select>
      <button class="task-delete" :aria-label="'删除'+task.title" :disabled="busy" @click="remove(task)">删除</button>
    </div>
  <p v-if="!filtered.length" class="empty-row">暂无任务，可新建任务或调整筛选条件。</p>
</div>
</template>
<style scoped>
.identity-dot{display:inline-block;width:.5rem;height:.5rem;border-radius:50%;margin-right:.5rem;flex-shrink:0}
.task-tools{display:flex;justify-content:space-between}
.task-row{display:grid;grid-template-columns:auto minmax(0,1fr) auto auto}
.task-delete{font-size:.85rem;white-space:nowrap}
@media(max-width:600px){.task-row{grid-template-columns:auto minmax(0,1fr) auto}.task-row select{grid-column:2}.task-row .task-delete{grid-column:3;grid-row:1 / span 2}}
</style>
