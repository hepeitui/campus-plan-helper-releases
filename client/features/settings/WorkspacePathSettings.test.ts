// @vitest-environment jsdom
// 验证路径选择仅更新草稿，明确保存后才写设置并刷新工作区。
// 覆盖取消、失败、迟到初始读取与并发禁用，确认浏览器及 Android 不伪造目录能力。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, type App } from 'vue'
import WorkspacePathSettings from './WorkspacePathSettings.vue'
// 提前创建原生能力标志与路径操作替身，使各用例可以单独指定返回值。
const mocks = vi.hoisted(() => ({ native: true, load: vi.fn(), choose: vi.fn(), save: vi.fn(), reload: vi.fn(), refresh: vi.fn() }))
// 模拟 Tauri 运行环境；isTauri 返回当前用例设置的能力标志。
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => mocks.native }))
// 让组件通过测试替身读取、选择、写入路径和重载工作区。
vi.mock('../../shared/native', () => ({ loadGlobalWorkspaceRoot: mocks.load, chooseWorkspaceRoot: mocks.choose, setGlobalWorkspaceRoot: mocks.save, reloadWorkspace: mocks.reload }))
// 替换工作区状态入口；useWorkspace 提供可检查调用次数的刷新函数。
vi.mock('../../shared/state/workspace', () => ({ useWorkspace: () => ({ refresh: mocks.refresh }) }))
let app: App | undefined
// 等待路径操作的 Promise 回调和 Vue 渲染。
async function settle() { for (let i = 0; i < 12; i++) await Promise.resolve(); await nextTick() }
// 把路径设置面板挂载到页面，等待初始路径读取后返回容器。
async function mount() { const host = document.createElement('div'); document.body.append(host); app = createApp(WorkspacePathSettings); app.mount(host); await settle(); return host }
// 在面板里按显示文案查找路径操作按钮。
function button(host: HTMLElement, text: string) { return Array.from(host.querySelectorAll('button')).find(value => value.textContent?.includes(text))! }
// 模拟用户手输根目录，让输入事件驱动真实的草稿更新流程。
function edit(host: HTMLElement, value: string) { const input = host.querySelector('input')!; input.value = value; input.dispatchEvent(new Event('input', { bubbles: true })) }
// 创建可由用例手动完成的 Promise，以控制选择、读取和保存的返回时机。
function deferred<T>() { let resolve!: (value: T) => void; const promise = new Promise<T>(done => { resolve = done }); return { promise, resolve } }
// 为每个用例设置默认的 Windows 桌面环境；保存替身原样返回传入路径。
beforeEach(() => { mocks.native = true; mocks.load.mockResolvedValue('C:\\old'); mocks.choose.mockResolvedValue(null); mocks.save.mockImplementation(async path => path); mocks.reload.mockResolvedValue(undefined); mocks.refresh.mockResolvedValue(undefined); vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Windows NT 10.0') })
// 释放路径面板并重置环境和操作替身，避免前一个用例污染页面。
afterEach(() => { app?.unmount(); app = undefined; document.body.innerHTML = ''; vi.restoreAllMocks(); vi.resetAllMocks() })
it('keeps a selected directory as a draft until explicit save', async () => { mocks.choose.mockResolvedValue('D:\\chosen'); const host = await mount(); button(host, '选择路径').click(); await settle(); expect(host.querySelector('input')!.value).toBe('D:\\chosen'); expect(mocks.save).not.toHaveBeenCalled(); button(host, '保存路径').click(); await settle(); expect(mocks.save).toHaveBeenCalledWith('D:\\chosen'); expect(mocks.reload).toHaveBeenCalledOnce(); expect(mocks.refresh).toHaveBeenCalledOnce(); expect(host.textContent).toContain('重启后'); expect(host.textContent).toContain('旧路径不会删除') })
it('keeps the typed draft on cancel and exposes a disabled pending chooser', async () => { const pending = deferred<string | null>(); mocks.choose.mockReturnValue(pending.promise); const host = await mount(); edit(host, 'E:\\typed'); button(host, '选择路径').click(); await settle(); expect(button(host, '正在选择路径').disabled).toBe(true); expect(button(host, '保存路径').disabled).toBe(true); expect(host.querySelector('input')!.disabled).toBe(true); pending.resolve(null); await settle(); expect(host.querySelector('input')!.value).toBe('E:\\typed'); expect(mocks.save).not.toHaveBeenCalled(); expect(button(host, '选择路径').disabled).toBe(false) })
it('reports picker failure without discarding the draft and clears it on retry', async () => { mocks.choose.mockRejectedValueOnce(new Error('系统对话框失败')); const host = await mount(); edit(host, 'E:\\typed'); button(host, '选择路径').click(); await settle(); expect(host.querySelector('[role=alert]')?.textContent).toContain('选择路径失败'); expect(host.querySelector('input')!.value).toBe('E:\\typed'); button(host, '选择路径').click(); await settle(); expect(host.querySelector('[role=alert]')).toBeNull(); expect(mocks.save).not.toHaveBeenCalled() })
it.each(['selection', 'typing'] as const)('does not overwrite newer %s with the initial loaded path', async action => { const pending = deferred<string | null>(); mocks.load.mockReturnValue(pending.promise); mocks.choose.mockResolvedValue('D:\\new'); const host = await mount(); if (action === 'selection') { button(host, '选择路径').click(); await settle() } else edit(host, 'D:\\new'); pending.resolve('C:\\stale'); await settle(); expect(host.querySelector('input')!.value).toBe('D:\\new') })
it('trims saves, prevents duplicate saves and retains the draft after save failure', async () => { const pending = deferred<string>(); mocks.save.mockReturnValue(pending.promise); const host = await mount(); edit(host, '  D:\\new  '); button(host, '保存路径').click(); await settle(); expect(button(host, '保存中').disabled).toBe(true); expect(button(host, '选择路径').disabled).toBe(true); expect(mocks.save).toHaveBeenCalledExactlyOnceWith('D:\\new'); pending.resolve('D:\\normalized'); await settle(); expect(host.querySelector('input')!.value).toBe('D:\\normalized'); mocks.save.mockRejectedValueOnce(new Error('不可写')); edit(host, 'E:\\draft'); button(host, '保存路径').click(); await settle(); expect(host.querySelector('[role=alert]')?.textContent).toContain('保存路径失败'); expect(host.querySelector('input')!.value).toBe('E:\\draft'); expect(mocks.reload).toHaveBeenCalledOnce(); edit(host, '   '); await settle(); expect(button(host, '保存路径').disabled).toBe(true) })
it.each(['Android 14', 'browser'])('honestly disables unsupported directory picking on %s', async platform => { if (platform === 'browser') mocks.native = false; else vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(platform); const host = await mount(); expect(button(host, '选择路径').disabled).toBe(true); expect(host.textContent).toContain(platform === 'browser' ? '原生应用' : 'Android 暂不支持'); expect(mocks.choose).not.toHaveBeenCalled() })
