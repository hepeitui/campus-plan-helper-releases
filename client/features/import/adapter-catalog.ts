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
