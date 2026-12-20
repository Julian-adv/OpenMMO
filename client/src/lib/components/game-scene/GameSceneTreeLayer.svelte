<script lang="ts">
  import { T } from '@threlte/core'
  import * as THREE from 'three'
  import type { TerrainTile } from './terrain-utils'
  import { TERRAIN_TILE_SIZE } from './terrain-utils'
  import type { TerrainTreeDataManager } from '../../managers/terrainTreeDataManager'
  import {
    getTreeInstanceData,
    type TreePlacementData,
  } from '../../utils/tree-data'
  import { FLOATS_PER_INSTANCE } from '../../utils/vegetation-instances'
  import { loadGLB } from '../../utils/gltfCache'
  import { snowyStandardMaterial } from '../../shaders/snow-cover-nodes'
  import { leafSeason } from '../../shaders/foliage-season-nodes'
  import { SvelteSet } from 'svelte/reactivity'
  import type { Position } from '../../utils/movementUtils'
  import { viewRayRun } from '../../utils/iso-occlusion'
  import { treeInView } from './tree-visibility'

  interface Props {
    terrainTiles: TerrainTile[]
    treeDataManager: TerrainTreeDataManager | null
    playerPosition: Position | null
    maxInstances?: number
    treeCastsShadow?: boolean
  }

  let {
    terrainTiles,
    treeDataManager = null,
    playerPosition = null,
    maxInstances = 1024,
    treeCastsShadow = true,
  }: Props = $props()

  const treeGroup = new THREE.Group()

  export function getGroup(): THREE.Group {
    return treeGroup
  }

  interface GlobalSlot {
    mesh: THREE.InstancedMesh
    /** Semi-transparent mesh shown when tree occludes the player. */
    ghostMesh: THREE.InstancedMesh
    typeIdx: number
    leaves: boolean
  }

  const GHOST_OPACITY = 0.15

  /** Bare canopies skip their draw and shadow passes. */
  export function setLeavesShown(shown: boolean) {
    for (const slot of globalSlots) {
      if (!slot.leaves) continue
      slot.mesh.visible = shown
      slot.ghostMesh.visible = shown
    }
  }

  const globalSlots: GlobalSlot[] = []
  const treeTypes = ['tree1', 'tree2'] as const
  const treeRadius = treeTypes.map(() => 0)
  let modelsReady = false
  let modelsLoadPromise: Promise<boolean> | null = null

  // Reusable temp objects for matrix composition
  const _mat4 = new THREE.Matrix4()
  const _pos = new THREE.Vector3()
  const _quat = new THREE.Quaternion()
  const _scale = new THREE.Vector3()
  const _up = new THREE.Vector3(0, 1, 0)

  function ensureModelsLoaded(): Promise<boolean> {
    if (modelsReady) return Promise.resolve(true)
    if (modelsLoadPromise) return modelsLoadPromise

    modelsLoadPromise = (async () => {
      try {
        const models = await Promise.all([
          loadGLB('/models/vegetation/tree.glb'),
          loadGLB('/models/vegetation/tree2.glb'),
        ])

        const capacity = Math.max(1, Math.floor(maxInstances))
        for (const [t, { scene }] of models.entries()) {
          scene.updateMatrixWorld(true)
          const sceneInv = new THREE.Matrix4().copy(scene.matrixWorld).invert()

          scene.traverse((child) => {
            if (!(child as THREE.Mesh).isMesh) return
            const mesh = child as THREE.Mesh
            const srcMat = (
              Array.isArray(mesh.material) ? mesh.material[0] : mesh.material
            ) as THREE.MeshStandardMaterial

            // Bake local transforms once per mesh.
            const localMatrix = new THREE.Matrix4()
              .copy(mesh.matrixWorld)
              .premultiply(sceneInv)
            const geo = mesh.geometry.clone()
            geo.applyMatrix4(localMatrix)
            geo.computeBoundingSphere()
            const bounds = geo.boundingSphere!
            treeRadius[t] = Math.max(
              treeRadius[t],
              bounds.center.length() + bounds.radius
            )

            // GLB meshes: "Tw"/"Tw.001" = trunk, "Fronds"/"Fronds.001" = leaves
            const isTrunk = mesh.name.startsWith('Tw')
            const mat = snowyStandardMaterial(
              srcMat,
              isTrunk ? undefined : leafSeason
            )
            if (isTrunk) mat.side = THREE.FrontSide

            const im = new THREE.InstancedMesh(geo, mat, capacity)
            im.castShadow = treeCastsShadow
            im.receiveShadow = true

            // Ghost mesh: same geometry, semi-transparent material
            const ghostMat = mat.clone()
            ghostMat.transparent = true
            ghostMat.depthWrite = false
            ghostMat.opacity = GHOST_OPACITY
            ghostMat.alphaTest = 0
            const ghostIm = new THREE.InstancedMesh(geo, ghostMat, capacity)
            ghostIm.castShadow = false
            ghostIm.receiveShadow = true

            // Seed dummy instances so WebGPU pipelines compile during load
            for (const m of [im, ghostIm]) {
              m.count = 1
              _mat4.makeTranslation(0, -100000, 0)
              m.setMatrixAt(0, _mat4)
              m.instanceMatrix.needsUpdate = true
              treeGroup.add(m)
            }

            globalSlots.push({
              mesh: im,
              ghostMesh: ghostIm,
              typeIdx: t,
              leaves: !isTrunk,
            })
          })
        }

        modelsReady = true
        return true
      } catch (e) {
        console.error('Failed to load tree models:', e)
        modelsLoadPromise = null
        return false
      }
    })()
    return modelsLoadPromise
  }

  // Approximate bounds at scale 1.0 per tree type [tree1, tree2]
  const TREE_OCCLUDE_HEIGHT: [number, number] = [2.9, 3.4]
  const TREE_OCCLUDE_HALF_W: [number, number] = [0.8, 1.1]

  const shadow = new THREE.Vector3()
  const HIDDEN = 0
  const VISIBLE = 1
  const GHOST = 2
  const trees = treeTypes.map(
    () => new Map<string, { raw: Float32Array; states: Uint8Array }>()
  )
  const fetchedTiles = new SvelteSet<string>()
  const pendingTiles = new SvelteSet<string>()
  let tilesChanged = true

  function setTile(key: string, data?: TreePlacementData | null) {
    for (const [t, type] of treeTypes.entries()) {
      const raw = data && getTreeInstanceData(data, type)
      if (raw?.length) {
        trees[t].set(key, {
          raw,
          states: new Uint8Array(raw.length / FLOATS_PER_INSTANCE),
        })
        tilesChanged = true
      } else if (trees[t].delete(key)) {
        tilesChanged = true
      }
    }
  }

  function rebuildGlobalMeshes() {
    for (const { mesh, ghostMesh, typeIdx } of globalSlots) {
      mesh.count = ghostMesh.count = 0
      for (const { raw, states } of trees[typeIdx].values()) {
        for (let i = 0; i < states.length; i++) {
          if (states[i] === HIDDEN) continue
          const target = states[i] === GHOST ? ghostMesh : mesh
          if (target.count >= target.instanceMatrix.count) continue
          const base = i * FLOATS_PER_INSTANCE
          _pos.fromArray(raw, base)
          _quat.setFromAxisAngle(_up, raw[base + 3])
          _scale.setScalar(raw[base + 4])
          target.setMatrixAt(target.count++, _mat4.compose(_pos, _quat, _scale))
        }
      }

      for (const target of [mesh, ghostMesh]) {
        if (!target.count) continue
        target.computeBoundingSphere()
        target.instanceMatrix.needsUpdate = true
        // Reattach to force a WebGPU buffer upload.
        treeGroup.add(target)
      }
    }
  }

  function treeState(
    view: THREE.Frustum,
    position: THREE.Vector3,
    type: number,
    scale: number,
    player: Position
  ) {
    const radius = treeRadius[type] * scale + 1
    if (!treeInView(view, position, radius, shadow)) return HIDDEN
    const { x, y, z } = position
    const h = TREE_OCCLUDE_HEIGHT[type] * scale
    const hw = TREE_OCCLUDE_HALF_W[type] * scale
    const run = viewRayRun(
      player.x,
      player.y,
      player.z,
      x - hw,
      y,
      z - hw,
      x + hw,
      y + h,
      z + hw
    )
    return run >= 0 ? GHOST : VISIBLE
  }

  export function update(view: THREE.Frustum, light?: THREE.DirectionalLight) {
    const player = playerPosition
    if (!player || !modelsReady) return
    if (treeCastsShadow && light?.castShadow)
      shadow.subVectors(light.target.position, light.position)
    else shadow.set(0, 0, 0)

    let changed = tilesChanged
    tilesChanged = false
    for (let t = 0; t < trees.length; t++) {
      for (const { raw, states } of trees[t].values()) {
        for (let i = 0; i < states.length; i++) {
          const base = i * FLOATS_PER_INSTANCE
          _pos.fromArray(raw, base)
          const state = treeState(view, _pos, t, raw[base + 4], player)
          if (states[i] !== state) {
            states[i] = state
            changed = true
          }
        }
      }
    }
    if (changed) rebuildGlobalMeshes()
  }

  $effect(() => {
    const tMgr = treeDataManager
    if (!tMgr) return

    return tMgr.onTileUpdated((tileX, tileZ) => {
      setTile(`${tileX}_${tileZ}`, tMgr.getCachedTreeData(tileX, tileZ))
    })
  })

  $effect(() => {
    const tMgr = treeDataManager
    if (!tMgr) return

    return tMgr.onInvalidateAll(() => {
      for (const group of trees) group.clear()
      fetchedTiles.clear()
      pendingTiles.clear()
      tilesChanged = true
    })
  })

  $effect(() => {
    const tMgr = treeDataManager
    if (!tMgr) return

    for (const tile of terrainTiles) {
      const tk = tile.id
      if (fetchedTiles.has(tk) || pendingTiles.has(tk)) continue

      const tileX = Math.round(tile.position[0] / TERRAIN_TILE_SIZE)
      const tileZ = Math.round(tile.position[2] / TERRAIN_TILE_SIZE)

      pendingTiles.add(tk)

      tMgr
        .loadTreeData(tileX, tileZ)
        .then((treeData) => {
          if (!pendingTiles.delete(tk)) return
          setTile(tk, treeData)
          fetchedTiles.add(tk)
          return ensureModelsLoaded()
        })
        .catch(() => {
          pendingTiles.delete(tk)
        })
    }

    const tileIds = new Set(terrainTiles.map((t) => t.id))
    for (const tk of fetchedTiles) {
      if (tileIds.has(tk)) continue
      fetchedTiles.delete(tk)
      setTile(tk)
    }
  })
</script>

<T is={treeGroup} />
