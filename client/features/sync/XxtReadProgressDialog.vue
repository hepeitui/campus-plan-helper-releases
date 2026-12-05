<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { vDialog } from '../../shared/directives/dialog'
import { useWorkspace } from '../../shared/state/workspace'
import { cancelXxtRead, closeXxtRead, hideXxtRead, xxtReadState } from './xxt-read-progress'
const state = xxtReadState
const { workspace } = useWorkspace()
watch(() => workspace.value?.workspaceId, hideXxtRead, { flush: 'sync' })
const now = ref(Date.now())
let timer: ReturnType<typeof setInterval> | undefined
watch(() => state.value?.startedAt, value => {
  if (timer) clearInterval(timer)
  now.value = Date.now()
  if (value !== undefined) timer = setInterval(() => { now.value = Date.now() }, 1000)
}, { immediate: true })
onBeforeUnmount(() => { if (timer) clearInterval(timer) })
const elapsed = computed(() => Math.max(0, Math.floor(((state.value?.settledAt ?? now.value) - (state.value?.startedAt ?? now.value)) / 1000)))
const stages = { starting: '正在开始读取', authenticating: '正在验证会话', courses: '正在读取课程列表', assignments: '正在读取作业', exams: '正在读取考试', notices: '正在读取通知', preparing: '正在整理读取结果', saving: '正在保存到工作区' }
function escape() {
  if (state.value?.settledAt !== undefined) closeXxtRead()
  else void cancelXxtRead()
}
</script>

<template>
  <Teleport to="body">
    <div v-if="state" v-dialog class="dialog-backdrop xxt-read-backdrop" @keydown.esc.stop.prevent="escape">
      <section class="dialog xxt-read-dialog" role="dialog" aria-modal="true" aria-labelledby="xxt-read-title" aria-describedby="xxt-read-status" tabindex="-1" autofocus>
        <h2 id="xxt-read-title">学习通读取</h2>
        <p v-if="state.error" id="xxt-read-status" role="alert">{{ state.errorMessage }}本次操作未报告保存成功。</p>
        <p v-else-if="state.cancelled" id="xxt-read-status" role="status">已取消读取，现有数据保持不变。</p>
        <p v-else id="xxt-read-status" role="status">{{ state.cancelling ? '正在取消，请等待读取结束…' : stages[state.progress.stage] }}</p>
        <template v-if="!state.error && !state.cancelled">
          <label v-if="state.progress.coursesTotal !== null && state.progress.coursesTotal > 0" class="course-progress">已读取课程 {{ state.progress.coursesRead }} / {{ state.progress.coursesTotal }}<progress aria-label="已读取课程" :value="state.progress.coursesRead" :max="state.progress.coursesTotal"/></label>
          <div v-else-if="state.progress.coursesTotal !== null || ['starting', 'authenticating', 'courses', 'assignments'].includes(state.progress.stage)" class="course-progress"><span>已读取课程 {{ state.progress.coursesRead }} · {{ state.progress.coursesTotal === 0 ? '没有课程' : '总数尚未确定' }}</span><progress v-if="state.progress.coursesTotal === null" aria-label="正在读取学习通"/></div>
          <progress v-else aria-label="正在读取学习通"/>
        </template>
        <dl class="read-counts">
          <div><dt>作业</dt><dd>{{ state.progress.assignmentsRead }}</dd></div>
          <div><dt>考试</dt><dd>{{ state.progress.examsRead }}</dd></div>
          <div><dt>通知</dt><dd>{{ state.progress.noticesRead }}</dd></div>
          <div><dt>通知页</dt><dd>{{ state.progress.noticePagesRead }}</dd></div>
        </dl>
        <p class="muted">已用时 {{ elapsed }} 秒</p>
        <p v-if="state.cancelError" role="alert">取消请求未被接受，读取仍在进行；请等待实际结果。</p>
        <p v-if="state.progress.stage === 'saving' && state.settledAt === undefined">正在保存，无法取消。请等待保存结果。</p>
        <footer>
          <button v-if="state.settledAt !== undefined" type="button" @click="closeXxtRead">关闭</button>
          <button v-else type="button" :disabled="state.cancelling || !state.progress.cancellable" @click="cancelXxtRead">{{ state.cancelling ? '正在取消…' : '取消读取' }}</button>
        </footer>
      </section>
    </div>
  </Teleport>
</template>

<style scoped>
.xxt-read-backdrop{z-index:2000}
.xxt-read-dialog{box-sizing:border-box;width:min(390px,calc(100vw - 32px));max-width:100%;max-height:calc(100dvh - 32px);overflow:auto;display:grid;gap:16px;padding:24px;background:var(--surface);color:var(--text)}
h2,p,dl,dd{margin:0}h2{font-size:22px}p,label{overflow-wrap:anywhere}.course-progress{display:grid;gap:8px}progress{display:block;width:100%;height:12px;accent-color:var(--accent)}.read-counts{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px}.read-counts>div{display:flex;justify-content:space-between;gap:8px}dd{font-variant-numeric:tabular-nums}.muted{color:var(--muted)}footer{display:flex;justify-content:flex-end}button{min-height:44px;min-width:100px}button:focus-visible{outline:2px solid var(--accent);outline-offset:3px}
</style>
