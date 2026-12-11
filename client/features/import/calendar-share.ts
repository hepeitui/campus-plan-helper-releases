// 校验公开课表的格式、字段和课程关联，再构造当前工作区的导入预览。
// 通过命名空间稳定映射实体并绑定修订指纹，剥离旧学习数据且不生成删除命令。
import { v5 } from 'uuid'
import { t } from '../../i18n'
import { dateDay, expandCourse, validateCourse, validateSemester, type Semester, type CoursePattern, type CourseException } from '../../shared/domain/academic'
import type { Command, Workspace } from '../../shared/domain/contracts'
import type { FileImportPreview } from './table-model'

export const MAX_SHARE_BYTES = 4 * 1024 * 1024
export interface CalendarShare { type: 'campus-planner.calendar-share'; version: 1; workspaceId: string; createdAt: string; semesters: Semester[]; courses: CoursePattern[]; exceptions: CourseException[] }
const namespace = '7723ae45-1820-4d26-a0b4-e89e0f94ae11'
// 拒绝共享课表中未列入白名单的字段。
const keys = (value: object, allowed: string[]) => { if (Object.keys(value).some(key => !allowed.includes(key))) throw new Error(t('sharing.errors.unexpected-fields')) }
// 递归按键排序序列化，比较导入前后的内容时忽略属性顺序。
function canonical(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value) ?? 'undefined'
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`
  return `{${Object.entries(value).sort(([a],[b])=>a.localeCompare(b)).map(([key,item])=>`${JSON.stringify(key)}:${canonical(item)}`).join(',')}}`
}
// 检查共享文件的大小、结构及课表引用；若剥除旧学习通数据则通知调用方。
export function parseCalendarShare(text: string, onIgnoredLearning?: () => void): CalendarShare {
  if (new TextEncoder().encode(text).length > MAX_SHARE_BYTES) throw new Error(t('sharing.errors.too-large'))
  let value:CalendarShare
  try { value=JSON.parse(text) as CalendarShare } catch { throw new Error(t('sharing.errors.invalid-json')) }
  if (!value || typeof value !== 'object') throw new Error(t('sharing.errors.invalid-format'))
  keys(value, ['type','version','workspaceId','createdAt','semesters','courses','exceptions','xxt'])
  if ('xxt' in value) {
    delete value.xxt
    onIgnoredLearning?.()
  }
  if (value.type !== 'campus-planner.calendar-share' || value.version !== 1 || typeof value.workspaceId !== 'string' || !value.workspaceId || typeof value.createdAt !== 'string' || !Number.isFinite(Date.parse(value.createdAt))) throw new Error(t('sharing.errors.unsupported-format'))
  const ids = new Set<string>()
  for (const list of [value.semesters,value.courses,value.exceptions]) {
    if (!Array.isArray(list) || list.length > 10000) throw new Error(t('sharing.errors.invalid-list'))
    for (const item of list) { if (!item || typeof item !== 'object' || typeof item.id !== 'string' || !item.id || item.id.length > 256 || ids.has(item.id)) throw new Error(t('sharing.errors.invalid-id')); ids.add(item.id) }
  }
  for (const semester of value.semesters) { keys(semester,['id','name','timezone','week1Monday','weekCount','sections','importSourceKey']); for (const slot of semester.sections) keys(slot,['section','start','end']); validateSemester(semester) }
  for (const course of value.courses) {
    keys(course,['id','sourceId','semesterId','source','externalId','title','teacher','location','weekday','startSection','endSection','weeks','importDetails'])
    const semester=value.semesters.find(s=>s.id===course.semesterId)
    if (!semester) throw new Error(t('sharing.errors.missing-semester'))
    if (![course.teacher,course.location,course.externalId].every(s=>s===null||typeof s==='string') || (course.importDetails!==undefined&&typeof course.importDetails!=='string')) throw new Error(t('sharing.errors.invalid-course-text'))
    validateCourse(course,semester)
  }
  for (const exception of value.exceptions) {
    keys(exception,['id','courseId','originalDate','kind','date','start','end'])
    const course=value.courses.find(c=>c.id===exception.courseId)
    if (!course || !['cancel','move','extra'].includes(exception.kind)) throw new Error(t('sharing.errors.invalid-exception'))
    dateDay(exception.originalDate)
    if (exception.kind!=='cancel') { dateDay(exception.date); if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(exception.start)||!/^([01]\d|2[0-3]):[0-5]\d$/.test(exception.end)||exception.start>=exception.end) throw new Error(t('sharing.errors.invalid-exception-time')) }
    expandCourse(course,value.semesters.find(s=>s.id===course.semesterId)!,[exception])
  }
  return value
}
// 把共享课表映射为接收工作区的实体，生成绑定当前修订且不删除记录的预览。
export async function buildCalendarSharePreview(share: CalendarShare, workspace: Workspace): Promise<FileImportPreview> {
  share=parseCalendarShare(JSON.stringify(share))
  const commands: Command[]=[]
  const result:FileImportPreview={settings:null,rows:[],errors:[],candidates:[],draft:null}
  const source=`calendar-share:${v5(share.workspaceId,namespace)}`
  // 将远端实体标识按接收工作区、来源和类型稳定映射为本地标识。
  const id=(kind:string,remote:string)=>v5(JSON.stringify([workspace.workspaceId,source,kind,remote]),namespace)
  // 比对已导入实体，记录预览行，并只为新增或变更的内容创建写入命令。
  const add=(kind:Command['kind'],remote:string,payload:Record<string,unknown>)=>{
    const entityId=id(kind,remote), existing=workspace.entities.find(e=>e.id===entityId)
    const prior=existing?.versions.length===1&&!existing.versions[0]!.deleted?existing.versions[0]!.payload:null
    if(existing&&(!prior||existing.kind!==kind)) throw new Error(t('sharing.errors.source-conflict'))
    const action=prior?canonical(prior)===canonical(payload)?'unchanged':'update':'add'
    if(action!=='unchanged')commands.push({id:entityId,kind,deleted:false,payload})
    result.rows.push({row:result.rows.length+1,payload,entityId,action})
  }
  for(const s of share.semesters)add('semester',s.id,{id:id('semester',s.id),name:s.name,timezone:s.timezone,week1Monday:s.week1Monday,weekCount:s.weekCount,sections:s.sections,importSourceKey:`${source}:${id('semester',s.id)}`})
  for(const c of share.courses)add('course',c.id,{id:id('course',c.id),sourceId:`${source}:${id('course',c.id)}`,semesterId:id('semester',c.semesterId),source:'file',externalId:null,title:c.title,teacher:c.teacher,location:c.location,weekday:c.weekday,startSection:c.startSection,endSection:c.endSection,weeks:c.weeks})
  for(const e of share.exceptions)add('course_exception',e.id,{...e,id:id('course_exception',e.id),courseId:id('course',e.courseId)})
  const fingerprint=Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256',new TextEncoder().encode(JSON.stringify([share.workspaceId,commands,workspace.workspaceRevision]))))).map(b=>b.toString(16).padStart(2,'0')).join('')
  result.draft={workspaceId:workspace.workspaceId,generation:source,fingerprint,commands}
  return result
}
