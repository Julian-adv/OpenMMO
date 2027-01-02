import { derived, get } from 'svelte/store'
import titlesJson from '../../../../data/titles.json'
import { locale, translate, type Locale, type MessageKey } from '../i18n'

interface TitleDef {
  id: string
  name: string
  nameKo: string
  source: string
  order: number
  dungeonId?: string
  kills?: number
  strBonus?: number
}

const defs = titlesJson as Record<string, TitleDef>

function nameIn(id: string, language: Locale): string {
  const def = defs[id]
  if (!def) return id
  return translate(
    `title.${id}` as MessageKey,
    { defaultValue: language === 'ko' ? def.nameKo || def.name : def.name },
    language
  )
}

/** Follow the game language for displayed titles. */
export const titleName = derived(
  locale,
  (language) => (id: string) => nameIn(id, language)
)

/** Non-reactive lookup for one-off text (chat lines). */
export function titleNameNow(id: string): string {
  return get(titleName)(id)
}

/** Kills that earn a dungeon's title, if it has one. */
export function dungeonKillGoal(dungeonId: string): number | undefined {
  return Object.values(defs).find(
    (def) => def.source === 'dungeon_kills' && def.dungeonId === dungeonId
  )?.kills
}

/** STR lent while the title is shown. */
export function titleStrBonus(id: string): number {
  return defs[id]?.strBonus ?? 0
}

/** Disgraces show in red above the name. */
export function titleColor(id: string): string {
  return defs[id]?.source === 'disgrace' ? '#fc8181' : '#d6bcfa'
}
