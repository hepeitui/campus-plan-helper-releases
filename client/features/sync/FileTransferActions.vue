<script setup lang="ts">
// 提供本地记录包导出、预览覆盖及本机工作区切换界面。
// 将隐私同意与覆盖确认分离，以工作区和修订门禁隔离异步结果，不复用旧预览。
import { nextTick, onBeforeUnmount, ref, useId, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { useI18n } from '../../i18n'
import { useWorkspace } from '../../shared/state/workspace'
import { exportBackup, previewBackup, restoreBackup, recoveryError, type RecoveryPreview } from './file-transfer'
import type { Workspace } from '../../shared/domain/contracts'

const { t } = useI18n()
const { workspace, adopt } = useWorkspace()
const available = isTauri()
const id = useId()
const busy = ref(false), error = ref(''), notice = ref('')
const preview = ref<RecoveryPreview>(), confirmed = ref(false)
const exportOpen = ref(false), exportConfirmed = ref(false)
const exportButton = ref<HTMLButtonElement>(), exportHeading = ref<HTMLElement>()
const previewHeading = ref<HTMLElement>()
const localWorkspaces = ref<string[]>([]), selectedWorkspace = ref('')
let epoch = 0, disposed = false

// 清空覆盖预览和导出同意，并让尚未返回的操作结果失效。
function reset() {
  epoch++
  preview.value = undefined
  confirmed.value = false
  exportOpen.value = false
  exportConfirmed.value = false
}
// 工作区或修订一变就同步清理旧预览和确认状态。
watch([() => workspace.value?.workspaceId, () => workspace.value?.workspaceRevision], reset, { flush: 'sync' })
// 组件卸载前让所有未完成的操作结果失效。
onBeforeUnmount(() => { disposed = true; reset() })
// 判断异步操作是否仍可更新当前迁移界面。
const current = (token: number) => !disposed && token === epoch

// 在原生环境中逐个执行迁移操作，并只为仍有效的操作显示错误。
async function run(action: (token: number) => Promise<void>) {
  if (busy.value || !available) return
  busy.value = true
  error.value = ''
  notice.value = ''
  const token = epoch
  try { await action(token) }
  catch (cause) { if (current(token)) error.value = recoveryError(cause) }
  finally { busy.value = false }
}
// 打开未勾选同意的隐私确认面板，并将焦点移到标题。
async function requestExport() {
  if (busy.value || !available) return
  exportConfirmed.value = false
  exportOpen.value = true
  await nextTick()
  exportHeading.value?.focus()
}
// 关闭导出确认面板、撤回本次同意并将焦点还给导出按钮。
async function cancelExport() {
  exportOpen.value = false
  exportConfirmed.value = false
  await nextTick()
  exportButton.value?.focus()
}
// 用户明确同意后调用原生导出，并区分文件已写入和取消保存。
async function exportFile() {
  if (!exportOpen.value || !exportConfirmed.value) return
  await run(async token => {
    const result = await exportBackup()
    if (!current(token)) return
    notice.value = t(result.written ? 'migration.exported' : 'migration.export-cancelled')
    await cancelExport()
  })
}
// 清除旧预览，再打开本机文件选择器并展示新记录包的覆盖预览。
async function openFile() {
  if (busy.value || !available) return
  reset()
  await run(async token => {
    const result = await previewBackup()
    if (!current(token)) return
    if (result) {
      preview.value = result
      await nextTick()
      previewHeading.value?.focus()
    } else notice.value = t('migration.selection-cancelled')
  })
}
// 仅在用户确认覆盖后提交当前预览，并采纳原生返回的工作区。
async function restore() {
  const frozen = preview.value
  if (!frozen || !confirmed.value || busy.value) return
  await run(async token => {
    const result = await restoreBackup(frozen.previewId)
    if (!current(token)) return
    preview.value = undefined
    confirmed.value = false
    adopt(result)
    notice.value = t('migration.restored')
  })
}
// 读取本机已有的工作区标识，供切换下拉框使用。
async function listLocal() {
  await run(async token => {
    const ids = await invoke<string[]>('list_workspaces')
    if (current(token)) localWorkspaces.value = ids
  })
}
// 请求原生端切换到选中的本机工作区，并应用返回的工作区。
async function switchLocal() {
  const workspaceId = selectedWorkspace.value
  if (!workspaceId) return
  await run(async token => {
    const value = await invoke<Workspace>('switch_workspace', { workspaceId })
    if (current(token)) adopt(value)
  })
}
</script>

<template>
  <section class="file-transfer" :aria-busy="busy" :aria-labelledby="`${id}-title`">
    <h3 :id="`${id}-title`">{{ t('migration.title') }}</h3>
    <aside class="transfer-warning" role="note">
      <strong>{{ t('migration.warning-privacy') }}</strong>
      <p>{{ t('migration.privacy-hint') }}</p>
    </aside>
    <p v-if="!available" class="transfer-feedback" role="status">{{ t('migration.native-required') }}</p>
    <div class="transfer-options">
      <div class="transfer-option">
        <h4>{{ t('migration.export') }}</h4>
        <p>{{ t('migration.export-desc') }}</p>
        <button ref="exportButton" class="btn btn-secondary" :disabled="busy || !available" :aria-expanded="exportOpen" :aria-controls="`${id}-export`" @click="requestExport">{{ t('migration.export') }}</button>
      </div>
      <div class="transfer-option">
        <h4>{{ t('migration.import') }}</h4>
        <p>{{ t('migration.import-desc') }}</p>
        <button class="btn btn-secondary" :disabled="busy || !available" @click="openFile">{{ t('migration.import') }}</button>
      </div>
    </div>
    <section v-if="exportOpen" :id="`${id}-export`" class="transfer-confirm" :aria-labelledby="`${id}-export-title`">
      <h4 :id="`${id}-export-title`" ref="exportHeading" tabindex="-1">{{ t('migration.export-confirm-title') }}</h4>
      <p>{{ t('migration.excluded-data') }}</p>
      <label class="transfer-consent">
        <input v-model="exportConfirmed" type="checkbox" :disabled="busy">
        <span>{{ t('migration.export-confirmation') }}</span>
      </label>
      <div class="transfer-actions">
        <button class="btn btn-primary" :disabled="busy || !exportConfirmed" @click="exportFile">{{ t('migration.confirm-export') }}</button>
        <button class="btn btn-secondary" :disabled="busy" @click="cancelExport">{{ t('common.cancel') }}</button>
      </div>
    </section>
    <details class="transfer-details">
      <summary>{{ t('migration.details') }}</summary>
      <p>{{ t('migration.excluded-data') }}</p>
    </details>
    <section v-if="preview" class="preview" :aria-labelledby="`${id}-preview-title`">
      <h3 :id="`${id}-preview-title`" ref="previewHeading" tabindex="-1">{{ t('migration.preview') }}</h3>
      <dl class="transfer-counts">
        <div><dt>{{ t('migration.record-count') }}</dt><dd>{{ preview.records }}</dd></div>
        <div><dt>{{ t('migration.conflict-count') }}</dt><dd>{{ preview.conflicts }}</dd></div>
      </dl>
      <dl class="transfer-workspaces">
        <div><dt>{{ t('migration.source-workspace') }}</dt><dd>{{ preview.workspaceId }}</dd></div>
        <div><dt>{{ t('migration.target-workspace') }}</dt><dd>{{ preview.currentWorkspaceId }}</dd></div>
      </dl>
      <p v-if="preview.includesXxt || preview.hasCredentials" class="transfer-feedback" role="note">{{ t('migration.legacy-excluded') }}</p>
      <aside :id="`${id}-overwrite-warning`" class="transfer-warning transfer-warning-danger" role="note">
        <h4>{{ t('migration.overwrite-title') }}</h4>
        <strong>{{ t('migration.confirm-override-text') }}</strong>
        <p>{{ t('migration.overwrite-hint') }}</p>
      </aside>
      <p>{{ t('migration.preserved-data') }}</p>
      <p>{{ t('migration.revision-hint') }}</p>
      <label class="transfer-consent">
        <input v-model="confirmed" type="checkbox" :disabled="busy" :aria-describedby="`${id}-overwrite-warning`">
        <span>{{ t('migration.confirmation') }}</span>
      </label>
      <div class="transfer-actions">
        <button class="btn btn-danger" :disabled="busy || !confirmed" @click="restore">{{ t('migration.confirm-replace') }}</button>
        <button class="btn btn-secondary" :disabled="busy" @click="reset">{{ t('migration.cancel-preview') }}</button>
      </div>
    </section>
    <details class="transfer-details">
      <summary>{{ t('migration.local-workspaces') }}</summary>
      <div class="transfer-local">
        <button class="btn btn-secondary" :disabled="busy || !available" @click="listLocal">{{ t('migration.list-workspaces') }}</button>
        <template v-if="localWorkspaces.length">
          <label class="transfer-field">
            <span>{{ t('migration.switch-workspace') }}</span>
            <select v-model="selectedWorkspace" :disabled="busy">
              <option value="">{{ t('common.select') }}</option>
              <option v-for="workspaceId in localWorkspaces" :key="workspaceId" :value="workspaceId">{{ workspaceId === workspace?.workspaceId ? t('migration.current-workspace', { id: workspaceId }) : workspaceId }}</option>
            </select>
          </label>
          <button class="btn btn-secondary" :disabled="busy || !selectedWorkspace || selectedWorkspace === workspace?.workspaceId" @click="switchLocal">{{ t('migration.switch-selected') }}</button>
        </template>
      </div>
    </details>
    <p v-if="busy" class="transfer-feedback" role="status">{{ t('migration.processing') }}</p>
    <p v-if="notice" class="transfer-feedback" role="status">{{ notice }}</p>
    <p v-if="error" class="transfer-feedback transfer-error" role="alert">{{ error }}</p>
  </section>
</template>

<style scoped>
.file-transfer {
  display: grid;
  gap: var(--space-lg);
  min-width: 0;
  color: var(--color-text-primary);
  line-height: var(--line-height-body);
}
.file-transfer p, .file-transfer h3, .file-transfer h4, .file-transfer dl, .file-transfer dd { margin: 0; overflow-wrap: anywhere; }
.file-transfer h3 { font-size: var(--font-size-section); }
.file-transfer h4 { font-size: var(--font-size-body); font-weight: var(--font-weight-semibold); }
.transfer-warning, .transfer-confirm, .preview {
  display: grid;
  gap: var(--space-md);
  padding: var(--space-lg);
  border-radius: var(--radius-md);
}
.transfer-warning { background: var(--color-warning-background); border-inline-start: var(--border-event) solid var(--color-warning-border); }
.transfer-warning-danger { background: var(--color-danger-background); border-color: var(--color-danger); }
.transfer-options { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--space-lg); }
.transfer-option { display: grid; grid-template-rows: auto 1fr auto; gap: var(--space-sm); min-width: 0; }
.transfer-option button { justify-self: start; }
.transfer-confirm, .preview { background: var(--color-background); border: var(--border-width) solid var(--color-border); }
.transfer-actions { display: flex; flex-wrap: wrap; gap: var(--space-sm); }
.transfer-consent { display: flex; align-items: flex-start; gap: var(--space-md); padding-block: var(--space-md); cursor: pointer; }
.transfer-consent input { flex: none; margin-block-start: var(--space-xs); }
.transfer-consent span { min-width: 0; overflow-wrap: anywhere; }
.transfer-counts { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--space-lg); }
.transfer-counts > div { display: grid; gap: var(--space-xs); }
.transfer-counts dd { font-size: var(--font-size-close); font-variant-numeric: tabular-nums; }
.transfer-workspaces { display: grid; gap: var(--space-md); }
.transfer-workspaces > div { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 2fr); gap: var(--space-md); }
.transfer-workspaces dd { text-align: right; }
.transfer-details { min-width: 0; }
.transfer-details summary { display: list-item; padding-block: var(--space-md); cursor: pointer; }
.transfer-details p, .transfer-local { margin-block-start: var(--space-md); }
.transfer-local, .transfer-field { display: grid; gap: var(--space-sm); }
.transfer-local { justify-items: start; }
.transfer-field { width: 100%; }
.transfer-field select { width: 100%; min-width: 0; }
.transfer-feedback { padding: var(--space-md); border-radius: var(--radius-sm); background: var(--color-hover); }
.transfer-error { background: var(--color-danger-background); }
.file-transfer :focus-visible { outline: var(--focus-width) solid var(--color-focus); outline-offset: var(--focus-offset); }
@media (max-width: 640px) {
  .transfer-options { grid-template-columns: minmax(0, 1fr); gap: var(--space-2xl); }
  .file-transfer button, .file-transfer select, .transfer-details summary { min-height: var(--height-lg); }
  .transfer-option button, .transfer-actions button, .transfer-local > button { width: 100%; }
  .transfer-actions { flex-direction: column; }
  .transfer-workspaces > div { grid-template-columns: minmax(0, 1fr); gap: var(--space-xs); }
  .transfer-workspaces dd { text-align: left; }
}
</style>
