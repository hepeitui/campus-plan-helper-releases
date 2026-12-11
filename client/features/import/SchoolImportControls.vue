<script setup lang="ts">
// 提供教务窗口的读取、关闭及可信交互操作浮窗。
// 监听原生交互请求并返回本人选择，将捕获候选发给主窗口，卸载时释放监听。
import { getCurrentWindow } from '@tauri-apps/api/window'
import { emit as emitEvent, listen, type UnlistenFn } from '@tauri-apps/api/event'
import { closeSchoolImport, resolveSchoolAdapterInteraction } from './school-native'
import { readSchoolCapture } from './school-capture'
import { onMounted, onBeforeUnmount, ref } from 'vue'
import { useI18n } from '../../i18n'
import { vDialog } from '../../shared/directives/dialog'
const { t } = useI18n()

const busy = ref(false)
const notice = ref('ready')
const error = ref('')
interface Interaction { requestId:string;kind:'alert'|'prompt'|'selection';title:string;content?:string;defaultText?:string;items?:string[];defaultSelectedIndex?:number }
const interaction=ref<Interaction>()
const answer=ref('')
const selection=ref(0)
let unlisten:UnlistenFn|undefined
let disposed=false
// 挂载时订阅原生交互请求，若订阅完成时已卸载则立即释放。
// 处理收到的交互请求，显示表单并填入该请求的默认文本或选项。
onMounted(async()=>{try{const off=await listen<Interaction>('school-adapter-interaction',event=>{interaction.value=event.payload;answer.value=event.payload.defaultText??'';selection.value=event.payload.defaultSelectedIndex??0});if(disposed)off();else unlisten=off}catch(cause){error.value=String(cause)}})
// 卸载时标记控制浮窗已关闭，并移除原生事件监听。
onBeforeUnmount(()=>{disposed=true;unlisten?.()})
// 关闭当前提示并用原请求标识返回用户答复或取消结果。
async function resolve(value:string|number|boolean|null){const request=interaction.value;if(!request)return;interaction.value=undefined;try{await resolveSchoolAdapterInteraction(request.requestId,value)}catch(cause){error.value=String(cause)}}
// 读取当前页的课表候选并发给主窗口，同时更新浮窗状态。
async function capture() {
  if (busy.value) return
  busy.value = true; error.value = ''; notice.value = 'reading'
  try { const payload = await readSchoolCapture(); await emitEvent('school-capture-ready', payload); notice.value = 'read' }
  catch (cause) { error.value = String(cause); notice.value = 'failed' }
  finally { busy.value = false }
}
// 结束原生教务导入会话，并确保当前浮窗也被关闭。
async function close() {
  try { await closeSchoolImport() } finally { await getCurrentWindow().close() }
}
</script>

<template>
  <div class="school-controls-shell">
    <section class="school-controls" role="region" :aria-label="t('import.controls.title')" :aria-busy="busy">
      <strong>{{t('import.controls.title')}}</strong>
      <p role="status">{{ t(`import.controls.${notice}`) }}</p>
      <button :disabled="busy" @click="capture">{{t('import.read-current')}}</button>
      <button :disabled="busy" @click="close">{{t('import.controls.close-window')}}</button>
      <small v-if="error" role="alert">{{ error }}</small>
      <form v-if="interaction" v-dialog role="dialog" aria-modal="true" :aria-label="interaction.title" @keydown.esc.stop="resolve(null)" @submit.prevent="resolve(interaction.kind==='alert'?true:interaction.kind==='prompt'?answer:selection)">
        <strong>{{interaction.title}}</strong><p v-if="interaction.content">{{interaction.content}}</p>
        <label v-if="interaction.kind==='prompt'">{{t('import.controls.adapter-input')}}<input v-model="answer" type="text" maxlength="4096"></label>
        <label v-if="interaction.kind==='selection'">{{t('import.controls.select-item')}}<select v-model.number="selection"><option v-for="(item,index) in interaction.items" :key="index" :value="index">{{item}}</option></select></label>
        <button type="submit">{{t('import.controls.confirm')}}</button><button type="button" @click="resolve(null)">{{t('import.controls.cancel-read')}}</button>
      </form>
    </section>
  </div>
</template>

<style scoped>
.school-controls-shell{position:fixed;inset:0;z-index:var(--z-dialog);pointer-events:none;display:flex;align-items:flex-end;justify-content:flex-end;padding:var(--space-lg)}
.school-controls{pointer-events:auto;display:grid;gap:var(--space-md);width:min(var(--width-school-controls),100%);max-height:100%;overflow:auto;padding:var(--space-lg);border:var(--border-width) solid var(--color-border);border-radius:var(--radius-lg);background:var(--color-surface);color:var(--color-text-primary);box-shadow:var(--shadow-lg)}
.school-controls p,.school-controls small{margin:0;overflow-wrap:anywhere;color:var(--color-text-primary);font-size:var(--font-size-body)}
.school-controls button{min-height:var(--height-md)}
.school-controls form,.school-controls label{display:grid;gap:var(--space-sm);min-width:0}
.school-controls form{padding:var(--space-md);border-radius:var(--radius-md);background:var(--color-background)}
.school-controls input,.school-controls select{min-width:0;width:100%}
@media(max-width:640px){.school-controls-shell{padding:var(--space-sm)}.school-controls button,.school-controls input,.school-controls select{min-height:var(--height-lg)}}
</style>
