import { expect, it } from 'vitest'
import { ADAPTER_SCHOOLS, ADAPTER_REVISION, adapterSourceKey, findAdapterSchools } from './adapter-catalog'
it('identifies an immutable bundled revision and excludes non-school tools',()=>{
  expect(ADAPTER_REVISION).toMatch(/^[a-f0-9]{40}$/)
  expect(ADAPTER_SCHOOLS.some(s=>s.id==='GLOBAL_TOOLS')).toBe(false)
})
it('searches current school names and IDs without depending on upstream inventory counts',()=>{
  const school=ADAPTER_SCHOOLS[0]!
  expect(findAdapterSchools(` ${school.id.toLowerCase()} `)).toContainEqual(school)
  expect(findAdapterSchools(school.name)).toContainEqual(school)
  expect(findAdapterSchools('__campus_missing_school_fixture__')).toEqual([])
})
it('keeps adapter source identities distinct across schools and adapters',()=>{
  expect(adapterSourceKey('school','one')).not.toBe(adapterSourceKey('school','two'))
  expect(adapterSourceKey('school','one')).not.toBe(adapterSourceKey('other','one'))
})
