import fs from 'node:fs'
import path from 'node:path'
import crypto from 'node:crypto'
import { NodeIO } from '@gltf-transform/core'
import { ALL_EXTENSIONS, EXTTextureWebP } from '@gltf-transform/extensions'
import { dedup, weld, prune, simplify, meshopt } from '@gltf-transform/functions'
import {
  MeshoptDecoder,
  MeshoptEncoder,
  MeshoptSimplifier,
} from 'meshoptimizer'
import sharp from 'sharp'

function parseArgs(argv) {
  const args = {
    yaw: 0,
    rx: 0,
    rz: 0,
    scaleX: 1,
    scaleY: 1,
    scaleZ: 1,
    texSize: 512,
    quality: 85,
    targetTris: 4200,
    error: 0.01,
  }
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]
    if (a === '--in') args.input = argv[++i]
    else if (a === '--out') args.output = argv[++i]
    else if (a === '--yaw') args.yaw = Number(argv[++i])
    else if (a === '--rx') args.rx = Number(argv[++i])
    else if (a === '--rz') args.rz = Number(argv[++i])
    else if (a === '--scale-x') args.scaleX = Number(argv[++i])
    else if (a === '--scale-y') args.scaleY = Number(argv[++i])
    else if (a === '--scale-z') args.scaleZ = Number(argv[++i])
    else if (a === '--height') args.height = Number(argv[++i])
    else if (a === '--width') args.width = Number(argv[++i])
    else if (a === '--depth') args.depth = Number(argv[++i])
    else if (a === '--max') args.max = Number(argv[++i])
    else if (a === '--target-tris') args.targetTris = Number(argv[++i])
    else if (a === '--error') args.error = Number(argv[++i])
    else if (a === '--tex-size') args.texSize = Number(argv[++i])
    else if (a === '--quality') args.quality = Number(argv[++i])
  }
  if (!args.input || !args.output) {
    throw new Error('Usage: node tools/process-entrance-prop.mjs --in raw.glb --out out.glb [--height H|--width W|--depth D|--max M] [--yaw deg] [--target-tris N]')
  }
  return args
}

function mulMat4(a, b) {
  const out = new Float64Array(16)
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      out[c * 4 + r] =
        a[0 * 4 + r] * b[c * 4 + 0] +
        a[1 * 4 + r] * b[c * 4 + 1] +
        a[2 * 4 + r] * b[c * 4 + 2] +
        a[3 * 4 + r] * b[c * 4 + 3]
    }
  }
  return out
}

function rotXMat(rad) {
  const c = Math.cos(rad), s = Math.sin(rad)
  return new Float64Array([1,0,0,0, 0,c,s,0, 0,-s,c,0, 0,0,0,1])
}
function rotYMat(rad) {
  const c = Math.cos(rad), s = Math.sin(rad)
  return new Float64Array([c,0,-s,0, 0,1,0,0, s,0,c,0, 0,0,0,1])
}
function rotZMat(rad) {
  const c = Math.cos(rad), s = Math.sin(rad)
  return new Float64Array([c,s,0,0, -s,c,0,0, 0,0,1,0, 0,0,0,1])
}

function applyMatPoint(m, x, y, z) {
  return [
    m[0] * x + m[4] * y + m[8] * z + m[12],
    m[1] * x + m[5] * y + m[9] * z + m[13],
    m[2] * x + m[6] * y + m[10] * z + m[14],
  ]
}

function applyMatDir(m, x, y, z) {
  const nx = m[0] * x + m[4] * y + m[8] * z
  const ny = m[1] * x + m[5] * y + m[9] * z
  const nz = m[2] * x + m[6] * y + m[10] * z
  const len = Math.hypot(nx, ny, nz) || 1
  return [nx / len, ny / len, nz / len]
}

function countTriangles(doc) {
  let tris = 0
  for (const mesh of doc.getRoot().listMeshes()) {
    for (const prim of mesh.listPrimitives()) {
      const idx = prim.getIndices()
      if (idx) tris += idx.getCount() / 3
      else {
        const pos = prim.getAttribute('POSITION')
        if (pos) tris += pos.getCount() / 3
      }
    }
  }
  return Math.round(tris)
}

async function main() {
  const args = parseArgs(process.argv.slice(2))
  await MeshoptDecoder.ready
  await MeshoptEncoder.ready
  await MeshoptSimplifier.ready

  const io = new NodeIO()
    .registerExtensions(ALL_EXTENSIONS)
    .registerDependencies({
      'meshopt.decoder': MeshoptDecoder,
      'meshopt.encoder': MeshoptEncoder,
    })

  const doc = await io.read(args.input)
  const rawTris = countTriangles(doc)

  // Bake all node world matrices + user rotation directly into vertex attributes.
  const rotMat = mulMat4(
    rotYMat((args.yaw * Math.PI) / 180),
    mulMat4(
      rotXMat((args.rx * Math.PI) / 180),
      rotZMat((args.rz * Math.PI) / 180)
    )
  )

  const min = [Infinity, Infinity, Infinity]
  const max = [-Infinity, -Infinity, -Infinity]
  const processedPos = new Set()
  const processedNorm = new Set()

  for (const node of doc.getRoot().listNodes()) {
    const mesh = node.getMesh()
    if (!mesh) continue
    const world = new Float64Array(node.getWorldMatrix())
    const combined = mulMat4(rotMat, world)
    for (const prim of mesh.listPrimitives()) {
      const pos = prim.getAttribute('POSITION')
      if (pos && !processedPos.has(pos)) {
        processedPos.add(pos)
        const arr = new Float32Array(pos.getCount() * 3)
        for (let i = 0; i < pos.getCount(); i++) {
          const v = pos.getElement(i, [0, 0, 0])
          const [x, y, z] = applyMatPoint(combined, v[0], v[1], v[2])
          arr[i * 3] = x
          arr[i * 3 + 1] = y
          arr[i * 3 + 2] = z
          if (x < min[0]) min[0] = x
          if (y < min[1]) min[1] = y
          if (z < min[2]) min[2] = z
          if (x > max[0]) max[0] = x
          if (y > max[1]) max[1] = y
          if (z > max[2]) max[2] = z
        }
        pos.setArray(arr)
      }
      const norm = prim.getAttribute('NORMAL')
      if (norm && !processedNorm.has(norm)) {
        processedNorm.add(norm)
        const arr = new Float32Array(norm.getCount() * 3)
        for (let i = 0; i < norm.getCount(); i++) {
          const n = norm.getElement(i, [0, 0, 0])
          const [nx, ny, nz] = applyMatDir(combined, n[0], n[1], n[2])
          arr[i * 3] = nx
          arr[i * 3 + 1] = ny
          arr[i * 3 + 2] = nz
        }
        norm.setArray(arr)
      }
      const tan = prim.getAttribute('TANGENT')
      if (tan) prim.setAttribute('TANGENT', null)
    }
  }

  for (const node of doc.getRoot().listNodes()) {
    node.setTranslation([0, 0, 0])
    node.setRotation([0, 0, 0, 1])
    node.setScale([1, 1, 1])
  }

  const rawW = max[0] - min[0]
  const rawH = max[1] - min[1]
  const rawD = max[2] - min[2]
  let scale = 1
  if (args.height) scale = args.height / rawH
  else if (args.width) scale = args.width / rawW
  else if (args.depth) scale = args.depth / rawD
  else if (args.max) scale = args.max / Math.max(rawW, rawH, rawD)

  const cx = (min[0] + max[0]) / 2
  const cz = (min[2] + max[2]) / 2
  const baseY = min[1]

  const sx = scale * args.scaleX
  const sy = scale * args.scaleY
  const sz = scale * args.scaleZ

  for (const pos of processedPos) {
    const arr = pos.getArray()
    for (let i = 0; i < arr.length; i += 3) {
      arr[i] = (arr[i] - cx) * sx
      arr[i + 1] = (arr[i + 1] - baseY) * sy
      arr[i + 2] = (arr[i + 2] - cz) * sz
    }
    pos.setArray(arr)
  }

  if (args.scaleX !== 1 || args.scaleY !== 1 || args.scaleZ !== 1) {
    for (const norm of processedNorm) {
      const arr = norm.getArray()
      for (let i = 0; i < arr.length; i += 3) {
        const nx = arr[i] / args.scaleX
        const ny = arr[i + 1] / args.scaleY
        const nz = arr[i + 2] / args.scaleZ
        const len = Math.hypot(nx, ny, nz) || 1
        arr[i] = nx / len
        arr[i + 1] = ny / len
        arr[i + 2] = nz / len
      }
      norm.setArray(arr)
    }
  }

  const finalSize = [
    +(rawW * sx).toFixed(2),
    +(rawH * sy).toFixed(2),
    +(rawD * sz).toFixed(2),
  ]

  await Promise.all(
    doc.getRoot().listTextures().map(async (tex) => {
      const img = tex.getImage()
      if (!img) return
      const buf = await sharp(Buffer.from(img))
        .resize(args.texSize, args.texSize, { fit: 'inside', withoutEnlargement: true })
        .webp({ quality: args.quality, effort: 6 })
        .toBuffer()
      tex.setImage(new Uint8Array(buf))
      tex.setMimeType('image/webp')
    })
  )
  doc.createExtension(EXTTextureWebP).setRequired(true)

  await doc.transform(dedup(), weld())
  if (args.targetTris > 0 && rawTris > args.targetTris) {
    const ratio = Math.max(0.05, Math.min(1, args.targetTris / rawTris))
    await doc.transform(
      simplify({
        simplifier: MeshoptSimplifier,
        ratio,
        error: args.error,
        lockBorder: true,
      })
    )
  }
  await doc.transform(
    prune(),
    meshopt({ encoder: MeshoptEncoder, level: 'medium' })
  )

  const finalTris = countTriangles(doc)
  fs.mkdirSync(path.dirname(args.output), { recursive: true })
  const glb = await io.writeBinary(doc)
  fs.writeFileSync(args.output, glb)
  const bytes = glb.byteLength
  const sha256 = crypto.createHash('sha256').update(glb).digest('hex')

  console.log(
    JSON.stringify({
      input: args.input,
      output: args.output,
      raw_triangles: rawTris,
      triangles: finalTris,
      size_m: finalSize,
      bytes,
      sha256,
    })
  )
}

main().catch((err) => {
  console.error(err)
  process.exit(1)
})
