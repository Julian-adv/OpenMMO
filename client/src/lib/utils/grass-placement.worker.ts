import { expandGrass } from './grass-placement'

self.onmessage = (
  event: MessageEvent<{ id: number; args: Parameters<typeof expandGrass> }>
) => {
  const { id, args } = event.data
  const data = expandGrass(...args)
  self.postMessage({ id, data }, { transfer: [data.buffer] })
}
