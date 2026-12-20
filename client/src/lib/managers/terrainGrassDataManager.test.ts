import { afterEach, expect, it, vi } from 'vitest'
import { TerrainGrassDataManager } from './terrainGrassDataManager'
import { TerrainHeightManager } from './terrainHeightManager'
import { expandGrass } from '../utils/grass-placement'
import { decodeGrassData } from '../utils/grass-data'
import { loadTerrainFile } from '../network/terrainFileSource'

vi.mock('../network/terrainFileSource', () => ({ loadTerrainFile: vi.fn() }))

const heights = new Uint16Array(65 * 65).fill(10200)

function tile(count: number) {
  const bytes = new Uint8Array(4 + 64 * 64 * 3)
  new DataView(bytes.buffer).setUint32(0, 0x47523034, true)
  bytes[4] = count
  return bytes
}

function setup() {
  const heightsManager = new TerrainHeightManager()
  heightsManager.setHeightmap(-22, 74, heights)
  const jobs: (() => void)[] = []
  const fail = vi.fn()
  const terminate = vi.fn()
  vi.stubGlobal(
    'Worker',
    class {
      terminate = terminate
      onmessage!: (event: MessageEvent) => void
      onerror!: () => void
      postMessage({
        id,
        args,
      }: {
        id: number
        args: Parameters<typeof expandGrass>
      }) {
        jobs.push(() =>
          this.onmessage(
            new MessageEvent('message', {
              data: { id, data: expandGrass(...args) },
            })
          )
        )
        fail.mockImplementation(() => this.onerror())
      }
    }
  )
  const grass = new TerrainGrassDataManager(heightsManager)
  const update = vi.fn()
  grass.onTileUpdated(update)
  const start = async (count: number) => {
    grass.applySnapshot(-22, 74, tile(count))
    await Promise.resolve()
  }
  return { grass, update, jobs, fail, terminate, start }
}

afterEach(() => vi.unstubAllGlobals())

it('only publishes the newest grass when a snapshot is replaced during decoding', async () => {
  const { grass, update, jobs, start } = setup()
  await start(5)
  const first = grass.loadGrassData(-22, 74)
  await start(12)
  expect(update).not.toHaveBeenCalled()
  jobs[1]()
  const decoded = await grass.loadGrassData(-22, 74)
  expect(decoded).toEqual(decodeGrassData(tile(12).buffer, -22, 74, heights))
  jobs[0]()
  expect(await first).toBe(decoded)
  expect(update).toHaveBeenCalledExactlyOnceWith(-22, 74)
  expect(grass.getCachedGrassData(-22, 74)).toBe(decoded)
})

it('does not restore an evicted tile after the worker returns', async () => {
  const { grass, update, jobs, start } = setup()
  await start(5)
  const pending = grass.loadGrassData(-22, 74)
  grass.evictExcept(new Set())
  jobs[0]()
  expect(await pending).toBeNull()
  expect(grass.getCachedGrassData(-22, 74)).toBeNull()
  expect(update).not.toHaveBeenCalled()
})

it('reloads a tile whose landscaping is invalidated while it decodes', async () => {
  const { grass, jobs, start } = setup()
  vi.mocked(loadTerrainFile).mockResolvedValue({
    bytes: tile(9),
    cleared: new Uint8Array(0),
  })
  await start(5)
  const pending = grass.loadGrassData(-22, 74)
  grass.invalidateLandscaping(-22, 74)
  jobs[0]()
  await vi.waitFor(() => expect(jobs).toHaveLength(2))
  jobs[1]()
  expect(await pending).toEqual(
    decodeGrassData(tile(9).buffer, -22, 74, heights)
  )
})

it('keeps an empty snapshot when an older decode finishes', async () => {
  const { grass, update, jobs, start } = setup()
  await start(5)
  const pending = grass.loadGrassData(-22, 74)
  grass.applySnapshot(-22, 74, null)
  jobs[0]()
  expect(await pending).toBeNull()
  expect(await grass.loadGrassData(-22, 74)).toBeNull()
  expect(update).toHaveBeenCalledExactlyOnceWith(-22, 74)
})

it('keeps pending requests separate across world resets', async () => {
  const { grass, jobs, start } = setup()
  await start(5)
  const previous = grass.loadGrassData(-22, 74)
  grass.invalidateAll()
  await start(9)
  jobs[1]()
  const current = await grass.loadGrassData(-22, 74)
  jobs[0]()
  expect(await previous).toBeNull()
  expect(current?.shortCount).toBe(9)
  expect(grass.getCachedGrassData(-22, 74)).toBe(current)
})

it('uses local placement if the worker fails', async () => {
  const { grass, fail, terminate, start } = setup()
  await start(3)
  fail()
  expect((await grass.loadGrassData(-22, 74))?.shortCount).toBe(3)
  expect(terminate).toHaveBeenCalledOnce()
})

it('applies landscaping changes received during placement', async () => {
  const { grass, update, jobs, start } = setup()
  await start(5)
  const pending = grass.loadGrassData(-22, 74)
  grass.applyLandscapingMask(-22, 74, new Uint8Array([1]))
  jobs[0]()
  await vi.waitFor(() => expect(jobs).toHaveLength(2))
  expect(update).not.toHaveBeenCalled()
  jobs[1]()
  expect((await pending)?.shortCount).toBe(0)
  expect(update).toHaveBeenCalledOnce()
})

it('terminates pending work on scene disposal', async () => {
  const { grass, update, terminate, start } = setup()
  await start(5)
  const pending = grass.loadGrassData(-22, 74)
  grass.dispose()
  expect(await pending).toBeNull()
  expect(terminate).toHaveBeenCalledOnce()
  expect(update).not.toHaveBeenCalled()
})
