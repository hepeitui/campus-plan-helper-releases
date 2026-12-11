<script setup lang="ts">
// 管理桌面工作区根目录草稿、系统选择器及明确保存流程。
// 防止迟到读取覆盖新输入，保存后重载工作区并说明重启生效，不迁移或删除旧目录。
import { onMounted, ref } from 'vue'
import { isTauri } from '@tauri-apps/api/core'
import { chooseWorkspaceRoot, loadGlobalWorkspaceRoot, reloadWorkspace, setGlobalWorkspaceRoot } from '../../shared/native'
import { useWorkspace } from '../../shared/state/workspace'
import { useI18n } from '../../i18n'
const { t } = useI18n()

const { refresh } = useWorkspace()
const path = ref('')
const busy = ref(false)
const choosing = ref(false)
const notice = ref('')
const error = ref('')
const android = /Android/i.test(navigator.userAgent)
const pickerAvailable = isTauri() && !android
let draftRevision = 0

// 更新手输路径草稿并清除提示，使未返回的初始读取不再覆盖它。
function editPath(event: Event) {
  draftRevision++
  path.value = (event.target as HTMLInputElement).value
  notice.value = ''; error.value = ''
}
// 读取已保存的路径；仅在读取期间草稿未被编辑或选择时填入。
async function load() {
  const revision = draftRevision
  try {
    const loaded = await loadGlobalWorkspaceRoot()
    if (revision === draftRevision) path.value = loaded ?? ''
  } catch { /* 加载失败时保留当前草稿。 */ }
}
// 打开桌面系统目录选择器，只在选中目录后更新草稿，不立即保存。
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
  } catch (cause) { error.value = t('settings.path.choose-error', { error: String(cause) }) }
  finally { choosing.value = false }
}
// 保存去除首尾空白的路径，再重载工作区并刷新界面状态。
async function save() {
  if (!path.value.trim() || busy.value || choosing.value) return
  draftRevision++
  busy.value = true; notice.value = ''; error.value = ''
  try {
    path.value = await setGlobalWorkspaceRoot(path.value.trim())
    await reloadWorkspace()
    await refresh()
    notice.value = t('settings.path.saved')
  } catch (cause) { error.value = t('settings.path.save-error', { error: String(cause) }) } finally { busy.value = false }
}
// 组件首次挂载时读取已保存的工作区根目录。
onMounted(load)
</script>

<template>
  <section class="workspace-path-settings" :aria-busy="busy || choosing">
    <div class="path-description"><h2>{{ t('settings.path.title') }}</h2><p class="muted" id="workspace-path-help">{{ t('settings.path.description') }}</p></div>
    <div class="path-form">
      <label class="path-field">{{ t('settings.path.root') }}<input :value="path" type="text" :placeholder="t('settings.path.placeholder')" :disabled="busy || choosing" aria-describedby="workspace-path-help" spellcheck="false" @input="editPath"></label>
      <div class="workspace-path-actions">
        <button type="button" :disabled="!pickerAvailable || busy || choosing" :aria-busy="choosing" @click="choose">{{ choosing ? t('settings.path.choosing') : t('settings.path-select') }}</button>
        <button type="button" :disabled="busy || choosing || !path.trim()" @click="save">{{ busy ? t('common.saving') : t('settings.path.save') }}</button>
      </div>
      <p v-if="!pickerAvailable" class="muted">{{ android ? t('settings.path.android-unavailable') : t('settings.path.native-required') }}</p>
      <p v-if="notice" class="path-status" role="status">{{ notice }}</p>
      <p v-if="error" class="error-notice" role="alert">{{ error }}</p>
    </div>
  </section>
</template>

<style scoped>
.workspace-path-settings { display:grid; grid-template-columns:var(--width-settings-label) minmax(0,1fr); gap:var(--space-2xl); min-width:0; }
.path-description,.path-form,.path-field { display:grid; align-content:start; gap:var(--space-md); min-width:0; }
h2,p { margin:0; overflow-wrap:anywhere; }
h2 { font-size:var(--font-size-section); }
.path-field { gap:var(--space-sm); font-weight:var(--font-weight-medium); }
.path-field input { width:100%; min-width:0; }
.workspace-path-actions { display:flex; flex-wrap:wrap; gap:var(--space-sm); }
.workspace-path-actions button { margin:0; }
.path-status { padding:var(--space-md); border-radius:var(--radius-md); background:var(--color-success-background); color:var(--color-text-primary); }
@media(max-width:1100px) { .workspace-path-settings { grid-template-columns:1fr; } }
@media(max-width:640px) { .workspace-path-actions { display:grid; grid-template-columns:1fr; } }
</style>
