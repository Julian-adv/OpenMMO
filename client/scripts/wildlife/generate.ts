import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { encodeWildlife } from './encode'

const dir = 'public/models/wildlife'
await mkdir(dir, { recursive: true })
for await (const { model, bytes } of encodeWildlife()) {
  const path = join(dir, model.kind + '.glb')
  const previous = await readFile(path).catch(() => undefined)
  if (!previous?.equals(bytes)) {
    await writeFile(path, bytes)
    console.log(path, bytes.length)
  }
}
