import debuffsJson from '../../../../data/debuffs.json'
import { translate, type Locale, type MessageKey } from '../i18n'

export interface DebuffPresentation {
  label: string
  icon: string
  note: string
  applied: string
  expired: string
  /** A beneficial effect (buff dish), shown with the buffs. */
  buff: boolean
}

export interface PresentedDebuff extends DebuffPresentation {
  id: string
  /** Localized remaining time. */
  remaining: string
}

const DEFS: Record<
  string,
  {
    name?: string
    durationSecs?: number
    armorWeightMult?: number
    staggerM?: number
    buff?: boolean
    group?: string
  }
> = debuffsJson

function mealPresentation(
  id: Extract<keyof typeof debuffsJson, `meal_${string}`>,
  icon: string,
  applied: string
) {
  return {
    labelKey: `debuff.${id}.name`,
    noteKey: `debuff.${id}.note`,
    icon,
    applied,
    expired: 'The meal wears off.',
  } as const
}

const PRESENTATION: Record<
  string,
  {
    labelKey: MessageKey
    noteKey: MessageKey
    icon: string
    applied: string
    expired: string
  }
> = {
  food_poisoning: {
    labelKey: 'debuff.food_poisoning.name',
    noteKey: 'debuff.food_poisoning.note',
    icon: '☠️',
    applied: 'Your stomach churns — food poisoning! Cooked food next time.',
    expired: 'The sickness passes. You feel yourself again.',
  },
  bleed: {
    labelKey: 'debuff.bleed.name',
    noteKey: 'debuff.bleed.note',
    icon: '🩸',
    applied: 'You are bleeding!',
    expired: 'The bleeding stops.',
  },
  wet: {
    labelKey: 'debuff.wet.name',
    noteKey: 'debuff.wet.note',
    icon: '💧',
    applied: 'You are soaked through — heavy going until you dry off.',
    expired: 'Your clothes are dry again.',
  },
  cold: {
    labelKey: 'debuff.cold.name',
    noteKey: 'debuff.cold.note',
    icon: '🥶',
    applied: 'The cold has got into your bones — find a fire to warm up.',
    expired: 'The chill leaves you.',
  },
  tipsy: {
    labelKey: 'debuff.tipsy.name',
    noteKey: 'debuff.tipsy.note',
    icon: '🍺',
    applied: 'A warm glow spreads through you. Just the one, mind.',
    expired: 'The glow fades.',
  },
  drunk: {
    labelKey: 'debuff.drunk.name',
    noteKey: 'debuff.drunk.note',
    icon: '🍻',
    applied: 'The room tilts a little. Maybe that was one too many.',
    expired: 'Your head clears.',
  },
  wasted: {
    labelKey: 'debuff.wasted.name',
    noteKey: 'debuff.wasted.note',
    icon: '🥴',
    applied: 'The floor keeps moving. Walking is going to be an adventure.',
    expired: 'You sober up, more or less.',
  },
  poison: {
    labelKey: 'debuff.poison.name',
    noteKey: 'debuff.poison.note',
    icon: '🐍',
    applied: 'Venom burns in your veins!',
    expired: 'The venom fades.',
  },
  stone_touch: {
    labelKey: 'debuff.petrified.name',
    noteKey: 'debuff.petrified.note',
    icon: '🪨',
    applied: 'Your limbs lock and you turn to stone!',
    expired: 'The stone cracks away and you can move again.',
  },
  eye_stare: {
    labelKey: 'debuff.petrified.name',
    noteKey: 'debuff.petrified.note',
    icon: '👁️',
    applied: 'The eye stares back and you cannot move!',
    expired: 'The stare lets go of you.',
  },
  stone_gaze: {
    labelKey: 'debuff.petrified.name',
    noteKey: 'debuff.petrified.note',
    icon: '🐍',
    applied: 'You meet her eyes and turn to stone!',
    expired: 'The stone cracks away and you can move again.',
  },
  petrified: {
    labelKey: 'debuff.petrified.name',
    noteKey: 'debuff.petrified.note',
    icon: '🪨',
    applied: 'Crystal creeps over you and you turn to stone!',
    expired: 'The stone cracks away and you can move again.',
  },
  meal_hunt: mealPresentation(
    'meal_hunt',
    '🍖',
    'Your weapon damage increases by 1 for an hour.'
  ),
  meal_guard: mealPresentation('meal_guard', '🍲', 'Guard +1 for one hour.'),
  meal_swift: mealPresentation(
    'meal_swift',
    '🍛',
    'Movement speed +10% for one hour.'
  ),
  meal_fervor: mealPresentation(
    'meal_fervor',
    '🍢',
    'Attack speed +10% for one hour.'
  ),
  meal_depth: mealPresentation(
    'meal_depth',
    '🥧',
    'Max mana +20% for one hour.'
  ),
  meal_flow: mealPresentation(
    'meal_flow',
    '🍯',
    'Mana regeneration +50% for one hour.'
  ),
  meal_insight: mealPresentation(
    'meal_insight',
    '📖',
    'The meal settles well — every kill teaches you more for the next hour.'
  ),
}

export function replacedMealBuff(
  next: string | undefined,
  active: { id: string; until: number }[],
  now: number
) {
  if (!next || DEFS[next]?.group !== 'meal') return
  return active.find(
    (d) => d.until > now && d.id !== next && DEFS[d.id]?.group === 'meal'
  )
}

export function debuffPresentation(
  id: string,
  language?: Locale
): DebuffPresentation {
  const presentation = PRESENTATION[id]
  const label = presentation
    ? translate(presentation.labelKey, {}, language)
    : (DEFS[id]?.name ?? id)
  return {
    label,
    icon: presentation?.icon ?? '⚠️',
    note: presentation ? translate(presentation.noteKey, {}, language) : '',
    applied: presentation?.applied ?? `You are afflicted: ${label}.`,
    expired: presentation?.expired ?? `${label} wears off.`,
    buff: DEFS[id]?.buff === true,
  }
}

/** How far off a click a walker under this debuff may land (doc/DEBUFF.md). */
export function debuffStaggerM(id: string) {
  return DEFS[id]?.staggerM ?? 0
}

/** A debuff's full duration in ms, for effects that fade with what's left. */
export function debuffDurationMs(id: string) {
  return (DEFS[id]?.durationSecs ?? 0) * 1_000
}

/** Combined `armor` weight factor of the debuffs currently up (doc/DEBUFF.md). */
export function armorWeightMult(ids: string[]) {
  return ids.reduce((mult, id) => mult * (DEFS[id]?.armorWeightMult ?? 1), 1)
}

export function formatRemaining(ms: number, language?: Locale) {
  const seconds = Math.max(0, Math.ceil(ms / 1_000))
  return seconds >= 60
    ? translate(
        'duration.minutes',
        { count: Math.ceil(seconds / 60) },
        language
      )
    : translate('duration.seconds', { count: seconds }, language)
}
