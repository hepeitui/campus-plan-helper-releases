<script setup lang="ts">
// 展示节假日来源、启用状态及手动刷新，复用共享控制器的缓存与请求状态。
// 同步外部状态并转发设置变化，卸载时释放控制器引用而不另建刷新链路。
import { onMounted, onBeforeUnmount, watch } from 'vue'
import { validateHolidaySourceUrl, type HolidaySyncState } from './holidays'
import { acquireHolidayController } from './holiday-controller'
import { useI18n } from '../../i18n'
const { t } = useI18n()
const props = withDefaults(defineProps<{ state?: HolidaySyncState }>(), { state: undefined })
const emit = defineEmits<{ 'update:state': [state: HolidaySyncState]; sync: []; 'update:enabled': [enabled: boolean]; 'update:sourceUrl': [url: string] }>()
const { controller, release } = acquireHolidayController(props.state)
const { state, syncing } = controller
let emitted: HolidaySyncState | undefined
// 接收非本组件刚发出的外部状态，并按自动刷新规则重新检查来源。
watch(() => props.state, value => { if (value && value !== emitted) { controller.replace(value); void controller.refresh() } })
// 将控制器的新状态复制后发给父组件，避免直接传递内部状态。
watch(state, value => { emitted = { ...value, holidays: [...value.holidays] }; emit('update:state', emitted) })
// 通过控制器启停节假日同步，并通知父组件新的开关状态。
function setEnabled(enabled: boolean) { controller.setEnabled(enabled); emit('update:enabled', enabled) }
// 将新来源地址交给控制器处理，并把输入值通知父组件。
function setSourceUrl(url: string) { controller.setSourceUrl(url); emit('update:sourceUrl', url) }
// 通知父组件用户发起了同步，再强制刷新而不等缓存到期。
function sync() { emit('sync'); void controller.refresh(true) }
// 清除本机的节假日缓存，并恢复为停用状态。
function reset() { controller.reset() }
// 挂载后发起一次普通刷新，仍遵守启停与缓存规则。
onMounted(() => { void controller.refresh() })
// 卸载前归还共享控制器的使用引用。
onBeforeUnmount(release)
</script>

<template>
  <section class="holiday-sync" aria-labelledby="holiday-sync-title">
    <div class="heading">
      <div><h3 id="holiday-sync-title">{{ t('holidays.title') }}</h3><p>{{ t('holidays.subtitle') }}</p></div>
      <button type="button" class="btn btn-secondary" :aria-pressed="state.enabled" @click="setEnabled(!state.enabled)">{{ t(state.enabled ? 'holidays.disable' : 'holidays.enable') }}</button>
    </div>
    <label class="source-field">{{ t('holidays.source-url') }}
      <input :value="state.sourceUrl" type="url" inputmode="url" :placeholder="t('holidays.source-placeholder')" :disabled="!state.enabled" aria-describedby="holiday-source-help" @input="setSourceUrl(($event.target as HTMLInputElement).value)">
    </label>
    <p id="holiday-source-help" class="source-help">{{ t('holidays.errors.invalid-url') }}</p>
    <div class="actions">
      <button type="button" class="btn btn-secondary" :disabled="!state.enabled || syncing || !validateHolidaySourceUrl(state.sourceUrl)" @click="sync()">{{ t(syncing ? 'common.syncing' : 'holidays.sync') }}</button>
      <button v-if="state.holidays.length" type="button" class="btn btn-secondary" @click="reset">{{ t('holidays.clear') }}</button>
    </div>
    <p class="data-hint">{{ t('holidays.data-hint') }}</p>
    <details class="help">
      <summary>{{ t('holidays.help') }}</summary>
      <p>{{ t('holidays.coverage-hint') }}</p>
      <p>{{ t('holidays.sync-hint') }}</p>
    </details>
    <p v-if="state.lastSuccess" class="status" role="status">{{ t('holidays.last-success', { time: new Date(state.lastSuccess).toLocaleString() }) }}</p>
    <p v-if="state.lastError" class="status error" role="alert">{{ t('holidays.sync-error', { error: state.lastError }) }}</p>
  </section>
</template>

<style scoped>
.holiday-sync { display: grid; gap: var(--space-lg); min-width: 0; padding: var(--space-xl); border: 1px solid var(--color-border); border-radius: var(--radius-lg); background: var(--color-surface); color: var(--color-text-primary); }
.heading { display: flex; align-items: center; justify-content: space-between; gap: var(--space-lg); }
.heading h3 { margin: 0; font-size: var(--font-size-section); }
.heading p { margin: var(--space-xs) 0 0; }
.source-field { display: grid; gap: var(--space-sm); font-weight: 600; }
.source-field input { width: 100%; min-width: 0; min-height: var(--height-md); }
.source-help { margin-top: calc(-1 * var(--space-sm)); }
.holiday-sync p { margin-bottom: 0; color: var(--color-text-primary); line-height: 1.6; overflow-wrap: anywhere; }
.actions { display: flex; flex-wrap: wrap; gap: var(--space-sm); }
.holiday-sync button { min-height: var(--height-md); white-space: normal; }
.data-hint { margin: 0; font-weight: 600; }
.help { padding: var(--space-md) var(--space-lg); border-radius: var(--radius-md); background: var(--color-background); }
.help summary { display: list-item; min-height: var(--height-md); align-content: center; cursor: pointer; font-weight: 600; }
.help p { margin-top: var(--space-md); }
.status { margin: 0; padding: var(--space-md) var(--space-lg); border: 1px solid var(--color-border); border-radius: var(--radius-md); }
.error { border-color: var(--color-danger); background: var(--color-background); }
.holiday-sync :is(button, input, summary):focus-visible { outline: var(--focus-width) solid var(--color-focus); outline-offset: var(--focus-offset); }
@media (max-width: 640px) {
  .holiday-sync { padding: var(--space-lg); }
  .heading { align-items: stretch; flex-direction: column; }
  .actions { display: grid; }
  .holiday-sync :is(button, input, summary) { min-height: var(--height-lg); }
}
</style>
