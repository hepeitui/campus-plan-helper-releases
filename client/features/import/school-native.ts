// 定义教务会话与捕获契约，封装隔离教务窗口和适配器交互的原生命令。
// 自动协议不传显式协议值；这里只传递候选，不承担工作区预览或保存。
import { invoke } from '@tauri-apps/api/core'

export interface SchoolImportSession {
  status: 'opened' | 'login_required'
  origin: string
}
export interface SchoolCapture {
  status: 'manual_mapping_required'
  origin: string
  tables: string[][][]
  protocol?: 'urp' | 'zhengfang' | 'qiangzhi' | 'kingosoft'
  protocolData?: unknown
  adapterId?: string
  importedSchedule?: unknown
}
// 将用户答复交回原生适配器，并按请求标识关联到原提示。
export const resolveSchoolAdapterInteraction = (requestId: string, value: string | number | boolean | null) => invoke<void>('resolve_school_adapter_interaction', { requestId, value })
// 发起隔离的教务导入会话；自动模式让原生端自行识别协议。
export const openSchoolImport = (schoolKey = 'ncst', entryUrl?: string, protocol?: 'auto' | 'urp' | 'zhengfang' | 'qiangzhi' | 'kingosoft', adapterId?: string) => invoke<SchoolImportSession>('open_school_import', { schoolKey, entryUrl, protocol: protocol === 'auto' ? undefined : protocol, adapterId })
// 请求原生教务窗口导航到可读取的课表页面。
export const navigateSchoolImport = () => invoke<void>('navigate_school_import')
// 请求原生端读取当前教务页，返回课表候选而不保存。
export const captureSchool = () => invoke<SchoolCapture>('capture_school')
// 请求原生端结束当前教务导入会话。
export const closeSchoolImport = () => invoke<void>('close_school_import')
