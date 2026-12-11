<script setup lang="ts">
// 协调教务捕获、表格文件与公开课表导入，展示映射、时间校对及两阶段预览。
// 来源或工作区变化会使预览与确认失效；仅在原生保存成功后采纳工作区并关闭窗口。
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { readImportFile, readSchoolTable } from './file-table'
import { buildImportPreview } from './import-preview'
import type { ColumnMapping } from './table-model'
import { SCHOOL_PROFILES } from './school-profiles'
import { readSchoolCapture } from './school-capture'
import { findAdapterSchools, adapterSourceKey, type AdapterSchool } from './adapter-catalog'
import { prepareShiguangImport } from './shiguang-import'
import { previewImport, applyImport } from '../../shared/native'
import { openSchoolImport, navigateSchoolImport, closeSchoolImport, type SchoolCapture } from './school-native'
import type { ImportPreview } from '../../shared/domain/contracts'
import { projectWorkspace } from '../../shared/domain/workspace'
import { useWorkspace, describeError } from '../../shared/state/workspace'
import { vDialog } from '../../shared/directives/dialog'
import { v4 } from 'uuid'
import type { Semester } from '../../shared/domain/academic'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { parseCalendarShare, buildCalendarSharePreview, MAX_SHARE_BYTES, type CalendarShare } from './calendar-share'
import { useI18n } from '../../i18n'
const { t, te } = useI18n()
const sharedCalendar=ref<CalendarShare>()
const ignoredLearning=ref(false)
// 清除公开课表时，同步清掉旧学习数据已忽略的提示。
watch(sharedCalendar,value=>{if(!value)ignoredLearning.value=false},{flush:'sync'})
const emit=defineEmits<{close:[]}>()
const {workspace,adopt}=useWorkspace()
const table=ref<Awaited<ReturnType<typeof readImportFile>>>()
const result=ref<Awaited<ReturnType<typeof buildImportPreview>>>()
const mapping=ref<ColumnMapping>({}),semesterId=ref(''),sourceKey=ref(''),error=ref(''),busy=ref(false),previewId=ref('')
const newAnchorId=ref(v4())
const selectedSchool=ref<AdapterSchool|null>(null)
const selectedAdapterId=ref('')
// 按所选标识取得当前学校对应的适配器。
const selectedAdapter=computed(()=>selectedSchool.value?.adapters.find(a=>a.id===selectedAdapterId.value))
// 根据当前语言生成适配器类别的显示名称。
const adapterCategoryLabels = computed<Record<string,string>>(()=>({GENERAL_TOOL:t('import.adapter-category.general'),BACHELOR_AND_ASSOCIATE:t('import.adapter-category.undergraduate'),POSTGRADUATE:t('import.adapter-category.postgraduate')}))
const schoolQuery=ref('')
// 从已打包的适配器目录中搜索学校。
const filteredSchools=computed(()=>findAdapterSchools(schoolQuery.value))
// 按名称搜索通用教务入口，最多显示 40 所学校。
const fallbackSchools=computed(()=>SCHOOL_PROFILES.filter(s=>schoolQuery.value.trim()&&s.label.includes(schoolQuery.value.trim())).slice(0,40))
const fallbackSchoolId=ref('')
const customSchoolUrl=ref('')
const selectedProtocol=ref<'auto'|'urp'|'zhengfang'|'qiangzhi'|'kingosoft'>('auto')
const sourceKind=ref<'adapter'|'generic'|'file'>('adapter')
// 切换学校时默认选中其第一个适配器。
watch(selectedSchool,school=>{selectedAdapterId.value=school?.adapters[0]?.id??''},{flush:'sync'})
// 切换适配器时，将入口地址改为该适配器的默认值。
watch(selectedAdapter,adapter=>{customSchoolUrl.value=adapter?.entryUrl??''},{flush:'sync'})
// 选择通用教务学校时，填入目录中的入口地址。
watch(fallbackSchoolId,id=>{customSchoolUrl.value=SCHOOL_PROFILES.find(s=>s.key===id)?.entryUrl??''})
const week1Monday=ref(''),weekCount=ref(20)
const sections=ref<Semester['sections']>([])
// 检查所选学期是否已经保存作息。
const hasSavedTimes=computed(()=>!!semesters.value.find(s=>s.id===semesterId.value)?.sections.length)
// 读取导入来源自带的节次时间，供校对时参考。
const sourceTimes=computed(()=>table.value?.sectionTimes??[])
// 将节次错误去重后合并展示，其他错误仍按行保留。
const visibleErrors=computed(()=>{const errors=result.value?.errors??[];const times=errors.filter(e=>e.field==='sections');return [...errors.filter(e=>e.field!=='sections'),...(times.length?[{...times[0]!,context:undefined,message:[...new Set(times.map(e=>e.message))].join('；')}]:[])]})
const advancedOpen=ref(false)
// 为每张捕获表生成选项摘要，包括课程数、示例和识别状态。
const tableChoices=computed(()=>capture.value?.tables.map((_,i)=>{const parsed=readSchoolTable(capture.value!,i);const titles=[...new Set(parsed.recognizedGrid?parsed.rows.map((row,index)=>parsed.rowMetadata?.[index]?.label||String(row[0]??'')).filter(Boolean):[])];return {count:parsed.recognizedGrid?parsed.rows.length:0,example:titles.slice(0,2).join('、'),errors:parsed.errors.length||!parsed.recognizedGrid}})??[])
const associations=ref<Record<number,string>>({})
const capture = ref<SchoolCapture>()
const tableIndex = ref(-1)
const nativePreview = ref<ImportPreview>()
const importMode = ref<'choose'|'file'|'school'>('choose')
const schoolState = ref<'idle'|'opened'|'login_required'|'extracting'|'preview'>('idle')
// 将课程的新增、更新和未变化状态转换成显示文字。
const actionLabels = computed(()=>({add:t('import.action.add'),update:t('import.action.update'),unchanged:t('import.action.unchanged')}))
// 根据已加载的来源和预览结果确定当前导入步骤。
const stage = computed(()=>previewId.value ? 4 : result.value ? 3 : table.value || sharedCalendar.value || capture.value?.importedSchedule!==undefined || importMode.value==='school' ? 2 : 1)
// 提供当前语言下的四个导入步骤名称。
const stageNames = computed(()=>[t('import.stage-source'),t('import.stage-adjust'),t('import.preview-title'),t('import.stage-confirm')])
const sourceOptions = ['adapter','generic','file'] as const
const protocolOptions = ['auto','urp','zhengfang','qiangzhi','kingosoft'] as const
// 将多条节次时间拼成便于校对的显示文本。
function timesText(times:Semester['sections']) { return times.map(s=>t('import.section-time',{section:s.section,start:s.start,end:s.end})).join('；') }
// 将课表中的星期编号转换成当前语言的星期名称。
function weekdayText(value:unknown) { return t('import.weekday-name',{day:t(`import.weekday-names.${Number(value)-1}`)}) }
// 清除预览和确认，并让仍在等待的异步结果过期。
function invalidate(){previewGeneration++;previewId.value='';nativePreview.value=undefined;result.value=undefined;confirmed.value=false}
const confirmed=ref(false)
let previewGeneration=0
// 设置来源键并选中与它关联的学期；没有匹配时等待新建或手选。
function selectAutomaticSource(label:string){const existing=semesters.value.find(s=>s.importSourceKey===label);semesterId.value=existing?.id??'';sourceKey.value=label}
// 校验所选入口为不含凭据的 HTTPS 地址，再打开独立教务窗口等待登录。
async function openSchool(){if(busy.value)return;invalidate();busy.value=true;error.value='';try{if(sourceKind.value==='adapter'&&!selectedAdapter.value)throw new Error(t('import.errors.adapter-required'));const url=customSchoolUrl.value.trim();let parsed:URL;try{parsed=new URL(url)}catch{throw new Error(t('import.errors.https-required'))}if(parsed.protocol!=='https:'||parsed.username||parsed.password)throw new Error(t('import.errors.https-required'));const schoolId=sourceKind.value==='adapter'?selectedSchool.value!.id:fallbackSchoolId.value||'generic';selectAutomaticSource(adapterSourceKey(schoolId,sourceKind.value==='adapter'?selectedAdapter.value!.id:`generic-${selectedProtocol.value}`));await openSchoolImport(schoolId,url,selectedProtocol.value,sourceKind.value==='adapter'?selectedAdapter.value!.id:undefined);importMode.value='school';schoolState.value='login_required'}catch(cause){error.value=describeError(cause)}finally{busy.value=false}}
// 清除旧预览并请求教务窗口导航至课表页。
async function navigateSchool(){invalidate();busy.value=true;error.value='';try{await navigateSchoolImport()}catch(cause){error.value=describeError(cause)}finally{busy.value=false}}
// 读取当前教务课表，仅在本次读取仍有效时展示结果或错误。
async function readSchool(){invalidate();const generation=previewGeneration;busy.value=true;error.value='';schoolState.value='extracting';try{const payload=await readSchoolCapture();if(generation!==previewGeneration)return;capture.value=payload;tableIndex.value=-1;selectSchoolTable();schoolState.value='preview'}catch(cause){if(generation===previewGeneration){schoolState.value='login_required';error.value=describeError(cause)}}finally{busy.value=false}}
let unlisten: UnlistenFn | undefined
let disposed=false
// 对话框挂载后订阅教务浮窗的捕获事件，若已卸载则立即释放新监听。
onMounted(async() => {
  // 接收当前学校导入模式和适配器对应的捕获候选，刷新待预览表格。
  try { const off = await listen<SchoolCapture>('school-capture-ready', event => {
    if(importMode.value!=='school'||(event.payload.adapterId && event.payload.adapterId!==selectedAdapterId.value))return
    invalidate()
    capture.value = event.payload
    tableIndex.value = -1
    selectSchoolTable()
    schoolState.value = 'preview'
  });if(disposed)off();else unlisten=off } catch { /* 原生 IPC 不可用时，静态目录仍可使用。 */ }
})
// 卸载时释放跨窗口监听，并使尚未完成的导入操作失效。
onBeforeUnmount(() => { disposed=true;invalidate();sharedCalendar.value=undefined;void unlisten?.() })
// 按所选表格重建列映射输入；适配器已有结构化候选时交给后续预览处理。
function selectSchoolTable(){invalidate();if(capture.value){mapping.value={};if(capture.value.importedSchedule!==undefined){table.value=undefined;error.value='';return}table.value=readSchoolTable(capture.value,tableIndex.value);error.value=table.value.errors.map(item=>item.message).join('；')}}
// 读取适配器候选提供的学期起始日期，供用户核对。
const sourceStartDate=computed(()=>{const payload=capture.value?.importedSchedule;if(!payload||typeof payload!=='object'||!('config' in payload))return '';const config=payload.config;if(!config||typeof config!=='object'||!('semesterStartDate' in config))return '';return typeof config.semesterStartDate==='string'?config.semesterStartDate:''})
// 关闭对话框前清掉临时导入数据，并关闭已打开的教务窗口。
async function closeDialog(){invalidate();sharedCalendar.value=undefined;if(schoolState.value!=='idle'){try{await closeSchoolImport()}catch{/* 窗口可能已经关闭。 */}}emit('close')}
// 从当前工作区提取可供导入选择的学期。
const semesters=computed(()=>workspace.value?projectWorkspace(workspace.value).semesters:[])
// 切换学期时载入其日期和作息；未选学期则重置为新学期。
watch(semesterId,id=>{
  const anchor=semesters.value.find(s=>s.id===id)
  if(anchor){week1Monday.value=anchor.week1Monday;weekCount.value=anchor.weekCount;sections.value=anchor.sections.map(s=>({...s}))}
  else {newAnchorId.value=v4();week1Monday.value='';weekCount.value=20;sections.value=[]}
  invalidate()
})
// 未手选学期时，只在来源键唯一匹配的情况下自动选择。
watch(sourceKey,key=>{
  if(semesterId.value)return
  const known=semesters.value.filter(s=>s.importSourceKey===key.trim())
  if(known.length===1)semesterId.value=known[0]!.id
})
// 进入文件模式时使用本地文件导入的默认来源名称。
watch(importMode,mode=>{if(mode==='file')selectAutomaticSource(t('import.file-source-name'))})
const useManualTimes=ref(false)
// 改变是否采用手工时间后，要求重新生成预览并确认。
watch(useManualTimes,invalidate,{flush:'sync'})
// 收到新的捕获结果时，必须重新确认是否采用手工时间。
watch(capture,()=>{useManualTimes.value=false},{flush:'sync'})
// 修改学期、列映射、课程关联或来源键时立即使旧预览失效。
watch([week1Monday,weekCount,sections,mapping,associations,sourceKey],invalidate,{deep:true,flush:'sync'})
// 监听工作区标识和修订号；任一变化都清除来源内容与预览。
watch([()=>workspace.value?.workspaceId,()=>workspace.value?.workspaceRevision],()=>{invalidate();capture.value=undefined;table.value=undefined;sharedCalendar.value=undefined},{flush:'sync'})
// 改变导入渠道、学校、协议或地址时，丢弃旧候选并切回相应入口。
watch([sourceKind,selectedSchool,selectedAdapterId,selectedProtocol,customSchoolUrl,fallbackSchoolId],()=>{invalidate();capture.value=undefined;table.value=undefined;sharedCalendar.value=undefined;importMode.value=sourceKind.value==='file'?'file':'choose';if(sourceKind.value==='file')selectAutomaticSource(t('import.file-source-name'))},{flush:'sync'})
const fields = ['title','weekday','startSection','endSection','weeks','teacher','location','externalId'] as const
// 将所选文件按公开课表 JSON 或普通表格读取，只保留当前来源的结果。
async function readFile(event:Event){invalidate();capture.value=undefined;sharedCalendar.value=undefined;table.value=undefined;const file=(event.target as HTMLInputElement).files?.[0];if(!file)return;const generation=previewGeneration;busy.value=true;error.value='';try{if(file.name.toLowerCase().endsWith('.json')){if(file.size>MAX_SHARE_BYTES)throw new Error(t('import.errors.share-too-large'));let ignored=false;const parsed=parseCalendarShare(await file.text(),()=>{ignored=true});if(generation===previewGeneration){sharedCalendar.value=parsed;ignoredLearning.value=ignored}}else{const loaded=await readImportFile(file);if(generation===previewGeneration){table.value=loaded;mapping.value={}}}}catch(cause){if(generation===previewGeneration)error.value=String(cause)}finally{busy.value=false}}
// 校对来源和作息并生成本地预览；草稿有效时再向原生端申请确认用的预览标识。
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
    let semester:Semester={...existing,id:existing?.id??newAnchorId.value,name:existing?.name??t('import.default-source-name'),timezone:'Asia/Shanghai',week1Monday:week1Monday.value,weekCount:weekCount.value,sections:(useManualTimes.value?sections.value:[]).map(s=>({...s}))}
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
// 仅保存已明确确认的预览，且只在工作区未切换时采纳结果并关闭对话框。
async function apply(){if(!previewId.value||busy.value||!confirmed.value)return;const workspaceId=workspace.value?.workspaceId,workspaceRevision=workspace.value?.workspaceRevision;const generation=previewGeneration;busy.value=true;error.value='';try{const updated=await applyImport(previewId.value);if(generation!==previewGeneration||workspace.value?.workspaceId!==workspaceId||workspace.value?.workspaceRevision!==workspaceRevision)return;adopt(updated);await closeDialog()}catch(cause){if(generation===previewGeneration)error.value=describeError(cause)}finally{busy.value=false}}
</script>
<template>
  <div v-dialog class="dialog-backdrop" @click.self="closeDialog">
    <section class="dialog import-dialog" role="dialog" aria-modal="true" aria-labelledby="import-title" :aria-busy="busy" @keydown.esc="closeDialog">
      <header class="import-header"><h2 id="import-title">{{t('import.title')}}</h2><button type="button" @click="closeDialog">{{t('common.close')}}</button></header>
      <nav :aria-label="t('import.progress')">
        <p class="progress-caption" role="status">{{t('import.stage-progress',{current:stage,total:4,name:stageNames[stage-1]})}}</p>
        <ol class="import-progress"><li v-for="(name,index) in stageNames" :key="name" :class="{reached:index+1<=stage}" :aria-current="stage===index+1?'step':undefined">{{name}}</li></ol>
      </nav>
      <div class="import-content">
        <fieldset class="source-options"><legend>{{t('import.source-select')}}</legend><label v-for="kind in sourceOptions" :key="kind" class="source-card" :class="{selected:sourceKind===kind}"><input v-model="sourceKind" type="radio" name="import-source" :value="kind"><span>{{t(`import.sources.${kind}`)}}</span></label></fieldset>
        <section v-if="importMode==='choose'" class="import-section">
          <h3>{{t('import.school')}}</h3>
          <label>{{t('import.search-school')}}<input v-model="schoolQuery" type="search" :placeholder="t('import.search-placeholder')" aria-controls="school-results"></label>
          <template v-if="sourceKind==='adapter'">
            <div id="school-results" class="school-results" role="group" :aria-label="t('import.school')"><button v-for="school in filteredSchools" :key="school.id" type="button" class="school-result" :aria-pressed="selectedSchool?.id===school.id" @click="selectedSchool=school"><strong>{{school.name}}</strong><span>{{t('import.adapter-count',{count:school.adapters.length})}}</span></button></div>
            <p v-if="!filteredSchools.length" role="status">{{t('import.no-school')}}</p>
            <p v-if="selectedSchool && !selectedSchool.adapters.length" class="import-notice" role="status">{{t('import.no-adapter')}}</p>
            <label v-if="selectedSchool?.adapters.length">{{t('import.adapter')}}<select v-model="selectedAdapterId"><option v-for="adapter in selectedSchool.adapters" :key="adapter.id" :value="adapter.id">{{adapterCategoryLabels[adapter.category] ?? adapter.category}} · {{adapter.name}}</option></select></label>
            <div v-if="selectedAdapter" class="source-details"><p>{{t('import.maintainer',{name:selectedAdapter.maintainer || t('common.not-provided')})}}</p><p>{{selectedAdapter.description || t('import.no-description')}}</p><p>{{t('import.original-entry',{url:selectedAdapter.entryUrl || t('import.missing-entry')})}}</p><p v-if="selectedAdapter.entryUrl.startsWith('http:')" class="import-notice" role="alert">{{t('import.http-warning')}}</p></div>
            <details><summary>{{t('import.catalog-details')}}</summary><p>{{t('import.catalog-warning')}}</p></details>
          </template>
          <template v-else>
            <label>{{t('import.fallback-school')}}<select v-model="fallbackSchoolId"><option value="">{{t('import.custom-entry')}}</option><option v-for="school in fallbackSchools" :key="school.key" :value="school.key">{{school.label}}</option></select></label>
            <label>{{t('import.generic-system')}}<select v-model="selectedProtocol"><option v-for="protocol in protocolOptions" :key="protocol" :value="protocol">{{t(`import.protocol.${protocol}`)}}</option></select></label><p>{{t('import.fallback-hint')}}</p>
          </template>
          <label>{{t('import.actual-entry')}}<input v-model="customSchoolUrl" type="url" :placeholder="t('import.entry-placeholder')" required></label>
          <footer class="import-actions"><button type="button" class="btn-primary" :disabled="busy || (sourceKind==='adapter' && !selectedAdapter)" @click="openSchool">{{t('import.open-school')}}</button></footer>
        </section>
        <section v-if="importMode==='school'" class="import-section">
          <h3>{{t('import.read-schedule')}}</h3><p>{{t('import.school-read-hint')}}</p>
          <div class="import-actions"><button v-if="sourceKind==='generic'" type="button" :disabled="busy" @click="navigateSchool">{{t('import.navigate-school')}}</button><button type="button" :disabled="busy" @click="readSchool">{{t('import.read-current')}}</button></div>
          <details v-if="capture && capture.importedSchedule===undefined" @toggle="advancedOpen=($event.target as HTMLDetailsElement).open"><summary>{{t('import.advanced')}}</summary><template v-if="advancedOpen"><p>{{t('import.advanced-hint')}}</p><label>{{t('import.internal-table')}}<select v-model.number="tableIndex" @change="selectSchoolTable"><option :value="-1">{{t('import.auto-detect')}}</option><option v-for="(choice,i) in tableChoices" :key="i" :value="i">{{t('import.table-option',{index:i+1,count:choice.count})}}{{choice.example?` · ${choice.example}`:''}}{{choice.errors?` · ${t('import.needs-correction')}`:''}}</option></select></label><p v-for="(e,i) in result?.errors" :key="i">{{t('import.internal-error',{row:e.row,error:e.message})}}</p></template></details>
        </section>
        <form v-if="importMode==='file' || table || capture?.importedSchedule!==undefined" class="editor-form import-section" @submit.prevent="preview">
          <h3 class="full">{{t('import.stage-adjust')}}</h3>
          <label v-if="importMode==='file'" class="full">{{t('import.file')}}<input type="file" accept=".json,.html,.htm,.csv,.xlsx" @change="readFile"></label>
          <p class="full import-notice">{{t('import.flow-hint')}}</p>
          <p v-if="sourceStartDate" class="full">{{t('import.source-start-date',{date:sourceStartDate})}}</p>
          <p v-if="sharedCalendar" class="full">{{t('import.shared-summary',{semesters:sharedCalendar.semesters.length,courses:sharedCalendar.courses.length,exceptions:sharedCalendar.exceptions.length})}}</p>
          <p v-if="sharedCalendar && ignoredLearning" class="full import-notice" role="alert">{{t('import.ignored-learning')}}</p>
          <template v-if="!sharedCalendar"><label>{{t('import.first-week-monday')}}<input v-model="week1Monday" type="date" required></label><label>{{t('import.teaching-weeks')}}<input v-model.number="weekCount" type="number" min="1" max="60" required></label></template>
          <p v-if="sourceTimes.length" class="full">{{t('import.source-times',{times:timesText(sourceTimes)})}}</p>
          <details v-if="!sharedCalendar" class="full" :open="result?.errors.some(e=>e.field==='sections')"><summary>{{t('import.complete-times')}}</summary><p>{{t('import.times-hint')}}</p><p v-if="hasSavedTimes">{{t('import.saved-times-hint')}}</p><label class="check-label"><input v-model="useManualTimes" type="checkbox"><span>{{t('import.confirm-manual-times')}}</span></label><div v-for="(section,i) in sections" :key="i" class="section-time-row"><label>{{t('course.class-period')}}<input v-model.number="section.section" type="number" min="1" max="100"></label><label>{{t('import.class-start-time')}}<input v-model="section.start" type="time" :aria-label="t('import.section-start-label',{section:section.section})"></label><label>{{t('import.class-end-time')}}<input v-model="section.end" type="time" :aria-label="t('import.section-end-label',{section:section.section})"></label><button type="button" @click="sections.splice(i,1)">{{t('import.remove-section')}}</button></div><button type="button" @click="sections.push({section:Math.max(0,...sections.map(s=>s.section))+1,start:'',end:''})">{{t('import.add-section')}}</button></details>
          <details v-if="table && !table.recognizedGrid" class="full"><summary>{{t('import.manual-mapping')}}</summary><div class="mapping-grid"><label v-for="field in fields" :key="field">{{t(`import.fields.${field}`)}}<select v-model="mapping[field]"><option :value="undefined">{{t('import.auto-mapping')}}</option><option v-for="(header,i) in table.headers" :key="i" :value="i">{{header || t('import.column-number',{index:i+1})}}</option></select></label></div></details>
          <footer class="full import-actions"><button :disabled="busy || (!table && !sharedCalendar && capture?.importedSchedule===undefined)">{{busy?t('common.loading'):t('import.generate-preview')}}</button></footer>
        </form>
        <section v-if="result" class="import-section preview-section">
          <h3>{{t('import.preview-title')}}</h3>
          <p v-if="result.settings">{{t('import.settings-summary',{action:actionLabels[result.settings.action],date:result.settings.anchor.week1Monday,weeks:result.settings.anchor.weekCount})}}</p>
          <p v-if="capture?.importedSchedule!==undefined">{{t('import.actual-times-hint')}}</p>
          <p>{{t('import.changes-summary',{kind:t(sharedCalendar?'import.records':'import.courses'),added:result.rows.filter(r=>r.action==='add').length,updated:result.rows.filter(r=>r.action==='update').length,unchanged:result.rows.filter(r=>r.action==='unchanged').length,deleted:result.draft?.commands.filter(c=>c.deleted).length ?? 0})}}</p>
          <p v-if="nativePreview && previewId">{{t('import.native-summary',{added:nativePreview.added,updated:nativePreview.updated,deleted:nativePreview.deleted})}}</p>
          <ul class="import-rows">
            <li v-for="r in result.rows" :key="r.row" class="import-preview-row">
              <div class="preview-row-heading"><strong>{{r.payload.title || r.payload.name || t('import.course-exception')}}</strong><span>{{actionLabels[r.action]}}</span></div>
              <template v-if="sharedCalendar">
                <p v-if="r.payload.week1Monday">{{t('import.semester-summary',{date:r.payload.week1Monday,weeks:r.payload.weekCount})}}</p>
                <p v-if="Array.isArray(r.payload.sections)">{{timesText(r.payload.sections as Semester['sections'])}}</p>
                <template v-if="r.payload.semesterId"><p>{{t('import.course-slot',{day:weekdayText(r.payload.weekday),start:r.payload.startSection,end:r.payload.endSection,weeks:Array.isArray(r.payload.weeks)?r.payload.weeks.join('、'):t('import.no-valid-weeks')})}}</p><p>{{t('import.actual-time',{time:(result.rows.find(s=>s.entityId===r.payload.semesterId)?.payload.sections as Semester['sections'] | undefined)?.filter(s=>s.section===r.payload.startSection||s.section===r.payload.endSection).map(s=>`${s.start}–${s.end}`).join('；') ?? ''})}}</p></template>
                <p v-if="r.payload.kind">{{r.payload.originalDate}} · {{t(`import.exception-${r.payload.kind==='extra'?'add':r.payload.kind}`)}} {{r.payload.date}} {{r.payload.start}}–{{r.payload.end}}</p>
              </template>
              <template v-else><p>{{weekdayText(r.payload.weekday)}}</p><p v-if="result.settings">{{t('import.actual-time',{time:`${result.settings.anchor.sections.find(s=>s.section===Number(r.payload.startSection))?.start ?? ''}–${result.settings.anchor.sections.find(s=>s.section===Number(r.payload.endSection))?.end ?? ''}`})}}</p><p>{{t('import.course-weeks',{weeks:Array.isArray(r.payload.weeks)?r.payload.weeks.join('、'):t('import.no-valid-weeks')})}}</p></template>
              <p v-if="r.payload.importDetails">{{r.payload.importDetails}}</p><p v-else-if="r.payload.teacher || r.payload.location">{{[r.payload.teacher,r.payload.location].filter(Boolean).join(' · ')}}</p>
            </li>
            <li v-for="(e,i) in visibleErrors" :key="'error'+i" class="import-notice" role="alert">{{e.context?`${e.context} · `:''}}{{t(te(`import.fields.${e.field}`)?`import.fields.${e.field}`:'import.fields.file')}}：{{e.message}}</li>
          </ul>
          <label v-for="c in result.candidates" :key="c.row">{{t('import.association-candidates',{title:result.rows.find(r=>r.row===c.row)?.payload.title || t('import.courses')})}}<select v-model="associations[c.row]"><option value="">{{t('import.choose-association')}}</option><option value="new">{{t('import.new-course')}}</option><option v-for="id in c.entityIds" :key="id" :value="id">{{t('import.associate-id',{id})}}</option></select></label>
          <p v-if="result.candidates.length">{{t('import.association-hint')}}</p>
          <footer class="confirmation-footer"><h3>{{t('import.stage-confirm')}}</h3><p class="import-notice">{{t('import.save-warning')}}</p><label class="check-label"><input v-model="confirmed" type="checkbox" :disabled="!previewId || busy"><span>{{t('import.confirmation')}}</span></label><div class="import-actions"><button type="button" @click="closeDialog">{{t('common.cancel')}}</button><button class="primary btn-primary" :disabled="!previewId || busy || !confirmed" @click="apply">{{busy?t('import.importing'):t('import.save-local')}}</button></div></footer>
        </section>
        <p v-if="error" class="import-notice" role="alert">{{t('import.error-retained',{error})}}</p>
      </div>
    </section>
  </div>
</template>
<style scoped>
.import-dialog{display:flex;flex-direction:column;gap:var(--space-lg);width:min(var(--width-import-dialog),100%);max-height:calc(100dvh - var(--space-3xl));overflow:hidden;color:var(--color-text-primary)}
.import-header,.preview-row-heading{display:flex;align-items:center;justify-content:space-between;gap:var(--space-lg)}
.import-header h2,.import-dialog h3,.import-dialog p{margin:0}
.import-dialog h3{font-size:var(--font-size-section)}
.import-content{display:grid;gap:var(--space-2xl);overflow:auto;min-height:0;padding:var(--space-xs)}
.import-section{display:grid;gap:var(--space-lg);min-width:0}
.import-dialog label{display:grid;gap:var(--space-sm);font-size:var(--font-size-body);min-width:0}
.import-dialog input,.import-dialog select{width:100%;min-width:0}
.import-dialog input[type=checkbox],.import-dialog input[type=radio]{width:auto;flex-shrink:0}
.import-dialog p,.import-dialog strong,.import-dialog span{overflow-wrap:anywhere}
.progress-caption{font-size:var(--font-size-body)}
.import-progress{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:var(--space-sm);list-style:none;padding:0;margin:var(--space-sm) 0 0;font-size:var(--font-size-note)}
.import-progress li{border-top:var(--space-xs) solid var(--color-border);padding-top:var(--space-sm)}
.import-progress .reached{border-color:var(--color-accent-primary)}
.source-options{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:var(--space-sm);border:0;padding:0;margin:0;min-width:0}
.source-options legend{margin-bottom:var(--space-md);font-weight:var(--font-weight-semibold)}
.source-options .source-card{display:flex;align-items:flex-start;gap:var(--space-sm);padding:var(--space-md);background:var(--color-background);border:var(--border-width) solid var(--color-control-border);border-radius:var(--radius-md);cursor:pointer}
.source-card.selected{background:var(--color-active);border-color:var(--color-text-secondary)}
.source-card:focus-within{outline:var(--focus-width) solid var(--color-focus);outline-offset:var(--focus-offset)}
.school-results{display:grid;gap:var(--space-sm);max-height:var(--height-import-preview);overflow:auto}
.school-result{display:flex;justify-content:space-between;align-items:center;text-align:left;gap:var(--space-md);min-height:var(--height-lg);flex-shrink:0}
.school-result[aria-pressed=true]{background:var(--color-active);border-color:var(--color-text-secondary)}
.source-details,.import-notice{display:grid;gap:var(--space-sm);padding:var(--space-md);border-radius:var(--radius-md);background:var(--color-background)}
.import-notice{background:var(--color-warning-background);border-inline-start:var(--space-xs) solid var(--color-warning-border)}
.import-dialog details{min-width:0}
.import-dialog summary{cursor:pointer;min-height:var(--height-lg);padding-block:var(--space-sm)}
.import-dialog details p{margin-block:var(--space-sm)}
.section-time-row{display:grid;grid-template-columns:minmax(0,1fr) repeat(2,minmax(0,2fr)) auto;gap:var(--space-sm);align-items:end;margin-block:var(--space-md)}
.mapping-grid{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:var(--space-md)}
.import-actions{display:flex;flex-wrap:wrap;gap:var(--space-sm);justify-content:flex-end}
.import-dialog .check-label{display:flex;flex-direction:row;align-items:center;gap:var(--space-md);min-height:var(--height-lg)}
.import-rows{list-style:none;margin:0;padding:0;display:grid;gap:var(--space-md)}
.import-preview-row{padding:var(--space-lg);border:var(--border-width) solid var(--color-border);border-radius:var(--radius-md);white-space:normal}
.import-preview-row p{margin-top:var(--space-sm);font-variant-numeric:tabular-nums}
.confirmation-footer{display:grid;gap:var(--space-md);padding-top:var(--space-lg);border-top:var(--border-width) solid var(--color-border)}
@media(max-width:640px){
  .dialog-backdrop{padding:0}
  .import-dialog{width:100%;height:100dvh;max-height:100dvh;border-radius:0;padding:var(--space-lg)}
  .source-options,.mapping-grid{grid-template-columns:minmax(0,1fr)}
  .source-options .source-card{align-items:center}
  .section-time-row{grid-template-columns:repeat(2,minmax(0,1fr))}
  .import-actions{display:grid;grid-template-columns:minmax(0,1fr)}
  .import-dialog button,.import-dialog input:not([type=radio]):not([type=checkbox]),.import-dialog select{min-height:var(--height-lg)}
}
</style>
