import { expect, it } from 'vitest'
import { makeRoom } from './house-room.fixture'
import {
  buildHouseGroup,
  disposeHouseGroup,
  prepareHouseGroup,
} from './house-geometry'

it('yields between rooms and publishes the complete house with doors and floors', () => {
  const room = makeRoom()
  room.wallNorth[1] = { variant: 'door', texture: 0, isOpen: true }
  const house = {
    id: 'inn',
    ownerId: 'owner',
    origin: { x: 4, y: 1, z: 6 },
    rooms: [room, makeRoom({ floorLevel: 1 })],
  }
  const build = prepareHouseGroup(house, 'hash', { quadrant: 2 })
  for (const _room of house.rooms) expect(build.next().done).toBe(false)
  let step = build.next()
  while (!step.done) step = build.next()
  const result = step.value
  const sync = buildHouseGroup(house, 'hash', { quadrant: 2 })
  expect(result.aabb).toEqual(sync.aabb)
  expect(result.mergedMeshCount).toBe(sync.mergedMeshCount)
  expect(result.floorGroups.size).toBe(2)
  expect(result.roomsHash).toBe('hash')
  expect(result.quadrant).toBe(2)
  expect(result.doors[0].isOpen).toBe(true)
  disposeHouseGroup(result.houseGroup)
  disposeHouseGroup(sync.houseGroup)
})
