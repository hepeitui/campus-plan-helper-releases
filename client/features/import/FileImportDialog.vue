<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { readImportFile, readSchoolTable, buildImportPreview, type ColumnMapping } from './index'
import { SCHOOL_PROFILES } from './school-profiles'
import { readSchoolCapture } from './school-capture'
import { findAdapterSchools, adapterSourceKey, type AdapterSchool } from './adapter-catalog'
import { prepareShiguangImport } from './shiguang-import'
import { previewImport, applyImport, openSchoolImport, navigateSchoolImport, closeSchoolImport, type SchoolCapture, type ImportPreview } from '../../shared/native'
import { projectWorkspace } from '../../shared/domain/workspace'
import { useWorkspace, describeError } from '../../shared/state/workspace'
import { vDialog } from '../../shared/directives/dialog'
import { v4 } from 'uuid'
import type { Semester } from '../../shared/domain/academic'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { parseCalendarShare, buildCalendarSharePreview, MAX_SHARE_BYTES, type CalendarShare } from '../calendar/calendar-share'
const sharedCalendar=ref<CalendarShare>()
const ignoredLearning=ref(false)
watch(sharedCalendar,value=>{if(!value)ignoredLearning.value=false},{flush:'sync'})
const emit=defineEmits<{close:[]}>()
const {workspace,adopt}=useWorkspace()
const table=ref<Awaited<ReturnType<typeof readImportFile>>>()
const result=ref<Awaited<ReturnType<typeof buildImportPreview>>>()
const mapping=ref<ColumnMapping>({}),semesterId=ref(''),sourceKey=ref(''),error=ref(''),busy=ref(false),previewId=ref('')
const newAnchorId=ref(v4())
const selectedSchool=ref<AdapterSchool|null>(null)
const selectedAdapterId=ref('')
const selectedAdapter=computed(()=>selectedSchool.value?.adapters.find(a=>a.id===selectedAdapterId.value))
const adapterCategoryLabels:Record<string,string>={GENERAL_TOOL:'通用教务',BACHELOR_AND_ASSOCIATE:'本科 / 专科',POSTGRADUATE:'研究生'}
const schoolQuery=ref('')
const filteredSchools=computed(()=>findAdapterSchools(schoolQuery.value))
const fallbackSchools=computed(()=>SCHOOL_PROFILES.filter(s=>schoolQuery.value.trim()&&s.label.includes(schoolQuery.value.trim())).slice(0,40))
const fallbackSchoolId=ref('')
const customSchoolUrl=ref('')
const selectedProtocol=ref<'auto'|'urp'|'zhengfang'|'qiangzhi'|'kingosoft'>('auto')
const sourceKind=ref<'adapter'|'generic'|'file'>('adapter')
watch(selectedSchool,school=>{selectedAdapterId.value=school?.adapters[0]?.id??''},{flush:'sync'})
watch(selectedAdapter,adapter=>{customSchoolUrl.value=adapter?.entryUrl??''},{flush:'sync'})
watch(fallbackSchoolId,id=>{customSchoolUrl.value=SCHOOL_PROFILES.find(s=>s.key===id)?.entryUrl??''})
const week1Monday=ref(''),weekCount=ref(20)
const sections=ref<Semester['sections']>([])
const hasSavedTimes=computed(()=>!!semesters.value.find(s=>s.id===semesterId.value)?.sections.length)
const sourceTimes=computed(()=>table.value?.sectionTimes??[])
const visibleErrors=computed(()=>{const errors=result.value?.errors??[];const times=errors.filter(e=>e.field==='sections');return [...errors.filter(e=>e.field!=='sections'),...(times.length?[{...times[0]!,context:undefined,message:[...new Set(times.map(e=>e.message))].join('；')}]:[])]})
const advancedOpen=ref(false)
const tableChoices=computed(()=>capture.value?.tables.map((_,i)=>{const parsed=readSchoolTable(capture.value!,i);const titles=[...new Set(parsed.recognizedGrid?parsed.rows.map((row,index)=>parsed.rowMetadata?.[index]?.label||String(row[0]??'')).filter(Boolean):[])];return {count:parsed.recognizedGrid?parsed.rows.length:0,example:titles.slice(0,2).join('、'),errors:parsed.errors.length||!parsed.recognizedGrid}})??[])
const associations=ref<Record<number,string>>({})
const capture = ref<SchoolCapture>()
const tableIndex = ref(-1)
const nativePreview = ref<ImportPreview>()
const importMode = ref<'choose'|'file'|'school'>('choose')
const schoolState = ref<'idle'|'opened'|'login_required'|'extracting'|'preview'>('idle')
const actionLabels = {add:'新增',update:'更新',unchanged:'不变'}
function invalidate(){previewGeneration++;previewId.value='';nativePreview.value=undefined;result.value=undefined;confirmed.value=false}
const confirmed=ref(false)
let previewGeneration=0
function selectAutomaticSource(label:string){const existing=semesters.value.find(s=>s.importSourceKey===label);semesterId.value=existing?.id??'';sourceKey.value=label}
async function openSchool(){if(busy.value)return;invalidate();busy.value=true;error.value='';try{if(sourceKind.value==='adapter'&&!selectedAdapter.value)throw new Error('该学校没有拾光适配项，请明确选择通用教务或本机文件');const url=customSchoolUrl.value.trim();const parsed=new URL(url);if(parsed.protocol!=='https:'||parsed.username||parsed.password)throw new Error('仅可打开不含账号密码的学校实际 HTTPS 入口；HTTP 不会自动升级');const schoolId=sourceKind.value==='adapter'?selectedSchool.value!.id:fallbackSchoolId.value||'generic';selectAutomaticSource(adapterSourceKey(schoolId,sourceKind.value==='adapter'?selectedAdapter.value!.id:`generic-${selectedProtocol.value}`));await openSchoolImport(schoolId,url,selectedProtocol.value,sourceKind.value==='adapter'?selectedAdapter.value!.id:undefined);importMode.value='school';schoolState.value='login_required'}catch(cause){error.value=describeError(cause)}finally{busy.value=false}}
async function navigateSchool(){invalidate();busy.value=true;error.value='';try{await navigateSchoolImport()}catch(cause){error.value=describeError(cause)}finally{busy.value=false}}
async function readSchool(){invalidate();const generation=previewGeneration;busy.value=true;error.value='';schoolState.value='extracting';try{const payload=await readSchoolCapture();if(generation!==previewGeneration)return;capture.value=payload;tableIndex.value=-1;selectSchoolTable();schoolState.value='preview'}catch(cause){if(generation===previewGeneration){schoolState.value='login_required';error.value=describeError(cause)}}finally{busy.value=false}}
let unlisten: UnlistenFn | undefined
let disposed=false
onMounted(async() => {
  try { const off = await listen<SchoolCapture>('school-capture-ready', event => {
    if(importMode.value!=='school'||(event.payload.adapterId && event.payload.adapterId!==selectedAdapterId.value))return
    invalidate()
    capture.value = event.payload
    tableIndex.value = -1
    selectSchoolTable()
    schoolState.value = 'preview'
  });if(disposed)off();else unlisten=off } catch { /* Static catalog remains usable without native IPC. */ }
})
onBeforeUnmount(() => { disposed=true;invalidate();sharedCalendar.value=undefined;void unlisten?.() })
function selectSchoolTable(){invalidate();if(capture.value){mapping.value={};if(capture.value.importedSchedule!==undefined){table.value=undefined;error.value='';return}table.value=readSchoolTable(capture.value,tableIndex.value);error.value=table.value.errors.map(item=>item.message).join('；')}}
const sourceStartDate=computed(()=>{const payload=capture.value?.importedSchedule;if(!payload||typeof payload!=='object'||!('config' in payload))return '';const config=payload.config;if(!config||typeof config!=='object'||!('semesterStartDate' in config))return '';return typeof config.semesterStartDate==='string'?config.semesterStartDate:''})
async function closeDialog(){invalidate();sharedCalendar.value=undefined;if(schoolState.value!=='idle'){try{await closeSchoolImport()}catch{/* window may already be closed */}}emit('close')}
const semesters=computed(()=>workspace.value?projectWorkspace(workspace.value).semesters:[])
watch(semesterId,id=>{
  const anchor=semesters.value.find(s=>s.id===id)
  if(anchor){week1Monday.value=anchor.week1Monday;weekCount.value=anchor.weekCount;sections.value=anchor.sections.map(s=>({...s}))}
  else {newAnchorId.value=v4();week1Monday.value='';weekCount.value=20;sections.value=[]}
  invalidate()
})
watch(sourceKey,key=>{
  if(semesterId.value)return
  const known=semesters.value.filter(s=>s.importSourceKey===key.trim())
  if(known.length===1)semesterId.value=known[0]!.id
})
watch(importMode,mode=>{if(mode==='file')selectAutomaticSource('本机文件课表')})
const useManualTimes=ref(false)
watch(useManualTimes,invalidate,{flush:'sync'})
watch(capture,()=>{useManualTimes.value=false},{flush:'sync'})
watch([week1Monday,weekCount,sections,mapping,associations,sourceKey],invalidate,{deep:true,flush:'sync'})
watch([()=>workspace.value?.workspaceId,()=>workspace.value?.workspaceRevision],()=>{invalidate();capture.value=undefined;table.value=undefined;sharedCalendar.value=undefined},{flush:'sync'})
watch([sourceKind,selectedSchool,selectedAdapterId,selectedProtocol,customSchoolUrl,fallbackSchoolId],()=>{invalidate();capture.value=undefined;table.value=undefined;sharedCalendar.value=undefined;importMode.value=sourceKind.value==='file'?'file':'choose';if(sourceKind.value==='file')selectAutomaticSource('本机文件课表')},{flush:'sync'})
const fields=[{key:'title',label:'课程名'},{key:'weekday',label:'星期'},{key:'startSection',label:'开始节次'},{key:'endSection',label:'结束节次'},{key:'weeks',label:'教学周'},{key:'teacher',label:'教师'},{key:'location',label:'地点'},{key:'externalId',label:'稳定排课 ID'}] as const
const errorLabels:Record<string,string>={...Object.fromEntries(fields.map(field=>[field.key,field.label])),file:'课表内容',mapping:'课表识别',sections:'时间',settings:'课表设置',sourceKey:'课表来源',source:'来源身份',identity:'课程标识',association:'课程关联',disable:'停用课程'}
async function readFile(event:Event){invalidate();capture.value=undefined;sharedCalendar.value=undefined;table.value=undefined;const file=(event.target as HTMLInputElement).files?.[0];if(!file)return;const generation=previewGeneration;busy.value=true;error.value='';try{if(file.name.toLowerCase().endsWith('.json')){if(file.size>MAX_SHARE_BYTES)throw new Error('公开课表超过4MB');let ignored=false;const parsed=parseCalendarShare(await file.text(),()=>{ignored=true});if(generation===previewGeneration){sharedCalendar.value=parsed;ignoredLearning.value=ignored}}else{const loaded=await readImportFile(file);if(generation===previewGeneration){table.value=loaded;mapping.value={}}}}catch(cause){if(generation===previewGeneration)error.value=String(cause)}finally{busy.value=false}}
async function preview(){
  invalidate()
  if((!table.value&&!sharedCalendar.value&&capture.value?.importedSchedule===undefined)||!workspace.value)return
  const generation=previewGeneration,currentWorkspace=workspace.value
  busy.value=true;error.value=''
  try{
    if(sharedCalendar.value){
      const built=await buildCalendarSharePreview(sharedCalendar.value,currentWorkspace)
      if(generation!==previewGeneration)return
      result.value=built
      if(built.draft){const native=await previewImport(built.draft);if(generation!==previewGeneration)return;nativePreview.value=native;previewId.value=native.previewId}
      return
    }
    const existing=semesters.value.find(s=>s.id===semesterId.value)
    let semester:Semester={...existing,id:existing?.id??newAnchorId.value,name:existing?.name??'课表来源',timezone:'Asia/Shanghai',week1Monday:week1Monday.value,weekCount:weekCount.value,sections:(useManualTimes.value?sections.value:[]).map(s=>({...s}))}
    let input=table.value
    if(capture.value?.importedSchedule!==undefined){
      let payload=capture.value.importedSchedule
      if(useManualTimes.value&&payload&&typeof payload==='object'){
        const existingSlots='timeSlots' in payload&&Array.isArray(payload.timeSlots)?payload.timeSlots:[]
        const sourceNumbers=new Set(existingSlots.filter(slot=>slot&&typeof slot==='object'&&'number' in slot).map(slot=>slot.number))
        payload={...payload,timeSlots:[...existingSlots,...semester.sections.filter(section=>!sourceNumbers.has(section.section)).map(section=>({number:section.section,startTime:section.start,endTime:section.end}))]}
      }
      const prepared=prepareShiguangImport(payload,semester)
      input=prepared.table;semester=prepared.semester
    }
    const built=await buildImportPreview(input!,mapping.value,semester,currentWorkspace,{sourceKey:sourceKey.value.trim(),associations:associations.value})
    if(generation!==previewGeneration)return
    result.value=built
    if(built.draft){const native=await previewImport(built.draft);if(generation!==previewGeneration)return;nativePreview.value=native;previewId.value=native.previewId}
  }catch(cause){if(generation===previewGeneration)error.value=describeError(cause)}finally{busy.value=false}
}
async function apply(){if(!previewId.value||busy.value||!confirmed.value)return;const workspaceId=workspace.value?.workspaceId,workspaceRevision=workspace.value?.workspaceRevision;const generation=previewGeneration;busy.value=true;error.value='';try{const updated=await applyImport(previewId.value);if(generation!==previewGeneration||workspace.value?.workspaceId!==workspaceId||workspace.value?.workspaceRevision!==workspaceRevision)return;adopt(updated);await closeDialog()}catch(cause){if(generation===previewGeneration)error.value=describeError(cause)}finally{busy.value=false}}
</script>
<template><div v-dialog class="dialog-backdrop" @click.self="closeDialog"><section class="dialog import-dialog" role="dialog" aria-modal="true" aria-label="导入课程" @keydown.esc="closeDialog"><header><h2>导入课程</h2><button @click="closeDialog">关闭</button></header><p class="muted">选择学校并打开实际 HTTPS 教务入口，登录后读取课表。</p>
<label class="full">导入来源<select v-model="sourceKind"><option value="adapter">拾光学校 / 通用适配目录</option><option value="generic">通用可见表格（备用）</option><option value="file">本机文件 JSON / HTML / CSV / XLSX</option></select></label>
<div v-if="importMode==='choose'" class="full">
<label>搜索学校<input v-model="schoolQuery" type="search" placeholder="学校名称或缩写"></label>
<template v-if="sourceKind==='adapter'">
<label>学校 / 通用教务<select v-model="selectedSchool"><option :value="null" disabled>请选择</option><option v-for="school in filteredSchools" :key="school.id" :value="school">{{school.name}}</option></select></label>
<p v-if="!filteredSchools.length" role="status">固定拾光清单中没有该学校。只能选择通用教务 / 可见表格或本机文件；学校入口不代表专用适配。</p>
<p v-if="selectedSchool && !selectedSchool.adapters.length" role="status">该学校尚未适配，没有可执行的拾光适配项。请选择通用教务或文件来源。</p>
<label v-if="selectedSchool?.adapters.length">学历 / 适配项<select v-model="selectedAdapterId"><option v-for="adapter in selectedSchool.adapters" :key="adapter.id" :value="adapter.id">{{adapterCategoryLabels[adapter.category] ?? adapter.category}} · {{adapter.name}}</option></select></label>
<div v-if="selectedAdapter"><p>维护者：{{selectedAdapter.maintainer || '未提供'}}</p><p>{{selectedAdapter.description || '上游未提供说明'}}</p><p>原始入口：{{selectedAdapter.entryUrl || '未提供，请填写学校实际 HTTPS 入口'}}</p><p v-if="selectedAdapter.entryUrl.startsWith('http:')" role="alert">原始 HTTP 入口存在明文传输风险，本应用不会打开或自动升级。请填写学校实际提供的 HTTPS 替代入口；不保证存在或可用。</p></div>
<p class="muted">目录来自固定版本拾光资源，不代表已经真实账号验证。华北理工大学（NCST）不在专用适配清单时，请明确选择目录中的 URP 通用项，或使用备用来源。</p>
</template>
<template v-else><label>备用学校入口<select v-model="fallbackSchoolId"><option value="">自填入口</option><option v-for="school in fallbackSchools" :key="school.key" :value="school.key">{{school.label}}</option></select></label><label>通用教务<select v-model="selectedProtocol"><option value="auto">可见表格 / 自动识别</option><option value="urp">URP 通用</option><option value="zhengfang">正方通用</option><option value="qiangzhi">强智通用</option><option value="kingosoft">青果通用</option></select></label><p class="muted">这些学校仅提供备用入口，不是学校专用拾光适配。请本人登录后打开包含课程的可见表格。</p></template>
<label>学校实际 HTTPS 入口<input v-model="customSchoolUrl" type="url" placeholder="https://" required></label>
<button type="button" :disabled="busy || (sourceKind==='adapter' && !selectedAdapter)" @click="openSchool">打开教务系统，由本人登录</button></div>
<div v-if="importMode==='school'" class="full"><p class="muted">由本人完成登录并打开完整学期课表，再手动读取当前页；不会自动保存。读取后会自动识别课程，无需选择网页表格。</p><button v-if="sourceKind==='generic'" type="button" :disabled="busy" @click="navigateSchool">手动跳转课表页面</button><button type="button" :disabled="busy" @click="readSchool">手动读取当前页</button><details v-if="capture && capture.importedSchedule===undefined" @toggle="advancedOpen=($event.target as HTMLDetailsElement).open"><summary>高级识别 / 纠错</summary><template v-if="advancedOpen"><p class="muted">以下是网页内部表格，不是课程。仅在自动识别有误时切换。</p><label>网页内部表格<select v-model.number="tableIndex" @change="selectSchoolTable"><option :value="-1">自动识别课程</option><option v-for="(choice,i) in tableChoices" :key="i" :value="i">表格 {{i+1}} · {{choice.count}} 条课程记录{{choice.example?` · ${choice.example}`:''}}{{choice.errors?' · 需纠错':''}}</option></select></label><p v-for="(e,i) in result?.errors" :key="i">内部记录 {{e.row}}：{{e.message}}</p></template></details></div>
<form v-if="importMode==='file' || table || capture?.importedSchedule!==undefined" class="editor-form" @submit.prevent="preview">
<label v-if="importMode==='file'" class="full">课表文件<input type="file" accept=".json,.html,.htm,.csv,.xlsx" @change="readFile"></label>
<p class="full import-guide">读取 → 设置第一教学周 → 生成预览 → 核对实际时间并确认本机事务。未出现的旧课程会保留，不会自动删除。</p>
<p v-if="sourceStartDate" class="full muted">来源开学日期：{{sourceStartDate}}。开学日不一定是第一教学周周一，请填写并核对下方日期；组合时间将按当前日期重新生成。</p>
<p v-if="sharedCalendar" class="full">公开课表：{{sharedCalendar.semesters.length}} 个学期、{{sharedCalendar.courses.length}} 门课程、{{sharedCalendar.exceptions.length}} 条课程例外。保留文件内每个学期的第一周周一与真实时间。</p>
<p v-if="sharedCalendar && ignoredLearning" class="full" role="alert">已忽略旧文件中的学习通记录及账号信息；仅可导入课程，不会导入任务或保存凭据。</p>
<template v-if="!sharedCalendar"><label>第一教学周周一<input v-model="week1Monday" type="date" required></label><label>教学周数<input v-model.number="weekCount" type="number" min="1" max="60" required></label></template>
<p v-if="sourceTimes.length" class="full muted">来源作息：{{sourceTimes.map(s=>`第${s.section}节 ${s.start}–${s.end}`).join('；')}}</p>
<details class="full" :open="result?.errors.some(e=>e.field==='sections')"><summary>学校时间 / 补全缺失作息</summary><p class="muted">优先使用来源中的实际时间。仅在来源缺少时间时，按需要的节号填写学校真实 HH:mm；没有预设学校作息。</p><p v-if="hasSavedTimes" class="muted">下方保留了此来源保存过的时间段，可能是课程合并时段，并非学校物理节次。请逐节核对、修改后明确勾选采用；未勾选不会用于补全来源时间。</p><label><input v-model="useManualTimes" type="checkbox">我已核对，采用以下手工作息补全缺失时间</label><div v-for="(section,i) in sections" :key="i" class="editor-form section-time-row"><label>节次<input v-model.number="section.section" type="number" min="1" max="100"></label><label>开始<input v-model="section.start" type="time" :aria-label="`第${section.section}节开始`"></label><label>结束<input v-model="section.end" type="time" :aria-label="`第${section.section}节结束`"></label><button type="button" @click="sections.splice(i,1)">移除节次</button></div><button type="button" @click="sections.push({section:Math.max(0,...sections.map(s=>s.section))+1,start:'',end:''})">添加缺失节次</button></details>
<template v-if="table && !table.recognizedGrid"><details class="full"><summary>手动列映射</summary><label v-for="f in fields" :key="f.key">{{f.label}}<select v-model="mapping[f.key]"><option :value="undefined">自动识别 / 不映射</option><option v-for="(header,i) in table.headers" :key="i" :value="i">{{header || `第 ${i+1} 列`}}</option></select></label></details></template><footer class="full"><button :disabled="busy || (!table && !sharedCalendar && capture?.importedSchedule===undefined)">{{busy?'读取中…':'生成预览'}}</button></footer></form>
<div v-if="result">
  <h3>导入预览</h3>
  <p v-if="result.settings">课表设置：{{actionLabels[result.settings.action]}} · 第一教学周周一 {{result.settings.anchor.week1Monday}} · {{result.settings.anchor.weekCount}} 周</p>
  <p v-if="capture?.importedSchedule!==undefined" class="muted">以下显示实际 HH:mm；内部时间段编码不是学校节号。</p>
  <p>{{sharedCalendar?'记录':'课程'}}：{{result.rows.filter(r=>r.action==='add').length}} 新增 / {{result.rows.filter(r=>r.action==='update').length}} 更新 / {{result.rows.filter(r=>r.action==='unchanged').length}} 不变 / {{result.draft?.commands.filter(c=>c.deleted).length ?? 0}} 确认停用</p>
  <p v-if="nativePreview && previewId" class="muted">本机事务核对（含课表设置）：{{nativePreview.added}} 新增 / {{nativePreview.updated}} 更新 / {{nativePreview.deleted}} 确认停用</p>
  <ul class="import-rows">
    <li v-for="r in result.rows" :key="r.row" class="import-preview-row">
      <template v-if="sharedCalendar">
        <strong>{{r.payload.title || r.payload.name || '课程例外'}}</strong><span>（{{actionLabels[r.action]}}）</span>
        <p v-if="r.payload.week1Monday">第一教学周周一：{{r.payload.week1Monday}} · {{r.payload.weekCount}} 周</p>
        <p v-if="Array.isArray(r.payload.sections)">{{(r.payload.sections as Semester['sections']).map(s=>`第${s.section}节 ${s.start}–${s.end}`).join('；')}}</p>
        <template v-if="r.payload.semesterId"><p>星期{{['一','二','三','四','五','六','日'][Number(r.payload.weekday)-1]}} · 第{{r.payload.startSection}}–{{r.payload.endSection}}节 · 教学周：{{Array.isArray(r.payload.weeks)?r.payload.weeks.join('、'):''}}</p><p>实际时间：{{(result.rows.find(s=>s.entityId===r.payload.semesterId)?.payload.sections as Semester['sections'] | undefined)?.filter(s=>s.section===r.payload.startSection||s.section===r.payload.endSection).map(s=>`${s.start}–${s.end}`).join('；')}}</p></template>
        <p v-if="r.payload.kind">{{r.payload.originalDate}} · {{r.payload.kind==='cancel'?'停课':r.payload.kind==='move'?'调课':'加课'}} {{r.payload.date}} {{r.payload.start}}–{{r.payload.end}}</p>
      </template>
      <template v-else>
        <strong>{{r.payload.title}}</strong><span>（{{actionLabels[r.action]}}）</span>
        <p>星期{{['一','二','三','四','五','六','日'][Number(r.payload.weekday)-1]}}</p>
        <p v-if="result.settings">上课时间：{{result.settings.anchor.sections.find(s=>s.section===Number(r.payload.startSection))?.start}}–{{result.settings.anchor.sections.find(s=>s.section===Number(r.payload.endSection))?.end}}</p>
        <p>教学周：{{Array.isArray(r.payload.weeks)?r.payload.weeks.join('、'):'无有效周次'}}</p>
      </template>
      <p v-if="r.payload.importDetails">{{r.payload.importDetails}}</p>
      <p v-else-if="r.payload.teacher || r.payload.location">{{[r.payload.teacher,r.payload.location].filter(Boolean).join(' · ')}}</p>
    </li>
    <li v-for="(e,i) in visibleErrors" :key="'error'+i" role="alert">{{e.context?`${e.context} · `:''}}{{errorLabels[e.field] || '课表内容'}}：{{e.message}}</li>
  </ul>
  <label v-for="c in result.candidates" :key="c.row">{{result.rows.find(r=>r.row===c.row)?.payload.title || '课程'}}存在多个关联候选<select v-model="associations[c.row]"><option value="">请选择关联</option><option value="new">作为独立新课程</option><option v-for="id in c.entityIds" :key="id" :value="id">关联 {{id}}</option></select></label>
  <p v-if="result.candidates.length" class="muted">选择后重新生成预览。</p>
  <label><input v-model="confirmed" type="checkbox" :disabled="!previewId || busy">已核对课程、教学周和实际时间</label>
  <button class="primary" :disabled="!previewId || busy || !confirmed" @click="apply">确认保存到本机</button>
</div>
<p v-if="error" role="alert">{{error}}。原有数据未被替换，请重新预览。</p>
</section></div></template>
<style scoped>
.import-dialog { display: grid; gap: 16px; }
.import-dialog > .full { display: grid; gap: 16px; min-width: 0; }
.import-dialog label { display: grid; gap: 8px; font-size: 14px; min-width: 0; }
.import-dialog input,.import-dialog select { width: 100%; min-width: 0; }
.import-dialog input[type=checkbox] { width: auto; justify-self: start; }
.import-dialog button { min-height: 44px; }
.import-dialog p { overflow-wrap: anywhere; }
.import-preview-row { padding: 12px 0; overflow-wrap: anywhere; white-space: normal; }
.import-preview-row + .import-preview-row { border-top: 1px solid var(--rule); }
.import-preview-row p { margin: 5px 0 0; }
</style>
