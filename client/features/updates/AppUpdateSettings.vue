<script setup lang="ts">
// 提供自动检查偏好、手动检查及平台适用的安装和权限恢复入口。
// 挂载时接入共享更新控制器，组件切换不丢失既有下载或错误状态。
import { computed, onMounted } from 'vue'
import { appUpdates } from './update-controller'
import { useI18n } from '../../i18n'
const { t } = useI18n()
const state = appUpdates.state
// 在检查、下载、校验或安装进行时禁用手动检查按钮。
const busy = computed(() => ['checking', 'downloading', 'verifying', 'installing'].includes(state.status))
// 挂载时先初始化控制器，再向原生端刷新 Android 更新状态。
onMounted(() => { void appUpdates.initialize().then(() => appUpdates.refresh()) })
</script>
<template>
<section class="app-update-settings" :aria-busy="busy">
<h2>{{ t('settings.app-updates') }}</h2>
<div class="update-controls">
<p>{{ t('updates.current-version', { version: state.currentVersion || t('common.not-read') }) }}</p>
<p v-if="state.platform === 'browser'" class="muted">{{ t('updates.browser-unavailable') }}</p>
<template v-else-if="state.platform === 'windows-portable'">
<p>{{ t('updates.standalone-hint') }}</p>
<button type="button" @click="appUpdates.openRelease()">{{ t('updates.open-release') }}</button>
</template>
<template v-else-if="state.platform === 'windows' || state.platform === 'android'">
<label class="update-preference"><input type="checkbox" :checked="state.autoCheck" @change="appUpdates.setAutoCheck(($event.target as HTMLInputElement).checked)">{{ t('updates.auto-check') }}</label>
<p v-if="state.preferenceError" role="alert">{{ state.preferenceError }}</p>
<button type="button" :disabled="busy" @click="appUpdates.check()">{{ state.status === 'checking' ? t('updates.checking') : state.checkError ? t('updates.recheck') : t('updates.check') }}</button>
<p v-if="state.status === 'current'" role="status">{{ t('updates.current') }}</p>
<details class="update-help"><summary>{{ t('settings.update-help') }}</summary><p>{{ t('updates.source-hint') }}</p><p v-if="state.platform === 'android'">{{ t('updates.android-hint') }}</p></details>
<p v-if="state.version" role="status">{{ t('updates.available', { version: state.version }) }}</p>
</template>
<p v-else class="muted">{{ t('updates.platform-unavailable') }}</p>
<p v-if="state.checkError" role="alert">{{ state.checkError }}</p>
<p v-if="state.statusError" role="alert">{{ state.statusError }}</p>
<button v-if="state.statusError" type="button" @click="appUpdates.refresh()">{{ t('updates.refresh') }}</button>
<p v-if="state.error" role="alert">{{ state.error }}</p>
<button v-if="!state.initialized && state.platform !== 'browser'" type="button" @click="appUpdates.initialize()">{{ t('updates.retry-initialize') }}</button>
</div>
</section>
</template>
<style scoped>
.app-update-settings { display:grid; grid-template-columns:var(--width-settings-label) minmax(0,1fr); gap:var(--space-2xl); min-width:0; padding-top:var(--space-2xl); border-top:var(--border-width) solid var(--color-divider); }
h2 { margin:0; font-size:var(--font-size-section); }
.update-controls { display:grid; gap:var(--space-md); min-width:0; }
.app-update-settings p { margin:0; overflow-wrap:anywhere; }
.app-update-settings button { justify-self:start; }
.update-preference { display:flex; align-items:center; gap:var(--space-sm); min-height:var(--height-lg); }
.update-preference input { flex:none; }
.update-help { color:var(--color-text-secondary); }
.update-help summary { min-height:var(--height-md); align-content:center; cursor:pointer; }
[role=alert],[role=status] { padding:var(--space-md); border-radius:var(--radius-md); background:var(--color-background); color:var(--color-text-primary); }
[role=alert] { background:var(--color-danger-background); }
@media(max-width:1100px) { .app-update-settings { grid-template-columns:1fr; } }
@media(max-width:640px) { .app-update-settings button { width:100%; } }
</style>
