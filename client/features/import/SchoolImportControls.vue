<script setup lang="ts">
import { getCurrentWindow } from '@tauri-apps/api/window'
import { emit as emitEvent, listen, type UnlistenFn } from '@tauri-apps/api/event'
import { closeSchoolImport, resolveSchoolAdapterInteraction } from '../../shared/native'
import { readSchoolCapture } from './school-capture'
import { onMounted, onBeforeUnmount, ref } from 'vue'

const busy = ref(false)
const notice = ref('本人登录并打开课表后，手动读取当前页')
const error = ref('')
interface Interaction { requestId:string;kind:'alert'|'prompt'|'selection';title:string;content?:string;defaultText?:string;items?:string[];defaultSelectedIndex?:number }
const interaction=ref<Interaction>()
const answer=ref('')
const selection=ref(0)
let unlisten:UnlistenFn|undefined
let disposed=false
onMounted(async()=>{try{const off=await listen<Interaction>('school-adapter-interaction',event=>{interaction.value=event.payload;answer.value=event.payload.defaultText??'';selection.value=event.payload.defaultSelectedIndex??0});if(disposed)off();else unlisten=off}catch(cause){error.value=String(cause)}})
onBeforeUnmount(()=>{disposed=true;unlisten?.()})
async function resolve(value:string|number|boolean|null){const request=interaction.value;if(!request)return;interaction.value=undefined;try{await resolveSchoolAdapterInteraction(request.requestId,value)}catch(cause){error.value=String(cause)}}
async function capture() {
  if (busy.value) return
  busy.value = true; error.value = ''; notice.value = '正在读取课表…'
  try { const payload = await readSchoolCapture(); await emitEvent('school-capture-ready', payload); notice.value = '已读取，请返回应用核对预览' }
  catch (cause) { error.value = String(cause); notice.value = '操作失败，教务窗口保持打开' }
  finally { busy.value = false }
}
async function close() {
  try { await closeSchoolImport() } finally { await getCurrentWindow().close() }
}
</script>

<template>
  <div class="school-controls-shell">
    <section class="school-controls" role="dialog" aria-label="课表导入操作">
      <strong>课表导入操作</strong>
      <p>{{ notice }}</p>
      <button :disabled="busy" @click="capture">手动读取当前页</button>
      <button :disabled="busy" @click="close">关闭导入窗口</button>
      <small v-if="error" role="alert">{{ error }}</small>
      <form v-if="interaction" role="dialog" aria-modal="true" :aria-label="interaction.title" @submit.prevent="resolve(interaction.kind==='alert'?true:interaction.kind==='prompt'?answer:selection)">
        <strong>{{interaction.title}}</strong><p v-if="interaction.content">{{interaction.content}}</p>
        <label v-if="interaction.kind==='prompt'">适配器请求的输入<input v-model="answer" type="text" maxlength="4096"></label>
        <label v-if="interaction.kind==='selection'">选择项目<select v-model.number="selection"><option v-for="(item,index) in interaction.items" :key="index" :value="index">{{item}}</option></select></label>
        <button type="submit">确认</button><button type="button" @click="resolve(null)">取消本次读取</button>
      </form>
    </section>
  </div>
</template>

<style scoped>
.school-controls-shell{position:fixed;inset:0;z-index:9999;pointer-events:none;display:flex;align-items:flex-end;justify-content:flex-end;padding:18px}
.school-controls{pointer-events:auto;display:grid;gap:8px;width:300px;padding:14px;border:1px solid var(--line,#d9dee7);border-radius:10px;background:var(--surface,#fff);box-shadow:0 10px 30px rgb(0 0 0 / 18%)}
.school-controls p,.school-controls small{margin:0;overflow-wrap:anywhere}.school-controls button{min-height:40px}
</style>
