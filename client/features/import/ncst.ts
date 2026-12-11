// SPDX-License-Identifier: AGPL-3.0-or-later
// 校验华北理工教务捕获的 HTTPS 来源与登录状态，识别需要本人处理的页面。
// 使用惰性 HTML 解析辨认结构，未知格式明确拒绝，不从未验证页面猜出导入草稿。
import { parse, type DefaultTreeAdapterMap } from 'parse5'
import type { Semester } from '../../shared/domain/academic'
import type { ImportDraft } from '../../shared/domain/contracts'
export interface SchoolCapture { url: string; html: string; authenticated?: boolean; responses?: Array<{ url: string; body: string }> }
export class SchoolImportError extends Error {
  // 保存供调用方区分需登录与格式不受支持的错误代码。
  constructor(public readonly code: 'SCHOOL_LOGIN_REQUIRED' | 'SCHOOL_FORMAT_UNSUPPORTED') { super(code); this.name = 'SchoolImportError' }
}
/** 尚无经过验证的华北理工（NCST）登录后测试样本。遇到未知页面结构时，绝不能当作空课表。 */
// 核对华北理工教务来源并用惰性解析识别登录页，不读取密码或猜测课表。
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
