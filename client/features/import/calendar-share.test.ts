// 验证公开课表导入保留真实作息和例外，重导幂等且不碰私人任务。
// 检查命名空间、修订指纹、字段白名单及旧学习数据和凭据的隔离。
import { describe, expect, it, vi } from 'vitest'
import { buildCalendarSharePreview, parseCalendarShare } from './calendar-share'
import { projectWorkspace } from '../../shared/domain/workspace'
import type { Workspace } from '../../shared/domain/contracts'
// 生成带固定格式元数据的公开课表 JSON，供解析测试使用。
const serializeCalendarShare=(value:typeof input)=>JSON.stringify({...value,type:'campus-planner.calendar-share',version:1,createdAt:'2026-11-28T00:00:00Z'})
const input={workspaceId:'sender',semesters:[{id:'s',name:'秋季',timezone:'Asia/Shanghai' as const,week1Monday:'2026-09-07',weekCount:20,sections:[{section:1,start:'08:35',end:'09:20'}]}],courses:[{id:'c',sourceId:'private-account-key',semesterId:'s',source:'file' as const,externalId:'private-external',title:'数学',teacher:null,location:'一教',weekday:1 as const,startSection:1,endSection:1,weeks:[1,2]}],exceptions:[{id:'e',courseId:'c',originalDate:'2026-09-07',kind:'move' as const,date:'2026-09-08',start:'10:15',end:'11:00'}]}
// 创建尚无实体且关闭同步功能的接收工作区。
const empty=():Workspace=>({workspaceId:'receiver',workspaceRevision:3,deviceId:'device',settings:{xxtEnabled:false},entities:[]})
describe('public timetable files',()=>{
 it('roundtrips real times and exceptions through the workspace projection',async()=>{
  const text=serializeCalendarShare(input)
  const share=parseCalendarShare(text),workspace=empty()
  const preview=await buildCalendarSharePreview(share,workspace)
  expect(preview.draft?.commands.map(c=>c.kind)).toEqual(['semester','course','course_exception'])
  workspace.entities=preview.draft!.commands.map(c=>({id:c.id,kind:c.kind,revision:1,versions:[{versionId:'v',clock:{device:1},deleted:false,payload:Object.fromEntries(Object.entries(c.payload!).reverse())}]}))
  const projected=projectWorkspace(workspace)
  expect(projected.semesters[0]?.week1Monday).toBe('2026-09-07')
  expect(projected.occurrences.find(o=>o.date==='2026-09-08')?.start).toBe('2026-09-08T10:15:00+08:00')
  expect((await buildCalendarSharePreview(share,workspace)).draft?.commands).toEqual([])
  share.courses[0]!.title='高等数学'
  const updated=await buildCalendarSharePreview(share,workspace)
  expect(updated.draft?.commands).toHaveLength(1)
  expect(updated.draft?.commands[0]?.id).toBe(projected.courses[0]?.id)
  expect(updated.draft?.commands[0]?.deleted).toBe(false)
 })
 it('namespaces incoming entity IDs and binds fingerprints to workspace revisions',async()=>{
  const share=parseCalendarShare(serializeCalendarShare(input)),workspace=empty()
  workspace.entities=[{id:'c',kind:'task',revision:1,versions:[{versionId:'v',clock:{d:1},deleted:false,payload:{id:'c',title:'私人任务'}}]}]
  const first=await buildCalendarSharePreview(share,workspace)
  expect(first.draft!.commands.every(c=>c.id!=='c')).toBe(true)
  const next=await buildCalendarSharePreview(share,{...workspace,workspaceRevision:4})
  expect(next.draft!.fingerprint).not.toBe(first.draft!.fingerprint)
  expect(first.draft!.commands.some(c=>c.deleted)).toBe(false)
 })
 it('rejects missing anchors, unknown private fields, impossible weeks and missing real sections',()=>{
  const share=parseCalendarShare(serializeCalendarShare(input))
  expect(()=>parseCalendarShare(JSON.stringify({...share,tasks:[]}))).toThrow()
  expect(()=>parseCalendarShare(JSON.stringify({...share,semesters:[]}))).toThrow()
  share.courses[0]!.weeks=[21];expect(()=>parseCalendarShare(JSON.stringify(share))).toThrow()
  share.courses[0]!.weeks=[1];share.courses[0]!.endSection=2;expect(()=>parseCalendarShare(JSON.stringify(share))).toThrow()
 })
 it.each([null,{},[],{credentials:{username:'private-student',password:'private-password'},records:{format:3,workspaceId:'sender',entities:[{id:'private-task',kind:'task',versions:[]}]}}])('strips legacy learning data before projection and fingerprinting %#',async xxt=>{
  const plain=parseCalendarShare(serializeCalendarShare(input))
  const ignored=vi.fn()
  const share=parseCalendarShare(JSON.stringify({...plain,xxt}),ignored)
  expect(ignored).toHaveBeenCalledOnce()
  expect(share).toEqual(plain)
  expect('xxt' in share).toBe(false)
  const preview=await buildCalendarSharePreview(share,empty())
  expect(preview).toEqual(await buildCalendarSharePreview(plain,empty()))
  expect(preview.draft!.commands.map(c=>c.kind)).toEqual(['semester','course','course_exception'])
  expect(JSON.stringify(preview)).not.toContain('private-password')
  expect(JSON.stringify(preview)).not.toContain('private-student')
  expect(JSON.stringify(preview)).not.toContain('private-task')
 })
 it('does not echo plaintext credentials when rejecting unsafe legacy input',()=>{
  const payload=JSON.stringify({...input,type:'campus-planner.calendar-share',version:1,createdAt:'2026-11-28T00:00:00Z',password:'private-password',xxt:{credentials:{username:'private-student',password:'private-password'}}})
  expect(()=>parseCalendarShare(payload)).toThrow('公开课表含不允许的字段')
 })
})
