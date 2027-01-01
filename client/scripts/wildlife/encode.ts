import {
  Document,
  NodeIO,
  TextureInfo,
  VertexLayout,
  type GLTF,
  type TypedArray,
} from '@gltf-transform/core'
import {
  EXTMeshoptCompression,
  EXTTextureWebP,
  KHRMeshQuantization,
} from '@gltf-transform/extensions'
import { MeshoptEncoder } from 'meshoptimizer'
import { encodeTextures } from './textures'
import { getMonsterDef } from '../../src/lib/data/monsterDefs'
import type { Texture } from 'three'
import { species, type Species } from './models'
import { buildModel } from './wildlife'

const io = new NodeIO()
  .registerExtensions([
    EXTMeshoptCompression,
    EXTTextureWebP,
    KHRMeshQuantization,
  ])
  .registerDependencies({ 'meshopt.encoder': MeshoptEncoder })
  .setVertexLayout(VertexLayout.SEPARATE)

type Model = ReturnType<typeof buildModel> & { kind: Species }

export async function* encodeWildlife() {
  await MeshoptEncoder.ready
  const coats = new Map<Texture, Model[]>()
  for (const kind of species) {
    const def = getMonsterDef(kind)
    if (def?.model !== `wildlife/${kind}.glb`)
      throw new Error(`Missing model for ${kind}`)
    const model = { kind, ...buildModel(kind, def) }
    const map = model.mesh.material.map!
    const group = coats.get(map)
    if (group) group.push(model)
    else coats.set(map, [model])
  }
  for (const group of coats.values()) {
    const images = await encodeTextures(
      group.map(({ mesh }) => mesh.geometry),
      group[0].mesh.material
    )
    for (const model of group)
      yield { model, bytes: await encode(model, images) }
  }
}

function encode({ kind, mesh, animations }: Model, images: Uint8Array[]) {
  const doc = new Document()
  doc.createExtension(EXTMeshoptCompression).setRequired(true)
  doc.createExtension(EXTTextureWebP).setRequired(true)
  doc.createExtension(KHRMeshQuantization).setRequired(true)
  const buffer = doc.createBuffer()
  const accessor = (type: GLTF.AccessorType, data: TypedArray) =>
    doc.createAccessor().setType(type).setArray(data).setBuffer(buffer)
  const [base, normal, roughness] = images.map((image) =>
    doc.createTexture().setMimeType('image/webp').setImage(image)
  )
  const {
    position,
    normal: normals,
    color,
    uv,
    skinIndex,
    skinWeight,
  } = mesh.geometry.attributes
  // glTF limits COLOR_0 to [0, 1]. Restore the linear multiplier on load.
  const colorScale = Math.max(1, ...color.array)
  const colors = Uint16Array.from(color.array, (v) =>
    Math.round((65535 * v) / colorScale)
  )
  const coords = Uint16Array.from(uv.array, (v) => Math.round(65535 * v))
  const directions = Int16Array.from(normals.array, (v) =>
    Math.round(32767 * v)
  )
  const material = doc
    .createMaterial()
    .setMetallicFactor(0)
    .setBaseColorTexture(base)
    .setNormalTexture(normal)
    .setMetallicRoughnessTexture(roughness)
    .setExtras({ wildlifeColorScale: colorScale })
  const clamp = TextureInfo.WrapMode.CLAMP_TO_EDGE
  for (const info of [
    material.getBaseColorTextureInfo(),
    material.getNormalTextureInfo(),
    material.getMetallicRoughnessTextureInfo(),
  ])
    info!.setWrapS(clamp).setWrapT(clamp)

  // The two joint weights must still add up to one after rounding.
  const weights = new Uint16Array(skinWeight.array.length)
  for (let i = 0; i < weights.length; i += 4) {
    weights[i] = Math.round(65535 * skinWeight.array[i])
    weights[i + 1] = 65535 - weights[i]
  }
  const joints = Uint8Array.from(skinIndex.array, (j, i) =>
    weights[i] ? j : 0
  )
  const primitive = doc
    .createPrimitive()
    .setMaterial(material)
    .setIndices(
      accessor('SCALAR', Uint16Array.from(mesh.geometry.index!.array))
    )
    .setAttribute(
      'POSITION',
      accessor('VEC3', Float32Array.from(position.array))
    )
    .setAttribute('NORMAL', accessor('VEC3', directions).setNormalized(true))
    .setAttribute('TEXCOORD_0', accessor('VEC2', coords).setNormalized(true))
    .setAttribute('COLOR_0', accessor('VEC3', colors).setNormalized(true))
    .setAttribute('JOINTS_0', accessor('VEC4', joints))
    .setAttribute('WEIGHTS_0', accessor('VEC4', weights).setNormalized(true))
  const root = doc
    .createNode(kind)
    .setMesh(doc.createMesh().addPrimitive(primitive))
  doc.createScene().addChild(root)
  const { bones, boneInverses } = mesh.skeleton
  const inverse = new Float32Array(boneInverses.flatMap((m) => m.elements))
  const skin = doc
    .createSkin()
    .setInverseBindMatrices(accessor('MAT4', inverse))
  root.setSkin(skin)
  const nodes = new Map<string, typeof root>()
  for (const bone of bones) {
    const node = doc
      .createNode(bone.name)
      .setTranslation(bone.position.toArray())
    nodes.set(bone.name, node)
    skin.addJoint(node)
    if (bone.parent === mesh) {
      root.addChild(node)
      skin.setSkeleton(node)
    } else nodes.get(bone.parent!.name)!.addChild(node)
  }

  for (const clip of animations) {
    if (!clip.validate()) throw new Error(`Invalid ${kind} clip: ${clip.name}`)
    const animation = doc.createAnimation(clip.name)
    const timeline = new Map<string, ReturnType<typeof accessor>>()
    for (const track of clip.tracks) {
      const [name, property] = track.name.split('.')
      const path =
        property === 'quaternion'
          ? 'rotation'
          : property === 'position'
            ? 'translation'
            : 'scale'
      const key = track.times.join(',')
      if (!timeline.has(key))
        timeline.set(key, accessor('SCALAR', track.times.slice()))
      const sampler = doc
        .createAnimationSampler()
        .setInput(timeline.get(key)!)
        .setOutput(
          accessor(path === 'rotation' ? 'VEC4' : 'VEC3', track.values.slice())
        )
      animation
        .addSampler(sampler)
        .addChannel(
          doc
            .createAnimationChannel()
            .setTargetNode(nodes.get(name)!)
            .setTargetPath(path)
            .setSampler(sampler)
        )
    }
  }
  return io.writeBinary(doc)
}
