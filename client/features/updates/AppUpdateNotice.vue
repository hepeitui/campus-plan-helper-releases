<script setup lang="ts">
// 展示共享更新状态、发布说明、下载字节及平台对应的安装或继续操作。
// 明确区分下载、校验和安装阶段，只有本人操作才启动安装，说明文本不作为 HTML 执行。
import { computed } from 'vue'
import { appUpdates } from './update-controller'
import { useI18n } from '../../i18n'
const { t } = useI18n()
const state = appUpdates.state
// 将下载、校验和安装视为进行中，防止用户重复发起安装。
const installing = computed(() => ['downloading', 'verifying', 'installing'].includes(state.status))
// 仅在 Android 上显示适用的安装权限和下载取消入口。
const android = computed(() => state.platform === 'android')
// 按平台和更新阶段生成继续、重试或确认安装的按钮文案。
const action = computed(() => android.value
  ? ['ready', 'permission-required', 'installer-opened'].includes(state.status) ? t('updates.continue-install') : state.status === 'error' || state.status === 'cancelled' ? t('updates.retry-install') : t('updates.download-install')
  : state.status === 'error' ? t('updates.retry-exit-install') : t('updates.confirm-exit-install'))
// 只在已知总字节数时计算整数下载百分比，并将显示值限制在 100%。
const percentage = computed(() => state.total ? Math.min(100, Math.floor(state.downloaded / state.total * 100)) : undefined)
</script>
<template>
<section v-if="(state.platform === 'windows' || android) && (state.version || state.error)" class="update-notice" :aria-label="t('updates.title')">
<template v-if="state.version">
<strong>{{ t('updates.new-version', { version: state.version }) }}</strong>
<details><summary>{{ t('updates.release-notes') }}</summary><p class="update-notes">{{ state.notes || t('updates.no-notes') }}</p></details>
<p>{{ android ? t('updates.android-warning') : t('updates.desktop-warning') }}</p>
</template>
<div v-if="installing" role="status">
<template v-if="state.status === 'downloading'">
<progress :value="state.total ? state.downloaded : undefined" :max="state.total || undefined" :aria-label="t('updates.download-progress-label')"/>
<p>{{ percentage !== undefined ? t('updates.download-known', { downloaded: (state.downloaded / 1048576).toFixed(1), total: (state.total! / 1048576).toFixed(1), percent: percentage }) : t('updates.download-unknown', { downloaded: (state.downloaded / 1048576).toFixed(1) }) }}</p>
</template>
<p v-else>{{ state.status === 'verifying' ? t('updates.verifying') : t('updates.preparing-exit') }}</p>
</div>
<p v-if="state.error" role="alert">{{ state.error }}</p>
<p v-if="state.status === 'permission-required'" role="status">{{ t('updates.permission-required') }}</p>
<p v-if="state.status === 'ready'" role="status">{{ t('updates.ready') }}</p>
<p v-if="state.status === 'installer-opened'" role="status">{{ t('updates.installer-opened') }}</p>
<p v-if="state.status === 'cancelled'" role="status">{{ t('updates.cancelled') }}</p>
<button v-if="android && (state.status === 'downloading' || state.status === 'verifying')" type="button" @click="appUpdates.cancel()">{{ t('updates.cancel-download') }}</button>
<button v-if="state.status === 'permission-required'" type="button" @click="appUpdates.openInstallSettings()">{{ t('updates.install-settings') }}</button>
<button v-if="state.version" type="button" :disabled="installing || state.status === 'checking' || (state.status === 'permission-required' && !state.canRequestInstalls)" @click="appUpdates.install()">{{ action }}</button>
<button v-else type="button" :disabled="state.status === 'checking'" @click="appUpdates.check()">{{ t('updates.recheck') }}</button>
<button v-if="android && state.error" type="button" @click="appUpdates.refresh()">{{ t('updates.refresh') }}</button>
</section>
</template>
<style scoped>
.update-notice { padding:var(--space-lg); margin:0 0 var(--space-xl); background:var(--color-surface); border:var(--border-width) solid var(--color-border); border-radius:var(--radius-lg); display:grid; gap:var(--space-md); min-width:0; }
.update-notice p { margin:0; overflow-wrap:anywhere; }
.update-notice summary { min-height:var(--height-lg); display:list-item; align-content:center; cursor:pointer; }
.update-notice button { justify-self:start; white-space:normal; text-align:left; }
.update-notes { white-space:pre-wrap; max-height:var(--height-import-preview); overflow:auto; }
[role=alert] { padding:var(--space-md); border-radius:var(--radius-md); background:var(--color-danger-background); color:var(--color-text-primary); }
progress { width:100%; accent-color:var(--color-accent-primary); }
@media(max-width:640px) { .update-notice button { width:100%; } }
</style>
