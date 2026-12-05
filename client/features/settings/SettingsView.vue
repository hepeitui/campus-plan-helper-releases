<script setup lang="ts">
import { useWorkspace } from '../../shared/state/workspace'
import type { EntityKind } from '../../shared/native'
import HolidaySyncActions from '../sync/HolidaySyncActions.vue'
import WorkspacePathSettings from './WorkspacePathSettings.vue'
import XxtSourceActions from '../sync/XxtSourceActions.vue'
import FileTransferActions from '../sync/FileTransferActions.vue'
import LocalReminderSettings from './LocalReminderSettings.vue'
import AppUpdateSettings from '../updates/AppUpdateSettings.vue'
const emit=defineEmits<{edit:[kind:EntityKind,row?:any]; 'display-change':[key:string,value:boolean]; 'restart-onboarding':[]; 'import-timetable':[]}>()
const props=defineProps<{display?:Record<string,boolean>}>()
const {adopt}=useWorkspace()
const options=[['calendarCourses','日历仅显示课程与日程筛选'],['calendarTasks','日历仅显示任务筛选'],['schoolImport','学校文件导入'],['holidaySync','节日与放假日同步']] as const
</script>
<template><div class="settings-layout">
<details class="settings-fold" open><summary>工作区路径</summary><div data-onboarding="settings"><WorkspacePathSettings/></div></details>
<details class="settings-fold"><summary>应用更新</summary><AppUpdateSettings/></details>
<details class="settings-fold" open><summary>数据检查</summary><slot name="data-check"/></details>
<details class="settings-fold" open><summary>导出与导入</summary><section data-onboarding="file-transfer"><h2>完整记录导入与导出</h2><p>记录包用于设备迁移，导入会覆盖当前工作区，不与旧记录合并，请先导出本机其他记录留存。文件不加密，永不包含学习通记录或账号密码。旧文件中的学习通内容也不会导入，需在本机登录后读取。以前分享的课表文件仍可通过「导入课表文件」预览并导入安全课程。</p><button @click="emit('import-timetable')">导入课表文件</button><FileTransferActions/></section></details>
<details class="settings-fold" open><summary>学习通自动同步</summary><section class="settings-section" data-onboarding="xxt"><p class="muted">默认关闭；登录后选择范围，点击「读取并加入」完成首次加入后，可另行授权定期读取作业、考试与通知，后台运行和系统提醒另行控制。</p><XxtSourceActions @imported="adopt"/></section></details>
<details v-if="props.display?.holidaySync!==false" class="settings-fold"><summary>节日与放假日同步</summary><HolidaySyncActions/></details>
<details class="settings-fold"><summary>界面显示</summary><section class="settings-section"><p class="muted">只控制可选入口，不影响已保存的数据。</p><div class="display-options"><label v-for="[key,label] in options" :key="key"><input type="checkbox" :checked="props.display?.[key]!==false" @change="emit('display-change',key,($event.target as HTMLInputElement).checked)">{{label}}</label></div></section></details>
<details class="settings-fold"><summary>本机提醒</summary><LocalReminderSettings/></details>
<details class="settings-fold" open><summary>使用帮助</summary><section class="settings-section"><button data-onboarding-replay @click="emit('restart-onboarding')">重新查看新手引导</button></section></details>
</div></template>
