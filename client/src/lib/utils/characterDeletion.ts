export const INSTANT_DELETION_MAX_LEVEL = 5
export const SHORT_DELETION_MAX_LEVEL = 10

export type DeletionWait = 'instant' | 'hour' | 'day'

export function deletionWait(level: number): DeletionWait {
  if (level <= INSTANT_DELETION_MAX_LEVEL) return 'instant'
  if (level <= SHORT_DELETION_MAX_LEVEL) return 'hour'
  return 'day'
}
