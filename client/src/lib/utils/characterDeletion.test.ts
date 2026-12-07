import { describe, expect, it } from 'vitest'
import { deletionWait } from './characterDeletion'

describe('deletionWait', () => {
  it.each([
    [1, 'instant'],
    [5, 'instant'],
    [6, 'hour'],
    [10, 'hour'],
    [11, 'day'],
    [60, 'day'],
  ] as const)('level %i waits %s', (level, wait) => {
    expect(deletionWait(level)).toBe(wait)
  })
})
