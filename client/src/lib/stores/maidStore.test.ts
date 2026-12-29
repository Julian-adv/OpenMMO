import { expect, it } from 'vitest'
import { contractEscrow } from './maidStore'

it('reserves ten silver per office shift without a fee', () => {
  expect(contractEscrow(10, true)).toEqual({ escrow: 10_000, fee: 0 })
})

it('reserves two gold per applicant shift plus the office fee', () => {
  expect(contractEscrow(3, false)).toEqual({ escrow: 60_000, fee: 6_000 })
})
