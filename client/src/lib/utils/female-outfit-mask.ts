import * as THREE from 'three'
import type { GLTF } from 'three/examples/jsm/loaders/GLTFLoader.js'

interface OutfitMask {
  mesh_index: number
  primitive_index: number
  primitive_triangles: number
  hide_triangle_indices: number[]
  vertex_adjustments?: VertexAdjustment[]
  clip_below_y?: TriangleClip
  // Skin kept on the side each plane's normal points to, e.g. up to a glove's cuff.
  clip_planes?: PlaneClip[]
}

interface VertexAdjustment {
  vertex: number
  position: [number, number, number]
  normal: [number, number, number]
}

interface TriangleClip {
  height: number
  outer_start?: number
  outer_slope?: number
  triangle_indices: number[]
}

interface PlaneClip {
  point: [number, number, number]
  normal: [number, number, number]
  triangle_indices: number[]
}

type Clip = TriangleClip | PlaneClip

function filterTriangles(
  geometry: THREE.BufferGeometry,
  hidden: Uint8Array,
  appended: number[] = []
) {
  const source = geometry.index!.array
  let count = appended.length
  for (let i = 0; i < hidden.length; i++) {
    if (!hidden[i]) count += 3
  }
  const Index =
    geometry.attributes.position.count >= 65535 ? Uint32Array : Uint16Array
  const indices = new Index(count)
  let next = 0
  for (let i = 0; i < hidden.length; i++) {
    if (hidden[i]) continue
    indices[next++] = source[3 * i]
    indices[next++] = source[3 * i + 1]
    indices[next++] = source[3 * i + 2]
  }
  indices.set(appended, next)
  geometry.setIndex(new THREE.BufferAttribute(indices, 1))
}

function clipTriangles(
  geometry: THREE.BufferGeometry,
  clips: Clip[],
  hidden: Uint8Array
) {
  const index = geometry.index!
  const position = geometry.attributes.position
  const extras: { a: number; b: number; t: number }[] = []
  const edges = new Map<string, number>()
  const appended: number[] = []
  const distance = (p: THREE.Vector3, clip: Clip) =>
    'normal' in clip
      ? (p.x - clip.point[0]) * clip.normal[0] +
        (p.y - clip.point[1]) * clip.normal[1] +
        (p.z - clip.point[2]) * clip.normal[2]
      : p.y -
        clip.height -
        Math.max(0, Math.abs(p.x) - (clip.outer_start ?? Infinity)) *
          (clip.outer_slope ?? 0)
  const from = new THREE.Vector3()
  const to = new THREE.Vector3()
  const between = new THREE.Vector3()
  const inside = (vertex: number, clip: Clip) =>
    distance(from.fromBufferAttribute(position, vertex), clip) >= 0
  const crossing = (a: number, b: number, clip: Clip) => {
    const key = `${Math.min(a, b)}:${Math.max(a, b)}:${clips.indexOf(clip)}`
    const existing = edges.get(key)
    if (existing !== undefined) return existing
    from.fromBufferAttribute(position, a)
    to.fromBufferAttribute(position, b)
    let low = 0,
      high = 1
    const insideA = distance(from, clip) >= 0
    for (let i = 0; i < 24; i++) {
      const t = (low + high) / 2
      if (distance(between.lerpVectors(from, to, t), clip) >= 0 === insideA)
        low = t
      else high = t
    }
    const t = (low + high) / 2
    const result = position.count + extras.length
    extras.push({ a, b, t })
    edges.set(key, result)
    return result
  }
  for (const clip of clips) {
    for (const triangle of clip.triangle_indices) {
      if (hidden[triangle]) continue
      hidden[triangle] = 1
      const vertices = [0, 1, 2].map((i) => index.getX(triangle * 3 + i))
      const polygon: number[] = []
      for (let i = 0; i < 3; i++) {
        const a = vertices[i],
          b = vertices[(i + 1) % 3]
        const insideA = inside(a, clip)
        const insideB = inside(b, clip)
        if (insideA) polygon.push(a)
        if (insideA !== insideB) polygon.push(crossing(a, b, clip))
      }
      for (let i = 1; i + 1 < polygon.length; i++)
        appended.push(polygon[0], polygon[i], polygon[i + 1])
    }
  }
  if (!extras.length) {
    filterTriangles(geometry, hidden, appended)
    return
  }
  for (const [name, attribute] of Object.entries(geometry.attributes)) {
    const array =
      name === 'skinIndex'
        ? new Uint16Array(
            (attribute.count + extras.length) * attribute.itemSize
          )
        : new Float32Array(
            (attribute.count + extras.length) * attribute.itemSize
          )
    if (
      attribute instanceof THREE.BufferAttribute &&
      !attribute.normalized &&
      attribute.array.constructor === array.constructor
    ) {
      array.set(attribute.array)
    } else {
      for (let i = 0; i < attribute.count; i++)
        for (let j = 0; j < attribute.itemSize; j++)
          array[i * attribute.itemSize + j] = attribute.getComponent(i, j)
    }
    if (name !== 'skinIndex' && name !== 'skinWeight') {
      for (let i = 0; i < extras.length; i++) {
        const { a, b, t } = extras[i]
        for (let j = 0; j < attribute.itemSize; j++)
          array[(attribute.count + i) * attribute.itemSize + j] =
            THREE.MathUtils.lerp(
              attribute.getComponent(a, j),
              attribute.getComponent(b, j),
              t
            )
      }
    }
    geometry.setAttribute(
      name,
      new THREE.BufferAttribute(array, attribute.itemSize)
    )
  }
  const joint = geometry.attributes.skinIndex
  const weight = geometry.attributes.skinWeight
  for (let i = 0; i < extras.length; i++) {
    const { a, b, t } = extras[i]
    const weights = new Map<number, number>()
    for (const [vertex, factor] of [
      [a, 1 - t],
      [b, t],
    ])
      for (let k = 0; k < 4; k++) {
        const bone = joint.getComponent(vertex, k)
        weights.set(
          bone,
          (weights.get(bone) ?? 0) + weight.getComponent(vertex, k) * factor
        )
      }
    const largest = [...weights.entries()]
      .sort((a, b) => b[1] - a[1])
      .slice(0, 4)
    const sum = largest.reduce((value, entry) => value + entry[1], 0)
    for (let k = 0; k < 4; k++) {
      joint.setComponent(position.count + i, k, largest[k]?.[0] ?? 0)
      weight.setComponent(position.count + i, k, (largest[k]?.[1] ?? 0) / sum)
    }
  }
  filterTriangles(geometry, hidden, appended)
}

export function femaleOutfitMask(base?: GLTF) {
  const states = new Map<
    THREE.Mesh,
    {
      original: THREE.BufferGeometry
      covered?: THREE.BufferGeometry
    }
  >()
  const slots = new Map<
    string,
    {
      mesh: THREE.Mesh
      hidden: number[]
      adjustments: VertexAdjustment[]
      clips: Clip[]
    }
  >()
  const equipped = new Set<string>()
  const apply = () => {
    for (const [mesh, state] of states) {
      let hidden: Uint8Array | undefined
      const adjustments = new Map<number, VertexAdjustment>()
      const clips: Clip[] = []
      for (const name of equipped) {
        const slot = slots.get(name)!
        if (slot.mesh === mesh) {
          if (slot.hidden.length || slot.clips.length) {
            hidden ??= new Uint8Array(state.original.index!.count / 3)
            for (const index of slot.hidden) hidden[index] = 1
          }
          for (const item of slot.adjustments)
            adjustments.set(item.vertex, item)
          clips.push(...slot.clips)
        }
      }
      mesh.geometry = state.original
      state.covered?.dispose()
      state.covered = undefined
      if (hidden || adjustments.size) {
        const covered = state.original.clone()
        for (const item of adjustments.values()) {
          covered.attributes.position.setXYZ(item.vertex, ...item.position)
          covered.attributes.normal.setXYZ(item.vertex, ...item.normal)
          const tangent = covered.attributes.tangent
          if (tangent) {
            const n = new THREE.Vector3(...item.normal)
            const t = new THREE.Vector3().fromBufferAttribute(
              tangent,
              item.vertex
            )
            t.addScaledVector(n, -t.dot(n)).normalize()
            tangent.setXYZ(item.vertex, t.x, t.y, t.z)
          }
        }
        if (hidden) {
          if (clips.length) clipTriangles(covered, clips, hidden)
          else filterTriangles(covered, hidden)
        }
        mesh.geometry = state.covered = covered
      }
    }
  }
  const toggle = (name: string, enabled: boolean) => {
    if (enabled && !slots.has(name))
      throw new Error('의상 가림 정보가 없습니다.')
    if (equipped.has(name) === enabled) return false
    if (enabled) equipped.add(name)
    else equipped.delete(name)
    return true
  }
  return {
    register(name: string, value: unknown, target?: THREE.Mesh) {
      const mask = value as OutfitMask | null
      if (
        !mask ||
        !Number.isInteger(mask.mesh_index) ||
        !Number.isInteger(mask.primitive_index) ||
        !Number.isInteger(mask.primitive_triangles) ||
        !Array.isArray(mask.hide_triangle_indices) ||
        mask.hide_triangle_indices.some(
          (index) =>
            !Number.isInteger(index) ||
            index < 0 ||
            index >= mask.primitive_triangles
        )
      )
        throw new Error('의상 가림 정보가 올바르지 않습니다.')
      let body: THREE.Mesh | undefined = target
      if (!target)
        base?.scene.traverse((node) => {
          const association = base.parser.associations.get(node)
          if (
            node instanceof THREE.Mesh &&
            association?.meshes === mask.mesh_index &&
            association.primitives === mask.primitive_index
          )
            body = node
        })
      const original = body && (states.get(body)?.original ?? body.geometry)
      const index = original?.index
      if (
        !body ||
        !original ||
        !index ||
        index.count !== mask.primitive_triangles * 3
      )
        throw new Error('몸체와 의상 가림 정보가 일치하지 않습니다.')
      if (slots.has(name))
        throw new Error('의상 가림 정보가 이미 등록되었습니다.')
      const adjustments = mask.vertex_adjustments ?? []
      const clip = mask.clip_below_y
      if (
        !Array.isArray(adjustments) ||
        adjustments.some(
          (item) =>
            !item ||
            !Number.isInteger(item.vertex) ||
            item.vertex < 0 ||
            item.vertex >= original.attributes.position.count ||
            !Array.isArray(item.position) ||
            item.position.length !== 3 ||
            !item.position.every(Number.isFinite) ||
            !Array.isArray(item.normal) ||
            item.normal.length !== 3 ||
            !item.normal.every(Number.isFinite)
        ) ||
        (adjustments.length > 0 && !original.attributes.normal)
      )
        throw new Error('의상 정점 보정 정보가 올바르지 않습니다.')
      if (
        clip &&
        (!Number.isFinite(clip.height) ||
          !Array.isArray(clip.triangle_indices) ||
          (clip.outer_start !== undefined &&
            (!Number.isFinite(clip.outer_start) || clip.outer_start < 0)) ||
          (clip.outer_slope !== undefined &&
            (!Number.isFinite(clip.outer_slope) || clip.outer_slope < 0)) ||
          clip.triangle_indices.some(
            (i) =>
              !Number.isInteger(i) || i < 0 || i >= mask.primitive_triangles
          ) ||
          !original.attributes.skinIndex ||
          !original.attributes.skinWeight)
      )
        throw new Error('의상 경계 정보가 올바르지 않습니다.')
      const planes = mask.clip_planes ?? []
      const vector = (value: unknown) =>
        Array.isArray(value) &&
        value.length === 3 &&
        value.every(Number.isFinite)
      if (
        !Array.isArray(planes) ||
        planes.some(
          (plane) =>
            !plane ||
            !vector(plane.point) ||
            !vector(plane.normal) ||
            !Array.isArray(plane.triangle_indices) ||
            plane.triangle_indices.some(
              (i) =>
                !Number.isInteger(i) || i < 0 || i >= mask.primitive_triangles
            )
        ) ||
        (planes.length > 0 &&
          (!original.attributes.skinIndex || !original.attributes.skinWeight))
      )
        throw new Error('의상 경계 정보가 올바르지 않습니다.')
      if (!states.has(body)) states.set(body, { original })
      slots.set(name, {
        mesh: body,
        hidden: mask.hide_triangle_indices,
        adjustments,
        clips: [...(clip ? [clip] : []), ...planes],
      })
    },
    setEquipped(name: string, enabled: boolean) {
      if (toggle(name, enabled)) apply()
    },
    setEquippedAll(entries: Record<string, boolean>) {
      let changed = false
      for (const [name, enabled] of Object.entries(entries))
        changed = toggle(name, enabled) || changed
      if (changed) apply()
    },
    /** The mesh's geometry before any mask, which mask triangle indices refer to. */
    source(mesh: THREE.Mesh): THREE.BufferGeometry {
      return states.get(mesh)?.original ?? mesh.geometry
    },
    unregister(name: string) {
      const wasEquipped = equipped.delete(name)
      slots.delete(name)
      if (wasEquipped) apply()
    },
    dispose() {
      for (const [mesh, state] of states) {
        mesh.geometry = state.original
        state.covered?.dispose()
      }
      states.clear()
      slots.clear()
      equipped.clear()
    },
  }
}
