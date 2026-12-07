// 验证官方高校名录与登录目录按学校准确关联，保留既有协议及来源身份。
// 检查 HTTPS 入口、HTTP 人工覆盖和未覆盖学校，避免把目录命中当成解析已验证。
import { describe, expect, it } from 'vitest'
import { OFFICIAL_UNIVERSITIES } from './official-universities'
import schoolLoginCatalog from './school-login-catalog.json'
import { SCHOOL_PROFILES } from './school-profiles'

describe('official university catalog', () => {
  it('matches the Ministry of Education 2026-06-17 roster', () => {
    expect(OFFICIAL_UNIVERSITIES).toHaveLength(3196)
    expect(OFFICIAL_UNIVERSITIES.filter(school => school.category === 'ordinary')).toHaveLength(2952)
    expect(OFFICIAL_UNIVERSITIES.filter(school => school.category === 'adult')).toHaveLength(244)
    expect(new Set(OFFICIAL_UNIVERSITIES.map(school => school.code)).size).toBe(3196)
    expect(new Set(OFFICIAL_UNIVERSITIES.map(school => school.name)).size).toBe(3196)
  })

  it('exposes every official institution without claiming unverified support', () => {
    const officialProfiles = SCHOOL_PROFILES.filter(profile => profile.officialCode)
    expect(officialProfiles).toHaveLength(3196)
    expect(new Set(officialProfiles.map(profile => profile.officialCode)).size).toBe(3196)
    expect(officialProfiles.filter(profile => profile.protocol === 'unknown')).toHaveLength(3179)
    expect(officialProfiles.every(profile => profile.supported)).toBe(true)
    expect(officialProfiles.filter(profile => !profile.entryUrl).every(profile => profile.requiresUrl)).toBe(true)
    expect(officialProfiles.filter(profile => profile.entryStatus === 'listed-https')).toHaveLength(752)
    expect(officialProfiles.filter(profile => profile.entryStatus === 'requires-https')).toHaveLength(611)
    expect(officialProfiles.filter(profile => profile.entryStatus === 'missing')).toHaveLength(1833)
  })

  it('preserves the existing explicit protocol mappings and source identities', () => {
    expect(SCHOOL_PROFILES.find(profile => profile.key === 'ncst')?.protocol).toBe('ncst')
    expect(SCHOOL_PROFILES.find(profile => profile.key === 'pku')?.protocol).toBe('urp')
    expect(SCHOOL_PROFILES.find(profile => profile.key === 'zju')?.protocol).toBe('zhengfang')
    expect(SCHOOL_PROFILES.find(profile => profile.key === 'sjtu')?.protocol).toBe('kingosoft')
    expect(SCHOOL_PROFILES[0]).toMatchObject({ key: 'ncst', origin: 'https://xjw1.ncst.edu.cn', entryUrl: 'https://xjw1.ncst.edu.cn' })
    expect(SCHOOL_PROFILES.find(profile => profile.key === 'pku')).toMatchObject({ origin: 'https://elective.pku.edu.cn', entryUrl: 'https://elective.pku.edu.cn/' })
  })

  it('prefills authentic non-NCST HTTPS directory entries without claiming parser verification', () => {
    for (const [label, entryUrl] of [
      ['安徽建筑大学', 'https://jwnew.ahjzu.edu.cn/xtgl/login_slogin.html'],
      ['安徽广播影视职业技术学院', 'https://jw.amtc.edu.cn/jsxsd/'],
      ['安徽财贸职业学院', 'https://jw.afc.edu.cn/jwglxt/xtgl/login_slogin.html'],
    ]) {
      expect(SCHOOL_PROFILES.find(profile => profile.label === label)).toMatchObject({
        entryUrl, supported: true, requiresUrl: false, protocol: 'unknown', entryStatus: 'listed-https',
        entrySource: 'https://raw.githubusercontent.com/baoozak/timetable/main/utils/schools.json',
      })
    }
  })

  it('requires a user HTTPS override for HTTP entries instead of upgrading the scheme', () => {
    expect(SCHOOL_PROFILES.find(profile => profile.key === 'whu')).toMatchObject({
      entryUrl: 'http://jwgl.whu.edu.cn/', supported: true, requiresUrl: true, entryStatus: 'requires-https',
    })
  })

  it('lets uncovered schools enter their own URL without matching similar names', () => {
    expect(SCHOOL_PROFILES.find(profile => profile.label === '中国人民大学')).toMatchObject({
      entryUrl: '', supported: true, requiresUrl: true, protocol: 'unknown', entryStatus: 'missing',
    })
    expect(SCHOOL_PROFILES.find(profile => profile.label === '湖北警官学院')).toMatchObject({
      entryUrl: '', origin: '', supported: true, requiresUrl: true,
    })
  })

  it('bundles the exact-name directory and exposes all four generic families', () => {
    expect(schoolLoginCatalog).toHaveLength(1542)
    expect(new Set(schoolLoginCatalog.map(school => school.name)).size).toBe(1542)
    for (const family of ['zhengfang', 'qiangzhi', 'urp', 'kingosoft']) {
      expect(SCHOOL_PROFILES.find(profile => profile.key === `other-${family}`)).toMatchObject({
        protocol: family, supported: true, requiresUrl: true,
      })
    }
  })
})
