// 统一主窗口与浮窗的课表读取入口，仅在找不到课表时导航后重读。
// 同时清理学校选项的括号附注；登录、超时等错误保留原失败语义。
import { captureSchool, navigateSchoolImport } from './school-native'

// Both entry points read the authenticated page before considering navigation.
// The native navigation command resolves only after a loaded table is ready.
export async function readSchoolCapture() {
  try {
    return await captureSchool()
  } catch (cause) {
    // Adapter failures have SCHOOL_ADAPTER_* / SCHOOL_CAPTURE_* codes and must
    // never trigger legacy timetable navigation or a different adapter.
    if (String(cause) !== 'SCHOOL_TABLE_NOT_FOUND') throw cause
  }
  await navigateSchoolImport()
  return captureSchool()
}

export function schoolOptionLabel(label: string) {
  let display = label
  while (/[（(]/.test(display)) {
    const stripped = display.replace(/（[^（）]*）|\([^()]*\)/g, '')
    if (stripped === display) break
    display = stripped
  }
  return display.trim()
}
