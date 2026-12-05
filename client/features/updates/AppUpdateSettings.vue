<script setup lang="ts">
import { computed, onMounted } from 'vue'
import { appUpdates } from './update-controller'
const state = appUpdates.state
const busy = computed(() => ['checking', 'downloading', 'verifying', 'installing'].includes(state.status))
onMounted(() => { void appUpdates.initialize().then(() => appUpdates.refresh()) })
</script>
<template>
<section class="settings-section app-update-settings">
<p>当前版本：{{ state.currentVersion || '未读取' }}</p>
<p v-if="state.platform === 'browser'" class="muted">浏览器不支持原生应用更新，请在已安装的学程应用中使用。</p>
<template v-else-if="state.platform === 'windows-portable'">
<p>当前为独立 EXE，不支持应用内安装更新。请从官方发布页手动下载，先保存编辑并备份记录，保留原工作区目录；不要用新目录启动后误以为旧数据丢失。</p>
<button @click="appUpdates.openRelease()">打开官方发布页</button>
</template>
<template v-else-if="state.platform === 'windows' || state.platform === 'android'">
<label class="update-preference"><input type="checkbox" :checked="state.autoCheck" @change="appUpdates.setAutoCheck(($event.target as HTMLInputElement).checked)">启动时检查更新（仅检查，不自动下载）</label>
<p v-if="state.preferenceError" role="alert">{{ state.preferenceError }}</p>
<button :disabled="busy" @click="appUpdates.check()">{{ state.status === 'checking' ? '正在检查…' : state.status === 'error' ? '重新检查更新' : '检查更新' }}</button>
<p v-if="state.status === 'current'" role="status">当前已是最新版本。</p>
<p v-else-if="state.status === 'idle'" class="muted">更新来自官方更新源，下载后验证签名；不会自动下载安装。</p>
<p v-if="state.version">发现新版本 {{ state.version }}。请查看上方更新通知，保存所有编辑后再下载安装。</p>
<p v-if="state.platform === 'android'">Android 更新需要系统确认，不会清理本机数据。安装权限返回后请继续安装。</p>
</template>
<p v-else class="muted">此平台不支持应用内更新。</p>
<p v-if="state.error" role="alert">{{ state.error }}</p>
<button v-if="!state.initialized && state.platform !== 'browser'" @click="appUpdates.initialize()">重试读取更新信息</button>
</section>
</template>
<style scoped>
.app-update-settings { display:grid; grid-template-columns:1fr; gap:12px; min-width:0; }
.app-update-settings p { margin:0; overflow-wrap:anywhere; }
.app-update-settings button { justify-self:start; min-height:44px; }
.update-preference { display:flex; align-items:center; gap:10px; min-height:44px; }
</style>
