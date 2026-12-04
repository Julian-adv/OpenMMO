<script lang="ts">
  import type { CharacterAppearance } from '../network/networkTypes'
  import { T } from '@threlte/core'
  import { updatePeltPhysics } from '../effects/pelt-rig'
  import { updateValkyrieWings } from '../effects/valkyrie-wings'
  import * as THREE from 'three'
  import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'
  import { onDestroy, untrack } from 'svelte'
  import { AnimationIndex } from '../types/animations'
  import { getWeaponAnimation } from '../data/weaponAnimationDefs'
  import { loadWeaponAnimations } from '../utils/weaponAnimations'
  import {
    createTwoHandedGrip,
    type TwoHandedGrip,
  } from '../utils/twoHandedGrip'
  import {
    createCharacterModelRoot,
    findBoneByName,
    getGltfAnimations,
    retargetOrderedCharacterAnimationsForModel,
    selectOrderedCharacterAnimations,
  } from '../utils/characterAnimationUtils'
  import {
    CHARACTER_ANIMATION_PACK_PATHS,
    getCharacterModelPath,
    getWeaponModelPath,
    isModularModel,
  } from '../utils/modelPaths'
  import { loadGLB } from '../utils/gltfCache'
  import {
    disposeCharacterSkeletons,
    loadCharacterModel,
    applyCharacterArmor,
    armorAppearanceKey,
    applyCharacterTabard,
    loadCharacterAnimationPack,
    modularSwordAttachment,
  } from '../utils/characterModel'
  import {
    ensureFemaleSeatedSkirtClips,
    femaleIdleSkirt,
    femaleSeatedSkirtClip,
    hasFemaleSeatedSkirtClips,
  } from '../utils/femaleCharacter'
  import { capeColorOf, getItemDef } from '../data/itemDefs'
  import { capeTextureUrl } from '../utils/networkUtils'
  import { wornTabard } from '../utils/tabard'
  import { isTorchItemDefId } from '../stores/inventoryStore'
  import {
    FALLBACK_TORCH_TIP_LOCAL_OFFSET,
    forearmLength,
    mainHandBoneFor,
    poseMainHandProp,
    poseOffHandProp,
    resolveTipNode,
  } from '../utils/handProps'
  import { TorchFireParticles } from '../effects/fire-particles'
  import { CharacterGrayscale } from '../shaders/character-grayscale'
  import {
    applyTorchFlickerWorld,
    TORCH_BASE_DECAY,
  } from '../utils/torchFlicker'
  import {
    attachCapeFit,
    DEFAULT_COLLAR_TUNING,
    fitCapeToSkeleton,
    type CapeRig,
  } from '../effects/cape-rig'
  import type {
    CharacterClass,
    Gender,
    VisibleEquipment,
  } from '../network/networkTypes'

  interface Props {
    positionX: number
    positionY: number
    positionZ: number
    rotationY?: number
    selected: boolean
    deletionPending?: boolean
    characterClass: CharacterClass
    appearance?: CharacterAppearance
    gender?: Gender
    equipment?: VisibleEquipment
    /** Needed to billboard the torch flame's particles. */
    camera?: THREE.Camera
  }

  let {
    positionX,
    positionY,
    positionZ,
    rotationY = 0,
    selected,
    deletionPending = false,
    characterClass,
    gender,
    appearance,
    equipment,
    camera,
  }: Props = $props()

  let characterGltfData = $state<GLTF | null>(null)
  let locomotionGltfData = $state<GLTF | null>(null)
  let combatMeleeGltfData = $state<GLTF | null>(null)

  const modelPath = $derived(getCharacterModelPath(characterClass, gender))
  const face = $derived(appearance?.face ?? 'default')
  const grayscale = new CharacterGrayscale()

  $effect(() => {
    grayscale.setEnabled(deletionPending)
  })

  $effect(() => {
    const path = modelPath
    let cancelled = false
    Promise.all([
      loadCharacterModel(path, { face }),
      loadCharacterAnimationPack(
        path,
        CHARACTER_ANIMATION_PACK_PATHS.locomotion
      ),
      loadCharacterAnimationPack(
        path,
        CHARACTER_ANIMATION_PACK_PATHS.combatMelee
      ),
    ])
      .then(([character, locomotion, combat]) => {
        if (cancelled) return
        characterGltfData = character
        locomotionGltfData = locomotion
        combatMeleeGltfData = combat
      })
      .catch((error) =>
        console.error('Failed to load character preview', error)
      )
    return () => {
      cancelled = true
    }
  })

  let mixer = $state<THREE.AnimationMixer | null>(null)
  let currentAction = $state<THREE.AnimationAction | null>(null)
  let modelRoot = $state<THREE.Group | null>(null)
  let clonedScene: THREE.Object3D | null = null
  let footBones: THREE.Bone[] = []
  let validAnimations = $state<THREE.AnimationClip[]>([])
  let appliedArmor: { root: THREE.Object3D; key: string } | undefined
  let appliedIdleSkirt: string | undefined
  let setupDone = $state(false)
  let setupGeneration = 0
  let weaponIdle: THREE.AnimationClip | undefined
  let weaponRestIdle = false

  $effect(() => {
    const root = modelRoot
    const profile = getWeaponAnimation(equipment?.main_hand)
    weaponIdle = undefined
    if (!root) return
    let cancelled = false
    if (profile) {
      void loadWeaponAnimations(modelPath, root, profile)
        .then((clips) => {
          if (cancelled) return
          weaponIdle = profile.idle ? clips.get(profile.idle) : undefined
          weaponRestIdle = !!profile.restIdle
          playIdleAnimation()
        })
        .catch((error) => console.error('Failed to load weapon preview', error))
    } else {
      untrack(playIdleAnimation)
    }
    return () => {
      cancelled = true
    }
  })

  const OVERLAP_BEFORE_END = 0.3

  let gltfReady = $derived(
    !!characterGltfData && !!locomotionGltfData && !!combatMeleeGltfData
  )

  function playIdleAnimation(targetRoot = modelRoot) {
    if (!mixer || validAnimations.length === 0) return

    const idleIndices = [
      AnimationIndex.IDLE1,
      AnimationIndex.IDLE2,
      AnimationIndex.IDLE3,
      AnimationIndex.IDLE4,
      AnimationIndex.IDLE5,
    ]
    const idleIndex =
      idleIndices[Math.floor(Math.random() * idleIndices.length)]
    const base = validAnimations[idleIndex]
    const skirtIdle =
      base && femaleSeatedSkirtClip(targetRoot, base.name, appliedIdleSkirt)
    const clip = weaponIdle ?? skirtIdle ?? base
    if (!clip) return

    const newAction = mixer.clipAction(clip)
    newAction.reset()
    const playOnce = clip !== weaponIdle
    newAction.loop = playOnce ? THREE.LoopOnce : THREE.LoopRepeat
    newAction.clampWhenFinished = playOnce
    newAction.paused = !selected

    if (currentAction && newAction !== currentAction) {
      if (selected) newAction.crossFadeFrom(currentAction, 0.3, false)
      else currentAction.stop()
    }

    newAction.play()
    currentAction = newAction
  }

  let capeRig: CapeRig | null = null
  let heldProps: THREE.Object3D[] = []
  let weaponGrip: TwoHandedGrip | null = null
  // Reject late equipment loads after detach.
  let equipGeneration = 0

  let torchFire: TorchFireParticles | null = null
  let torchFireGroup = $state<THREE.Group | null>(null)
  let torchLight = $state<THREE.PointLight | null>(null)
  let torchTipNode: THREE.Object3D | null = null
  let torchFlickerTime = 0
  const _torchTipWorld = new THREE.Vector3()

  // Dim the torch for the selection scene.
  const TORCH_LIGHT_INTENSITY_SCALE = 0.03
  const TORCH_LIGHT_DISTANCE = 6

  function attachHeldItem(
    characterRoot: THREE.Object3D,
    itemDefId: string | null | undefined,
    mainHand: boolean
  ): void {
    if (!itemDefId) return
    const worldModel = getItemDef(itemDefId)?.worldModel
    if (!worldModel) return

    const gen = equipGeneration
    // A bow is held in the left hand, so the slot no longer fixes the bone.
    const boneName = mainHand ? mainHandBoneFor(itemDefId) : 'LeftHand'
    loadGLB(getWeaponModelPath(worldModel)).then((gltf) => {
      const bone = findBoneByName(characterRoot, boneName)
      if (gen !== equipGeneration || !bone) return

      const prop = gltf.scene.clone()
      const socket = mainHand
        ? modularSwordAttachment(characterRoot, worldModel)
        : undefined
      if (mainHand && !socket) {
        poseMainHandProp(
          prop,
          itemDefId,
          boneName === 'LeftHand'
            ? forearmLength(characterRoot, boneName, `${modelPath}:${boneName}`)
            : undefined,
          modelPath
        )
      } else if (!mainHand) poseOffHandProp(prop, worldModel, modelPath)
      ;(socket ?? bone).add(prop)
      heldProps.push(prop)
      const grip = getWeaponAnimation(itemDefId)
      if (mainHand && grip?.offHandGripReach) {
        weaponGrip = createTwoHandedGrip(
          characterRoot,
          prop,
          grip.offHandGripReach,
          grip.offHandAhead
        )
      }

      if (isTorchItemDefId(itemDefId)) lightTorch(prop)
    })
  }

  /** The flame and its glow live in world space, following the tip node that
   *  rides the hand bone. */
  function lightTorch(torch: THREE.Object3D): void {
    torchTipNode = resolveTipNode(
      torch,
      'torch_tip',
      FALLBACK_TORCH_TIP_LOCAL_OFFSET
    )
    torchFire = new TorchFireParticles()
    torchFireGroup = torchFire.group

    // Starts dark; the first flicker frame places it and sets its intensity.
    torchLight = new THREE.PointLight(
      '#ffcc66',
      0,
      TORCH_LIGHT_DISTANCE,
      TORCH_BASE_DECAY
    )
  }

  function extinguishTorch(): void {
    torchFire?.dispose()
    torchFire = null
    torchFireGroup = null
    torchLight = null
    torchTipNode = null
  }

  function attachEquipment(
    characterRoot: THREE.Object3D,
    worn: VisibleEquipment | undefined
  ): void {
    attachHeldItem(characterRoot, worn?.main_hand, true)
    attachHeldItem(characterRoot, worn?.off_hand, false)

    const tabard = wornTabard(
      worn?.back,
      worn?.back_color,
      capeTextureUrl(worn?.back_texture)
    )
    void applyCharacterTabard(
      characterRoot,
      tabard?.skin ?? null,
      tabard?.undyed
    )
    const capeColor = capeColorOf(worn?.back, worn?.back_color)
    if (tabard || !capeColor) return

    const fit = fitCapeToSkeleton(
      characterRoot,
      DEFAULT_COLLAR_TUNING,
      modelPath
    )
    if (fit) {
      capeRig = attachCapeFit(fit, {
        color: capeColor,
        texture: capeTextureUrl(worn?.back_texture),
      })
    }
  }

  function detachEquipment(): void {
    if (modelRoot) grayscale.restore(modelRoot)
    if (torchFireGroup) grayscale.restore(torchFireGroup)
    weaponGrip = null
    equipGeneration++
    capeRig?.dispose()
    capeRig = null
    extinguishTorch()
    for (const prop of heldProps) prop.removeFromParent()
    heldProps = []
  }

  // Refresh equipment only when visible fields change.
  const wornKey = $derived(
    [
      equipment?.main_hand,
      equipment?.off_hand,
      equipment?.back,
      equipment?.back_color,
      equipment?.back_texture,
    ].join('|')
  )
  $effect(() => {
    void wornKey
    if (!modelRoot || !clonedScene) return
    attachEquipment(
      clonedScene,
      untrack(() => equipment)
    )
    return detachEquipment
  })

  $effect(() => {
    const root = modelRoot
    if (!root) return
    const key = armorAppearanceKey(equipment?.armor, appearance)
    if (appliedArmor?.root === root && appliedArmor.key === key) return
    appliedArmor = { root, key }
    grayscale.restore(root)
    let cancelled = false
    void applyCharacterArmor(root, equipment?.armor, appearance).then(
      async () => {
        if (cancelled || modelRoot !== root) return
        const skirt = femaleIdleSkirt(root)
        if (
          skirt === appliedIdleSkirt &&
          (!skirt || hasFemaleSeatedSkirtClips())
        )
          return
        if (skirt && !(await ensureFemaleSeatedSkirtClips())) return
        if (cancelled || modelRoot !== root) return
        appliedIdleSkirt = skirt
        playIdleAnimation(root)
      }
    )
    return () => {
      cancelled = true
    }
  })

  // --- Exported interface for parent game loop ---

  export function isGltfReady(): boolean {
    return gltfReady
  }

  export function isSetUp(): boolean {
    return setupDone
  }

  export function setup(): void {
    if (
      setupDone ||
      !characterGltfData ||
      !locomotionGltfData ||
      !combatMeleeGltfData
    )
      return
    setupDone = true

    const sourceScene = characterGltfData.scene
    const { clonedScene: newClonedScene, modelRoot: newModelRoot } =
      createCharacterModelRoot(sourceScene)
    const initialArmorKey = armorAppearanceKey(equipment?.armor, appearance)
    const armored = applyCharacterArmor(
      newModelRoot,
      equipment?.armor,
      appearance
    ).then(async () => {
      const skirt = femaleIdleSkirt(newModelRoot)
      const loaded = skirt ? await ensureFemaleSeatedSkirtClips() : true
      return { skirt, loaded }
    })
    const generation = ++setupGeneration

    const orderedAnims = selectOrderedCharacterAnimations(
      getGltfAnimations(characterGltfData),
      getGltfAnimations(locomotionGltfData),
      getGltfAnimations(combatMeleeGltfData)
    )

    const animations = isModularModel(modelPath)
      ? Promise.resolve(orderedAnims.map((selection) => selection.clip))
      : retargetOrderedCharacterAnimationsForModel(newModelRoot, orderedAnims, {
          base: sourceScene,
          locomotion: locomotionGltfData.scene,
          combatMelee: combatMeleeGltfData.scene,
        })
    Promise.all([animations, armored]).then(([clips, { skirt, loaded }]) => {
      if (generation !== setupGeneration) {
        disposeCharacterSkeletons(newModelRoot)
        return
      }
      appliedArmor = { root: newModelRoot, key: initialArmorKey }
      if (loaded) appliedIdleSkirt = skirt
      validAnimations = clips

      if (validAnimations.length > 0) {
        try {
          mixer = new THREE.AnimationMixer(newModelRoot)
          playIdleAnimation(newModelRoot)
          mixer.update(0)
        } catch (error) {
          console.warn('Failed to start preview animation clips', error)
          if (mixer) {
            mixer.stopAllAction()
            mixer = null
          }
          currentAction = null
          validAnimations = []
        }
      }

      // Set modelRoot only after animation is playing to avoid T-pose flash
      clonedScene = newClonedScene
      footBones = []
      newModelRoot.traverse((child) => {
        if (child instanceof THREE.Bone && /foot|toe/i.test(child.name)) {
          footBones.push(child)
        }
      })
      modelRoot = newModelRoot
    })
  }

  function updateTorch(delta: number): void {
    if (!torchFire || !torchTipNode) return

    torchTipNode.getWorldPosition(_torchTipWorld)
    torchFire.setOrigin(_torchTipWorld)
    torchFire.update(delta, camera)

    if (torchLight) {
      torchFlickerTime = applyTorchFlickerWorld(
        torchLight,
        torchFlickerTime,
        delta,
        _torchTipWorld.x,
        _torchTipWorld.y,
        _torchTipWorld.z,
        TORCH_LIGHT_INTENSITY_SCALE
      )
    }
  }

  const _footVec = new THREE.Vector3()

  export function update(delta: number): void {
    if (selected && mixer && currentAction) {
      mixer.update(delta)

      if (
        !isModularModel(modelPath) &&
        clonedScene &&
        modelRoot &&
        footBones.length > 0
      ) {
        clonedScene.position.y = 0
        modelRoot.updateMatrixWorld(true)

        const groupWorldY = modelRoot.parent
          ? modelRoot.parent.getWorldPosition(_footVec).y
          : positionY
        let lowestFootY = Infinity
        for (const bone of footBones) {
          bone.getWorldPosition(_footVec)
          const localY = _footVec.y - groupWorldY
          if (localY < lowestFootY) lowestFootY = localY
        }
        clonedScene.position.y = -lowestFootY
      }

      const clip = currentAction.getClip()
      if (clip && clip.duration > 0) {
        const remainingTime = clip.duration - currentAction.time
        if (
          currentAction.loop === THREE.LoopOnce &&
          remainingTime <= OVERLAP_BEFORE_END
        ) {
          playIdleAnimation()
        }
      }
    }

    // Update cloth and flames after the pose, even for unselected slots.
    weaponGrip?.update(
      currentAction?.getClip() === weaponIdle && !weaponRestIdle
    )
    capeRig?.update(delta, null)
    if (modelRoot) {
      updateValkyrieWings(modelRoot, delta, currentAction)
      updatePeltPhysics(modelRoot, delta)
    }
    updateTorch(delta)
    grayscale.sync(modelRoot, torchFireGroup)
  }

  export function dispose(): void {
    setupGeneration++
    grayscale.dispose()
    detachEquipment()
    if (mixer) {
      mixer.stopAllAction()
      if (modelRoot) mixer.uncacheRoot(modelRoot)
      mixer = null
    }
    currentAction = null
    clonedScene = null
    footBones = []
    if (modelRoot) disposeCharacterSkeletons(modelRoot)
    modelRoot = null
    appliedArmor = undefined
    appliedIdleSkirt = undefined
    validAnimations = []
    setupDone = false
  }

  // Pause/resume on selection change
  $effect(() => {
    if (!mixer || !currentAction) return

    if (selected) {
      currentAction.paused = false
      return
    }

    currentAction.paused = true
    currentAction.time = 0
    mixer.setTime(0)
  })

  onDestroy(() => {
    dispose()
  })
</script>

{#if modelRoot}
  <T.Group position={[positionX, positionY, positionZ]} rotation.y={rotationY}>
    <T is={modelRoot} />
  </T.Group>
{/if}

{#if torchFireGroup}
  <T is={torchFireGroup} />
{/if}
{#if torchLight}
  <T is={torchLight} />
{/if}
