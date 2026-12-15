const MINUTE = 60_000
const HOUR = 3_600_000

export const dashboardSections = [
  { id: 'concurrent', label: '동시 접속', group: '접속 · 활동', intervalMs: MINUTE },
  { id: 'unique', label: '유니크 계정', group: '접속 · 활동', intervalMs: HOUR },
  { id: 'countries', label: '국가별 접속', group: '접속 · 활동', intervalMs: 5 * MINUTE },
  { id: 'dungeon-population', label: '던전 층별 인원', group: '접속 · 활동', intervalMs: MINUTE },

  { id: 'hardware', label: '서버 하드웨어', group: '시스템', intervalMs: MINUTE },
  { id: 'network', label: '네트워크', group: '시스템', intervalMs: MINUTE },
  { id: 'asset-traffic', label: '정적 파일 전송량', group: '시스템', intervalMs: 10 * MINUTE },

  { id: 'gold', label: '서버 총 골드', group: '경제', intervalMs: HOUR },
  { id: 'gold-per-account', label: '1인당 골드', group: '경제', intervalMs: HOUR },
  { id: 'price-index', label: '물가 지수', group: '경제', intervalMs: HOUR },
  { id: 'item-gold-sources', label: '골드 생산', group: '경제', intervalMs: HOUR },
  { id: 'gold-sinks', label: '골드 소모', group: '경제', intervalMs: HOUR },

  { id: 'level-leaderboard', label: '레벨 순위', group: '순위 · 강화', intervalMs: HOUR },
  { id: 'gold-leaderboard', label: '골드 순위', group: '순위 · 강화', intervalMs: HOUR },
  { id: 'weapon-enchant-leaderboard', label: '무기 인챈트 순위', group: '순위 · 강화', intervalMs: HOUR },
  { id: 'weapon-enchant-failures', label: '무기 인챈트 실패', group: '순위 · 강화', intervalMs: HOUR },
  { id: 'armor-enchant-leaderboard', label: '방어구 인챈트 순위', group: '순위 · 강화', intervalMs: HOUR },
  { id: 'land-leaderboard', label: '영지 보유 순위', group: '순위 · 강화', intervalMs: HOUR },

  { id: 'rare-drops', label: '희귀 아이템 드롭', group: '드롭 · 레이드', intervalMs: HOUR },
  { id: 'field-raids', label: '필드 레이드', group: '드롭 · 레이드', intervalMs: HOUR },

  { id: 'families', label: '가문', group: '월드 · 운영', intervalMs: HOUR },
  { id: 'maids', label: '메이드 고용', group: '월드 · 운영', intervalMs: HOUR },
  { id: 'mercenaries', label: '용병 고용', group: '월드 · 운영', intervalMs: 5 * MINUTE },
  { id: 'pets', label: '펫 입양', group: '월드 · 운영', intervalMs: 5 * MINUTE },
  { id: 'heroic-tales', label: '영웅담 원장', group: '월드 · 운영', intervalMs: HOUR },
  { id: 'combat-audit-targets', label: '전투 기록 추적', group: '월드 · 운영', intervalMs: MINUTE },
] as const

export type DashboardSection = (typeof dashboardSections)[number]
export type SectionId = DashboardSection['id']

export const DEFAULT_SECTION: SectionId = 'concurrent'

export const dashboardSectionGroups: readonly { group: string, items: readonly DashboardSection[] }[] = (() => {
  const groups: { group: string, items: DashboardSection[] }[] = []
  for (const section of dashboardSections) {
    const last = groups.at(-1)
    if (last && last.group === section.group) last.items.push(section)
    else groups.push({ group: section.group, items: [section] })
  }
  return groups
})()

const sectionById = new Map<string, DashboardSection>(dashboardSections.map((section) => [section.id, section]))

export function parseSectionHash(hash: string): SectionId {
  const key = hash.replace(/^#/, '')
  return sectionById.has(key) ? key as SectionId : DEFAULT_SECTION
}

export function getSection(id: SectionId): DashboardSection {
  return sectionById.get(id)!
}

export function intervalLabel(intervalMs: number): string {
  return intervalMs >= HOUR ? `${intervalMs / HOUR}시간 갱신` : `${intervalMs / MINUTE}분 갱신`
}
