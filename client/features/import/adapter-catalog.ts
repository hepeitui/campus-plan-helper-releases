// 将打包适配目录暴露为学校与脚本选项，并提供名称和标识搜索。
// 来源键同时包含学校及适配器身份，目录存在不代表已验证学校支持。
import catalog from '../../../src-tauri/school-adapters/catalog.json'

export interface SchoolAdapter { id: string; name: string; category: string; script: string; entryUrl: string; maintainer: string; description: string }
export interface AdapterSchool { id: string; name: string; initial: string; adapters: SchoolAdapter[] }
export const ADAPTER_SCHOOLS: AdapterSchool[] = catalog.schools
export const ADAPTER_REVISION = catalog.revision
export function findAdapterSchools(query: string): AdapterSchool[] {
  const needle = query.trim().toLocaleLowerCase()
  return ADAPTER_SCHOOLS.filter(school => !needle || `${school.name} ${school.id} ${school.initial}`.toLocaleLowerCase().includes(needle))
}
export function adapterSourceKey(schoolId: string, adapterId?: string): string {
  return `school:${schoolId}:adapter:${adapterId ?? 'visible-table'}`
}
