import * as THREE from 'three'
import { describe, expect, it, vi } from 'vitest'
import {
  BARBARIAN_MODULAR_OUTFIT,
  DEFAULT_MODULAR_OUTFIT,
  KNIGHT_MODULAR_OUTFIT,
  applyModularFingerPose,
  bindModularFace,
  bindModularPart,
  modularAnimationClips,
  parseModularHandProfile,
  modularSwordTracks,
  poseModularSword,
  prepareCharacterPart,
  showModularOutfit,
  skinnedParts,
  type ModularHandProfile,
} from './modularCharacter'

function rig(id = 'test-rig', height = 1) {
  const root = new THREE.Group()
  root.userData.rig_id = id
  const bone = new THREE.Bone()
  bone.name = 'Hips'
  bone.position.y = height
  root.add(bone)
  const geometry = new THREE.BufferGeometry()
  geometry.setAttribute(
    'position',
    new THREE.Float32BufferAttribute([0, height, 0], 3)
  )
  geometry.setAttribute(
    'skinIndex',
    new THREE.Uint16BufferAttribute([0, 0, 0, 0], 4)
  )
  geometry.setAttribute(
    'skinWeight',
    new THREE.Float32BufferAttribute([1, 0, 0, 0], 4)
  )
  const mesh: THREE.SkinnedMesh = new THREE.SkinnedMesh(
    geometry,
    new THREE.MeshBasicMaterial()
  )
  root.add(mesh)
  root.updateMatrixWorld(true)
  mesh.bind(new THREE.Skeleton([bone]))
  return { root, bone, mesh }
}

const profile: ModularHandProfile = {
  rig_id: 'test-rig',
  iron_sword: { position: [0, 0.05, -0.03], quaternion: [0, 0, 0, 1] },
  finger_pose_sources: { walk: { RightHandPinky1: 'RightHandRing1' } },
}

it('culls character parts outside a shadow face while allowing animated poses', () => {
  const { root, mesh } = rig()
  prepareCharacterPart(mesh)
  const camera = new THREE.PerspectiveCamera(90, 1, 0.1, 25)
  const face = new THREE.Frustum().setFromProjectionMatrix(
    camera.projectionMatrix
  )
  expect(mesh.frustumCulled).toBe(true)
  root.position.set(6, 0, -5)
  root.updateMatrixWorld(true)
  expect(face.intersectsObject(mesh)).toBe(true)
  root.position.set(0, 0, 5)
  root.updateMatrixWorld(true)
  expect(face.intersectsObject(mesh)).toBe(false)
})

describe('modular outfit coverage', () => {
  it('restores shorts independently for characters sharing the skin material', () => {
    const skin = new THREE.MeshStandardMaterial({ name: 'restored_skin' })
    skin.map = new THREE.Texture()
    const exposed = new THREE.MeshStandardMaterial()
    const first = new THREE.SkinnedMesh(new THREE.BufferGeometry(), skin)
    const second = new THREE.SkinnedMesh(new THREE.BufferGeometry(), [
      exposed,
      skin,
    ])
    const parts = new Map<string, THREE.SkinnedMesh[]>()
    const underwear = { ...BARBARIAN_MODULAR_OUTFIT, pants: 'none' as const }

    showModularOutfit([first], parts, underwear)
    const shorts = first.material as THREE.MeshStandardMaterial
    expect(shorts.name).toBe('covered_skin')
    expect(shorts.color.toArray()).toEqual([0.58, 0.36, 0.25])
    expect(shorts.map).toBeNull()
    expect(second.material).toEqual([exposed, skin])
    expect(skin.map).not.toBeNull()

    showModularOutfit([second], parts, BARBARIAN_MODULAR_OUTFIT)
    expect(second.material).toEqual([exposed, skin])
    expect(first.material).toBe(shorts)
    showModularOutfit([first], parts, BARBARIAN_MODULAR_OUTFIT)
    expect(first.material).toBe(skin)
    showModularOutfit([first], parts, underwear)
    expect(first.material).toBe(shorts)

    const disposed = vi.fn()
    shorts.addEventListener('dispose', disposed)
    skin.dispose()
    expect(disposed).toHaveBeenCalledOnce()
  })

  it('tucks plate pants into loaded leather boots and restores them on removal or load failure', () => {
    const original = new THREE.PlaneGeometry(0.2, 0.8, 2, 4)
    original.translate(0.17, 0.4, 0)
    const pants = new THREE.SkinnedMesh(original)
    const parts = new Map([
      ['pants_plate', [pants]],
      ['boots_leather', [new THREE.SkinnedMesh()]],
    ])
    const outfit = { ...KNIGHT_MODULAR_OUTFIT, boots: 'leather' as const }
    const selected = showModularOutfit([], parts, outfit)
    expect(selected.has('pants_plate')).toBe(true)
    expect(pants.visible).toBe(true)
    const points = pants.geometry.attributes.position
    expect(points.count).toBeGreaterThan(0)
    expect(
      Math.min(
        ...Array.from({ length: points.count }, (_, i) => points.getY(i))
      )
    ).toBeCloseTo(0.235)
    showModularOutfit([], parts, { ...outfit, boots: 'none' })
    expect(pants.geometry).toBe(original)
    parts.set('boots_rogue', [new THREE.SkinnedMesh()])
    showModularOutfit([], parts, outfit)
    showModularOutfit([], parts, { ...outfit, boots: 'rogue' })
    expect(pants.geometry).toBe(original)
    showModularOutfit([], parts, outfit)
    parts.delete('boots_leather')
    showModularOutfit([], parts, outfit)
    expect(pants.geometry).toBe(original)
  })

  it('preserves exposed skin for barbarian armor and restores coverage when changing sets', () => {
    const regions = [
      'head',
      'neck',
      'torso',
      'upper_arms',
      'forearms',
      'hands',
      'legs',
      'ankles',
      'feet',
      'boot_ankles',
    ]
    const body = regions.map((region) => {
      const mesh = new THREE.SkinnedMesh()
      mesh.userData.region = region
      return mesh
    })
    const ids = ['helmet', 'top', 'pants', 'boots', 'gloves'].flatMap((slot) =>
      ['barbarian', 'plate'].map((style) => `${slot}_${style}`)
    )
    const parts = new Map(ids.map((id) => [id, [new THREE.SkinnedMesh()]]))
    showModularOutfit(body, parts, KNIGHT_MODULAR_OUTFIT)
    expect(
      body.filter((mesh) => mesh.visible).map((mesh) => mesh.userData.region)
    ).toEqual(['head', 'forearms'])
    showModularOutfit(body, parts, BARBARIAN_MODULAR_OUTFIT)
    expect(
      body.filter((mesh) => mesh.visible).map((mesh) => mesh.userData.region)
    ).toEqual(regions.slice(0, -1))
    for (const [id, meshes] of parts)
      expect(meshes[0].visible).toBe(id.endsWith('_barbarian'))
    showModularOutfit(body, parts, KNIGHT_MODULAR_OUTFIT)
    expect(
      body.filter((mesh) => mesh.visible).map((mesh) => mesh.userData.region)
    ).toEqual(['head', 'forearms'])
  })

  it('covers the neck and hides hair in plate armor, then restores them for cloth', () => {
    const head = new THREE.SkinnedMesh()
    head.userData.region = 'head'
    const neck = new THREE.SkinnedMesh()
    neck.userData.region = 'neck'
    const ids = [
      'hair_crop',
      'top_linen',
      'pants_cloth',
      'boots_leather',
      'top_plate',
      'pants_plate',
      'gloves_plate',
      'boots_plate',
      'helmet_plate',
    ]
    const parts = new Map(ids.map((id) => [id, [new THREE.SkinnedMesh()]]))
    showModularOutfit([head, neck], parts, {
      ...KNIGHT_MODULAR_OUTFIT,
      hair: 'hair_crop',
    })
    expect(head.visible).toBe(true)
    expect(neck.visible).toBe(false)
    expect(parts.get('hair_crop')![0].visible).toBe(false)
    expect(parts.get('top_linen')![0].visible).toBe(false)
    expect(parts.get('pants_cloth')![0].visible).toBe(false)
    expect(parts.get('helmet_plate')![0].visible).toBe(true)
    showModularOutfit([head, neck], parts, DEFAULT_MODULAR_OUTFIT)
    expect(neck.visible).toBe(true)
    expect(parts.get('hair_crop')![0].visible).toBe(true)
    expect(parts.get('helmet_plate')![0].visible).toBe(false)
  })

  it('restores body and underclothes after changing equipment, including grouped primitives', () => {
    const region = (name: string) => {
      const mesh = new THREE.SkinnedMesh()
      mesh.userData.region = name
      return mesh
    }
    const torso = region('torso')
    const hands = region('hands')
    const feet = region('feet')
    const legs = new THREE.Group()
    legs.userData.region = 'legs'
    const legPrimitive = new THREE.SkinnedMesh()
    legs.add(legPrimitive)
    const ankles = region('ankles')
    const bootAnkles = region('boot_ankles')
    const body = [torso, hands, feet, legPrimitive, ankles, bootAnkles]
    const shirt = [
      region('torso'),
      region('sleeves'),
      region('underarms'),
      region('armored_collar'),
    ]
    const pants = [
      region('main'),
      region('cuffs'),
      region('waist'),
      region('tucked_cuffs'),
    ]
    const parts = new Map([
      ['top_linen', shirt],
      ['pants_cloth', pants],
      ['top_leather', [region('armor')]],
      ['gloves_leather', [region('gloves')]],
      ['boots_leather', [region('boots')]],
      ['hair_crop', [region('hair')]],
      ['hair_sidepart', [region('hair')]],
    ])
    showModularOutfit(body, parts, {
      ...DEFAULT_MODULAR_OUTFIT,
      hair: 'hair_sidepart',
      top: 'leather',
      gloves: 'leather',
      boots: 'leather',
    })
    expect(body.every((mesh) => !mesh.visible)).toBe(true)
    expect(shirt.map((mesh) => mesh.visible)).toEqual([false, true, true, true])
    expect(pants.map((mesh) => mesh.visible)).toEqual([true, false, true, true])
    expect(parts.get('hair_crop')![0].visible).toBe(false)
    expect(parts.get('hair_sidepart')![0].visible).toBe(true)
    showModularOutfit(body, parts, {
      ...DEFAULT_MODULAR_OUTFIT,
      hair: 'hair_crop',
      top: 'linen',
      gloves: 'none',
      boots: 'none',
    })
    expect(shirt.map((mesh) => mesh.visible)).toEqual([true, true, true, false])
    expect([
      torso.visible,
      hands.visible,
      feet.visible,
      legPrimitive.visible,
    ]).toEqual([false, true, true, false])
    expect(pants.map((mesh) => mesh.visible)).toEqual([true, true, true, false])
    showModularOutfit(body, parts, {
      ...DEFAULT_MODULAR_OUTFIT,
      hair: 'none',
      top: 'none',
      gloves: 'none',
      boots: 'none',
    })
    expect([
      torso.visible,
      hands.visible,
      feet.visible,
      legPrimitive.visible,
    ]).toEqual([true, true, true, false])
    expect(pants.map((mesh) => mesh.visible)).toEqual([true, true, true, false])
    expect(
      [...parts]
        .filter(([id]) => id !== 'pants_cloth')
        .flatMap(([, meshes]) => meshes)
        .every((mesh) => !mesh.visible)
    ).toBe(true)
    const selected = showModularOutfit(body, parts, {
      ...DEFAULT_MODULAR_OUTFIT,
      pants: 'none',
    })
    expect(selected.has('pants_none')).toBe(false)
    expect(legPrimitive.visible).toBe(true)
    expect(ankles.visible).toBe(false)
    expect(bootAnkles.visible).toBe(true)
    expect(pants.every((mesh) => !mesh.visible)).toBe(true)
    showModularOutfit(body, parts, {
      ...DEFAULT_MODULAR_OUTFIT,
      pants: 'none',
      boots: 'none',
    })
    expect(ankles.visible).toBe(true)
    expect(bootAnkles.visible).toBe(false)
    expect(feet.visible).toBe(true)
    for (const boots of [true, false, true]) {
      showModularOutfit(body, parts, {
        ...DEFAULT_MODULAR_OUTFIT,
        hair: 'none',
        top: 'none',
        gloves: 'none',
        boots: boots ? 'leather' : 'none',
      })
      expect(legPrimitive.visible).toBe(false)
      expect(ankles.visible).toBe(false)
      expect(bootAnkles.visible).toBe(false)
      expect(pants.map((mesh) => mesh.visible)).toEqual([
        true,
        !boots,
        true,
        boots,
      ])
    }
  })
})

describe('baked modular animations', () => {
  function pack() {
    const source = rig()
    source.root.userData.animation_stage = 'modular-baked-v1'
    source.root.userData.variant = 'corrected'
    return {
      scene: source.root,
      animations: [
        new THREE.AnimationClip('jump', 1, [
          new THREE.VectorKeyframeTrack(
            'Hips.position',
            [0, 0.5, 1],
            [0, 1, 0, 0, 2, 0, 0, 1, 0]
          ),
        ]),
      ],
    }
  }

  it('plays baked values directly without changing their height or timing', () => {
    const body = rig()
    const source = pack()
    const [clip] = modularAnimationClips(body.root, source, 'corrected')
    const mixer = new THREE.AnimationMixer(body.root)
    mixer.clipAction(clip).play()
    mixer.update(0.5)
    expect(body.bone.position.y).toBe(2)
    expect(clip).toBe(source.animations[0])
    expect(clip.duration).toBe(1)
  })

  it('rejects a different rig, bind pose, processing stage or comparison variant', () => {
    const body = rig()
    expect(() =>
      modularAnimationClips(rig('other').root, pack(), 'corrected')
    ).toThrow('리그')
    expect(() =>
      modularAnimationClips(rig('test-rig', 2).root, pack(), 'corrected')
    ).toThrow('기준 골격')
    expect(() =>
      modularAnimationClips(body.root, pack(), 'comparison')
    ).toThrow('보정 단계')
    const source = pack()
    delete source.scene.userData.animation_stage
    expect(() => modularAnimationClips(body.root, source, 'corrected')).toThrow(
      '보정 단계'
    )
  })

  it('rejects weapon tracks and duplicate clips in a body-only pack', () => {
    const body = rig()
    const source = pack()
    source.animations[0].tracks[0].name = 'sword.position'
    expect(() => modularAnimationClips(body.root, source, 'corrected')).toThrow(
      '본 트랙'
    )
    const duplicate = pack()
    duplicate.animations.push(duplicate.animations[0].clone())
    expect(() =>
      modularAnimationClips(body.root, duplicate, 'corrected')
    ).toThrow('클립')
  })
})

describe('modular parts', () => {
  it('shares body textures with face parts while preserving their own maps and material settings', () => {
    const body = rig()
    body.mesh.userData.region = 'torso'
    const skin = new THREE.MeshStandardMaterial({
      map: new THREE.Texture(),
      normalMap: new THREE.Texture(),
      metalnessMap: new THREE.Texture(),
      roughnessMap: new THREE.Texture(),
    })
    body.mesh.material = skin
    const part = rig()
    const ownMap = new THREE.Texture()
    const face = new THREE.MeshStandardMaterial({ map: ownMap })
    part.mesh.material = face
    const neck = part.mesh.clone()
    const neckMaterial = new THREE.MeshStandardMaterial({
      roughness: 0.9,
      metalness: 0,
    })
    neckMaterial.userData.modular_body_textures = ['map']
    neck.material = neckMaterial
    part.root.add(neck)
    const head = part.mesh.clone()
    const headMaterial = new THREE.MeshStandardMaterial()
    headMaterial.userData.modular_body_textures = [
      'map',
      'normalMap',
      'metalnessMap',
      'roughnessMap',
    ]
    head.material = headMaterial
    part.root.add(head)

    const attached = bindModularFace(body.root, part.root)
    expect(attached).toHaveLength(3)
    expect(attached.every((mesh) => mesh.skeleton === body.mesh.skeleton)).toBe(
      true
    )
    expect(face.map).toBe(ownMap)
    expect(neckMaterial.map).toBe(skin.map)
    expect(neckMaterial.normalMap).toBeNull()
    expect(neckMaterial.roughness).toBe(0.9)
    expect(neckMaterial.metalness).toBe(0)
    for (const slot of [
      'map',
      'normalMap',
      'metalnessMap',
      'roughnessMap',
    ] as const)
      expect(headMaterial[slot]).toBe(skin[slot])
  })

  it('carries pelt physics settings to attached primitives without changing cached assets', () => {
    const body = rig()
    const part = rig()
    const config = {
      kind: 'plate',
      bone: 'Hips',
      pivot: [0, 1.055, 0.2],
      outward: [0, 0, 1],
      length: 0.365,
      colliders: [],
    }
    part.root.userData.pelt_physics = config
    const [attached] = bindModularPart(body.root, part.root)
    expect(attached.userData.pelt_physics).toEqual(config)
    expect(attached.geometry).toBe(part.mesh.geometry)
    expect(attached.material).toBe(part.mesh.material)
    expect(attached.skeleton).toBe(body.mesh.skeleton)
  })

  it('preserves separate panel and strap settings without applying physics to the belt', () => {
    const body = rig()
    const part = rig()
    const panel = new THREE.SkinnedMesh(part.mesh.geometry, part.mesh.material)
    const strap = new THREE.SkinnedMesh(part.mesh.geometry, part.mesh.material)
    part.root.add(panel, strap)
    panel.bind(part.mesh.skeleton)
    strap.bind(part.mesh.skeleton)
    panel.userData.pelt_physics = { kind: 'plate', bone: 'LeftUpLeg' }
    strap.userData.pelt_physics = { kind: 'strap', bone: 'Hips' }
    const [belt, attachedPanel, attachedStrap] = bindModularPart(
      body.root,
      part.root
    )
    expect(belt.userData.pelt_physics).toBeUndefined()
    expect(attachedPanel.userData.pelt_physics).toEqual(
      panel.userData.pelt_physics
    )
    expect(attachedStrap.userData.pelt_physics).toEqual(
      strap.userData.pelt_physics
    )
  })

  it('shares one skeleton across separate body material primitives', () => {
    const body = rig()
    const second = new THREE.SkinnedMesh(body.mesh.geometry, body.mesh.material)
    body.root.add(second)
    second.bind(
      new THREE.Skeleton([body.bone], body.mesh.skeleton.boneInverses)
    )
    bindModularPart(body.root, rig().root)
    expect(
      new Set(skinnedParts(body.root).map((mesh) => mesh.skeleton)).size
    ).toBe(1)
  })
  it('joins a moving character without duplicating bones or changing the source', () => {
    const body = rig()
    const part = rig()
    body.root.position.x = 3
    body.bone.position.y = 1.6
    const mixer = new THREE.AnimationMixer(body.root)
    const action = mixer
      .clipAction(
        new THREE.AnimationClip('walk', 2, [
          new THREE.VectorKeyframeTrack(
            'Hips.position',
            [0, 2],
            [0, 1, 0, 0, 2, 0]
          ),
        ])
      )
      .play()
    mixer.update(0.7)
    const position = body.bone.position.clone()
    const [attached] = bindModularPart(body.root, part.root)
    body.root.updateMatrixWorld(true)
    expect(attached.skeleton).toBe(body.mesh.skeleton)
    expect(skinnedParts(body.root)).toHaveLength(2)
    let bones = 0
    body.root.traverse((node) => {
      if (node instanceof THREE.Bone) bones++
    })
    expect(bones).toBe(1)
    expect(action.time).toBe(0.7)
    expect(body.bone.position).toEqual(position)
    const actual = attached
      .getVertexPosition(0, new THREE.Vector3())
      .applyMatrix4(attached.matrixWorld)
    const expected = body.mesh
      .getVertexPosition(0, new THREE.Vector3())
      .applyMatrix4(body.mesh.matrixWorld)
    expect(actual.distanceTo(expected)).toBeLessThan(1e-6)
    expect(part.mesh.parent).toBe(part.root)
    expect(part.bone.position.y).toBe(1)
    mixer.update(0.3)
    expect(action.time).toBe(1)
    expect(body.bone.position.y).toBe(1.5)
  })

  it('rejects mismatched rigs and bind matrices before altering the body', () => {
    const body = rig()
    expect(() => bindModularPart(body.root, rig('other').root)).toThrow(
      '리그 ID'
    )
    expect(() => bindModularPart(body.root, rig('test-rig', 2).root)).toThrow(
      '기준 행렬'
    )
    expect(skinnedParts(body.root)).toHaveLength(1)
  })
})

describe('modular hand profile', () => {
  it('animates the raised-hand attachment and returns to the carry before the loop seam', () => {
    const inward = new THREE.Quaternion().setFromAxisAngle(
      new THREE.Vector3(0, 0, 1),
      Math.PI / 18
    )
    const animated = parseModularHandProfile({
      ...profile,
      iron_sword_by_clip: {
        walk: {
          ...profile.iron_sword,
          keyframes: [
            { phase: 0, ...profile.iron_sword },
            {
              phase: 0.2,
              position: [0.01, 0.05, -0.03],
              quaternion: inward.toArray(),
            },
            { phase: 0.6, ...profile.iron_sword },
            { phase: 1, ...profile.iron_sword },
          ],
        },
      },
    })
    const source = new THREE.AnimationClip('walk', 2, [])
    const posed = source.clone()
    posed.tracks.push(
      ...modularSwordTracks(animated, 'test-rig', source, 'sword')
    )
    expect(source.tracks).toHaveLength(0)
    const root = new THREE.Group(),
      sword = new THREE.Object3D(),
      expected = new THREE.Object3D()
    sword.name = 'sword'
    root.add(sword)
    const mixer = new THREE.AnimationMixer(root)
    mixer.clipAction(posed).play()
    for (const phase of [0, 0.1, 0.2, 0.45, 0.6, 0.9, 0.999]) {
      mixer.setTime(phase * source.duration)
      poseModularSword(expected, animated, 'test-rig', 'walk', phase)
      expect(sword.position.distanceTo(expected.position)).toBeLessThan(1e-7)
      expect(
        sword.quaternion.clone().normalize().angleTo(expected.quaternion)
      ).toBeLessThan(1e-6)
    }
    poseModularSword(sword, animated, 'test-rig', 'walk', 1)
    expect(sword.position.toArray()).toEqual(profile.iron_sword.position)
    expect(sword.quaternion.toArray()).toEqual(profile.iron_sword.quaternion)
    poseModularSword(sword, animated, 'test-rig', 'combat_idle', 0.2)
    expect(sword.quaternion.toArray()).toEqual(profile.iron_sword.quaternion)
  })

  it('rejects unordered or incomplete attachment keyframes', () => {
    for (const phases of [
      [0, 0.2, 0.2, 1],
      [0.1, 1],
      [0, 0.9],
      [0, NaN, 1],
    ]) {
      expect(() =>
        parseModularHandProfile({
          ...profile,
          iron_sword_by_clip: {
            walk: {
              ...profile.iron_sword,
              keyframes: phases.map((phase) => ({
                phase,
                ...profile.iron_sword,
              })),
            },
          },
        })
      ).toThrow('키프레임')
    }
  })

  it('selects a walking attachment and falls back to the combat grip', () => {
    const walking = {
      ...profile,
      iron_sword_by_clip: {
        walk: { position: [0.01, 0.02, 0.03], quaternion: [0, 0, 1, 0] },
      },
    }
    const parsed = parseModularHandProfile(walking)
    const prop = new THREE.Group()
    poseModularSword(prop, parsed, 'test-rig', 'walk')
    expect(prop.position.toArray()).toEqual(
      walking.iron_sword_by_clip.walk.position
    )
    expect(prop.quaternion.toArray()).toEqual(
      walking.iron_sword_by_clip.walk.quaternion
    )
    poseModularSword(prop, parsed, 'test-rig', 'combat_idle')
    expect(prop.position.toArray()).toEqual(profile.iron_sword.position)
    expect(prop.quaternion.toArray()).toEqual(profile.iron_sword.quaternion)
    expect(() =>
      parseModularHandProfile({
        ...walking,
        iron_sword_by_clip: {
          walk: { position: [0, 0, 0], quaternion: [0, 0, 0, 0] },
        },
      })
    ).toThrow('동작별')
  })

  it('opens selected joints after copying, preserving the wrist and source clips', () => {
    const curled = new THREE.Quaternion().setFromAxisAngle(
      new THREE.Vector3(1, 0, 0),
      1.2
    )
    const makeTrack = (bone: string) =>
      new THREE.QuaternionKeyframeTrack(
        `${bone}.quaternion`,
        [0, 1],
        [...curled.toArray(), ...curled.toArray()]
      )
    const clip = new THREE.AnimationClip('combat_idle', 1, [
      makeTrack('RightHand'),
      makeTrack('RightHandRing2'),
      makeTrack('RightHandIndex2'),
    ])
    const customized: ModularHandProfile = {
      ...profile,
      finger_pose_sources: {
        combat_idle: { RightHandPinky2: 'RightHandRing2' },
      },
      finger_relaxation: {
        combat_idle: {
          RightHandIndex2: { rest_quaternion: [0, 0, 0, 1], amount: 0.25 },
          RightHandPinky2: { rest_quaternion: [0, 0, 0, 1], amount: 0.18 },
        },
      },
    }
    const adjusted = applyModularFingerPose(
      clip,
      parseModularHandProfile(customized),
      'test-rig'
    )
    for (const [bone, expected] of [
      ['RightHandIndex2', 0.9],
      ['RightHandPinky2', 0.984],
    ] as const) {
      const track = adjusted.tracks.find(
        (track) => track.name === `${bone}.quaternion`
      )!
      const rotation = new THREE.Quaternion().fromArray(track.values)
      expect(rotation.angleTo(new THREE.Quaternion())).toBeCloseTo(expected, 5)
      expect(rotation.length()).toBeCloseTo(1, 6)
    }
    expect(
      adjusted.tracks.find((track) => track.name === 'RightHand.quaternion')!
        .values
    ).toEqual(clip.tracks[0].values)
    expect(clip.tracks).toHaveLength(3)
    expect(
      new THREE.Quaternion()
        .fromArray(clip.tracks[2].values)
        .angleTo(new THREE.Quaternion())
    ).toBeCloseTo(1.2, 5)
    const noCopy = {
      ...customized,
      finger_pose_sources: {},
      finger_relaxation: {
        combat_idle: {
          RightHandIndex2:
            customized.finger_relaxation!.combat_idle.RightHandIndex2,
        },
      },
    }
    expect(applyModularFingerPose(clip, noCopy, 'test-rig')).not.toBe(clip)
  })

  it('rejects relaxation outside finger joints and invalid interpolation amounts', () => {
    for (const [bone, amount] of [
      ['RightHand', 0.2],
      ['RightHandIndex2', NaN],
      ['RightHandIndex2', 1.1],
    ] as const) {
      expect(() =>
        parseModularHandProfile({
          ...profile,
          finger_relaxation: {
            walk: { [bone]: { rest_quaternion: [0, 0, 0, 1], amount } },
          },
        })
      ).toThrow('펴기')
    }
  })

  it('fills missing grip tracks and preserves wrist motion and shared clips', () => {
    const wrist = new THREE.QuaternionKeyframeTrack(
      'LeftHand.quaternion',
      [0, 1],
      [0, 0, 0, 1, 0, 0, 0, 1]
    )
    const clip = new THREE.AnimationClip('torch_idle1', 1, [wrist])
    const rotation = new THREE.Quaternion()
      .setFromAxisAngle(new THREE.Vector3(1, 0, 0), 1.2)
      .toArray() as [number, number, number, number]
    const customized = parseModularHandProfile({
      ...profile,
      finger_poses: {
        torch: {
          clips: ['torch_idle1'],
          quaternions: { LeftHandMiddle2: rotation, RightHandIndex2: rotation },
        },
      },
    })
    const adjusted = applyModularFingerPose(clip, customized, 'test-rig')
    expect(clip.tracks).toHaveLength(1)
    expect(adjusted.tracks).toHaveLength(3)
    expect(adjusted.tracks[0].values).toEqual(wrist.values)
    for (const track of adjusted.tracks.slice(1))
      expect(
        new THREE.Quaternion()
          .fromArray(track.values)
          .angleTo(new THREE.Quaternion())
      ).toBeCloseTo(1.2, 5)
    expect(
      applyModularFingerPose(
        new THREE.AnimationClip('idle2', 1, []),
        customized,
        'test-rig'
      ).tracks
    ).toHaveLength(0)
    expect(() =>
      parseModularHandProfile({
        ...profile,
        finger_poses: {
          torch: {
            clips: ['torch_idle1'],
            quaternions: { LeftHand: rotation },
          },
        },
      })
    ).toThrow('자세')
  })

  it('copies finger motion without mutating shared clips or keyframe buffers', () => {
    const ring = new THREE.QuaternionKeyframeTrack(
      'RightHandRing1.quaternion',
      [0, 1],
      [0, 0, 0, 1, 0.6, 0, 0, 0.8]
    )
    const pinky = new THREE.QuaternionKeyframeTrack(
      'RightHandPinky1.quaternion',
      [0, 1],
      [0, 0, 0, 1, 0, 0, 0, 1]
    )
    const clip = new THREE.AnimationClip('walk', 1, [ring, pinky])
    const corrected = applyModularFingerPose(clip, profile, 'test-rig')
    const track = corrected.tracks.find((track) => track.name === pinky.name)!
    expect(track.values).toEqual(ring.values)
    expect(track.values).not.toBe(ring.values)
    expect(track.times).not.toBe(ring.times)
    track.values[4] = 0.2
    expect(pinky.values[4]).toBe(0)
    expect(ring.values[4]).toBeCloseTo(0.6)
    expect(clip.tracks).toEqual([ring, pinky])
    expect(() => applyModularFingerPose(clip, profile, 'other')).toThrow('리그')
  })

  it('rejects missing source tracks and malformed transforms', () => {
    expect(() =>
      applyModularFingerPose(
        new THREE.AnimationClip('walk', 1, []),
        profile,
        'test-rig'
      )
    ).toThrow('트랙')
    expect(parseModularHandProfile(profile)).toBe(profile)
    expect(() =>
      parseModularHandProfile({
        ...profile,
        iron_sword: { position: [NaN, 0, 0], quaternion: [0, 0, 0, 1] },
      })
    ).toThrow('형식')
    expect(() =>
      parseModularHandProfile({
        ...profile,
        iron_sword: { position: [0, 0, 0], quaternion: [0, 0, 0, 0] },
      })
    ).toThrow('정규화')
    const prop = new THREE.Group()
    poseModularSword(prop, profile, 'test-rig')
    expect(prop.position.toArray()).toEqual(profile.iron_sword.position)
    expect(() => poseModularSword(prop, profile, 'other')).toThrow('리그')
  })
})
