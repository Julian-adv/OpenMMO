import * as THREE from 'three'
import {
  MeshStandardNodeMaterial,
  NodeMaterial,
  QuadMesh,
  RenderTarget,
  type WebGPURenderer,
} from 'three/webgpu'
import {
  attribute,
  color,
  float,
  frontFacing,
  int,
  normalMap,
  texture,
  uv,
  vec2,
  vec3,
  vec4,
} from 'three/tsl'
import { getMaxTextureSize } from '../stores/graphicsSettings'
import { shrinkUnsentBitmap, unsentBitmap } from './gltfCache'

const LAYER_SIZE = 512
const LAYER_STEP = 32
/** A layer index travels as one normalized byte. */
const MAX_LAYERS = 256

type Standard = THREE.MeshStandardMaterial
type Sources = (THREE.Texture | null)[]
const sampleOf = (source: THREE.Texture) => texture(source, uv())
type Sample = ReturnType<typeof sampleOf>
/** Layers of a material: its colour map, and its packed relief and ORM maps. */
export type PartLayers = { color: number; surface: number }

function pixel(r: number, g: number, b: number) {
  const result = new THREE.DataTexture(new Uint8Array([r, g, b, 255]), 1, 1)
  result.needsUpdate = true
  return result
}

/** A growing 2D array texture filled by drawing source textures into layers;
 *  layer 0 holds the blanks. */
class LayerArray {
  readonly sample: Sample
  private target: RenderTarget
  private capacity = LAYER_STEP
  private readonly taken = new Map<
    string,
    { layer: number; users: number; sources: Sources }
  >()
  private readonly free: number[] = []
  private next = 1
  private stale = false
  private readonly inputs: Sample[]
  private readonly quad: QuadMesh

  constructor(
    private readonly renderer: WebGPURenderer,
    private readonly size: number,
    private readonly colorSpace: THREE.ColorSpace,
    private readonly blanks: THREE.Texture[],
    compose: (inputs: Sample[]) => NonNullable<NodeMaterial['fragmentNode']>
  ) {
    this.inputs = blanks.map(sampleOf)
    const blit = new NodeMaterial()
    blit.fragmentNode = compose(this.inputs)
    this.quad = new QuadMesh(blit)
    this.target = this.create()
    this.sample = sampleOf(this.target.texture)
  }

  private create() {
    const target = new RenderTarget(this.size, this.size, {
      depth: this.capacity,
      depthBuffer: false,
      generateMipmaps: true,
      minFilter: THREE.LinearMipmapLinearFilter,
      magFilter: THREE.LinearFilter,
      wrapS: THREE.RepeatWrapping,
      wrapT: THREE.RepeatWrapping,
      colorSpace: this.colorSpace,
    })
    // The first draw allocates the mip chain; later ones leave it to `flush`.
    this.paint(target, 0, [])
    target.texture.generateMipmaps = false
    return target
  }

  private paint(target: RenderTarget, layer: number, sources: Sources) {
    // An unsent bitmap goes through a throwaway texture, so the full-size
    // original never takes GPU memory for a part that is only drawn merged.
    const temporary: THREE.Texture[] = []
    this.inputs.forEach((input, i) => {
      const map = sources[i]
      const image = map && unsentBitmap(map)
      if (!map || !image) return (input.value = map ?? this.blanks[i])
      const copy = new THREE.Texture(image)
      copy.colorSpace = map.colorSpace
      copy.flipY = false
      copy.minFilter = THREE.LinearMipmapLinearFilter
      copy.needsUpdate = true
      temporary.push(copy)
      input.value = copy
    })
    const renderer = this.renderer
    const previous = renderer.getRenderTarget()
    renderer.setRenderTarget(target, layer)
    this.quad.render(renderer)
    renderer.setRenderTarget(previous)
    for (const copy of temporary) copy.dispose()
    for (const map of sources) if (map) void shrinkUnsentBitmap(map, this.size)
    if (this.stale) return
    this.stale = true
    queueMicrotask(() => this.flush())
  }

  /** Three would rebuild every layer's mips after each draw; do it once. */
  private flush() {
    this.stale = false
    ;(
      this.renderer.backend as unknown as {
        generateMipmaps(texture: THREE.Texture): void
      }
    ).generateMipmaps(this.target.texture)
  }

  /** -1 when the array cannot grow any further. */
  acquire(key: string, sources: Sources): number {
    const known = this.taken.get(key)
    if (known) {
      known.users++
      return known.layer
    }
    let layer = this.free.pop()
    if (layer === undefined) {
      if (this.next >= this.capacity) {
        if (this.capacity >= MAX_LAYERS) return -1
        this.target.dispose()
        this.capacity = Math.min(MAX_LAYERS, this.capacity + LAYER_STEP)
        this.target = this.create()
        this.sample.value = this.target.texture
        for (const entry of this.taken.values())
          this.paint(this.target, entry.layer, entry.sources)
      }
      layer = this.next++
    }
    this.taken.set(key, { layer, users: 1, sources })
    this.paint(this.target, layer, sources)
    return layer
  }

  release(key: string) {
    const known = this.taken.get(key)
    if (!known || --known.users > 0) return
    this.taken.delete(key)
    this.free.push(known.layer)
  }
}

const ormOf = (material: Standard) =>
  material.roughnessMap ?? material.metalnessMap
const surfaceKey = (material: Standard) =>
  `${material.normalMap?.uuid ?? ''}|${ormOf(material)?.uuid ?? ''}`

/** What the merged material cannot reproduce stays on its own mesh. */
export function plainPartMaterial(mesh: THREE.Mesh): Standard | null {
  const material = mesh.material
  if (Array.isArray(material)) return null
  const standard = material as Standard
  if (
    !standard.isMeshStandardMaterial ||
    (material as { isNodeMaterial?: boolean }).isNodeMaterial ||
    standard.side === THREE.BackSide ||
    standard.transparent ||
    standard.alphaTest > 0 ||
    standard.emissiveMap ||
    standard.emissive.getHex() !== 0 ||
    standard.aoMap ||
    standard.envMap ||
    (standard.metalnessMap &&
      standard.metalnessMap !== standard.roughnessMap) ||
    !mesh.geometry.getAttribute('normal')
  )
    return null
  for (const map of [standard.map, standard.normalMap, ormOf(standard)])
    if (map && map.channel !== 0) return null
  return standard
}

/** One layer per outfit texture in two 2D arrays, so every plain part of every
 *  character shares a single material. The surface array packs the relief in
 *  red and green with roughness in blue and metalness in alpha. */
export class PartTextureArrays {
  readonly material: MeshStandardNodeMaterial
  private readonly colors: LayerArray
  private readonly surfaces: LayerArray

  constructor(renderer: WebGPURenderer) {
    const size = Math.min(LAYER_SIZE, getMaxTextureSize() ?? LAYER_SIZE)
    const white = pixel(255, 255, 255)
    this.colors = new LayerArray(
      renderer,
      size,
      THREE.SRGBColorSpace,
      [white],
      ([map]) => map
    )
    this.surfaces = new LayerArray(
      renderer,
      size,
      THREE.NoColorSpace,
      [pixel(128, 128, 255), white],
      ([relief, orm]) => vec4(relief.r, relief.g, orm.g, orm.b)
    )

    const data = attribute('partData', 'vec4')
    const tint = attribute('partColor', 'vec4')
    const extra = attribute('partExtra', 'vec4')
    const layer = (value: typeof data.x) => int(value.mul(255).add(0.5))
    const map = this.colors.sample.depth(layer(data.x))
    const surface = this.surfaces.sample.depth(layer(data.y))
    const slope = surface.rg.mul(2).sub(1)
    const up = float(1).sub(slope.dot(slope)).max(0).sqrt()
    const material = new MeshStandardNodeMaterial({ side: THREE.DoubleSide })
    material.colorNode = map.rgb.mul(tint.rgb)
    material.roughnessNode = surface.b.mul(data.z)
    material.metalnessNode = surface.a.mul(data.w)
    // Merged parts carry no tangents, so the map is read in the derivative
    // frame, whose green axis is flipped.
    material.normalNode = normalMap(
      vec3(surface.rg, up.mul(0.5).add(0.5)),
      vec2(extra.x, extra.x.negate())
    )
    material.maskNode = frontFacing.or(extra.y.lessThan(0.5))
    this.material = material
    merged.add(material)
  }

  /** Takes the layers holding `material`'s maps; null when the arrays are full. */
  acquire(material: Standard): PartLayers | null {
    const map = material.map
    const relief = material.normalMap
    const orm = ormOf(material)
    const colorLayer = map ? this.colors.acquire(map.uuid, [map]) : 0
    if (colorLayer < 0) return null
    const surfaceLayer =
      relief || orm
        ? this.surfaces.acquire(surfaceKey(material), [relief, orm])
        : 0
    if (surfaceLayer < 0) {
      if (map) this.colors.release(map.uuid)
      return null
    }
    return { color: colorLayer, surface: surfaceLayer }
  }

  release(material: Standard) {
    if (material.map) this.colors.release(material.map.uuid)
    if (material.normalMap || ormOf(material))
      this.surfaces.release(surfaceKey(material))
  }
}

const arrays = new WeakMap<WebGPURenderer, PartTextureArrays>()
const merged = new WeakSet<THREE.Material>()

export function partTextureArrays(renderer: WebGPURenderer) {
  let result = arrays.get(renderer)
  if (!result) arrays.set(renderer, (result = new PartTextureArrays(renderer)))
  return result
}

/** Grey rock for a merged body, keeping its relief; null for other materials. */
export function stonePartMaterial(
  material: THREE.Material,
  tint: THREE.Color
): THREE.Material | null {
  if (!merged.has(material)) return null
  const copy = (material as MeshStandardNodeMaterial).clone()
  copy.colorNode = color(tint)
  copy.roughnessNode = float(1)
  copy.metalnessNode = float(0)
  return copy
}
