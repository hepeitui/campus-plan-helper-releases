// @vitest-environment jsdom
// 验证未加密记录包导出前的隐私同意，以及预览后明确覆盖当前工作区。
// 覆盖取消、脱敏错误、过期预览和工作区切换，确保无效结果不被采纳。
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, ref, type App } from 'vue'
import FileTransferActions from './FileTransferActions.vue'
import { t } from '../../i18n'
// 提前创建原生调用和工作区采纳的替身，供模块替换使用。
const mocks=vi.hoisted(()=>({invoke:vi.fn(),adopt:vi.fn(),available:true}))
// 替换原生接口模块；环境判断读取每个用例设置的可用标记。
vi.mock('@tauri-apps/api/core',()=>({invoke:mocks.invoke,isTauri:()=>mocks.available}))
const workspace=ref({workspaceId:'current',workspaceRevision:2})
// 替换工作区模块；其获取函数返回测试工作区和可观察的采纳入口。
vi.mock('../../shared/state/workspace',()=>({useWorkspace:()=>({workspace,adopt:mocks.adopt})}))
let app:App,host:HTMLElement
// 推进多轮异步响应和 Vue 更新，等待迁移界面稳定。
async function settle(){for(let i=0;i<8;i++){await Promise.resolve();await nextTick()}}
// 按完整文案找到并点击迁移按钮，然后等待界面更新。
async function button(text:string){const b=[...host.querySelectorAll('button')].find(b=>b.textContent===text)!;expect(b,text).toBeTruthy();b.click();await settle()}
// 按标签找到输入控件，模拟勾选或修改值并通知 Vue。
async function field(text:string,value:string|boolean){const label=[...host.querySelectorAll('label')].find(l=>l.textContent?.startsWith(text))!;expect(label,text).toBeTruthy();const input=label.querySelector('input,select') as HTMLInputElement;if(typeof value==='boolean')input.checked=value;else input.value=value;input.dispatchEvent(new Event('input',{bubbles:true}));input.dispatchEvent(new Event('change',{bubbles:true}));await settle()}
const preview={previewId:'p',workspaceId:'current',currentWorkspaceId:'current',workspaceRevision:2,records:3,conflicts:1,differentWorkspace:false,inputHash:'hash',includesXxt:true,hasCredentials:true}
// 在每个用例前重置替身和工作区，并挂载新的迁移界面。
beforeEach(()=>{vi.resetAllMocks();mocks.available=true;workspace.value={workspaceId:'current',workspaceRevision:2};host=document.createElement('div');document.body.append(host);app=createApp(FileTransferActions);app.mount(host)})
// 卸载迁移界面并移除挂载节点，避免影响下一用例。
afterEach(()=>{app.unmount();host.remove()})
it('requires explicit privacy consent before opening the native export dialog',async()=>{
  mocks.invoke.mockResolvedValue({written:true,localOnly:true})
  expect(host.querySelector('input[type=password]')).toBeNull()
  expect(host.textContent).toContain(t('migration.warning-privacy'))
  expect(host.textContent).toContain(t('migration.excluded-data'))
  await button(t('migration.export'))
  expect(mocks.invoke).not.toHaveBeenCalled()
  expect(document.activeElement?.textContent).toBe(t('migration.export-confirm-title'))
  await button(t('migration.confirm-export'))
  expect(mocks.invoke).not.toHaveBeenCalled()
  await field(t('migration.export-confirmation'),true)
  await button(t('migration.confirm-export'))
  expect(mocks.invoke).toHaveBeenCalledWith('export_backup')
  expect(host.textContent).toContain(t('migration.exported'))
  expect(mocks.adopt).not.toHaveBeenCalled()
})
it('cancels export consent and does not reuse it when reopened',async()=>{
  await button(t('migration.export'))
  await field(t('migration.export-confirmation'),true)
  await button(t('common.cancel'))
  expect(document.activeElement?.textContent).toBe(t('migration.export'))
  await button(t('migration.export'))
  await button(t('migration.confirm-export'))
  expect(mocks.invoke).not.toHaveBeenCalled()
  workspace.value={workspaceId:'current',workspaceRevision:3}
  await settle()
  expect(host.querySelector('.transfer-confirm')).toBeNull()
})
it('requires overwrite confirmation and explicitly excludes legacy learning information',async()=>{
  mocks.invoke.mockResolvedValueOnce(preview).mockResolvedValueOnce({workspaceId:'current',workspaceRevision:3})
  await button(t('migration.import'))
  expect(host.textContent).toContain(t('migration.confirm-override-text'))
  expect(host.textContent).toContain(t('migration.legacy-excluded'))
  expect([...host.querySelectorAll('.transfer-counts dd')].map(el=>el.textContent)).toEqual(['3','1'])
  expect(host.querySelectorAll('input[type=checkbox]')).toHaveLength(1)
  await button(t('migration.confirm-replace'))
  expect(mocks.invoke).toHaveBeenCalledTimes(1)
  await field(t('migration.confirmation'),true)
  await button(t('migration.confirm-replace'))
  expect(mocks.invoke).toHaveBeenLastCalledWith('restore_backup',{previewId:'p'})
  expect(mocks.adopt).toHaveBeenCalledWith({workspaceId:'current',workspaceRevision:3})
})
it('cancellation and malformed files never adopt or echo native details',async()=>{mocks.invoke.mockResolvedValueOnce(null);await button('打开记录包并预览');expect(host.textContent).toContain('已取消选择文件');mocks.invoke.mockRejectedValueOnce(new Error('TRANSFER_FORMAT_INVALID password=leaked'));await button('打开记录包并预览');expect(host.textContent).toContain('记录包格式无效');expect(host.textContent).not.toContain('leaked');expect(mocks.adopt).not.toHaveBeenCalled()})
// 应用的目标版本是 ES2022，不支持 Promise.withResolvers。
it('ignores a preview that completes after switching workspaces',async()=>{let finish!:(value:unknown)=>void;const pending=new Promise(resolve=>{finish=resolve});mocks.invoke.mockReturnValueOnce(pending);await button('打开记录包并预览');workspace.value={workspaceId:'new',workspaceRevision:1};await settle();finish(preview);await settle();expect(host.querySelector('.preview')).toBeNull();expect(mocks.adopt).not.toHaveBeenCalled()})
it('ignores a restore response after the active workspace changes',async()=>{let finish!:(value:unknown)=>void;const pending=new Promise(resolve=>{finish=resolve});mocks.invoke.mockResolvedValueOnce(preview).mockReturnValueOnce(pending);await button('打开记录包并预览');await field(t('migration.confirmation'),true);await button('确认覆盖当前工作区');workspace.value={workspaceId:'new',workspaceRevision:1};await settle();finish({workspaceId:'current',workspaceRevision:3});await settle();expect(mocks.adopt).not.toHaveBeenCalled()})
it('rejects stale previews without adopting a workspace',async()=>{mocks.invoke.mockResolvedValueOnce(preview).mockRejectedValueOnce(new Error('PREVIEW_STALE'));await button('打开记录包并预览');await field(t('migration.confirmation'),true);await button('确认覆盖当前工作区');expect(host.textContent).toContain('旧预览未应用');expect(mocks.adopt).not.toHaveBeenCalled()})
it('invalidates an open preview when the current revision changes',async()=>{mocks.invoke.mockResolvedValueOnce(preview);await button('打开记录包并预览');workspace.value={workspaceId:'current',workspaceRevision:3};await settle();expect(host.querySelector('.preview')).toBeNull();expect(mocks.adopt).not.toHaveBeenCalled()})
it('lists and switches other local workspaces without changing files',async()=>{mocks.invoke.mockResolvedValueOnce(['current','previous']).mockResolvedValueOnce({workspaceId:'previous',workspaceRevision:5});(host.querySelectorAll('details')[1] as HTMLDetailsElement).open=true;await button('查看本机工作区');await field('切换本机工作区','previous');await button('切换到所选工作区');expect(mocks.invoke).toHaveBeenLastCalledWith('switch_workspace',{workspaceId:'previous'});expect(mocks.adopt).toHaveBeenCalledWith({workspaceId:'previous',workspaceRevision:5})})
it.each([
  ['LEGACY_ENCRYPTED_BACKUP_UNSUPPORTED','migration.errors.legacy-encrypted'],
])('displays import failure %s without exposing native details',async(code,key)=>{mocks.invoke.mockResolvedValueOnce(preview).mockRejectedValueOnce(new Error(`${code} password=private-value`));await button('打开记录包并预览');await field(t('migration.confirmation'),true);await button('确认覆盖当前工作区');expect(host.querySelector('[role=alert]')?.textContent).toBe(t(key));expect(host.textContent).not.toContain('private-value');expect(mocks.adopt).not.toHaveBeenCalled()})
it('explains browser limitations and blocks all native file operations',async()=>{
  app.unmount()
  mocks.available=false
  app=createApp(FileTransferActions)
  app.mount(host)
  expect(host.textContent).toContain(t('migration.native-required'))
  for(const control of host.querySelectorAll('button')) expect(control.disabled).toBe(true)
  await button(t('migration.export'))
  await button(t('migration.import'))
  await button(t('migration.list-workspaces'))
  expect(mocks.invoke).not.toHaveBeenCalled()
})
