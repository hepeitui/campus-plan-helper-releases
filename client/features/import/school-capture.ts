// 统一主窗口与浮窗的课表读取入口，仅在找不到课表时导航后重读。
// 同时清理学校选项的括号附注；登录、超时等错误保留原失败语义。
import { captureSchool, navigateSchoolImport } from './school-native'

// 两个入口都会先读取登录后的页面，再决定是否跳转。
// 原生跳转命令要等课表加载完成、可以读取后才会返回。
export async function readSchoolCapture() {
  try {
    return await captureSchool()
  } catch (cause) {
    // 适配器失败时使用 SCHOOL_ADAPTER_* / SCHOOL_CAPTURE_* 错误码，
    // 不得因此跳转到旧版课表，也不得改用其他适配器。
    if (String(cause) !== 'SCHOOL_TABLE_NOT_FOUND') throw cause
  }
  await navigateSchoolImport()
  return captureSchool()
}

// 去掉校名中成对的中英文括号附注，包括嵌套附注。
export function schoolOptionLabel(label: string) {
  let display = label
  while (/[（(]/.test(display)) {
    const stripped = display.replace(/（[^（）]*）|\([^()]*\)/g, '')
    if (stripped === display) break
    display = stripped
  }
  return display.trim()
}
