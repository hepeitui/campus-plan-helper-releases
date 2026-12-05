<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useWorkspace } from '../../shared/state/workspace'
import { exportBackup, previewBackup, restoreBackup, recoveryError, type RecoveryPreview } from './file-transfer'
import type { Workspace } from '../../shared/native'
const { workspace, adopt } = useWorkspace()
const busy=ref(false),error=ref(''),notice=ref(''),preview=ref<RecoveryPreview>(),confirmed=ref(false)
const localWorkspaces=ref<string[]>([]),selectedWorkspace=ref('')
let epoch=0,disposed=false
function reset(){epoch++;preview.value=undefined;confirmed.value=false}
watch([()=>workspace.value?.workspaceId,()=>workspace.value?.workspaceRevision],reset,{flush:'sync'})
onBeforeUnmount(()=>{disposed=true;reset()})
async function run(action:(token:number)=>Promise<void>){if(busy.value)return;busy.value=true;error.value='';notice.value='';const token=epoch;try{await action(token)}catch(cause){if(!disposed&&token===epoch)error.value=recoveryError(cause)}finally{busy.value=false}}
const current=(token:number)=>!disposed&&token===epoch
async function exportFile(){await run(async token=>{const result=await exportBackup();if(current(token))notice.value=result.written?'记录包已写入，不含学习通记录或登录凭据。文件未加密，请妥善保管。':'已取消保存，未写入文件。'})}
async function openFile(){if(busy.value)return;reset();await run(async token=>{const result=await previewBackup();if(!current(token))return;if(result)preview.value=result;else notice.value='已取消选择文件，现有数据未改变。'})}
async function restore(){const frozen=preview.value;if(!frozen||!confirmed.value||busy.value)return;await run(async token=>{const result=await restoreBackup(frozen.previewId);if(!current(token))return;preview.value=undefined;confirmed.value=false;adopt(result);notice.value='当前工作区记录已替换，文件中未包含的旧记录及学习通记录已移除。学习通同步已关闭；登录信息保持不变，不会自动登录。'})}
async function listLocal(){await run(async token=>{const ids=await invoke<string[]>('list_workspaces');if(current(token))localWorkspaces.value=ids})}
async function switchLocal(){const id=selectedWorkspace.value;if(!id)return;await run(async token=>{const value=await invoke<Workspace>('switch_workspace',{workspaceId:id});if(current(token))adopt(value)})}
</script>
<template>
<section class="file-transfer" :aria-busy="busy">
<h3>完整记录包</h3>
<p class="privacy-warning" role="note"><strong>隐私警告：文件不加密，任何拿到文件的人都能读取全部内容。</strong>请勿公开上传、发到群聊或交给不可信的人；仅用于本人可信设备间迁移。</p>
<p>无需文件口令。永不包含学习通记录、来源绑定、账号密码、Cookie、设备身份或登录会话。学习通数据只能在本机登录后读取。不支持旧版加密记录包。</p>
<div class="actions"><button :disabled="busy" @click="exportFile">导出记录包</button><button :disabled="busy" @click="openFile">打开记录包并预览</button></div>
<section v-if="preview" class="preview">
<h3>覆盖当前工作区</h3>
<p>文件工作区 {{preview.workspaceId}}：{{preview.records}} 条记录 / {{preview.conflicts}} 项冲突。目标为本机当前工作区 {{preview.currentWorkspaceId}}。</p>
<p v-if="preview.includesXxt||preview.hasCredentials" role="note">旧文件中的学习通记录、来源绑定及账号密码已排除，不会导入；仅保留可安全导入的其他记录。学习通数据请在本机登录后重新读取。</p>
<p class="privacy-warning"><strong>这会替换当前工作区全部业务记录，不合并，也不另建工作区。</strong>文件未包含的内容都会移除，包括当前学习通记录。请先导出本机其他记录留存。</p>
<p>只覆盖当前工作区数据；保留本机设备身份、其他工作区、无关文件及登录会话。已有本机登录账号密码不变。学习通同步会关闭，不自动登录。</p>
<p>预览绑定当前修订，数据或工作区变化后必须重新预览。</p>
<label><input v-model="confirmed" type="checkbox" :disabled="busy">我已备份并理解当前工作区旧数据将被覆盖，确认替换</label>
<button :disabled="busy||!confirmed" @click="restore">确认覆盖当前工作区</button><button :disabled="busy" @click="reset">取消预览</button>
</section>
<button :disabled="busy" @click="listLocal">查看本机工作区</button><label v-if="localWorkspaces.length">切换本机工作区<select v-model="selectedWorkspace" :disabled="busy"><option value="">请选择</option><option v-for="id in localWorkspaces" :key="id" :value="id">{{id}}{{id===workspace?.workspaceId?'（当前）':''}}</option></select><button :disabled="busy||!selectedWorkspace||selectedWorkspace===workspace?.workspaceId" @click="switchLocal">切换到所选工作区</button></label>
<p v-if="busy" role="status">正在处理系统文件或记录数据…</p><p v-if="notice" role="status">{{notice}}</p><p v-if="error" role="alert">{{error}}</p>
</section>
</template>
<style scoped>
.file-transfer,.preview{display:grid;gap:14px;min-width:0;padding-block:12px}.file-transfer p,.file-transfer h3{margin:0;overflow-wrap:anywhere}.file-transfer label{display:flex;flex-wrap:wrap;align-items:center;gap:8px}.file-transfer input:not([type=checkbox]),.file-transfer select{width:100%;min-width:0;min-height:44px}.file-transfer button{min-height:44px}.actions{display:flex;flex-wrap:wrap;gap:10px}.preview{padding:16px;background:var(--ground)}
.privacy-warning{padding:14px;background:var(--ground);font-weight:500}.privacy-warning strong{font-weight:750}
</style>
