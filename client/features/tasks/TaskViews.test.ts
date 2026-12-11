// @vitest-environment jsdom
// 验证任务列表的完成恢复、删除、排序、重复实例操作和无日期任务展示。
// 检查修订提交、整组删除同意与失败保留，确保同名重复实例仍可准确辨认和操作。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { computed, createApp, h, nextTick, type App } from 'vue'
import { Settings } from 'luxon'
import TaskViews from './TaskViews.vue'
import { projectWorkspace } from '../../shared/domain/workspace'
import { adopt, useWorkspace } from '../../shared/state/workspace'
import type { Command, Workspace } from '../../shared/domain/contracts'
import { t } from '../../i18n'

// 在模块替换执行前创建可供测试控制的 IPC 替身。
const boundary = vi.hoisted(() => ({ invoke: vi.fn() }))
// 模块替身以可控函数接管 IPC。
// isTauri 固定返回 false，模拟非桌面环境。
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => false, invoke: boundary.invoke }))
let app: App, host: HTMLElement, data: Workspace
const edited = vi.fn()
const created = vi.fn()
// 等待异步工作区更新和 Vue 渲染落定，再读取页面。
async function settle() { for (let i = 0; i < 8; i++) { await Promise.resolve(); await nextTick() } }
// 按无障碍名称找到操作按钮，找不到时立即报出断言失败。
function control(label: string) { const found = host.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`); expect(found).not.toBeNull(); return found! }
// 写入并加载一条固定修订号的任务，方便验证后续提交。
function seed(payload: Record<string, unknown>) {
  data.entities = [{ id: 'task-one', kind: 'task', revision: 7, versions: [{ versionId: 'v7', clock: { synthetic: 7 }, deleted: false, payload }] }]
  adopt(structuredClone(data))
}
// 每例固定时间、初始化工作区，并挂载任务列表。
beforeEach(async () => {
  edited.mockReset()
  created.mockReset()
  vi.useFakeTimers({ toFake: ['Date'] }); vi.setSystemTime(new Date('2026-11-25T00:00:00+08:00'))
  data = { workspaceId: 'task-consumer', workspaceRevision: 7, deviceId: 'synthetic', entities: [], settings: { xxtEnabled: false } }
  boundary.invoke.mockReset()
  // 模拟保存端核对预期修订号、更新实体并返回新的工作区。
  boundary.invoke.mockImplementation(async (name: string, args: { command: Command; expectedRevision: number }) => {
    if (name !== 'commit') throw new Error('Unexpected IPC ' + name)
    const command: Command = JSON.parse(JSON.stringify(args.command))
    const entity = data.entities.find(e => e.id === command.id)!
    expect(args.expectedRevision).toBe(entity.revision)
    entity.revision++
    entity.versions = [{ versionId: 'v' + entity.revision, clock: { synthetic: entity.revision }, deleted: command.deleted, payload: command.payload }]
    data.workspaceRevision++
    return structuredClone(data)
  })
  vi.spyOn(window, 'confirm').mockReturnValue(true)
  seed({ title: '作业', status: 'done', due: '2026-11-25T12:00:00+08:00' })
  host = document.createElement('div'); document.body.append(host)
  // setup 将测试组件接入响应式工作区。
  // 计算属性从当前工作区投影任务；返回的渲染函数将投影交给列表，并记录编辑和创建事件。
  app = createApp({ setup() { const { workspace } = useWorkspace(); const tasks = computed(() => projectWorkspace(workspace.value!).tasks); return () => h(TaskViews, { tasks: tasks.value, onEdit: edited, onCreate: created }) } })
  app.mount(host); await settle()
})
// 每例结束后卸载列表、移除容器，并恢复计时器和替身。
afterEach(() => { app?.unmount(); host?.remove(); vi.useRealTimers(); vi.restoreAllMocks() })

it('deletes completed tasks directly from the list using the current entity revision', async () => {
  control(t('tasks.delete-label', { title: '作业' })).click(); await settle()
  expect(boundary.invoke).toHaveBeenCalledWith('commit', expect.objectContaining({ command: { id: 'task-one', kind: 'task', deleted: true, payload: null }, expectedRevision: 7 }))
  expect(host.textContent).not.toContain('作业')
  expect(data.entities[0].versions[0].deleted).toBe(true)
})

it('retains a failed deletion and disables repeated actions until it settles', async () => {
  let fail!: (reason: Error) => void
  // 暂缓首次提交，模拟请求尚未结束。
  // Promise 的执行函数保存拒绝入口，供测试在检查禁用状态后主动触发失败。
  boundary.invoke.mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject }))
  const remove = control(t('tasks.delete-label', { title: '作业' })); remove.click(); await settle()
  expect(remove.disabled).toBe(true)
  remove.click(); expect(boundary.invoke).toHaveBeenCalledTimes(1)
  fail(new Error('LOCAL_EDIT_CONFLICT')); await settle()
  expect(host.textContent).toContain('作业'); expect(control(t('tasks.delete-label', { title: '作业' })).disabled).toBe(false)
  expect(data.entities[0].versions[0].deleted).toBe(false)
  control(t('tasks.delete-label', { title: '作业' })).click(); await settle(); expect(host.textContent).not.toContain('作业')
})

it('requires explicit whole-series consent and never tombstones an occurrence identity', async () => {
  const key = '2026-11-25T12:00:00+08:00'
  seed({ title: '重复', status: 'todo', due: key, recurrence: { unit: 'day', interval: 1 }, occurrenceStatuses: { [key]: 'done' } }); await settle()
  vi.mocked(window.confirm).mockReturnValueOnce(false)
  control(t('tasks.delete-label', { title: '重复' })).click(); await settle()
  expect(window.confirm).toHaveBeenCalledWith('删除整组重复任务？所有次数都会删除。')
  expect(boundary.invoke).not.toHaveBeenCalled()
  control(t('tasks.delete-label', { title: '重复' })).click(); await settle()
  expect(data.entities[0].versions[0].deleted).toBe(true)
  expect(host.textContent).not.toContain('重复')
})

it('completes and restores only the selected occurrence while keeping completed history', async () => {
  const key = '2026-11-25T12:00:00+08:00'
  seed({ title: '重复', status: 'todo', due: key, recurrence: { unit: 'day', interval: 1 } }); await settle()
  host.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click(); await settle()
  expect(data.entities[0].versions[0].payload).toMatchObject({ status: 'todo', occurrenceStatuses: { [key]: 'done' } })
  const completed = host.querySelector<HTMLInputElement>('input:checked')!
  expect(completed).not.toBeNull()
  expect(completed.closest('.task-row')?.textContent).toContain('重复')
  completed.click(); await settle()
  expect(data.entities[0].revision).toBe(9)
  expect(data.entities[0].versions[0].payload).toMatchObject({ status: 'todo', occurrenceStatuses: { [key]: 'todo' } })
  expect(host.querySelector('input:checked')).toBeNull()
})

it('deletes completed unscheduled tasks', async () => {
  seed({ title: '无日期', status: 'done' }); await settle()
  control(t('tasks.delete-label', { title: '无日期' })).click(); await settle()
  expect(data.entities[0].versions[0].deleted).toBe(true)
})

// 用不同的实体标识批量写入并加载测试任务，供列表排序等场景使用。
function seedTasks(payloads: Record<string, unknown>[]) {
  data.entities = payloads.map<Workspace['entities'][number]>((payload, index) => ({ id: 'task-' + index, kind: 'task', revision: 7, versions: [{ versionId: 'v7', clock: { synthetic: 7 }, deleted: false, payload }] }))
  adopt(structuredClone(data))
}
// 按页面顺序提取任务按钮的标题文字，忽略日期和备注子元素。
const titles = () => [...host.querySelectorAll('.task-row .task-name')].map(button => [...button.childNodes].filter(node => node.nodeType === Node.TEXT_NODE).map(node => node.textContent).join('').trim())

it('orders unfinished tasks before completed tasks, retaining date ordering regardless of priority', async () => {
  seedTasks([
    { title: '无日期', status: 'todo', priority: 'high' },
    { title: '截止优先', status: 'todo', priority: 'high', start: '2026-11-20T09:00:00+08:00', due: '2026-11-27T12:00:00+08:00' },
    { title: '仅开始', status: 'in_progress', priority: 'low', start: '2026-11-26T09:00:00+08:00' },
    { title: '已完成', status: 'done', priority: 'low', due: '2026-11-24T12:00:00+08:00' },
    { title: '全天', status: 'todo', date: '2026-11-25' },
    { title: '预计截止', status: 'todo', due: '2026-11-25T12:00:00+08:00', dueEstimate: { value: '2026-11-25T12:00:00+08:00', precision: 'minute', observedAt: '2026-11-24T12:00:00+08:00', basis: 'server', remaining: '1天' } },
    { title: '开始优先日期', status: 'todo', date: '2026-11-25', start: '2026-11-28T09:00:00+08:00' },
    { title: '完成无日期', status: 'done' },
    { title: '完成仅开始', status: 'done', start: '2026-11-26T09:00:00+08:00' },
    { title: '完成全天', status: 'done', date: '2026-11-25' },
  ]); await settle()
  expect(titles()).toEqual(['全天', '预计截止', '仅开始', '截止优先', '开始优先日期', '无日期', '已完成', '完成全天', '完成仅开始', '完成无日期'])
  expect(host.querySelector('[aria-label="任务视图"]')).toBeNull()
  expect(host.querySelector('.task-row input:checked')).not.toBeNull()
  host.querySelectorAll<HTMLButtonElement>('.task-name')[3]!.click(); await settle()
  expect(edited).toHaveBeenLastCalledWith(expect.objectContaining({ entity: expect.objectContaining({ id: 'task-1' }) }), undefined)
})

it.each(['todo', 'done'])('compares offset times and Shanghai all-day dates with stable ties within the %s group', async status => {
  const previousZone = Settings.defaultZone
  Settings.defaultZone = 'America/Los_Angeles'
  try {
    seedTasks([
      { title: '相同时间甲', status, due: '2026-11-25T01:00:00+08:00' },
      { title: '较晚偏移', status, due: '2026-11-24T19:00:00-08:00' },
      { title: '全天', status, date: '2026-11-25' },
      { title: '较早偏移', status, due: '2026-11-25T01:00:00+10:00' },
      { title: '相同时间乙', status, due: '2026-11-24T17:00:00Z' },
    ]); await settle()
    expect(titles()).toEqual(['较早偏移', '全天', '相同时间甲', '相同时间乙', '较晚偏移'])
    data.entities.reverse(); adopt(structuredClone(data)); await settle()
    expect(titles()).toEqual(['较早偏移', '全天', '相同时间甲', '相同时间乙', '较晚偏移'])
  } finally { Settings.defaultZone = previousZone }
})

it('groups completed recurrence history separately and moves only the clicked occurrence', async () => {
  const key = '2026-11-24T12:00:00+08:00'
  seedTasks([
    { title: '重复', status: 'todo', due: key, recurrence: { unit: 'day', interval: 1 }, occurrenceStatuses: { [key]: 'done' } },
    { title: '中间', status: 'in_progress', due: '2026-11-25T08:00:00+08:00' },
  ]); await settle()
  expect(titles()).toEqual(['中间', '重复', '重复'])
  const checks = [...host.querySelectorAll<HTMLInputElement>('.task-row input')]
  expect(checks.map(input => input.checked)).toEqual([false, false, true])
  host.querySelectorAll<HTMLButtonElement>('.task-name')[1]!.click(); await settle()
  expect(edited).toHaveBeenLastCalledWith(expect.objectContaining({ entity: expect.objectContaining({ id: 'task-0' }) }), '2026-11-25T12:00:00.000+08:00')
  checks[1]!.click(); await settle()
  expect(titles()).toEqual(['中间', '重复', '重复', '重复'])
  expect([...host.querySelectorAll<HTMLInputElement>('.task-row input')].map(input => input.checked)).toEqual([false, false, true, true])
  const today = '2026-11-25T12:00:00.000+08:00'
  expect(data.entities[0].versions[0].payload).toMatchObject({ status: 'todo', occurrenceStatuses: { [key]: 'done', [today]: 'done' } })
  host.querySelectorAll<HTMLInputElement>('.task-row input')[3]!.click(); await settle()
  expect(titles()).toEqual(['中间', '重复', '重复'])
  expect([...host.querySelectorAll<HTMLInputElement>('.task-row input')].map(input => input.checked)).toEqual([false, false, true])
  expect(data.entities[0].versions[0].payload).toMatchObject({ status: 'todo', occurrenceStatuses: { [key]: 'done', [today]: 'todo' } })
})

it('moves a checked task behind unfinished dated and undated tasks and restores its chronological position', async () => {
  seedTasks([
    { title: '较晚', status: 'in_progress', due: '2026-11-28T12:00:00+08:00' },
    { title: '无日期', status: 'todo' },
    { title: '较早', status: 'todo', due: '2026-11-24T12:00:00+08:00' },
    { title: '完成无日期', status: 'done' },
    { title: '之前完成', status: 'done', due: '2026-11-23T12:00:00+08:00' },
  ]); await settle()
  expect(titles()).toEqual(['较早', '较晚', '无日期', '之前完成', '完成无日期'])
  host.querySelector<HTMLInputElement>('input:not(:checked)')!.click(); await settle()
  expect(titles()).toEqual(['较晚', '无日期', '之前完成', '较早', '完成无日期'])
  const completed = host.querySelector<HTMLInputElement>('input[aria-label="' + t('tasks.restore-label', { title: '较早' }) + '"]')!
  expect(completed.checked).toBe(true)
  completed.click(); await settle()
  expect(titles()).toEqual(['较早', '较晚', '无日期', '之前完成', '完成无日期'])
  expect(host.querySelector<HTMLInputElement>('input[aria-label="' + t('tasks.complete-label', { title: '较早' }) + '"]')!.checked).toBe(false)
})

it('reverses dated tasks within each completion group while keeping undated tasks last and ties stable', async () => {
  seedTasks([
    { title: '早', status: 'todo', due: '2026-11-24T12:00:00+08:00' },
    { title: '晚甲', status: 'in_progress', due: '2026-11-28T12:00:00+08:00' },
    { title: '无日期', status: 'todo' },
    { title: '晚乙', status: 'todo', due: '2026-11-28T12:00:00+08:00' },
    { title: '完成早', status: 'done', date: '2026-11-23' },
    { title: '完成晚', status: 'done', date: '2026-11-25' },
    { title: '完成无日期', status: 'done' },
  ]); await settle()
  const sort = host.querySelector<HTMLSelectElement>('.task-sort select')!
  sort.value = 'descending'; sort.dispatchEvent(new Event('change', { bubbles: true })); await settle()
  expect(titles()).toEqual(['晚甲', '晚乙', '早', '无日期', '完成晚', '完成早', '完成无日期'])
  sort.value = 'ascending'; sort.dispatchEvent(new Event('change', { bubbles: true })); await settle()
  expect(titles()).toEqual(['早', '晚甲', '晚乙', '无日期', '完成早', '完成晚', '完成无日期'])
})

it('offers a creation action from the empty list', async () => {
  seedTasks([]); await settle()
  host.querySelector<HTMLButtonElement>('.task-empty button')!.click(); await settle()
  expect(created).toHaveBeenCalledOnce()
  expect(host.querySelector('.task-row')).toBeNull()
})

it('distinguishes identical recurrence titles through each occurrence date and notes for every row action', async () => {
  seed({
    title: '重复作业',
    notes: '带上实验记录',
    status: 'todo',
    due: '2026-11-24T12:00:00+08:00',
    recurrence: { unit: 'day', interval: 1 },
    occurrenceStatuses: { '2026-11-24T12:00:00+08:00': 'done' },
  }); await settle()
  const rows = [...host.querySelectorAll<HTMLElement>('.task-row')]
  const descriptions = rows.map(row => {
    const name = row.querySelector<HTMLButtonElement>('.task-name')!
    expect(name.getAttribute('aria-label')).toBe(t('tasks.edit-label', { title: '重复作业' }))
    const ids = name.getAttribute('aria-describedby')!.split(' ')
    const elements = ids.map(id => document.getElementById(id)!)
    expect(elements.every(element => element && row.contains(element))).toBe(true)
    expect(elements.map(element => element.textContent)).toEqual([
      row.querySelector('small')!.textContent,
      '带上实验记录',
    ])
    for (const control of row.querySelectorAll('button, input, select')) {
      expect(control.getAttribute('aria-describedby')).toBe(ids.join(' '))
    }
    return elements[0]!.textContent
  })
  expect(new Set(descriptions).size).toBe(2)
  const ids = [...host.querySelectorAll('[id]')].map(element => element.id)
  expect(new Set(ids).size).toBe(ids.length)
})
