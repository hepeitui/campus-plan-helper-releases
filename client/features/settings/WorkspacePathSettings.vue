<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { chooseWorkspaceRoot, loadGlobalWorkspaceRoot, reloadWorkspace, setGlobalWorkspaceRoot } from '../../shared/native'
import { useWorkspace } from '../../shared/state/workspace'

const { refresh } = useWorkspace()
const path = ref('')
const busy = ref(false)
const choosing = ref(false)
const notice = ref('')
const error = ref('')
const android = /Android/i.test(navigator.userAgent)
const pickerAvailable = isTauri() && !android
let draftRevision = 0

function editPath(event: Event) {
  draftRevision++
  path.value = (event.target as HTMLInputElement).value
  notice.value = ''; error.value = ''
}
async function load() {
  const revision = draftRevision
  try {
    const loaded = await loadGlobalWorkspaceRoot()
    if (revision === draftRevision) path.value = loaded ?? ''
  } catch { /* Leave the current draft unchanged when loading fails. */ }
}
async function choose() {
  if (!pickerAvailable || busy.value || choosing.value) return
  choosing.value = true; error.value = ''
  draftRevision++
  try {
    const selected = await chooseWorkspaceRoot()
    if (selected !== null) {
      path.value = selected
      notice.value = ''
    }
  } catch (cause) { error.value = `选择路径失败：${String(cause)}` }
  finally { choosing.value = false }
}
async function save() {
  if (!path.value.trim() || busy.value || choosing.value) return
  draftRevision++
  busy.value = true; notice.value = ''; error.value = ''
  try {
    path.value = await setGlobalWorkspaceRoot(path.value.trim())
    await reloadWorkspace()
    await refresh()
    notice.value = '已保存。重启应用后从此路径打开工作区；旧路径不会删除。'
  } catch (cause) { error.value = `保存失败：${String(cause)}` } finally { busy.value = false }
}
onMounted(load)
</script>

<template>
  <section class="settings-section workspace-path-settings">
    <div><h2>全局工作区路径</h2><p class="muted">新安装默认使用程序安装目录；已有工作区或自定义路径保持不变。仅接受本机路径，更改会在重启应用后生效。</p></div>
    <div class="integration-form">
      <label class="integration-field">工作区根目录<input :value="path" type="text" placeholder="默认使用程序安装目录" :disabled="busy || choosing" spellcheck="false" @input="editPath"></label>
      <div class="workspace-path-actions">
        <button type="button" :disabled="!pickerAvailable || busy || choosing" :aria-busy="choosing" @click="choose">{{ choosing ? '正在选择路径…' : '选择路径' }}</button>
        <button type="button" :disabled="busy || choosing || !path.trim()" @click="save">{{ busy ? '保存中…' : '保存路径' }}</button>
      </div>
      <p v-if="!pickerAvailable" class="muted">{{ android ? 'Android 暂不支持选择工作区目录：系统目录授权不能作为本机数据库路径。' : '选择路径需要在原生应用中使用。' }}</p>
      <p v-if="notice" class="muted" role="status">{{ notice }}</p>
      <p v-if="error" class="error-notice" role="alert">{{ error }}</p>
    </div>
  </section>
</template>

<style scoped>
.workspace-path-actions { display: flex; flex-wrap: wrap; gap: 0.5rem; }
</style>
