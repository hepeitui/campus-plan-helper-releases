<script setup lang="ts">
import { onMounted, onBeforeUnmount, watch } from 'vue'
import { validateHolidaySourceUrl, type HolidaySyncState } from './holidays'
import { acquireHolidayController } from './holiday-controller'
const props = withDefaults(defineProps<{ state?: HolidaySyncState }>(), { state: undefined })
const emit = defineEmits<{ 'update:state': [state: HolidaySyncState]; sync: []; 'update:enabled': [enabled: boolean]; 'update:sourceUrl': [url: string] }>()
const { controller, release } = acquireHolidayController(props.state)
const { state, syncing } = controller
let emitted: HolidaySyncState | undefined
watch(() => props.state, value => { if (value && value !== emitted) { controller.replace(value); void controller.refresh() } })
watch(state, value => { emitted = { ...value, holidays: [...value.holidays] }; emit('update:state', emitted) })
function setEnabled(enabled: boolean) { controller.setEnabled(enabled); emit('update:enabled', enabled) }
function setSourceUrl(url: string) { controller.setSourceUrl(url); emit('update:sourceUrl', url) }
function sync() { emit('sync'); void controller.refresh(true) }
function reset() { controller.reset() }
onMounted(() => { void controller.refresh() })
onBeforeUnmount(release)
</script>

<template>
  <section class="holiday-sync" aria-labelledby="holiday-sync-title">
    <div class="heading"><div><h3 id="holiday-sync-title">节日与放假日同步</h3><p class="muted">自动同步 · 仅保存在本机</p></div><button type="button" @click="setEnabled(!state.enabled)">{{ state.enabled ? '关闭同步' : '启用同步' }}</button></div>
    <label>来源 URL <input :value="state.sourceUrl" type="url" inputmode="url" placeholder="https://example.edu/holidays.ics" :disabled="!state.enabled" @input="setSourceUrl(($event.target as HTMLInputElement).value)"></label>
    <button type="button" :disabled="!state.enabled || syncing || !validateHolidaySourceUrl(state.sourceUrl)" @click="sync()">{{ syncing ? '同步中…' : '手动同步' }}</button>
    <p class="warning">只更新本机节假日缓存，不会删除或改动课程。</p>
    <p class="muted">默认来源合并当年与下一年的法定放假安排和常见公历／农历节日（2000—2099 年），包括元宵、七夕、重阳、教师节等，不含所有地区或宗教节日；小年分别标注南北方日期。补班日不作为节日导入。自定义 JSON／ICS 仅显示该来源提供的日期，不额外补充。</p>
    <p class="muted">启动、回到前台及启用时自动检查，成功缓存七天；手动同步立即刷新。节日以「0:00 节日名」显示在日历顶部，不创建任务。仅接受无凭据、无查询参数的 HTTPS 地址；停用后不再请求，清除缓存同时停用。失败保留上次成功数据。</p>
    <p v-if="state.lastSuccess" class="muted">上次成功：{{ new Date(state.lastSuccess).toLocaleString() }}</p>
    <p v-if="state.lastError" role="alert">同步失败：{{ state.lastError }}</p>
    <button v-if="state.holidays.length" type="button" class="clear" @click="reset">清除本机缓存</button>
  </section>
</template>

<style scoped>
.holiday-sync{display:grid;gap:10px;padding:16px;border:1px solid var(--line,#d9dee7);background:var(--ground,#f7f8fa)}
.heading{display:flex;align-items:center;justify-content:space-between;gap:12px}.heading h3{margin:0}.heading p{margin:4px 0 0}.holiday-sync label{display:grid;gap:5px}.holiday-sync input{min-height:38px;padding:6px 9px;border:1px solid var(--line,#d9dee7);border-radius:4px}.holiday-sync button{min-height:38px}.muted{color:var(--muted,#687385);margin:0}.warning{margin:0;font-weight:600}.clear{justify-self:start}@media(max-width:640px){.heading{align-items:stretch;flex-direction:column}}
</style>
