import { render } from 'svelte/server'
import { expect, it } from 'vitest'
import PetBubbleIcon from '../components/PetBubbleIcon.svelte'
import { PET_KINDS, petHungerKey } from '../network/networkTypes'

it.each(PET_KINDS)('uses one hunger state for %s until fed', (kind) => {
  const pet = { kind, name: 'Pip', hungry_seconds: 0 }
  const display = (satiety: number) => petHungerKey({ ...pet, satiety })

  expect(display(61)).toBeNull()
  expect(display(60)).toBe('hunger.hungry')
  expect(display(0)).toBe(display(60))
  expect(display(120)).toBeNull()
})

it('renders distinct monochrome food icons for each pet', () => {
  const icons = PET_KINDS.map((kind) => {
    const { body } = render(PetBubbleIcon, { props: { kind } })
    expect(body).toContain('stroke="currentColor"')
    return body.match(/<path d="([^"]+)"/)?.[1]
  })
  expect(icons).not.toContain(undefined)
  expect(new Set(icons).size).toBe(PET_KINDS.length)
})
