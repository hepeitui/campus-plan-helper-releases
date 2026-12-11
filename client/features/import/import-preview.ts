// SPDX-License-Identifier: AGPL-3.0-or-later
// 按列映射、学期和来源选择将表格转成可核对的课程导入草稿。
// 校验周次与真实作息，匹配稳定实体并保留本地信息，以工作区修订生成预览指纹。
import { v4, v5 } from 'uuid'
import type { Command, Entity, Workspace } from '../../shared/domain/contracts'
import { parseWeeks, validateSemester, type Semester } from '../../shared/domain/academic'
import { automaticMapping, canonical, weekday } from './table-model'
import type { ColumnMapping, FileImportPreview, ImportField, ImportOptions, ImportTable } from './table-model'
import { t } from '../../i18n'

const required: ImportField[] = ['title', 'weekday', 'startSection', 'endSection', 'weeks']
// 只返回各版本内容一致且未删除的实体数据，避免把冲突当成有效记录。
function active(entity: Entity): Record<string, unknown> | null {
  const first = entity.versions[0]
  if (!first || first.deleted || !first.payload) return null
  if (entity.versions.some(version => version.deleted !== first.deleted || canonical(version.payload) !== canonical(first.payload))) return null
  return first.payload
}
// 将规范化的数据散列为十六进制 SHA-256，用于来源标识和草稿指纹。
async function hash(value: unknown): Promise<string> {
  return Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(canonical(value))))).map(byte => byte.toString(16).padStart(2, '0')).join('')
}
// 校验表格和学期、解析真实作息并匹配课程，仅在无错误和歧义时生成导入命令。
export async function buildImportPreview(input: ImportTable, mapping: ColumnMapping, semester: Semester, workspace: Workspace, options: ImportOptions): Promise<FileImportPreview> {
  const result: FileImportPreview = { rows: [], errors: [...input.errors], candidates: [], draft: null, settings: null }
  mapping = { ...automaticMapping(input), ...mapping }
  // 记录校验失败，并为数据行附上课程名称等定位信息。
  const fail = (row: number, field: string, message: string) => result.errors.push({ row, field, message, ...(row >= 2 ? { context: input.rowMetadata?.[row - 2]?.label ?? input.rows[row - 2]?.[mapping.title ?? -1] } : {}) })
  const known = workspace.entities.filter(entity => entity.kind === 'semester').map(entity => ({ entity, payload: active(entity) }))
  const associated = known.filter(item => item.payload?.importSourceKey === options.sourceKey.trim())
  if (associated.length > 1) { fail(1, 'sourceKey', t('import.errors.multiple-source-semesters')); return result }
  const selected = associated[0] ?? known.find(item => item.entity.id === semester.id)
  if (selected && !selected.payload) { fail(1, 'settings', t('import.errors.settings-conflict')); return result }
  const confirmedSections = semester.sections
  semester = { ...selected?.payload, ...semester, id: selected?.entity.id ?? semester.id, importSourceKey: options.sourceKey.trim(), sections: ((selected?.payload?.sections as Semester['sections'] | undefined) ?? semester.sections).map(section => ({ ...section })) }
  if (!options.sourceKey.trim() || options.sourceKey.trim().length > 256) fail(1, 'sourceKey', t('import.errors.source-name'))
  if (!input.recognizedGrid && required.some(field => mapping[field] === undefined)) {
    fail(1, 'mapping', t('import.errors.unrecognized-table'))
  }
  for (const field of required) if (!Number.isInteger(mapping[field]) || mapping[field]! < 0 || mapping[field]! >= input.headers.length) fail(1, field, t('import.errors.required-column', { field: t(`import.fields.${field}`) }))
  const indexes = Object.values(mapping)
  if (new Set(indexes).size !== indexes.length) fail(1, 'mapping', t('import.errors.duplicate-columns'))
  const auth = options.authenticated
  if (auth) {
    try {
      if (!/^[a-f0-9]{64}$/i.test(auth.accountKey) || new URL(auth.issuerOrigin).protocol !== 'https:' || !auth.platform.trim()) fail(1, 'source', t('import.errors.invalid-source-identity'))
    } catch { fail(1, 'source', t('import.errors.invalid-source-identity')) }
  }
  if (result.errors.length) return result
  const courses = workspace.entities.filter(entity => entity.kind === 'course').map(entity => ({ entity, payload: active(entity) })).filter(item => item.payload)
  const bindings = workspace.entities.filter(entity => entity.kind === 'source_binding').map(active).filter(value => value !== null)
  const commands: Command[] = []
  const resolved = new Map<number, { start: string; end: string }>()
  const missing = new Set<number>(), affected = new Set<string>()
  for (const [index, cells] of input.rows.entries()) {
    const start = Number(cells[mapping.startSection ?? -1]), end = Number(cells[mapping.endSection ?? -1])
    if (!Number.isInteger(start) || !Number.isInteger(end) || start < 1 || end < start || end > 100) continue
    const explicit = input.rowMetadata?.[index]?.time
    if (explicit) {
      if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(explicit.start) || !/^([01]\d|2[0-3]):[0-5]\d$/.test(explicit.end) || explicit.start >= explicit.end) fail(index + 2, 'sections', t('import.errors.invalid-course-time'))
      else resolved.set(index, explicit)
      continue
    }
    const source = new Map(confirmedSections.map(slot => [slot.section, slot]))
    for (const slot of input.sectionTimes ?? []) source.set(slot.section, slot)
    const absent = Array.from({ length: end - start + 1 }, (_, offset) => start + offset).filter(number => !source.has(number))
    if (absent.length) { absent.forEach(number => missing.add(number)); affected.add(cells[mapping.title ?? -1] || t('import.unnamed-course')); continue }
    const slots = Array.from({ length: end - start + 1 }, (_, offset) => source.get(start + offset)!)
    if (slots.some((slot, offset) => slot.start >= slot.end || (offset > 0 && slot.start < slots[offset - 1]!.end))) { fail(index + 2, 'sections', t('import.errors.overlapping-times')); continue }
    resolved.set(index, { start: slots[0]!.start, end: slots[slots.length - 1]!.end })
  }
  if (missing.size) fail(1, 'sections', t('import.errors.missing-section-times', { sections: [...missing].sort((a, b) => a - b).join('、'), courses: [...affected].join('、') }))
  const allocated = new Map<string, number>()
  for (const time of [...resolved.values()].sort((a, b) => `${a.start}/${a.end}`.localeCompare(`${b.start}/${b.end}`))) {
    const key = `${time.start}/${time.end}`
    if (allocated.has(key)) continue
    let slot = semester.sections.find(slot => slot.start === time.start && slot.end === time.end)
    if (!slot) {
      const section = Array.from({ length: 100 }, (_, index) => index + 1).find(number => !semester.sections.some(slot => slot.section === number))
      if (section === undefined) { fail(1, 'sections', t('import.errors.too-many-times')); continue }
      slot = { section, ...time }; semester.sections.push(slot)
    }
    allocated.set(key, slot.section)
  }
  semester.sections.sort((a, b) => a.section - b.section)
  if (!result.errors.length) {
    try { validateSemester(semester) } catch { fail(1, 'settings', t('import.errors.invalid-settings')) }
  }
  const settingsAction = selected ? canonical(selected.payload) === canonical(semester) ? 'unchanged' : 'update' : 'add'
  result.settings = { action: settingsAction, anchor: semester }
  if (settingsAction !== 'unchanged') commands.push({ id: semester.id, kind: 'semester', deleted: false, payload: { ...semester } })
  const seen = new Set<string>()
  for (let index = 0; index < input.rows.length; index++) {
    const cells = input.rows[index]!, row = index + 2
    if (cells.every(cell => !cell.trim())) continue
    // 按映射读取当前行的字段，去掉首尾空白，缺列时返回空串。
    const get = (field: ImportField) => mapping[field] === undefined ? '' : (cells[mapping[field]!] ?? '').trim()
    const before = result.errors.length
    const day = weekday(get('weekday')), start = /^\d+$/.test(get('startSection')) ? Number(get('startSection')) : NaN, end = /^\d+$/.test(get('endSection')) ? Number(get('endSection')) : NaN
    if (!get('title')) fail(row, 'title', t('import.errors.name-required'))
    if (!Number.isInteger(day) || day < 1 || day > 7) fail(row, 'weekday', t('import.errors.weekday-range'))
    if (!Number.isInteger(start) || !Number.isInteger(end) || start > end || start < 1 || end > 100) fail(row, 'sections', t('import.errors.section-range'))
    let weeks: number[] = []
    try { if (!get('weeks')) throw new Error('missing'); weeks = parseWeeks(get('weeks'), semester.weekCount) } catch { fail(row, 'weeks', get('weeks') ? t('import.errors.invalid-weeks') : t('import.errors.missing-weeks', { title: get('title') })) }
    if (result.errors.length !== before || !resolved.has(index)) continue
    const externalId = get('externalId') || null
    const imported = { semesterId: semester.id, source: 'file', externalId, title: get('title'), teacher: get('teacher') || null, location: get('location') || null, weekday: day, startSection: start, endSection: end, weeks }
    const businessKey = canonical([semester.id, auth && externalId ? auth.platform : options.sourceKey, externalId ? ['external', externalId] : ['local', imported]])
    const accountKey = auth?.accountKey
    const bindingId = auth ? v5(canonical(['binding', accountKey, businessKey]), workspace.workspaceId) : `file:${await hash([options.sourceKey, businessKey])}`
    const existingBinding = auth ? bindings.find(binding => binding.id === bindingId) : undefined
    if (auth && workspace.entities.some(entity => entity.id === bindingId) && !existingBinding) { fail(row, 'identity', t('import.errors.binding-conflict')); continue }
    const choice = options.associations?.[row]
    const exactLocal = !auth ? workspace.entities.filter(entity => entity.kind === 'course' && entity.versions.some(version => version.payload?.sourceId === bindingId)) : []
    if (exactLocal.length > 1 && !choice) { result.candidates.push({ row, entityIds: exactLocal.map(entity => entity.id) }); continue }
    let entityId = typeof existingBinding?.entityId === 'string' ? existingBinding.entityId : exactLocal.length === 1 ? exactLocal[0]!.id : undefined
    if (!entityId && choice && choice !== 'new') {
      if (!courses.some(course => course.entity.id === choice && course.payload!.semesterId === semester.id)) { fail(row, 'association', t('import.errors.association-unavailable')); continue }
      entityId = choice
    }
    if (!entityId && choice !== 'new') {
      const candidates = courses.filter(course => course.payload!.semesterId === semester.id && course.payload!.title === imported.title && course.payload!.teacher === imported.teacher && course.payload!.weekday === day && course.payload!.startSection === start && course.payload!.endSection === end && (!externalId?.startsWith('shiguang:') || course.payload!.externalId === externalId))
      if (candidates.length === 1) entityId = candidates[0]!.entity.id
      else if (candidates.length > 1) { result.candidates.push({ row, entityIds: candidates.map(candidate => candidate.entity.id) }); continue }
    }
    entityId ??= auth && externalId ? v5(canonical(['course', accountKey, businessKey]), workspace.workspaceId) : v4()
    if (seen.has(bindingId) || seen.has(entityId)) { fail(row, 'identity', t('import.errors.duplicate-course')); continue }
    seen.add(bindingId); seen.add(entityId)
    const existing = workspace.entities.find(entity => entity.id === entityId)
    const prior = existing ? active(existing) : null
    if (existing && (!prior || existing.kind !== 'course')) { fail(row, 'identity', t('import.errors.target-conflict')); continue }
    const sourceId = typeof prior?.sourceId === 'string' ? prior.sourceId : bindingId
    const time = resolved.get(index)!, slot = allocated.get(`${time.start}/${time.end}`)
    if (slot === undefined) continue
    const originalStart = semester.sections.find(item => item.section === start), originalEnd = semester.sections.find(item => item.section === end)
    const unchangedTime = originalStart?.start === time.start && originalEnd?.end === time.end
    const payload = { ...prior, ...imported, startSection: unchangedTime ? start : slot, endSection: unchangedTime ? end : slot, ...(input.rowMetadata?.[index]?.details ? { importDetails: input.rowMetadata[index]!.details } : {}), id: entityId, sourceId }
    const action = prior ? canonical(prior) === canonical(payload) ? 'unchanged' : 'update' : 'add'
    result.rows.push({ row, payload, entityId, action })
    if (action !== 'unchanged') commands.push({ id: entityId, kind: 'course', deleted: false, payload })
    if (auth && !existingBinding) commands.push({ id: bindingId, kind: 'source_binding', deleted: false, payload: { id: bindingId, platform: auth.platform, issuerOrigin: auth.issuerOrigin, accountKey, entityId, businessKey, sourceId, entityKind: 'course' } })
  }
  for (const id of new Set(options.disableIds ?? [])) {
    const target = courses.find(course => course.entity.id === id)
    if (!target || target.payload!.semesterId !== semester.id || seen.has(id)) fail(1, 'disable', t('import.errors.invalid-disable-target'))
    else commands.push({ id, kind: 'course', deleted: true, payload: null })
  }
  if (!result.errors.length && !result.candidates.length) result.draft = { workspaceId: workspace.workspaceId, generation: options.sourceKey, fingerprint: await hash({ input, mapping, semester, options }), commands }
  return result
}
