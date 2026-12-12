import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { remotePlayerManager as manager } from './remotePlayerManager'
import type { MovePath, MoveProgress } from '../network/networkTypes'

vi.mock('../wasm/onlinerpg_shared', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  passability_storey_ground_y: () => NaN,
}))

const id = 42
const position = (x: number, z = 0) => ({ x, y: 0, z })
const path: MovePath = {
  position: position(0),
  rotation: Math.PI / 2,
  floor_level: 0,
  request_id: 7,
  server_time_ms: 1000,
  speed: 3.735,
  termination: 'reached',
  waypoints: [
    { position: position(10), floor_level: 0 },
    { position: position(10, 10), floor_level: 0 },
  ],
}
function progress(
  ms: number,
  status: MoveProgress['status'] = 'moving'
): MoveProgress {
  return {
    request_id: path.request_id,
    server_time_ms: path.server_time_ms + ms,
    speed: status === 'moving' ? path.speed : 0,
    rotation: path.rotation,
    position: position((ms * path.speed) / 1000),
    floor_level: 0,
    next_waypoint: 0,
    status,
  }
}

describe('watched player movement', () => {
  let now = 0
  beforeEach(() => {
    now = 0
    vi.spyOn(performance, 'now').mockImplementation(() => now)
    manager.reset()
    manager.initPlayer(id, position(0), 0)
    manager.watchMovement(id, path)
  })
  afterEach(() => {
    manager.reset()
    vi.restoreAllMocks()
  })
  it.each([30, 60, 120])(
    'keeps the server pace between 5 Hz updates at %i fps',
    (fps) => {
      for (let frame = 0; frame < fps * 2; frame++) {
        now = (frame * 1000) / fps
        if (frame % (fps / 5) === 0) {
          const step = progress(now)
          manager.watchMovement(id, step)
          manager.setTargetPosition(id, step.position, step.rotation, true)
        }
        manager.update(1000 / fps)
        const player = manager.players.get(id)!
        expect(player.state).toBe('moving')
        expect(player.movementMode).toBe('run')
        expect(player.position.x).toBeCloseTo((now * path.speed) / 1000, 5)
      }
    }
  )
  it('stops on the final position even when the stop has its own request id', () => {
    now = 200
    const stop = progress(now, 'stopped')
    manager.watchMovement(id, { ...stop, request_id: 8 })
    for (let i = 0; i < 40; i++) {
      now += 16
      manager.update(16)
    }
    expect(manager.players.get(id)).toMatchObject({
      state: 'idle',
      position: stop.position,
    })
  })
  it('discards the old path after a teleport', () => {
    manager.teleportPlayer(id, position(32), 0)
    now = 200
    manager.watchMovement(id, progress(now))
    manager.update(16)
    expect(manager.players.get(id)?.position.x).toBe(32)
  })
  it('follows the path around corners and ignores older progress', () => {
    now = 2600
    manager.watchMovement(id, progress(now))
    manager.watchMovement(id, progress(200, 'stopped'))
    now = 2800
    manager.update(16)
    const p = manager.players.get(id)!.position
    expect(p.x).toBeCloseTo(10)
    expect(p.z).toBeCloseTo(2.8 * path.speed - 10)
  })
})
