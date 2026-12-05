// @vitest-environment jsdom
import { afterEach, expect, it, vi } from 'vitest'
import { createApp, nextTick, type App } from 'vue'
import SchoolImportControls from './SchoolImportControls.vue'
const mocks=vi.hoisted(()=>({listen:vi.fn(),resolve:vi.fn(),read:vi.fn(),emit:vi.fn()}))
vi.mock('@tauri-apps/api/event',()=>({listen:mocks.listen,emit:mocks.emit}))
vi.mock('@tauri-apps/api/window',()=>({getCurrentWindow:()=>({close:vi.fn()})}))
vi.mock('../../shared/native',()=>({closeSchoolImport:vi.fn(),resolveSchoolAdapterInteraction:mocks.resolve}))
vi.mock('./school-capture',()=>({readSchoolCapture:mocks.read}))
let app:App|undefined
afterEach(()=>{app?.unmount();document.body.innerHTML='';vi.resetAllMocks()})
it.each(['alert','prompt','selection'])('renders trusted %s interaction and resolves the original request',async kind=>{let deliver!:(event:{payload:unknown})=>void;mocks.listen.mockImplementation(async(_name,callback)=>{deliver=callback;return()=>{}});const host=document.createElement('div');document.body.append(host);app=createApp(SchoolImportControls);app.mount(host);await nextTick();deliver({payload:{requestId:'request',kind,title:'<script>remote</script>',content:'<button>not a control</button>',defaultText:'answer',items:['one','two'],defaultSelectedIndex:1}});await nextTick();expect(host.querySelector('script')).toBeNull();const form=host.querySelector('form')!;form.dispatchEvent(new Event('submit',{bubbles:true,cancelable:true}));await nextTick();expect(mocks.resolve).toHaveBeenCalledWith('request',kind==='alert'?true:kind==='prompt'?'answer':1)})
it('shares current-page capture and preserves the cross-window event',async()=>{mocks.listen.mockResolvedValue(()=>{});const payload={schoolId:'school',adapterId:'adapter',importedSchedule:{courses:[]}};mocks.read.mockResolvedValue(payload);const host=document.createElement('div');document.body.append(host);app=createApp(SchoolImportControls);app.mount(host);(host.querySelector('button') as HTMLButtonElement).click();for(let i=0;i<6;i++)await Promise.resolve();expect(mocks.read).toHaveBeenCalledOnce();expect(mocks.emit).toHaveBeenCalledWith('school-capture-ready',payload)})
