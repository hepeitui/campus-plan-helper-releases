<script setup lang="ts">
// 展示按完成状态、日期与方向排序的任务实例，并提供创建、编辑及状态操作。
// 重复任务按实例键更新，整组删除需明确确认；所有变更经当前实体修订提交。
import { computed, ref, useId } from 'vue'
import { DateTime } from 'luxon'
import { useI18n } from '../../i18n'
import { activeDueEstimate, dueEstimateDetails } from '../../shared/domain/workspace'
import type { Task, TaskOccurrence, TaskStatus } from '../../shared/domain/workspace'
import { tasksForList, taskStatusPayload } from './task-recurrence'
import { useWorkspace, type Row } from '../../shared/state/workspace'
import { taskColor } from './task-color'

const props = defineProps<{ tasks: Task[] }>()
const emit = defineEmits<{ edit: [row: Row, occurrenceKey?: string]; create: [] }>()
const { t, locale } = useI18n()
const { rows, save, busy } = useWorkspace()
const sortOrder = ref('ascending')
const descriptionPrefix = useId()
// 按任务实例和字段生成唯一的说明元素 ID，供控件引用。
function descriptionId(task: TaskOccurrence, field: 'time' | 'notes') {
  return `${descriptionPrefix}-${encodeURIComponent(task.id)}-${field}`
}
// 为控件组合时间和可选备注的读屏说明引用。
function descriptionIds(task: TaskOccurrence) {
  return `${descriptionId(task, 'time')}${task.notes ? ` ${descriptionId(task, 'notes')}` : ''}`
}
// 为状态下拉框提供可用状态及本地化标签。
const states = computed(() => [
  { id: 'todo', label: t('tasks.status.todo') },
  { id: 'in_progress', label: t('tasks.status.in-progress') },
  { id: 'done', label: t('tasks.status.completed') },
])
// 展开列表所需的任务实例，先按是否完成分组，再在组内按时间排序。
const filtered = computed(() => {
  // 依次取有效的截止、开始或日期作为排序时间；全为空或无效时排在组末。
  const time = (task: Task) => {
    for (const value of [task.due, task.start, task.date]) {
      if (!value) continue
      const date = DateTime.fromISO(value, { zone: 'Asia/Shanghai' })
      if (date.isValid) return date.toMillis()
    }
    return Infinity
  }
  return tasksForList(props.tasks, new Date()).map(task => ({ task, time: time(task) }))
    .sort((a, b) => {
      const group = Number(a.task.status === 'done') - Number(b.task.status === 'done')
      if (group) return group
      // 无日期的任务在升序和降序中都排在末尾；时间相同则按标识排序。
      if (a.time !== b.time) {
        if (a.time === Infinity) return 1
        if (b.time === Infinity) return -1
        return sortOrder.value === 'ascending' ? a.time - b.time : b.time - a.time
      }
      return a.task.id.localeCompare(b.task.id)
    })
    .map(item => item.task)
})
// 从任务实例追溯工作区中保存的原始任务实体。
function row(task: TaskOccurrence) { return rows.value.find(r => r.entity.id === task.entityId) }
// 打开原始任务的编辑入口，并传递具体实例键。
function edit(task: TaskOccurrence) { const found = row(task); if (found) emit('edit', found, task.occurrenceKey) }
// 用当前实体修订号保存状态；重复任务只更新所选实例。
async function status(task: TaskOccurrence, value: string) {
  if (busy.value) return
  const found = row(task)
  if (found) await save({ id: found.entity.id, kind: 'task', deleted: false, payload: taskStatusPayload(found.payload, value as TaskStatus, task.occurrenceKey) }, found.entity.revision)
}
// 确认后提交删除命令；重复任务明确提示会删除整组。
async function remove(task: TaskOccurrence) {
  if (busy.value) return
  const found = row(task)
  if (!found || !confirm(found.payload.recurrence ? t('tasks.confirm-delete-series') : t('tasks.confirm-delete-title', { title: task.title }))) return
  await save({ id: found.entity.id, kind: 'task', deleted: true, payload: null }, found.entity.revision)
}
// 区分无日期、全天日期和具体时刻，具体时刻按上海时区显示。
function format(value: string | null | undefined) {
  if (!value) return t('common.unscheduled')
  if (/^\d{4}-\d{2}-\d{2}$/.test(value)) return t('common.all-day-date', { date: value })
  return new Intl.DateTimeFormat(locale.value, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', timeZone: 'Asia/Shanghai' }).format(new Date(value))
}
</script>
<template>
  <section class="task-view" :aria-label="t('tasks.list-label')">
    <div class="task-tools" data-onboarding="tasks">
      <label class="task-sort">
        <span>{{ t('tasks.sort-by-time') }}</span>
        <select v-model="sortOrder" :aria-label="t('tasks.sort-by-time')">
          <option value="ascending">{{ t('tasks.sort-ascending') }}</option>
          <option value="descending">{{ t('tasks.sort-descending') }}</option>
        </select>
      </label>
      <button class="primary" @click="emit('create')">{{ t('tasks.action.create') }}</button>
    </div>
    <p class="task-sort-hint">{{ t('tasks.sort-hint') }}</p>
    <ul v-if="filtered.length" class="task-list">
      <li v-for="task in filtered" :key="task.id" class="task-row" :class="{ 'is-done': task.status === 'done' }">
        <label class="task-check" :title="t(task.status === 'done' ? 'tasks.restore-label' : 'tasks.complete-label', { title: task.title })">
          <input type="checkbox" :aria-label="t(task.status === 'done' ? 'tasks.restore-label' : 'tasks.complete-label', { title: task.title })" :aria-describedby="descriptionIds(task)" :checked="task.status === 'done'" :disabled="busy" @change="status(task, task.status === 'done' ? 'todo' : 'done')">
        </label>
        <button class="task-name" :aria-label="t('tasks.edit-label', { title: task.title })" :aria-describedby="descriptionIds(task)" :title="dueEstimateDetails(task) || t('tasks.edit-label', { title: task.title })" @click="edit(task)">
          <span class="identity-dot" :style="{ backgroundColor: taskColor(task.entityId) }" aria-hidden="true"></span>{{ task.title }}
          <small :id="descriptionId(task, 'time')">{{ activeDueEstimate(task) ? t('common.estimated-prefix') : '' }}{{ format(activeDueEstimate(task) ? task.due || task.date : task.due || task.start || task.date) }}</small>
          <small v-if="task.notes" :id="descriptionId(task, 'notes')" class="task-notes">{{ task.notes }}</small>
        </button>
        <div class="task-status">
          <span class="status-dot" :class="`status-${task.status}`" aria-hidden="true"></span>
          <select :aria-label="t('tasks.status-label', { title: task.title })" :aria-describedby="descriptionIds(task)" :value="task.status" :disabled="busy" @change="status(task, ($event.target as HTMLSelectElement).value)">
            <option v-for="state in states" :key="state.id" :value="state.id">{{ state.label }}</option>
          </select>
        </div>
        <div class="task-actions">
          <button class="task-icon" :aria-label="t('tasks.edit-label', { title: task.title })" :aria-describedby="descriptionIds(task)" :title="t('tasks.edit-label', { title: task.title })" @click="edit(task)">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" aria-hidden="true"><path d="m15 5 4 4M4 20l4-1L20 7a2.8 2.8 0 0 0-4-4L4 15z"/></svg>
          </button>
          <button class="task-icon task-delete" :aria-label="t('tasks.delete-label', { title: task.title })" :aria-describedby="descriptionIds(task)" :title="t('tasks.delete-label', { title: task.title })" :disabled="busy" @click="remove(task)">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" aria-hidden="true"><path d="M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7"/></svg>
          </button>
        </div>
      </li>
    </ul>
    <div v-else class="task-empty">
      <h2>{{ t('tasks.empty') }}</h2>
      <p>{{ t('tasks.empty-hint') }}</p>
      <button class="primary" @click="emit('create')">{{ t('tasks.action.create') }}</button>
    </div>
  </section>
</template>
<style scoped>
.task-view { min-width: 0; color: var(--color-text-primary); }
.task-tools { display: flex; align-items: end; justify-content: space-between; flex-wrap: wrap; gap: var(--space-lg); margin-bottom: var(--space-sm); }
.task-sort { display: flex; align-items: center; gap: var(--space-md); font-size: var(--font-size-body); }
.task-sort select { min-height: var(--height-md); }
.task-sort-hint { margin: 0 0 var(--space-xl); color: var(--color-text-secondary); font-size: var(--font-size-note); }
.task-list { display: grid; gap: var(--space-sm); list-style: none; margin: 0; padding: 0; border: 0; border-radius: 0; background: none; }
.task-row { display: grid; grid-template-columns: auto minmax(0, 1fr) auto auto; align-items: center; gap: var(--space-md); min-height: var(--height-task-row); padding: var(--space-md) var(--space-lg); border: var(--border-width) solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface); }
.task-check { display: grid; place-items: center; width: var(--height-md); min-height: var(--height-md); cursor: pointer; }
.task-row input[type=checkbox] { appearance: auto; margin: 0; width: var(--size-icon); height: var(--size-icon); min-height: var(--size-icon); border: var(--border-width) solid var(--color-control-border); border-radius: var(--radius-sm); accent-color: var(--color-text-primary); }
.task-row input[type=checkbox]:checked { box-shadow: none; }
.task-name { display: block; min-height: var(--height-md); padding: var(--space-xs) 0; color: var(--color-text-primary); border-radius: var(--radius-sm); font-size: var(--font-size-section); font-weight: var(--font-weight-medium); }
.task-name:hover { background: none; text-decoration: underline; }
.task-name small { margin-top: var(--space-xs); color: var(--color-text-secondary); font-size: var(--font-size-note); text-decoration: none; }
.task-notes { white-space: pre-line; }
.is-done .task-name { text-decoration: line-through; }
.identity-dot { display: inline-block; width: var(--space-sm); height: var(--space-sm); border-radius: var(--radius-lg); margin-right: var(--space-sm); }
.task-status { display: flex; align-items: center; gap: var(--space-sm); }
.status-dot { width: var(--space-sm); height: var(--space-sm); border-radius: var(--radius-lg); background: var(--color-text-muted); flex-shrink: 0; }
.status-in_progress { background: var(--color-accent-primary); }
.status-done { background: var(--color-success); }
.task-row select { min-height: var(--height-md); font-size: var(--font-size-body); color: var(--color-text-primary); }
.task-actions { display: flex; gap: var(--space-xs); }
.task-icon { display: grid; place-items: center; width: var(--height-md); min-height: var(--height-md); padding: var(--space-sm); border-color: var(--color-border); border-radius: var(--radius-md); background: var(--color-surface); color: var(--color-text-primary); }
.task-icon:hover { background: var(--color-hover); }
.task-delete:hover { background: var(--color-danger-background); }
.task-icon svg { width: var(--size-icon); height: var(--size-icon); stroke-width: var(--stroke-icon); }
.task-empty { padding: var(--space-3xl); border: var(--border-width) solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface); }
.task-empty h2 { margin: 0 0 var(--space-sm); font-size: var(--font-size-section); }
.task-empty p { margin: 0 0 var(--space-xl); color: var(--color-text-secondary); }
@media (max-width: 640px) {
  .task-tools { align-items: end; }
  .task-sort { flex: 1; flex-wrap: wrap; gap: var(--space-sm); }
  .task-tools button, .task-sort select { min-height: var(--height-lg); }
  .task-row { grid-template-columns: auto minmax(0, 1fr); gap: var(--space-sm); padding: var(--space-md); }
  .task-check { width: var(--height-lg); min-height: var(--height-lg); }
  .task-name { align-self: center; }
  .task-status { grid-column: 1 / -1; grid-row: 2; justify-self: start; }
  .task-row select { width: auto; min-height: var(--height-lg); }
  .task-actions { grid-column: 2; grid-row: 2; justify-self: end; }
  .task-icon { width: var(--height-lg); min-height: var(--height-lg); }
  .task-empty { padding: var(--space-2xl); }
}
</style>
