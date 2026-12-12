import assert from 'node:assert/strict'
import { weldPrimitive } from '@gltf-transform/functions'
import sharp from 'sharp'

function appendStrap(panel, strap, followers, cloth) {
  const offset = panel.getAttribute('POSITION').getCount()
  const { columns, rows } = cloth
  const position = strap.getAttribute('POSITION')
  const vertices = rows * 3 * 2
  assert.equal(position.getCount(), vertices)
  for (let i = 0; i < vertices; i++) {
    if (i % 3 === 1) continue
    const point = position.getElement(i, [])
    const flare = Math.min(1, Math.max(0, (1.08 - point[1]) / 0.12))
    point[0] += Math.sign(point[0]) * 0.013 * flare
    point[2] += 0.028 * flare
    position.setElement(i, point)
    const row = Math.floor(i / 3) % rows
    followers.push((row + 1) * columns - 1)
  }
  // Cloth vertices must stay in row order through mesh compression.
  for (const semantic of panel.listSemantics()) {
    const attr = panel.getAttribute(semantic)
    const a = attr.getArray()
    const b = strap.getAttribute(semantic).getArray()
    const edges = b.filter((_, i) => Math.floor(i / attr.getElementSize()) % 3 !== 1)
    attr.setArray(new a.constructor([...a, ...edges]))
  }
  const faces = [...panel.getIndices().getArray()]
  const indices = strap
    .getIndices()
    .getArray()
    .map((i) => offset + Math.floor(i / 3) * 2 + Number(i % 3 === 2))
  for (let i = 0; i < indices.length; i += 3) {
    const [a, b, c] = indices.subarray(i, i + 3)
    if (a !== b && a !== c && b !== c) faces.push(a, b, c)
  }
  panel.getIndices().setArray(new Uint32Array(faces))
}

export async function optimizeBarbarianPants(document) {
  const root = document.getRoot()
  const nodes = new Map(root.listNodes().map((node) => [node.getName(), node]))
  if (!nodes.has('barbarian_strap_left_0')) return
  const limits = new Map()
  const material = root.listMaterials().find((m) => m.getName() === 'Barbarian fur')
  const fur = material.getBaseColorTexture()
  const leather = root.listTextures().find((t) => t.getName() === 'barbarian_leather')
  const tile = (texture, height) =>
    sharp(texture.getImage()).resize(256, height, { fit: 'fill' }).png().toBuffer()
  const [furTile, leatherTile] = await Promise.all([tile(fur, 256), tile(leather, 128)])
  const atlas = await sharp({
    create: { width: 256, height: 384, channels: 3, background: 'black' },
  })
    .composite([
      { input: furTile, top: 0, left: 0 },
      { input: leatherTile, top: 256, left: 0 },
    ])
    .removeAlpha()
    .png()
    .toBuffer()
  fur.setName('fur_and_leather').setImage(atlas)
  for (const mesh of root.listMeshes()) {
    for (const prim of mesh.listPrimitives()) {
      const texture = prim.getMaterial().getBaseColorTexture()
      if (texture !== fur && texture !== leather) {
        const surface = prim.getMaterial()
        limits.set(surface.getNormalTexture(), 256)
        limits.set(surface.getMetallicRoughnessTexture(), 128)
        weldPrimitive(prim, { overwrite: true })
        continue
      }
      const uv = prim.getAttribute('TEXCOORD_0').getArray()
      for (let i = 1; i < uv.length; i += 2)
        uv[i] = (texture === fur ? 4 + uv[i] * 248 : 260 + uv[i] * 120) / 384
      prim.setMaterial(material)
    }
  }
  for (const side of ['left', 'right']) {
    const node = nodes.get('barbarian_pelt_' + side)
    const mesh = node.getMesh()
    const physics = node.getExtras().pelt_physics
    const panel = mesh.listPrimitives()[0]
    const followers = []
    for (const i of [0, 1]) {
      const strap = nodes.get('barbarian_strap_' + side + '_' + i)
      appendStrap(panel, strap.getMesh().listPrimitives()[0], followers, physics.cloth)
      strap.dispose()
    }
    physics.cloth.followers = followers
    mesh.setExtras({ ...mesh.getExtras(), pelt_physics: physics })
  }
  return limits
}
