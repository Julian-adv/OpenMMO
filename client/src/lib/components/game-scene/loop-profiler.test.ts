import { afterEach, expect, it, vi } from 'vitest'
import { createLoopProfiler } from './loop-profiler'

afterEach(() => {
  vi.restoreAllMocks()
})

it('reports the actual longest gap and the kill phase that preceded it', () => {
  const header = vi
    .spyOn(console, 'groupCollapsed')
    .mockImplementation(() => {})
  vi.spyOn(console, 'table').mockImplementation(() => {})
  vi.spyOn(console, 'groupEnd').mockImplementation(() => {})
  const now = vi.spyOn(performance, 'now')
  const profiler = createLoopProfiler(() => true)
  profiler.resetWindow(0)
  profiler.onFrame(1000, 16)
  now.mockReturnValue(1004)
  profiler.recordKillPhase('kobold', 'impact')
  profiler.flush(1005)
  profiler.onFrame(1210, 16)
  now.mockReturnValue(1220)
  profiler.recordKillPhase('kobold', 'fall')
  profiler.onFrame(1226, 16)
  profiler.flush(2010)
  expect(header).toHaveBeenLastCalledWith(
    expect.stringContaining(
      'maxDelta=210.00ms lastKillPhase=kobold.impact phaseToFrame=206ms'
    )
  )

  profiler.resetWindow(2100)
  profiler.onFrame(2116, 16)
  profiler.flush(3200)
  expect(header.mock.lastCall?.[0]).not.toContain('lastKillPhase')
})
