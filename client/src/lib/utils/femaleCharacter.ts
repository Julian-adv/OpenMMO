import * as THREE from 'three'
import { clone } from 'three/examples/jsm/utils/SkeletonUtils.js'
import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
import type {
  ArmorEquipment,
  CharacterAppearance,
} from '../network/networkTypes'
import { getItemDef } from '../data/itemDefs'
import { disposeGLTFResources, evictGLB, loadGLB, retainGLB } from './gltfCache'
import {
  MODULAR_FEMALE_DIRECTORY,
  MODULAR_FEMALE_MODEL_PATH,
  MODULAR_VALKYRIE_MODEL_PATH,
  MODULAR_FEMALE_RANGER_MODEL_PATH,
} from './modelPaths'
import {
  bindModularPart,
  prepareCharacterPart,
  skinnedParts,
} from './modularCharacter'
import { trimModularClothing } from './modularClothing'
import { femaleUnderwearColor } from './femaleUnderwearColor'
import { femaleOutfitMask } from './female-outfit-mask'
import { modularOutfitForArmor } from './modularEquipment'
import { attachValkyrieWings } from '../effects/valkyrie-wings'
import { fitFemaleHair } from './femaleHairFit'
import { fitFemaleHelmet } from './femaleHelmetFit'
import { neckPlaneMask, neckPlaneSlot } from './femaleNeckPlane'

const slots = ['top', 'bottom', 'boots', 'gloves', 'helmet'] as const
type Slot = (typeof slots)[number]
type Style =
  | 'plate'
  | 'barbarian'
  | 'rogue'
  | 'valkyrie'
  | 'caveman'
  | 'priest'
  | 'ranger'
  | 'bard'
  | 'ceremony'
  | 'shopkeeper'
  | 'innkeeper'
  | 'guard'
  | 'maid'
  | 'pink_maid'
  | 'navy_maid'
  | 'manager'
  | 'santa'
const prefixes: Record<Style, string> = {
  plate: '',
  barbarian: 'barbarian_',
  rogue: 'rogue_',
  valkyrie: 'valkyrie_',
  caveman: 'caveman_',
  priest: 'priest_',
  ranger: 'ranger_',
  bard: 'bard_',
  ceremony: 'ceremony_',
  shopkeeper: 'shopkeeper_',
  innkeeper: 'innkeeper_',
  guard: 'guard_',
  maid: 'maid_',
  pink_maid: 'pink_maid_',
  navy_maid: 'navy_maid_',
  manager: 'manager_',
  santa: 'santa_',
}
const styles = Object.keys(prefixes) as Style[]
const NO_HELMET_STYLES = [
  'rogue',
  'caveman',
  'ranger',
  'shopkeeper',
  'innkeeper',
  'pink_maid',
  'navy_maid',
  'manager',
] as const
type NoHelmetStyle = (typeof NO_HELMET_STYLES)[number]
const NO_HELMET_STYLE_SET = new Set<string>(NO_HELMET_STYLES)
const isNoHelmetStyle = (style: Style): style is NoHelmetStyle =>
  NO_HELMET_STYLE_SET.has(style)
type Helmet = Exclude<Style, NoHelmetStyle> | ItemHelmet
// Single-item helmets, loaded on first equip.
const ITEM_HELMETS = {
  brilliance: 'brilliance_helmet',
  blindfold: 'blindfold_helmet',
} as const
type ItemHelmet = keyof typeof ITEM_HELMETS
const isItemHelmet = (style: unknown): style is ItemHelmet =>
  typeof style === 'string' && style in ITEM_HELMETS
export type FemaleHair = Extract<
  CharacterAppearance['hair'],
  'bob' | 'long' | 'ponytail' | 'long_bangs' | 'long_wavy' | 'twintail'
>
export const FEMALE_HAIR_PARTS: Record<FemaleHair, string> = {
  bob: 'hair',
  long: 'valkyrie_hair',
  ponytail: 'ranger_hair',
  long_bangs: 'long_bangs_hair',
  long_wavy: 'long_wavy_hair',
  twintail: 'twintail_hair',
}
const HAIR_PART_NAMES = new Set([
  ...Object.values(FEMALE_HAIR_PARTS),
  'barbarian_hair',
])
export const isFemaleHair = (hair?: string): hair is FemaleHair =>
  !!hair && hair in FEMALE_HAIR_PARTS
// Model-path variants of the shared body: parts always loaded, and the hair worn when none was chosen.
type Variant = { fixed: string[]; hair: FemaleHair }
const VARIANTS: Record<string, Variant> = {
  [MODULAR_VALKYRIE_MODEL_PATH]: {
    fixed: ['valkyrie_hair', 'valkyrie_wings'],
    hair: 'long',
  },
  [MODULAR_FEMALE_RANGER_MODEL_PATH]: {
    fixed: ['ranger_hair'],
    hair: 'ponytail',
  },
}
const variantOf = (names: string[]) =>
  Object.values(VARIANTS).find((variant) =>
    variant.fixed.every((name) => names.includes(name))
  )
// Styles loaded on first equip rather than with the character, and the slots each one has.
const LAZY_STYLES: Partial<Record<Style, readonly Slot[]>> = {
  valkyrie: slots,
  caveman: slots.filter((slot) => slot !== 'helmet'),
  priest: slots,
  ranger: slots.filter((slot) => slot !== 'helmet'),
  bard: slots,
  ceremony: slots,
  shopkeeper: ['top', 'bottom', 'boots'],
  innkeeper: ['top', 'bottom', 'boots'],
  guard: slots,
  maid: slots,
  pink_maid: slots.filter((slot) => slot !== 'helmet'),
  navy_maid: ['top', 'bottom', 'boots'],
  manager: ['top', 'bottom', 'boots'],
  santa: slots.filter((slot) => slot !== 'gloves'),
}
const partName = (style: Style, slot: Slot | 'hair') =>
  `${prefixes[style]}${slot}`
const slotPart = (style: Style | ItemHelmet | null, slot: Slot) =>
  isItemHelmet(style) ? ITEM_HELMETS[style] : style && partName(style, slot)
const lazyParts = new Set<string>([
  ...Object.values(ITEM_HELMETS),
  ...Object.entries(LAZY_STYLES).flatMap(([style, styleSlots]) =>
    styleSlots.map((slot) => partName(style as Style, slot))
  ),
])
export const FEMALE_PARTS = styles
  .filter((style) => !(style in LAZY_STYLES))
  .flatMap((style) =>
    (['hair', ...slots] as const)
      .filter(
        (slot) => style !== 'rogue' || (slot !== 'hair' && slot !== 'helmet')
      )
      .map((slot) => partName(style, slot))
  )
  .concat('rogue_garters')
// All equipped boots share the 30° foot rotation.
export const FEMALE_BOOTS_PARTS = ['boots']
export const SHARED_HEEL_GROUND = 'shared_heel'
export const FEMALE_GROUND_PARTS = [...FEMALE_BOOTS_PARTS, SHARED_HEEL_GROUND]
// Baked tracks carry [bare, ...boots] values; this property picks one per character.
export const FEMALE_BOOTS_PROPERTY = 'femaleBoots'
// glTF allows one channel per node and path, so boots values ship as companion animations.
export const femaleBootsClipName = (clip: string, boots: string) =>
  `${clip}|${FEMALE_BOOTS_PROPERTY}:${boots}`
const models = new Map<string, Promise<GLTF>>()
const packs = new Map<string, Promise<GLTF>>()
const pairedBaseClips = new WeakMap<GLTF, THREE.AnimationClip[]>()
// The close-up face parts and the assembled scenes holding their own copies of their geometry.
const closeupFaceParts = new Map<string, GLTF>()
const closeupScenes: THREE.Object3D[] = []
export const FEMALE_FACES = [
  'ranger',
  'chic',
  'elegant',
  'mature',
  'brigid',
] as const
export type FemaleFace = (typeof FEMALE_FACES)[number]
export const isFemaleFace = (face?: string | null): face is FemaleFace =>
  !!face && (FEMALE_FACES as readonly string[]).includes(face)
export const femaleFace = (face?: string): FemaleFace => {
  if (face === 'custom') return 'chic'
  if (face === 'elegant' || face === 'mature' || face === 'brigid') return face
  return 'ranger'
}
// Body triangles the face part replaces, and the body triangle each neck strip triangle stands in for.
interface FacePart {
  body_triangles: number
  hide_triangle_indices: number[]
  strip_source_triangles: number[]
}

function baseClips(base: GLTF): THREE.AnimationClip[] {
  let clips = pairedBaseClips.get(base)
  if (!clips) {
    clips = pairFemaleClips(base.scene, base.animations)
    pairedBaseClips.set(base, clips)
  }
  return clips
}

export function assembleFemaleCharacter(
  base: GLTF,
  sources: GLTF[],
  names = FEMALE_PARTS,
  face: 'default' | 'custom' | FemaleFace = 'default',
  facePart?: GLTF
): THREE.Group {
  const scene = clone(base.scene) as THREE.Group
  const variant = variantOf(names)
  scene.userData.female_hair = FEMALE_HAIR_PARTS[variant ? variant.hair : 'bob']
  markFemaleBase(base, scene, !!facePart)
  scene.userData.modular_character = true
  scene.userData.modular_face = face
  scene.userData.female_parts = {}
  for (const [i, name] of names.entries()) {
    scene.userData.female_parts[name] = sources[i].scene.userData
    const meshes = bindModularPart(scene, sources[i].scene)
    for (const mesh of meshes) {
      mesh.userData.female_part = name
      fitFemaleHair(mesh, face, name)
      mesh.visible = variant ? variant.fixed.includes(name) : name === 'hair'
    }
    if (name === 'valkyrie_wings') attachValkyrieWings(scene, meshes)
  }
  if (facePart) bindFemaleFacePart(scene, facePart)
  for (const mesh of skinnedParts(scene)) prepareCharacterPart(mesh)
  return scene
}

/** Flags the base body in `scene` (a copy of `base.scene`) and hides the default eyelashes for the custom face, which brings its own. */
export function markFemaleBase(
  base: GLTF,
  scene: THREE.Object3D,
  customFace: boolean
) {
  base.scene.traverse((node) => {
    const association = base.parser.associations.get(node)
    if (!(node instanceof THREE.SkinnedMesh) || association?.meshes !== 0)
      return
    const mesh = scene.getObjectByName(node.name)!
    if (association.primitives === 0) mesh.userData.female_body = true
    else mesh.visible = !customFace
  })
}

/** Binds a face part; `female_face_part` lists the body triangles it replaces. */
export function bindFemaleFacePart(scene: THREE.Object3D, facePart: GLTF) {
  const name: string = facePart.scene.userData.female_part
  scene.userData.female_face_name = name
  scene.userData.female_face_part = facePart.scene.userData.female_face_part
  for (const mesh of bindModularPart(scene, facePart.scene))
    mesh.userData.female_part = name
}

/** `closeup` for screens that frame the character large, `game` for players in the world. */
export type CharacterDetail = 'closeup' | 'game'
/** The game part has the same geometry with 512 maps: in the game view a head covers a few dozen pixels. */
export const femaleFacePartPath = (
  face: FemaleFace = 'ranger',
  detail: CharacterDetail = 'closeup'
) =>
  `${MODULAR_FEMALE_DIRECTORY}/face_${face}${detail === 'game' ? '_512' : ''}.glb`

export function loadFemaleCharacter(
  path = MODULAR_FEMALE_MODEL_PATH,
  detail: CharacterDetail = 'closeup',
  face: FemaleFace = 'ranger'
): Promise<GLTF> {
  const key = `${path}:${face}:${detail}`
  let pending = models.get(key)
  if (!pending) {
    const names = [...FEMALE_PARTS, ...(VARIANTS[path]?.fixed ?? [])]
    const facePath = femaleFacePartPath(face, detail)
    pending = Promise.all([
      loadGLB(MODULAR_FEMALE_MODEL_PATH),
      loadGLB(facePath),
      Promise.all(
        names.map((name) => loadGLB(`${MODULAR_FEMALE_DIRECTORY}/${name}.glb`))
      ),
    ])
      .then(([base, facePart, sources]) => {
        const scene = assembleFemaleCharacter(
          base,
          sources,
          names,
          face,
          facePart
        )
        if (detail === 'closeup') {
          closeupFaceParts.set(facePath, facePart)
          closeupScenes.push(scene)
        }
        return {
          ...base,
          scene,
          scenes: [scene],
          animations: baseClips(base),
        }
      })
      .catch((error) => {
        models.delete(key)
        throw error
      })
    models.set(key, pending)
  }
  return pending
}

/**
 * Frees the close-up face parts' GPU memory and cached copies. The selection screen and the game share
 * one renderer, so without this the 1024 maps stay in VRAM beside the game parts' 512 ones.
 * Call once no close-up character is on screen; the next close-up loads its part again.
 */
export function releaseFemaleCloseup(): void {
  for (const key of models.keys())
    if (key.endsWith(':closeup')) models.delete(key)
  for (const scene of closeupScenes.splice(0))
    for (const mesh of skinnedParts(scene))
      if (mesh.userData.female_part === scene.userData.female_face_name)
        mesh.geometry.dispose()
  for (const [path, facePart] of closeupFaceParts) {
    evictGLB(path)
    disposeGLTFResources(facePart)
  }
  closeupFaceParts.clear()
}

export function loadFemaleAnimationPack(path: string): Promise<GLTF> {
  let pending = packs.get(path)
  if (!pending) {
    pending = Promise.all([loadGLB(MODULAR_FEMALE_MODEL_PATH), loadGLB(path)])
      .then(([base, pack]) => ({
        ...pack,
        animations: pairFemaleClips(base.scene, pack.animations),
      }))
      .catch((error) => {
        packs.delete(path)
        throw error
      })
    packs.set(path, pending)
  }
  return pending
}

function canonical(values: Float32Array, offset: number, rest: number[]) {
  let dot = 0
  for (let i = 0; i < 4; i++) dot += values[offset + i] * rest[i]
  if (dot < 0) for (let i = 0; i < 4; i++) values[offset + i] *= -1
}

/** Zips each clip's companion boots animations into `<node>.femaleBoots` [bare, ...boots] tracks. */
function pairFemaleClips(
  scene: THREE.Object3D,
  clips: THREE.AnimationClip[]
): THREE.AnimationClip[] {
  const byName = new Map(clips.map((clip) => [clip.name, clip]))
  const companions = new Set(
    clips.flatMap((clip) =>
      FEMALE_GROUND_PARTS.map((boots) => femaleBootsClipName(clip.name, boots))
    )
  )
  return clips
    .filter((clip) => !companions.has(clip.name))
    .map((clip) => {
      const variants = FEMALE_BOOTS_PARTS.map((boots) => {
        const variant = byName.get(femaleBootsClipName(clip.name, boots))
        if (!variant) throw new Error(`부츠 보정 동작이 없습니다: ${clip.name}`)
        return variant
      })
      const tracks = clip.tracks.slice()
      for (const { name } of variants[0].tracks) {
        const index = tracks.findIndex((track) => track.name === name)
        const bare = tracks[index]
        const sources = variants.map((variant) =>
          variant.tracks.find((track) => track.name === name)
        )
        if (name === 'Hips.position') {
          const shared = byName.get(
            femaleBootsClipName(clip.name, SHARED_HEEL_GROUND)
          )
          sources.push(
            shared
              ? shared.tracks.find((track) => track.name === name)
              : sources[0]
          )
        }
        const width = sources.length + 1
        if (
          !bare ||
          sources.some((track) => track?.times.length !== bare.times.length)
        )
          throw new Error(`부츠 보정 트랙이 맞지 않습니다: ${name}`)
        const [node] = name.split('.')
        const size = bare.getValueSize()
        const rest =
          size === 4 ? scene.getObjectByName(node)!.quaternion.toArray() : []
        const values = new Float32Array(bare.values.length * width)
        for (let i = 0; i < bare.times.length; i++) {
          for (const [v, track] of [bare, ...sources].entries()) {
            const offset = (i * width + v) * size
            for (let j = 0; j < size; j++)
              values[offset + j] = track!.values[i * size + j]
            if (size === 4) canonical(values, offset, rest)
          }
        }
        tracks[index] = new THREE.KeyframeTrack(
          `${node}.${FEMALE_BOOTS_PROPERTY}`,
          bare.times,
          values
        )
      }
      return new THREE.AnimationClip(
        clip.name,
        clip.duration,
        tracks,
        clip.blendMode
      )
    })
}

type Outfit = Record<Exclude<Slot, 'helmet'>, Style | null> & {
  helmet: Helmet | null
}

interface FemaleState {
  mask: ReturnType<typeof femaleOutfitMask>
  refreshBoots: () => void
  underwearColor: ReturnType<typeof femaleUnderwearColor>
  equipped?: Outfit
  hair?: string
  hairMasks: Set<string>
}

const states = new WeakMap<THREE.Object3D, FemaleState>()
const partLoads = new WeakMap<THREE.Object3D, Map<string, Promise<void>>>()
const latest = new WeakMap<
  THREE.Object3D,
  { armor?: ArmorEquipment; hair?: FemaleHair }
>()
// Hair shown for a bob under each helmet; long hair and ponytails stay as chosen.
const HELMET_HAIR: Record<Helmet, string | null> = {
  plate: null,
  brilliance: null,
  blindfold: 'hair',
  barbarian: 'barbarian_hair',
  valkyrie: 'hair',
  priest: 'hair',
  bard: 'hair',
  ceremony: 'hair',
  guard: null,
  maid: 'hair',
  santa: 'hair',
}
// Helmets with a hood round the whole head: no hair shows under them, whatever its style.
const HOODED_HELMETS = new Set<Helmet>(['guard'])
const hairPart = (scene: THREE.Object3D, hair?: FemaleHair): string =>
  hair ? FEMALE_HAIR_PARTS[hair] : scene.userData.female_hair

function femaleScene(root: THREE.Object3D) {
  return root.userData.female_parts
    ? root
    : root.children.find((child) => child.userData.female_parts)
}

// PropertyMixer skips unchanged values, so a boots toggle re-applies the last values.
function installBootsSwitch(scene: THREE.Object3D, state: FemaleState) {
  const offsets = scene.userData.female_parts.boots.heel_pose
    .local_quaternion_offsets as Record<string, number[]>
  const targets: [THREE.Object3D, THREE.Vector3 | THREE.Quaternion, number][] =
    Object.keys(offsets).map((name) => {
      const bone = scene.getObjectByName(name)!
      return [bone, bone.quaternion, 4]
    })
  const hips = scene.getObjectByName('Hips')!
  targets.push([hips, hips.position, 3])
  const refreshes = targets.map(([node, target, size]) => {
    const width = size === 3 ? 3 : 2
    const values = new Float32Array(size * width)
    let ready = false
    const select = () => {
      if (!ready) return
      const boots = state.equipped?.boots
      const variant =
        boots && size === 3 && boots !== 'plate' ? 2 : Number(!!boots)
      target.fromArray(values, variant * size)
      if (target instanceof THREE.Quaternion) target.normalize()
    }
    Object.assign(node, {
      [FEMALE_BOOTS_PROPERTY]: {
        fromArray(array: ArrayLike<number>, offset: number) {
          for (let i = 0; i < values.length; i++) values[i] = array[offset + i]
          ready = true
          select()
        },
        toArray(array: number[], offset: number) {
          for (let v = 0; v < width; v++)
            target.toArray(array, offset + v * size)
          return array
        },
      },
    })
    return select
  })
  return () => refreshes.forEach((refresh) => refresh())
}

const ROGUE_LEATHER_MODELS = new Set([
  'armor/leather_armor.glb',
  'armor/leather_gloves.glb',
  'armor/leather_boots.glb',
])

const LAZY_STYLE_PREFIXES = (Object.keys(LAZY_STYLES) as Style[]).map(
  (style) => [style, `armor/${prefixes[style]}`] as const
)

const femaleStyle = (itemId: string | null | undefined): Style | null => {
  if (!itemId) return null
  const item = getItemDef(itemId)
  const model = item?.worldModel ?? ''
  if (model === 'armor/chain_mail.glb') return 'guard'
  const outfit = LAZY_STYLE_PREFIXES.find(([, prefix]) =>
    model.startsWith(prefix)
  )?.[0]
  if (outfit) return outfit
  if (model.startsWith('armor/rogue_') || ROGUE_LEATHER_MODELS.has(model))
    return 'rogue'
  return item?.material === 'leather' || model.startsWith('armor/barbarian_')
    ? 'barbarian'
    : 'plate'
}

const femaleHelmet = (itemId: string | null | undefined): Helmet | null => {
  const modular = modularOutfitForArmor({ head: itemId }).helmet
  if (isItemHelmet(modular)) return modular
  const style = femaleStyle(itemId)
  return style && isNoHelmetStyle(style) ? 'barbarian' : style
}

const partLeases = new WeakMap<THREE.Object3D, (() => void)[]>()

function bindLazyFemalePart(
  scene: THREE.Object3D,
  name: string
): Promise<void> {
  let loads = partLoads.get(scene)
  if (!loads) partLoads.set(scene, (loads = new Map()))
  let load = loads.get(name)
  if (!load) {
    const current = loads
    const url = `${MODULAR_FEMALE_DIRECTORY}/${name}.glb`
    const release = retainGLB(url)
    load = loadGLB(url, { leased: true }).then(
      (gltf) => {
        if (partLoads.get(scene) !== current) {
          release()
          return
        }
        let leased = partLeases.get(scene)
        if (!leased) partLeases.set(scene, (leased = []))
        leased.push(release)
        scene.userData.female_parts[name] = gltf.scene.userData
        for (const mesh of bindModularPart(scene, gltf.scene)) {
          mesh.userData.female_part = name
          fitFemaleHair(mesh, scene.userData.modular_face, name)
          mesh.visible = false
          prepareCharacterPart(mesh)
        }
        const state = states.get(scene)
        if (state && !HAIR_PART_NAMES.has(name))
          registerLazyPart(scene, state, name)
      },
      (error) => {
        release()
        current.delete(name)
        throw error
      }
    )
    loads.set(name, load)
  }
  return load
}

function registerLazyPart(
  scene: THREE.Object3D,
  state: FemaleState,
  name: string
) {
  registerBodyMask(scene, state.mask, name)
}

export const neckSlot = (name: string) => `${name}:neck`

const FEMALE_TABARD = 'guard_tabard'
export const MAID_GARTERS = {
  maid: 'maid_garters',
  pink_maid: 'pink_maid_garters',
  navy_maid: 'navy_maid_garters',
} as const
const isMaidGarterStyle = (
  style: Style | null
): style is keyof typeof MAID_GARTERS => !!style && style in MAID_GARTERS
const maidGarters = (outfit: Outfit) =>
  isMaidGarterStyle(outfit.bottom) && isMaidGarterStyle(outfit.boots)
    ? MAID_GARTERS[outfit.boots]
    : null

/** The guard tabard's meshes on a female body, bound on first use; null on
 *  any other body. They start hidden. */
export async function femaleTabardMeshes(
  root: THREE.Object3D
): Promise<THREE.SkinnedMesh[] | null> {
  const scene = femaleScene(root)
  if (!scene) return null
  await bindLazyFemalePart(scene, FEMALE_TABARD)
  return skinnedParts(scene).filter(
    (mesh) => mesh.userData.female_part === FEMALE_TABARD
  )
}

/** Registers an outfit's body mask and, on a custom face, the same cut on the neck strip that stands in for those body triangles. */
function registerBodyMask(
  scene: THREE.Object3D,
  mask: FemaleState['mask'],
  name: string
) {
  const meshes = skinnedParts(scene)
  const value = scene.userData.female_parts[name].body_mask
  if (!value) return
  mask.register(
    name,
    value,
    meshes.find((mesh) => mesh.userData.female_body)
  )
  const face: FacePart | undefined = scene.userData.female_face_part
  const neck = meshes.find((mesh) => mesh.userData.female_neck)
  if (!face || !neck) return
  mask.register(
    neckSlot(name),
    neckStripMask(face, value.hide_triangle_indices),
    neck
  )
  if (!value.neck_plane) return
  // A stand collar also cuts the face part's own neck, which no body mask reaches.
  const slots: string[] = []
  meshes
    .filter(
      (mesh) => mesh.userData.female_part === scene.userData.female_face_name
    )
    .forEach((mesh, i) => {
      const cut = neckPlaneMask(mask.source(mesh), value.neck_plane)
      if (!cut) return
      mask.register(neckPlaneSlot(name, i), cut, mesh)
      slots.push(neckPlaneSlot(name, i))
    })
  ;(scene.userData.female_neck_planes ??= {})[name] = slots
}

/** The cut a body mask makes on the neck strip that stands in for those body triangles. */
export function neckStripMask(
  face: Pick<FacePart, 'strip_source_triangles'>,
  hide: number[]
) {
  const hidden = new Set<number>(hide)
  return {
    mesh_index: 0,
    primitive_index: 0,
    primitive_triangles: face.strip_source_triangles.length,
    hide_triangle_indices: face.strip_source_triangles.flatMap((source, i) =>
      hidden.has(source) ? [i] : []
    ),
  }
}

function femaleOutfit(armor?: ArmorEquipment): Outfit {
  return {
    top: femaleStyle(armor?.chest),
    bottom: femaleStyle(armor?.pants),
    boots: femaleStyle(armor?.boots),
    gloves: femaleStyle(armor?.hands),
    helmet: femaleHelmet(armor?.head),
  }
}

export async function applyFemaleArmorAsync(
  root: THREE.Object3D,
  armor?: ArmorEquipment,
  hair?: FemaleHair
): Promise<boolean> {
  const scene = femaleScene(root)
  if (!scene) return false
  latest.set(scene, { armor, hair })
  const outfit = femaleOutfit(armor)
  const missing = slots.flatMap((slot) => {
    const name = slotPart(outfit[slot], slot)
    return name && lazyParts.has(name) && !scene.userData.female_parts[name]
      ? [name]
      : []
  })
  const hairName = hairPart(scene, hair)
  if (!scene.userData.female_parts[hairName]) missing.push(hairName)
  const garters = maidGarters(outfit)
  if (garters && !scene.userData.female_parts[garters]) missing.push(garters)
  if (missing.length) {
    await Promise.all(
      missing.map((name) =>
        bindLazyFemalePart(scene, name).catch((error) => {
          console.error(`Failed to load female part: ${name}`, error)
        })
      )
    )
    if (!latest.has(scene)) return true
  }
  const request = latest.get(scene)!
  return applyFemaleArmor(root, request.armor, request.hair)
}

export function applyFemaleArmor(
  root: THREE.Object3D,
  armor?: ArmorEquipment,
  hair?: FemaleHair
): boolean {
  const scene = femaleScene(root)
  if (!scene) return false
  const equipped = femaleOutfit(armor)
  const wanted = hairPart(scene, hair)
  const chosen = scene.userData.female_parts[wanted] ? wanted : 'hair'
  for (const slot of slots) {
    const name = slotPart(equipped[slot], slot)
    if (name && !scene.userData.female_parts[name]) equipped[slot] = null
  }
  let state = states.get(scene)
  if (
    state?.equipped &&
    state.hair === chosen &&
    slots.every((slot) => state!.equipped![slot] === equipped[slot])
  )
    return true
  const meshes = skinnedParts(scene)
  const part = (name: string) =>
    meshes.filter((mesh) => mesh.userData.female_part === name)
  if (!state) {
    const { female_parts } = scene.userData
    const body = meshes.find((mesh) => mesh.userData.female_body)!
    const underwearColor = femaleUnderwearColor(body)
    const mask = femaleOutfitMask()
    for (const style of styles)
      for (const slot of slots) {
        const name = partName(style, slot)
        if (female_parts[name]) registerBodyMask(scene, mask, name)
      }
    const face: FacePart | undefined = scene.userData.female_face_part
    if (face)
      mask.register(
        scene.userData.female_face_name,
        {
          mesh_index: 0,
          primitive_index: 0,
          primitive_triangles: face.body_triangles,
          hide_triangle_indices: face.hide_triangle_indices,
        },
        body
      )
    mask.register('sleeves', female_parts.gloves.sleeve_mask, part('top')[0])
    state = {
      mask,
      underwearColor,
      refreshBoots: () => {},
      hairMasks: new Set(),
    }
    for (const name of Object.values(ITEM_HELMETS))
      if (female_parts[name]) registerLazyPart(scene, state, name)
    state.refreshBoots = installBootsSwitch(scene, state)
    states.set(scene, state)
  }
  const { helmet } = equipped
  const shownHair =
    helmet && HOODED_HELMETS.has(helmet)
      ? null
      : chosen !== FEMALE_HAIR_PARTS.bob || !helmet
        ? chosen
        : HELMET_HAIR[helmet]
  for (const name of HAIR_PART_NAMES)
    for (const mesh of part(name)) mesh.visible = name === shownHair
  // Worn whole, the guard's skirt would lie over the mail it belongs under.
  for (const mesh of part('guard_bottom'))
    trimModularClothing(mesh, equipped.top === 'guard' && 'female_guard_skirt')
  const shown: Record<string, boolean> = {
    sleeves: equipped.top === 'plate' && equipped.gloves === 'plate',
  }
  // Hair a helmet hides, brushed by hand in the female preview.
  const helmetName = slotPart(helmet, 'helmet')
  const hairMask =
    helmetName &&
    shownHair &&
    scene.userData.female_parts[helmetName]?.hair_masks?.[shownHair]
  if (helmetName)
    for (const mesh of part(helmetName))
      fitFemaleHelmet(mesh, helmetName, shownHair)
  const hairKey = hairMask && `${helmetName}:${shownHair}`
  const [hairMesh] = shownHair ? part(shownHair) : []
  if (hairKey && hairMesh && !state.hairMasks.has(hairKey)) {
    state.mask.register(hairKey, hairMask, hairMesh)
    state.hairMasks.add(hairKey)
  }
  for (const key of state.hairMasks) shown[key] = key === hairKey
  for (const style of styles)
    for (const slot of slots) {
      const name = partName(style, slot)
      if (!scene.userData.female_parts[name]) continue
      shown[name] = equipped[slot] === style
      for (const mesh of part(name)) mesh.visible = shown[name]
    }
  for (const [style, name] of Object.entries(ITEM_HELMETS)) {
    if (!scene.userData.female_parts[name]) continue
    shown[name] = helmet === style
    for (const mesh of part(name)) mesh.visible = shown[name]
  }
  for (const mesh of part('rogue_garters'))
    mesh.visible = equipped.bottom === 'rogue' && equipped.boots === 'rogue'
  for (const name of Object.values(MAID_GARTERS))
    for (const mesh of part(name)) mesh.visible = name === maidGarters(equipped)
  if (scene.userData.female_face_part) {
    shown[scene.userData.female_face_name] = true
    for (const name of Object.keys(shown))
      if (scene.userData.female_parts[name]?.body_mask) {
        shown[neckSlot(name)] = shown[name]
        for (const slot of scene.userData.female_neck_planes?.[name] ?? [])
          shown[slot] = shown[name]
      }
  }
  state.mask.setEquippedAll(shown)
  state.underwearColor(
    equipped.bottom === 'rogue',
    equipped.bottom === 'caveman',
    equipped.bottom === 'plate'
  )
  const bootsChanged = state.equipped?.boots !== equipped.boots
  state.equipped = equipped
  state.hair = chosen
  if (bootsChanged) state.refreshBoots()
  return true
}

export const FEMALE_SEATED_SKIRTS = [
  'maid',
  'pink_maid',
  'navy_maid',
  'santa',
  'ceremony',
] as const
// Skirts that also ship standing idle arm overrides in sit_skirt.glb.
export const FEMALE_STANDING_IDLE_SKIRTS = ['navy_maid'] as const
export const femaleSeatedSkirtClipName = (clip: string, skirt: string) =>
  `${clip}@${skirt}`

let seatedSkirtClips: Promise<Map<string, THREE.AnimationClip>> | undefined
let loadedSkirtClips: Map<string, THREE.AnimationClip> | undefined

/** Seated leg-cross clips shared by all `modular_female` characters. */
export const loadFemaleSeatedCrossClips = () =>
  loadFemaleAnimationPack(
    `${MODULAR_FEMALE_DIRECTORY}/animations/sit_cross.glb`
  ).then((pack) => pack.animations)

/** Skirt-specific seated and standing idle clips, keyed by `femaleSeatedSkirtClipName`. */
export function loadFemaleSeatedSkirtClips(): Promise<
  Map<string, THREE.AnimationClip>
> {
  seatedSkirtClips ??= loadFemaleAnimationPack(
    `${MODULAR_FEMALE_DIRECTORY}/animations/sit_skirt.glb`
  )
    .then((pack) => {
      const clips = new Map(
        pack.animations.map((source) => {
          const clip = source.clone()
          clip.name = source.name.slice(0, source.name.indexOf('@'))
          return [source.name, clip]
        })
      )
      loadedSkirtClips = clips
      return clips
    })
    .catch((error) => {
      seatedSkirtClips = undefined
      throw error
    })
  return seatedSkirtClips
}

export async function ensureFemaleSeatedSkirtClips(): Promise<boolean> {
  if (loadedSkirtClips) return true
  try {
    await loadFemaleSeatedSkirtClips()
    return true
  } catch (error) {
    console.error('Failed to load skirt clips', error)
    return false
  }
}

export const hasFemaleSeatedSkirtClips = () => !!loadedSkirtClips

/** The worn skirt whose seated clips replace the shared ones, if any. */
export function femaleSeatedSkirt(root: THREE.Object3D): string | undefined {
  const scene = femaleScene(root)
  const bottom = scene && states.get(scene)?.equipped?.bottom
  return bottom && (FEMALE_SEATED_SKIRTS as readonly string[]).includes(bottom)
    ? bottom
    : undefined
}

/** The worn skirt that ships standing idle overrides in `sit_skirt.glb`, if any. */
export function femaleIdleSkirt(root: THREE.Object3D): string | undefined {
  const skirt = femaleSeatedSkirt(root)
  return skirt &&
    (FEMALE_STANDING_IDLE_SKIRTS as readonly string[]).includes(skirt)
    ? skirt
    : undefined
}

export function femaleSeatedSkirtClip(
  root: THREE.Object3D | null | undefined,
  name: string,
  fallbackSkirt?: string
): THREE.AnimationClip | undefined {
  const skirt = (root && femaleSeatedSkirt(root)) ?? fallbackSkirt
  return skirt
    ? loadedSkirtClips?.get(femaleSeatedSkirtClipName(name, skirt))
    : undefined
}

export function disposeFemaleCharacter(root: THREE.Object3D) {
  const scene = femaleScene(root)
  if (!scene) return
  const state = states.get(scene)
  state?.mask.dispose()
  state?.underwearColor.dispose()
  states.delete(scene)
  partLoads.delete(scene)
  const leased = partLeases.get(scene)
  if (leased) {
    for (const release of leased) release()
    partLeases.delete(scene)
  }
  latest.delete(scene)
}
