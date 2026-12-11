// @vitest-environment jsdom
// 执行内存桥接宿主及实际适配器，验证受限保存接口和交互等待流程。
// 检查字段白名单、旧回复拒绝及重新打开时取消旧轮次，候选不直接写入工作区。
import { afterEach, describe, expect, it } from 'vitest'
import { readFileSync } from 'node:fs'
const host = readFileSync('src-tauri/src/school_adapter_host.js', 'utf8')
// 轮询读取本轮状态或待处理交互，按请求标识回复，或取消本轮捕获。
interface Controller { poll(): { done: boolean; error?: string; payload?: { courses: unknown[]; timeSlots: unknown[]; config: unknown; comboSchedule?: unknown }; interaction?: { requestId: string; kind: string; content?: string } }; resolve(id: string, value: unknown): boolean; cancel(): void }
// 在测试窗口运行指定适配器脚本，并返回该轮次的内存控制器。
const start = (source: string, id = 'round') => new Function('window', `return (${host})(${JSON.stringify(source)}, ${JSON.stringify(id)})`)(window) as Controller
// 逐次等待 Promise 回调，使保存和交互完成后再检查控制器状态。
const flush = async () => { for (let i = 0; i < 20; i++) await Promise.resolve() }
// 清除上一轮适配器测试使用的页面内容。
afterEach(() => { document.body.replaceChildren() })
describe('pinned adapter memory-only bridge', () => {
  it('executes the actual URP adapter DOM parser and waits for all saves', async () => {
    document.body.innerHTML = '<table><tr><th id="0_1">第一节(08:00-08:45)</th><td id="2_1"><div class="class_div"><p>数据库</p><p>王老师</p><p>1-3周</p><p>1-2节</p><p>A101</p></div></td></tr></table>'
    const controller = start(readFileSync('src-tauri/school-adapters/resources/urp_jiaowu/urp_01.js', 'utf8'))
    const interaction = controller.poll().interaction!
    expect(interaction.kind).toBe('alert')
    controller.resolve(interaction.requestId, true)
    await flush()
    expect(controller.poll()).toMatchObject({ done: true, payload: { courses: [{ name: '数据库', teacher: '王老师', position: 'A101', day: 2, startSection: 1, endSection: 2, weeks: [1, 2, 3] }], timeSlots: [{ number: 1, startTime: '08:00', endTime: '08:45' }], config: {} } })
  })
  it('all four save APIs resolve true but only stage whitelisted data', async () => {
    const controller = start(`(async()=>{const b=window.AndroidBridgePromise; for(const [name,data] of [['saveImportedCourses',[{name:'课程',password:'secret'}]],['savePresetTimeSlots',[{number:1,startTime:'08:00',endTime:'08:45',token:'secret'}]],['saveCourseConfig',{semesterTotalWeeks:18,cookie:'secret'}],['saveComboSchedule',{name:'组合',courses:[],password:'secret'}]]) { if(await b[name](JSON.stringify(data))!==true) throw Error('not true'); } window.AndroidBridge.notifyTaskCompletion()})()`)
    await flush()
    expect(controller.poll().payload).toEqual({ courses: [{ name: '课程' }], timeSlots: [{ number: 1, startTime: '08:00', endTime: '08:45' }], config: { semesterTotalWeeks: 18 }, comboSchedule: { name: '组合', courses: [] } })
  })
  it('supports named false-success validators and rejects stale replies', async () => {
    const controller = start(`function validate(v){return v==='ok'?false:'请重填'};(async()=>{await window.shiguangBridgePromise.showPrompt('标题','提示','', 'validate'); window.shiguangBridge.notifyTaskCompletion()})().catch(()=>{})`)
    const request = controller.poll().interaction!
    expect(controller.resolve('old', 'ok')).toBe(false)
    controller.resolve(request.requestId, 'bad')
    expect(controller.poll().interaction?.content).toBe('请重填')
    controller.resolve(request.requestId, 'ok')
    await flush()
    expect(controller.poll().done).toBe(true)
  })
  it('reopening cancels the old pending round and erases candidates', async () => {
    const old = start(`window.shiguangBridgePromise.showAlert('标题','正文','确定').catch(()=>{})`, 'old')
    const id = old.poll().interaction!.requestId
    start('', 'new')
    expect(old.resolve(id, true)).toBe(false)
    expect(old.poll()).toMatchObject({ done: true, error: 'SCHOOL_CAPTURE_CANCELLED' })
  })
})
