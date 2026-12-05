<script setup lang="ts">
import { computed } from 'vue'
import { appUpdates } from './update-controller'
const state = appUpdates.state
const installing = computed(() => ['downloading', 'verifying', 'installing'].includes(state.status))
const android = computed(() => state.platform === 'android')
const action = computed(() => android.value
  ? ['ready', 'permission-required', 'installer-opened'].includes(state.status) ? '继续安装（需系统确认）' : state.status === 'error' || state.status === 'cancelled' ? '重试下载并安装（需系统确认）' : '下载并安装更新（需系统确认）'
  : state.status === 'error' ? '确认重试下载并退出安装' : '已保存，确认下载并退出安装')
const percentage = computed(() => state.total ? Math.min(100, Math.floor(state.downloaded / state.total * 100)) : undefined)
</script>
<template>
<section v-if="(state.platform === 'windows' || android) && (state.version || state.error)" class="update-notice" aria-label="应用更新">
<template v-if="state.version">
<strong>学程新版本 {{ state.version }}</strong>
<details><summary>查看版本说明</summary><p class="update-notes">{{ state.notes || '此版本未提供说明。' }}</p></details>
<p v-if="android">请先保存所有编辑。下载并校验后交给系统确认安装；不会清理本机数据。</p>
<p v-else>请先保存所有编辑。确认后将下载、校验签名，应用会退出并启动安装程序。</p>
</template>
<div v-if="installing" role="status">
<template v-if="state.status === 'downloading'">
<progress :value="state.total ? state.downloaded : undefined" :max="state.total || undefined" aria-label="更新下载进度"/>
<p>已下载 {{ (state.downloaded / 1048576).toFixed(1) }} MB<template v-if="percentage !== undefined"> / {{ (state.total! / 1048576).toFixed(1) }} MB（{{ percentage }}%）</template><template v-else>（总大小未知）</template></p>
</template>
<p v-else-if="state.status === 'verifying'">正在校验安装包，请稍候。</p>
<p v-else>正在校验并准备退出安装，请勿关闭应用。</p>
</div>
<p v-if="state.error" role="alert">{{ state.error }}</p>
<p v-if="state.status === 'permission-required'" role="status">需要允许学程安装应用。请打开系统设置授权，返回后点击继续安装，无需重新下载。</p>
<p v-if="state.status === 'ready'" role="status">安装包已校验，可以继续安装。</p>
<p v-if="state.status === 'installer-opened'" role="status">已打开系统安装确认，尚未确认安装成功。如果取消了系统安装，可以继续安装。</p>
<p v-if="state.status === 'cancelled'" role="status">已取消下载，未启动安装。可重新下载。</p>
<button v-if="android && (state.status === 'downloading' || state.status === 'verifying')" @click="appUpdates.cancel()">取消下载</button>
<button v-if="state.status === 'permission-required'" @click="appUpdates.openInstallSettings()">打开安装权限设置</button>
<button v-if="state.version" :disabled="installing || state.status === 'checking' || (state.status === 'permission-required' && !state.canRequestInstalls)" @click="appUpdates.install()">{{ action }}</button>
<button v-else :disabled="state.status === 'checking'" @click="appUpdates.check()">重新检查更新</button>
<button v-if="android && state.error" @click="appUpdates.refresh()">刷新更新状态</button>
</section>
</template>
<style scoped>
.update-notice { padding:16px; margin:0 0 20px; background:var(--surface, #fff); border:1px solid var(--border, #e5e7eb); display:grid; gap:10px; min-width:0; }
.update-notice p { margin:0; overflow-wrap:anywhere; }
.update-notice summary,.update-notice button { min-height:44px; }
.update-notice summary { display:list-item; align-content:center; cursor:pointer; }
.update-notice button { justify-self:start; white-space:normal; text-align:left; }
.update-notes { white-space:pre-wrap; max-height:240px; overflow:auto; }
progress { width:min(100%, 400px); }
</style>
