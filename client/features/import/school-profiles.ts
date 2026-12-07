// 合并显式学校配置、官方高校名录与精确名称登录目录，构建学校入口选项。
// 分开标记协议支持和入口可信度；旧 HTTP 仅供辨认，不静默升级或模糊匹配。
import { OFFICIAL_UNIVERSITIES, type OfficialUniversity } from './official-universities'
import schoolLoginCatalog from './school-login-catalog.json'

export type SchoolProtocol = 'ncst' | 'zhengfang' | 'qiangzhi' | 'urp' | 'kingosoft' | 'unknown'
export interface SchoolProfile {
  key: string
  label: string
  origin: string
  entryUrl: string
  supported: boolean
  requiresUrl?: boolean
  protocol: SchoolProtocol
  officialCode?: string
  category?: OfficialUniversity['category']
  /** Directory presence is not a live-site, SSO, or parser verification. */
  entryStatus?: 'listed-https' | 'requires-https' | 'missing'
  entrySource?: string
}

const EXPLICIT_PROFILES: SchoolProfile[] = [
  { key: 'ncst', label: '华北理工大学（NCST）', origin: 'https://xjw1.ncst.edu.cn', entryUrl: 'https://xjw1.ncst.edu.cn', supported: true, protocol: 'ncst' },
  { key: 'pku', label: '北京大学', origin: 'https://elective.pku.edu.cn', entryUrl: 'https://elective.pku.edu.cn/', supported: true, protocol: 'urp' },
  { key: 'zju', label: '浙江大学', origin: 'https://jwbinfosys.zju.edu.cn', entryUrl: 'https://jwbinfosys.zju.edu.cn/', supported: true, protocol: 'zhengfang' },
  { key: 'ustc', label: '中国科学技术大学', origin: 'https://jw.ustc.edu.cn', entryUrl: 'https://jw.ustc.edu.cn/', supported: true, protocol: 'zhengfang' },
  { key: 'tzc', label: '台州学院', origin: 'https://vpn.tzc.edu.cn', entryUrl: 'https://vpn.tzc.edu.cn/', supported: true, protocol: 'zhengfang' },
  { key: 'haut', label: '河南工业大学', origin: 'https://jw.haut.edu.cn', entryUrl: 'https://jw.haut.edu.cn/jwglxt/', supported: true, protocol: 'zhengfang' },
  { key: 'zjnu', label: '浙江师范大学', origin: 'http://jwgl.zjnu.edu.cn', entryUrl: 'http://jwgl.zjnu.edu.cn/', supported: false, protocol: 'zhengfang' },
  { key: 'whu', label: '武汉大学', origin: 'http://jwgl.whu.edu.cn', entryUrl: 'http://jwgl.whu.edu.cn/', supported: false, protocol: 'qiangzhi' },
  { key: 'nankai', label: '南开大学', origin: 'http://eamis.nankai.edu.cn', entryUrl: 'http://eamis.nankai.edu.cn/', supported: false, protocol: 'qiangzhi' },
  { key: 'dlut', label: '大连理工大学', origin: 'http://teach.dlut.edu.cn', entryUrl: 'http://teach.dlut.edu.cn/', supported: false, protocol: 'qiangzhi' },
  { key: 'tsinghua', label: '清华大学', origin: 'http://zhjw.cic.tsinghua.edu.cn', entryUrl: 'http://zhjw.cic.tsinghua.edu.cn/', supported: false, protocol: 'urp' },
  { key: 'fudan', label: '复旦大学', origin: 'http://xk.fudan.edu.cn', entryUrl: 'http://xk.fudan.edu.cn/', supported: false, protocol: 'urp' },
  { key: 'hust', label: '华中科技大学', origin: 'http://hub.hust.edu.cn', entryUrl: 'http://hub.hust.edu.cn/', supported: false, protocol: 'urp' },
  { key: 'tju', label: '天津大学', origin: 'http://eam.tju.edu.cn', entryUrl: 'http://eam.tju.edu.cn/', supported: false, protocol: 'urp' },
  { key: 'seu', label: '东南大学', origin: 'http://ehall.seu.edu.cn', entryUrl: 'http://ehall.seu.edu.cn/', supported: false, protocol: 'urp' },
  { key: 'sjtu', label: '上海交通大学', origin: 'http://i.sjtu.edu.cn', entryUrl: 'http://i.sjtu.edu.cn/', supported: false, protocol: 'kingosoft' },
  { key: 'nju', label: '南京大学', origin: 'http://jw.nju.edu.cn', entryUrl: 'http://jw.nju.edu.cn/', supported: false, protocol: 'kingosoft' },
  { key: 'other-zhengfang', label: '其他学校 · 正方', origin: '', entryUrl: '', supported: true, requiresUrl: true, protocol: 'zhengfang' },
  { key: 'other-qiangzhi', label: '其他学校 · 强智', origin: '', entryUrl: '', supported: true, requiresUrl: true, protocol: 'qiangzhi' },
  { key: 'other-urp', label: '其他学校 · URP', origin: '', entryUrl: '', supported: true, requiresUrl: true, protocol: 'urp' },
  { key: 'other-kingosoft', label: '其他学校 · 青果', origin: '', entryUrl: '', supported: true, requiresUrl: true, protocol: 'kingosoft' },
]

function officialLabel(label: string) {
  return label.replace(/（.*$/, '')
}

const officialByName = new Map(OFFICIAL_UNIVERSITIES.map(school => [school.name, school]))
const catalogSource = 'https://raw.githubusercontent.com/baoozak/timetable/main/utils/schools.json'
const catalogByName = new Map(schoolLoginCatalog.map(school => [school.name, school]))

function entryMetadata(entryUrl: string, entrySource?: string): Pick<SchoolProfile, 'supported' | 'requiresUrl' | 'entryStatus' | 'entrySource'> {
  const https = entryUrl.startsWith('https://')
  return {
    supported: true,
    requiresUrl: !https,
    entryStatus: https ? 'listed-https' : entryUrl ? 'requires-https' : 'missing',
    entrySource,
  }
}

function directoryEntryUrl(value: string | undefined): string {
  if (!value || !/^https?:\/\//.test(value)) return ''
  try {
    return new URL(value).hostname ? value : ''
  } catch {
    return ''
  }
}
const explicitOfficialNames = new Set(EXPLICIT_PROFILES.map(profile => officialLabel(profile.label)))
const explicitProfiles = EXPLICIT_PROFILES.map(profile => {
  const official = officialByName.get(officialLabel(profile.label))
  const entry = catalogByName.get(officialLabel(profile.label))
  const enriched = {
    ...profile,
    ...entryMetadata(profile.entryUrl, entry?.url === profile.entryUrl ? catalogSource : undefined),
  }
  return official ? { ...enriched, officialCode: official.code, category: official.category } : enriched
})
const generatedProfiles = OFFICIAL_UNIVERSITIES
  .filter(school => !explicitOfficialNames.has(school.name))
  .map((school): SchoolProfile => {
    const entry = catalogByName.get(school.name)
    const entryUrl = directoryEntryUrl(entry?.url)
    return {
      key: `school-${school.code}`,
      label: school.name,
      origin: entryUrl ? new URL(entryUrl).origin : '',
      entryUrl,
      ...entryMetadata(entryUrl, entry ? catalogSource : undefined),
      // An upstream system label does not establish our parser compatibility.
      protocol: 'unknown',
      officialCode: school.code,
      category: school.category,
    }
  })

export const SCHOOL_PROFILES: SchoolProfile[] = [...explicitProfiles, ...generatedProfiles]

export const NCST_PROFILE = SCHOOL_PROFILES[0]!


