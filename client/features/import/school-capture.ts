import { captureSchool, navigateSchoolImport } from '../../shared/native'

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
