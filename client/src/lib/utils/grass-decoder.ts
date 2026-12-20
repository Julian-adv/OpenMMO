import { expandGrass, type GrassPlacementData } from './grass-placement'

type Result = { id: number; data: GrassPlacementData }

export class GrassDecoder {
  private worker?: Worker
  private disabled = typeof Worker === 'undefined'
  private disposed = false
  private nextId = 0
  private pending = new Map<number, (data: GrassPlacementData | null) => void>()

  async decode(...args: Parameters<typeof expandGrass>) {
    if (this.disposed) return null
    if (this.disabled) return expandGrass(...args)
    try {
      if (!this.worker) {
        const worker = new Worker(
          new URL('./grass-placement.worker.ts', import.meta.url),
          { type: 'module' }
        )
        worker.onmessage = ({ data: { id, data } }: MessageEvent<Result>) => {
          this.pending.get(id)?.(data)
          this.pending.delete(id)
        }
        worker.onerror = worker.onmessageerror = () => this.stop()
        this.worker = worker
      }
      const id = this.nextId++
      const worker = this.worker
      const data = await new Promise<GrassPlacementData | null>((resolve) => {
        this.pending.set(id, resolve)
        worker.postMessage({ id, args })
      })
      if (data) return data
    } catch {
      this.stop()
    }
    return this.disposed ? null : expandGrass(...args)
  }

  dispose() {
    this.disposed = true
    this.stop()
  }

  private stop() {
    this.disabled = true
    this.worker?.terminate()
    this.worker = undefined
    for (const resolve of this.pending.values()) resolve(null)
    this.pending.clear()
  }
}
