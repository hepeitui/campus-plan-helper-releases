<script setup lang="ts">
// 依据共享读取状态展示学习通阶段、计数、耗时和结果提示。
// 取消须等待原生结算，保存中禁止关闭；切换工作区隐藏旧状态并清理计时器。
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { vDialog } from '../../shared/directives/dialog'
import { useWorkspace } from '../../shared/state/workspace'
import { cancelXxtRead, closeXxtRead, hideXxtRead, xxtReadState } from './xxt-read-progress'
import { useI18n } from '../../i18n'
const { t } = useI18n()
const state = xxtReadState
const { workspace } = useWorkspace()
// 切换工作区时立即隐藏旧读取的弹窗。
watch(() => workspace.value?.workspaceId, hideXxtRead, { flush: 'sync' })
const now = ref(Date.now())
let timer: ReturnType<typeof setInterval> | undefined
// 读取开始或弹窗隐藏时重置计时器，只在存在读取状态时每秒更新时间。
watch(() => state.value?.startedAt, value => {
  if (timer) clearInterval(timer)
  now.value = Date.now()
  if (value !== undefined) timer = setInterval(() => { now.value = Date.now() }, 1000)
}, { immediate: true })
// 组件卸载前停掉计时器，不再更新耗时。
onBeforeUnmount(() => { if (timer) clearInterval(timer) })
// 按整秒显示读取耗时，结算后以完成时间为止。
const elapsed = computed(() => Math.max(0, Math.floor(((state.value?.settledAt ?? now.value) - (state.value?.startedAt ?? now.value)) / 1000)))
// Escape 在结算后关闭弹窗，在读取期间尝试请求取消。
function escape() {
  if (state.value?.settledAt !== undefined) closeXxtRead()
  else void cancelXxtRead()
}
</script>

<template>
  <Teleport to="body">
    <div v-if="state" v-dialog class="dialog-backdrop xxt-read-backdrop" @keydown.esc.stop.prevent="escape">
      <section class="dialog xxt-read-dialog" role="dialog" aria-modal="true" aria-labelledby="xxt-read-title" aria-describedby="xxt-read-status" tabindex="-1" autofocus>
        <h2 id="xxt-read-title">{{ t('xxt.progress.title') }}</h2>
        <p v-if="state.error" id="xxt-read-status" class="feedback error" role="alert">{{ t('xxt.progress.error', { error: state.errorMessage }) }}</p>
        <p v-else-if="state.cancelled" id="xxt-read-status" class="feedback" role="status">{{ t('xxt.progress.cancelled') }}</p>
        <p v-else id="xxt-read-status" role="status">{{ t(state.cancelling ? 'xxt.progress.cancelling' : `xxt.progress.${state.progress.stage}`) }}</p>
        <template v-if="!state.error && !state.cancelled">
          <label v-if="state.progress.coursesTotal !== null && state.progress.coursesTotal > 0" class="course-progress">{{ t('xxt.progress.course-count', { read: state.progress.coursesRead, total: state.progress.coursesTotal }) }}<progress :aria-label="t('xxt.progress.courses-label')" :value="state.progress.coursesRead" :max="state.progress.coursesTotal"/></label>
          <div v-else-if="state.progress.coursesTotal !== null || ['starting', 'authenticating', 'courses', 'assignments'].includes(state.progress.stage)" class="course-progress"><span>{{ t('xxt.progress.course-count-unknown', { read: state.progress.coursesRead, status: t(state.progress.coursesTotal === 0 ? 'xxt.progress.no-courses' : 'xxt.progress.unknown-total') }) }}</span><progress v-if="state.progress.coursesTotal === null" :aria-label="t('xxt.progress.reading-label')"/></div>
          <progress v-else :aria-label="t('xxt.progress.reading-label')"/>
        </template>
        <dl class="read-counts">
          <div><dt>{{ t('xxt.progress.assignments-count') }}</dt><dd>{{ state.progress.assignmentsRead }}</dd></div>
          <div><dt>{{ t('xxt.progress.exams-count') }}</dt><dd>{{ state.progress.examsRead }}</dd></div>
          <div><dt>{{ t('xxt.progress.notices-count') }}</dt><dd>{{ state.progress.noticesRead }}</dd></div>
          <div><dt>{{ t('xxt.progress.notice-pages') }}</dt><dd>{{ state.progress.noticePagesRead }}</dd></div>
        </dl>
        <p class="elapsed">{{ t('xxt.progress.elapsed', { seconds: elapsed }) }}</p>
        <p v-if="state.cancelError" class="feedback error" role="alert">{{ t('xxt.progress.cancel-rejected') }}</p>
        <p v-if="state.progress.stage === 'saving' && state.settledAt === undefined" class="feedback">{{ t('xxt.progress.saving-hint') }}</p>
        <footer>
          <button v-if="state.settledAt !== undefined" type="button" @click="closeXxtRead">{{ t('common.close') }}</button>
          <button v-else type="button" :disabled="state.cancelling || !state.progress.cancellable" @click="cancelXxtRead">{{ t(state.cancelling ? 'xxt.progress.cancel-pending' : 'xxt.progress.cancel') }}</button>
        </footer>
      </section>
    </div>
  </Teleport>
</template>

<style scoped>
.xxt-read-backdrop{z-index:calc(var(--z-dialog) + var(--z-dialog))}
.xxt-read-dialog{box-sizing:border-box;width:min(var(--width-dialog),calc(100vw - var(--space-3xl)));max-width:100%;max-height:calc(100dvh - var(--space-3xl));overflow:auto;display:grid;gap:var(--space-lg);padding:var(--space-2xl);background:var(--color-surface);color:var(--color-text-primary);border-radius:var(--radius-lg)}
h2,p,dl,dd{margin:0}h2{font-size:var(--font-size-dialog)}p,label{overflow-wrap:anywhere}.course-progress{display:grid;gap:var(--space-sm)}progress{display:block;width:100%;height:var(--space-md);accent-color:var(--color-accent-primary)}.read-counts{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:var(--space-md);padding:var(--space-lg);background:var(--color-background);border-radius:var(--radius-md)}.read-counts>div{display:flex;justify-content:space-between;gap:var(--space-sm)}dd,.elapsed{font-variant-numeric:tabular-nums}.elapsed{color:var(--color-text-secondary)}footer{display:flex;justify-content:flex-end}button{min-height:var(--height-md)}button:focus-visible{outline:var(--focus-width) solid var(--color-focus);outline-offset:var(--focus-offset)}.feedback{padding:var(--space-md);border-radius:var(--radius-md);background:var(--color-active)}.feedback.error{background:var(--color-danger-background);border-inline-start:var(--focus-width) solid var(--color-danger)}
@media(max-width:640px){.xxt-read-dialog{padding:var(--space-lg);gap:var(--space-lg)}button{width:100%;min-height:var(--height-lg)}}
</style>
