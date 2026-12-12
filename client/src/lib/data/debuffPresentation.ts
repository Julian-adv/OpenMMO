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
  }
> = debuffsJson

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
  meal_might: {
    labelKey: 'debuff.meal_might.name',
    noteKey: 'debuff.meal_might.note',
    icon: '🍖',
    applied: 'The meal settles well — hits land harder for the next hour.',
    expired: 'The meal wears off.',
  },
  meal_guard: {
    labelKey: 'debuff.meal_guard.name',
    noteKey: 'debuff.meal_guard.note',
    icon: '🍲',
    applied:
      'The meal settles well — blows find you less often for the next hour.',
    expired: 'The meal wears off.',
  },
  meal_swift: {
    labelKey: 'debuff.meal_swift.name',
    noteKey: 'debuff.meal_swift.note',
    icon: '🍛',
    applied: 'The meal settles well — your feet feel light for the next hour.',
    expired: 'The meal wears off.',
  },
  meal_fervor: {
    labelKey: 'debuff.meal_fervor.name',
    noteKey: 'debuff.meal_fervor.note',
    icon: '🍢',
    applied:
      'The meal settles well — your strikes come quicker for the next hour.',
    expired: 'The meal wears off.',
  },
  meal_depth: {
    labelKey: 'debuff.meal_depth.name',
    noteKey: 'debuff.meal_depth.note',
    icon: '🥧',
    applied: 'The meal settles well — your mana runs deeper for the next hour.',
    expired: 'The meal wears off.',
  },
  meal_flow: {
    labelKey: 'debuff.meal_flow.name',
    noteKey: 'debuff.meal_flow.note',
    icon: '🍯',
    applied:
      'The meal settles well — your mana returns faster for the next hour.',
    expired: 'The meal wears off.',
  },
  meal_insight: {
    labelKey: 'debuff.meal_insight.name',
    noteKey: 'debuff.meal_insight.note',
    icon: '📖',
    applied:
      'The meal settles well — every kill teaches you more for the next hour.',
    expired: 'The meal wears off.',
  },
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
