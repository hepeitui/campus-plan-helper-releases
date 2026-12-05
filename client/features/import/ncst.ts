// SPDX-License-Identifier: AGPL-3.0-or-later
import { parse, type DefaultTreeAdapterMap } from 'parse5'
import type { Semester } from '../../shared/domain/academic'
import type { ImportDraft } from '../../shared/native'
export interface SchoolCapture { url: string; html: string; authenticated?: boolean; responses?: Array<{ url: string; body: string }> }
export class SchoolImportError extends Error {
  constructor(public readonly code: 'SCHOOL_LOGIN_REQUIRED' | 'SCHOOL_FORMAT_UNSUPPORTED') { super(code); this.name = 'SchoolImportError' }
}
/** No authenticated NCST fixture has been verified. Unknown markup must never mean an empty timetable. */
export function parseNcst(capture: SchoolCapture, _semester: Semester): ImportDraft {
  let url: URL
  try { url = new URL(capture.url) } catch { throw new SchoolImportError('SCHOOL_FORMAT_UNSUPPORTED') }
  if (url.protocol !== 'https:' || url.hostname !== 'xjw1.ncst.edu.cn') throw new SchoolImportError('SCHOOL_FORMAT_UNSUPPORTED')
  const document = parse(capture.html)
  const pending: DefaultTreeAdapterMap['node'][] = [document]
  let login = /\/login(?:[/?#]|$)/i.test(url.pathname)
  while (pending.length) {
    const node = pending.pop()!
    if ('attrs' in node && node.attrs.some(attribute => attribute.name === 'type' && attribute.value.toLowerCase() === 'password')) login = true
    if ('childNodes' in node) pending.push(...node.childNodes)
  }
  if (login || capture.authenticated === false) throw new SchoolImportError('SCHOOL_LOGIN_REQUIRED')
  throw new SchoolImportError('SCHOOL_FORMAT_UNSUPPORTED')
}
