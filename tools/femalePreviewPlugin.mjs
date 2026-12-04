import { readFile, stat } from 'node:fs/promises'
import { sources, output } from './lib/female-preview.mjs'
import { ensureFemalePreview } from './lib/ensure-female-preview.mjs'
import { valkyriePreviewFit } from './lib/valkyrie-preview-fit.mjs'
import { outfitPreviewFit } from './lib/outfit-preview-fit.mjs'
import { helmetHairBrush } from './lib/helmet-hair-brush.mjs'
import { femaleHairFit } from './lib/female-hair-fit.mjs'
import { femaleHairline } from './lib/female-hairline.mjs'
import { femaleHelmetFit } from './lib/female-helmet-fit.mjs'

const pending = new Map()

export function femalePreviewPlugin() {
  return {
    name: 'female-preview-assets',
    apply: 'serve',
    handleHotUpdate({ file }) {
      if (/\/client\/src\/lib\/data\/female(Hair|Helmet)Fits\.json$/.test(file)) return []
    },
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const faces = {
          '/__female-preview/face-custom.glb': 'tripo_custom_v1/base_custom_preview.glb',
          '/__female-preview/face-ranger.glb': 'tripo_ranger_v1/base_ranger.glb',
          '/__female-preview/face-chic.glb': 'tripo_chic_v2/base_chic.glb',
          '/__female-preview/face-elegant.glb': 'tripo_bust_v1/base_elegant.glb',
          '/__female-preview/face-mature.glb': 'tripo_mature_v1/base_mature.glb',
        }
        const face = faces[req.url?.split('?')[0]]
        if (req.method !== 'GET' || !face) return next()
        const target = new URL(`../assets/modular_human_female_01/faces/${face}`, import.meta.url)
        void stat(target).then(async info => {
          const etag = `W/"${info.size}-${info.mtimeMs}"`
          res.setHeader('Cache-Control', 'private, no-cache')
          res.setHeader('ETag', etag)
          if (req.headers['if-none-match'] === etag) {
            res.writeHead(304)
            res.end()
            return
          }
          const bytes = await readFile(target)
          res.writeHead(200, { 'Content-Type': 'model/gltf-binary', 'Content-Length': bytes.length })
          res.end(bytes)
        }).catch(next)
      })
      server.middlewares.use((req, res, next) => {
        if (req.url !== '/__female-preview/capture-valkyrie-fit') return next()
        if (req.method !== 'POST' || req.headers['sec-fetch-site'] === 'cross-site') {
          res.writeHead(400)
          res.end()
          return
        }
        server.ws.send({ type: 'custom', event: 'valkyrie-save-fit' })
        res.writeHead(202, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' })
        res.end(JSON.stringify({ requested: true }))
      })
      server.middlewares.use(valkyriePreviewFit())
      server.middlewares.use(outfitPreviewFit())
      server.middlewares.use(helmetHairBrush())
      server.middlewares.use(femaleHairFit())
      server.middlewares.use(femaleHairline())
      server.middlewares.use(femaleHelmetFit())
      server.middlewares.use((req, res, next) => {
        const match = /^\/__female-preview\/(base|bob|warrior|long_bangs|long_wavy|twintail|valkyrie)\.glb$|^\/__female-preview\/(animations)\.json$/.exec(req.url?.split('?')[0] ?? '')
        if (req.method !== 'GET' || !match) return next()
        const name = match[1] ?? match[2]
        if (!Object.hasOwn(sources, name)) return next()
        if (!pending.has(name)) pending.set(name, ensureFemalePreview(name).finally(() => pending.delete(name)))
        void pending.get(name).then(async () => {
          const compressed = name === 'animations' && /\bgzip\b/.test(req.headers['accept-encoding'] ?? '')
          const target = compressed ? new URL(output(name).href + '.gz') : output(name)
          const info = await stat(target)
          const etag = `W/"${info.size}-${info.mtimeMs}"`
          res.setHeader('Cache-Control', 'private, no-cache')
          res.setHeader('ETag', etag)
          if (name === 'animations') res.setHeader('Vary', 'Accept-Encoding')
          if (req.headers['if-none-match'] === etag) {
            res.statusCode = 304
            res.end()
            return
          }
          const bytes = await readFile(target)
          res.setHeader('Content-Type', name === 'animations' ? 'application/json' : 'model/gltf-binary')
          if (compressed) res.setHeader('Content-Encoding', 'gzip')
          res.setHeader('Content-Length', bytes.length)
          res.end(bytes)
        }).catch(next)
      })
    },
  }
}
