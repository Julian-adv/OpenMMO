import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { INITIAL_YAW } from '../../utils/camera-view'
import {
  cameraMovementHeading,
  KeyboardDirectionSender,
} from './keyboard-direction'

beforeEach(() => vi.useFakeTimers({ toFake: ['performance'] }))
afterEach(() => vi.useRealTimers())

it('maps WASD directions relative to the camera yaw', () => {
  // Default SW->NE isometric camera (-45 deg): W goes NE (+x, -z), D goes SE (+x, +z).
  expect(
    cameraMovementHeading({ forward: 1, turn: 0 }, INITIAL_YAW)
  ).toBeCloseTo((3 * Math.PI) / 4, 6)
  expect(
    cameraMovementHeading({ forward: 0, turn: 1 }, INITIAL_YAW)
  ).toBeCloseTo(Math.PI / 4, 6)
  expect(
    cameraMovementHeading({ forward: -1, turn: 0 }, INITIAL_YAW)
  ).toBeCloseTo(-Math.PI / 4, 6)
  expect(
    cameraMovementHeading({ forward: 0, turn: -1 }, INITIAL_YAW)
  ).toBeCloseTo((-3 * Math.PI) / 4, 6)
  expect(
    cameraMovementHeading({ forward: 1, turn: 1 }, INITIAL_YAW)
  ).toBeCloseTo(Math.PI / 2, 6)

  // Camera at east (+x) looking west (-x): W goes west (-x), D goes north (-z).
  expect(
    cameraMovementHeading({ forward: 1, turn: 0 }, Math.PI / 2)
  ).toBeCloseTo(-Math.PI / 2, 6)
  expect(
    Math.abs(cameraMovementHeading({ forward: 0, turn: 1 }, Math.PI / 2))
  ).toBeCloseTo(Math.PI, 6)
})

it('renews held input once per second while sending key changes and release immediately', () => {
  const send = vi.fn()
  const stop = vi.fn()
  const sender = new KeyboardDirectionSender(send, stop)

  for (let frame = 0; frame < 60; frame++) {
    sender.update({ forward: 1, turn: 0 }, INITIAL_YAW, false)
    vi.advanceTimersByTime(16)
  }
  expect(send).toHaveBeenCalledTimes(1)
  expect(send.mock.calls[0][0]).toEqual({
    rotation: cameraMovementHeading({ forward: 1, turn: 0 }, INITIAL_YAW),
    forward: 1,
    turn: 0,
    sprinting: false,
  })

  vi.advanceTimersByTime(40)
  sender.update({ forward: 1, turn: 0 }, INITIAL_YAW, false)
  expect(send).toHaveBeenCalledTimes(2)
  expect(send.mock.calls[1][0]).toEqual(send.mock.calls[0][0])

  vi.advanceTimersByTime(10)
  sender.update({ forward: 0, turn: 1 }, INITIAL_YAW, true)
  expect(send).toHaveBeenCalledTimes(3)
  expect(send.mock.lastCall?.[0]).toEqual({
    rotation: cameraMovementHeading({ forward: 0, turn: 1 }, INITIAL_YAW),
    forward: 1,
    turn: 0,
    sprinting: true,
  })

  sender.update({ forward: 0, turn: 1 }, INITIAL_YAW, false)
  expect(send).toHaveBeenCalledTimes(4)
  expect(send.mock.lastCall?.[0].sprinting).toBe(false)

  vi.advanceTimersByTime(999)
  sender.update({ forward: 0, turn: 1 }, INITIAL_YAW, false)
  expect(send).toHaveBeenCalledTimes(4)

  sender.update(null, INITIAL_YAW, false)
  vi.advanceTimersByTime(2000)
  sender.update(null, INITIAL_YAW, false)
  sender.clear()
  expect(stop).toHaveBeenCalledTimes(1)
  expect(send).toHaveBeenCalledTimes(4)
})

it('updates heading during camera rotation past the angle threshold and throttle interval', () => {
  const send = vi.fn()
  const sender = new KeyboardDirectionSender(send, vi.fn())
  const deg = Math.PI / 180

  sender.update({ forward: 1, turn: 0 }, 0, false)
  expect(send).toHaveBeenCalledTimes(1)

  vi.advanceTimersByTime(200)
  sender.update({ forward: 1, turn: 0 }, 4 * deg, false)
  expect(send).toHaveBeenCalledTimes(1)

  sender.update({ forward: 1, turn: 0 }, 6 * deg, false)
  expect(send).toHaveBeenCalledTimes(2)
  expect(send.mock.lastCall?.[0].rotation).toBeCloseTo(
    cameraMovementHeading({ forward: 1, turn: 0 }, 6 * deg),
    6
  )

  vi.advanceTimersByTime(50)
  sender.update({ forward: 1, turn: 0 }, 30 * deg, false)
  expect(send).toHaveBeenCalledTimes(2)

  vi.advanceTimersByTime(100)
  sender.update({ forward: 1, turn: 0 }, 30 * deg, false)
  expect(send).toHaveBeenCalledTimes(3)
  expect(send.mock.lastCall?.[0].rotation).toBeCloseTo(
    cameraMovementHeading({ forward: 1, turn: 0 }, 30 * deg),
    6
  )
})

it('handles camera yaw wraparound and stays responsive right after lease renewal', () => {
  const send = vi.fn()
  const sender = new KeyboardDirectionSender(send, vi.fn())

  sender.update({ forward: 1, turn: 0 }, Math.PI - 0.02, false)
  expect(send).toHaveBeenCalledTimes(1)

  vi.advanceTimersByTime(200)
  sender.update({ forward: 1, turn: 0 }, -Math.PI + 0.02, false)
  expect(send).toHaveBeenCalledTimes(1)

  vi.advanceTimersByTime(800)
  sender.update({ forward: 1, turn: 0 }, -Math.PI + 0.02, false)
  expect(send).toHaveBeenCalledTimes(2)
  expect(send.mock.calls[1][0]).toEqual(send.mock.calls[0][0])

  vi.advanceTimersByTime(10)
  sender.update({ forward: 1, turn: 0 }, -Math.PI + 0.15, false)
  expect(send).toHaveBeenCalledTimes(3)
  expect(send.mock.lastCall?.[0].rotation).toBeCloseTo(
    cameraMovementHeading({ forward: 1, turn: 0 }, -Math.PI + 0.15),
    6
  )
})
