<script setup lang="ts">
// 装配工作区路径、来源刷新、记录包迁移、提醒与更新等设置区域。
// 从工作区状态展示冲突和异常实体，将编辑与引导动作交给上层协调。
import { useWorkspace } from '../../shared/state/workspace'
import type { EntityKind } from '../../shared/domain/contracts'
import HolidaySyncActions from '../sync/HolidaySyncActions.vue'
import WorkspacePathSettings from './WorkspacePathSettings.vue'
import XxtSourceActions from '../sync/XxtSourceActions.vue'
import FileTransferActions from '../sync/FileTransferActions.vue'
import LocalReminderSettings from './LocalReminderSettings.vue'
import AppUpdateSettings from '../updates/AppUpdateSettings.vue'
import { useI18n } from '../../i18n'
const { t } = useI18n()
const emit=defineEmits<{edit:[kind:EntityKind,row?:any]; 'display-change':[key:string,value:boolean]; 'restart-onboarding':[]; 'import-timetable':[]}>()
const props=defineProps<{display?:Record<string,boolean>}>()
const {adopt}=useWorkspace()
const options=[['calendarCourses','calendar-courses'],['calendarTasks','calendar-tasks'],['schoolImport','school-import'],['holidaySync','holiday-sync']] as const
</script>
<template>
  <div class="settings-layout">
    <details class="settings-fold" open>
      <summary>{{ t('settings.application') }}</summary>
      <div class="application-panels">
        <div data-onboarding="settings"><WorkspacePathSettings/></div>
        <AppUpdateSettings/>
      </div>
    </details>
    <details class="settings-fold" open><summary>{{ t('settings.data-check') }}</summary><div class="settings-panel"><slot name="data-check"/></div></details>
    <details class="settings-fold" open>
      <summary>{{ t('settings.import-export') }}</summary>
      <section class="settings-panel" data-onboarding="file-transfer">
        <h2>{{ t('settings.migration-title') }}</h2>
        <details class="settings-help"><summary>{{ t('settings.migration-help') }}</summary><p>{{ t('settings.migration-hint') }}</p><p>{{ t('settings.legacy-share-hint') }}</p></details>
        <button type="button" @click="emit('import-timetable')">{{ t('settings.import-calendar-file') }}</button>
        <FileTransferActions/>
      </section>
    </details>
    <details class="settings-fold" open><summary>{{ t('settings.xxt-sync') }}</summary><section class="settings-panel" data-onboarding="xxt"><p class="muted">{{ t('settings.xxt-hint') }}</p><XxtSourceActions @imported="adopt"/></section></details>
    <details v-if="props.display?.holidaySync!==false" class="settings-fold"><summary>{{ t('settings.holiday-sync') }}</summary><div class="settings-panel"><HolidaySyncActions/></div></details>
    <details class="settings-fold">
      <summary>{{ t('settings.display') }}</summary>
      <section class="settings-panel"><p class="muted">{{ t('settings.display-hint') }}</p><div class="display-options"><label v-for="[key,label] in options" :key="key"><input type="checkbox" :checked="props.display?.[key]!==false" @change="emit('display-change',key,($event.target as HTMLInputElement).checked)">{{ t(`settings.display-options.${label}`) }}</label></div></section>
    </details>
    <details class="settings-fold"><summary>{{ t('settings.reminders') }}</summary><LocalReminderSettings/></details>
    <details class="settings-fold" open><summary>{{ t('settings.help') }}</summary><section class="settings-panel"><button type="button" data-onboarding-replay @click="emit('restart-onboarding')">{{ t('settings.replay-onboarding') }}</button></section></details>
  </div>
</template>
<style scoped>
.settings-layout { display:grid; gap:var(--space-lg); width:100%; min-width:0; }
.settings-fold { padding:0; border:var(--border-width) solid var(--color-border); border-radius:var(--radius-lg); background:var(--color-surface); min-width:0; }
.settings-fold > summary { padding:var(--space-lg) var(--space-xl); min-height:var(--height-lg); align-content:center; font-size:var(--font-size-section); }
.settings-fold[open] > summary { margin:0; border-bottom:var(--border-width) solid var(--color-divider); }
.application-panels { display:grid; gap:var(--space-2xl); padding:var(--space-xl); }
.application-panels > div { min-width:0; }
.settings-panel { display:grid; gap:var(--space-lg); padding:var(--space-xl); min-width:0; }
.settings-panel h2 { margin:0; font-size:var(--font-size-section); }
.settings-panel p { margin:0; overflow-wrap:anywhere; }
.settings-panel > button { justify-self:start; }
.settings-help { color:var(--color-text-secondary); }
.settings-help summary { cursor:pointer; min-height:var(--height-md); align-content:center; }
.settings-help p + p { margin-top:var(--space-sm); }
.display-options { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:var(--space-md); }
.display-options label { display:flex; align-items:center; gap:var(--space-sm); min-height:var(--height-lg); }
.display-options input { flex:none; }
@media(max-width:640px) {
  .application-panels,.settings-panel { padding:var(--space-lg); }
  .settings-fold > summary { padding-inline:var(--space-lg); }
  .display-options { grid-template-columns:1fr; }
  .settings-panel > button { width:100%; }
}
</style>
