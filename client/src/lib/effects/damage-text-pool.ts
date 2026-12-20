import * as THREE from 'three'
import { MeshBasicNodeMaterial } from 'three/webgpu'
import { languages, translate } from '../i18n'
import type { PlayerDamageInfo, PlayerGoldInfo } from '../stores/gameStore'
import { drawOutlinedText } from '../utils/textBadge'
import { createTextTexture } from '../utils/text-label-pool'
import { WorldText } from '../utils/worldText'

const CANVAS_W = 512
const CANVAS_H = 128
const PX_FONT = 64
const FONT = `${PX_FONT}px sans-serif`
const PIXELS_PER_UNIT = 256
const OUTLINE_PX = 7
const MAX_SLOTS = 48
const LIFE_S = 1
const RISE_M_PER_S = 0.75
const missLabels = languages.map(({ value }) =>
  translate('combat.missLabel', {}, value)
)
const GLYPHS = [...new Set('0123456789!+-gsc .' + missLabels.join(''))]
const COLUMNS = 6
const CELL_W = 80
const MAX_GLYPHS = 24
const STYLE = {
  color: '#ffffff',
  outlineColor: '#000000',
  outlineWidth: OUTLINE_PX,
}

const FULL_LABEL = { width: CANVAS_W, u: 0, v: 1, u2: 1, v2: 0 }

function createAtlas() {
  const canvas = document.createElement('canvas')
  canvas.width = COLUMNS * CELL_W
  canvas.height = Math.ceil(GLYPHS.length / COLUMNS) * CANVAS_H
  const ctx = canvas.getContext('2d')!
  ctx.font = FONT
  const glyphs = new Map<string, typeof FULL_LABEL>()
  for (let i = 0; i < GLYPHS.length; i++) {
    const char = GLYPHS[i]
    const x = (i % COLUMNS) * CELL_W
    const y = Math.floor(i / COLUMNS) * CANVAS_H
    drawOutlinedText(ctx, char, x + CELL_W / 2, y + CANVAS_H / 2, STYLE)
    glyphs.set(char, {
      width: ctx.measureText(char).width,
      u: x / canvas.width,
      v: 1 - y / canvas.height,
      u2: (x + CELL_W) / canvas.width,
      v2: 1 - (y + CANVAS_H) / canvas.height,
    })
  }
  const texture = createTextTexture(canvas)
  return { texture, glyphs }
}

const indices: number[] = []
for (let i = 0; i < MAX_GLYPHS * 4; i += 4) {
  indices.push(i, i + 1, i + 2, i + 2, i + 1, i + 3)
}
const QUAD_INDEX = new THREE.Uint16BufferAttribute(indices, 1)

function createGeometry() {
  const geometry = new THREE.BufferGeometry()
  geometry.setIndex(QUAD_INDEX)
  geometry.setAttribute(
    'position',
    new THREE.BufferAttribute(new Float32Array(MAX_GLYPHS * 12), 3)
  )
  geometry.setAttribute(
    'uv',
    new THREE.BufferAttribute(new Float32Array(MAX_GLYPHS * 8), 2)
  )
  return geometry
}

interface Slot {
  mesh: THREE.Mesh<THREE.BufferGeometry, MeshBasicNodeMaterial>
  popup?: WorldText
  fallback?: THREE.CanvasTexture
  text?: string
  owner: DamageTextEmitter | null
  life: number
  yOffset: number
}

class DamageTextPool {
  readonly group = new THREE.Group()
  readonly atlas = createAtlas()
  private readonly slots: Slot[] = []
  private readonly numbers = new Set<Slot>()
  private cursor = 0

  constructor() {
    this.group.name = 'damage-text'
    for (let i = 0; i < MAX_SLOTS; i++) this.slots.push(this.createSlot())
  }

  acquire(
    owner: DamageTextEmitter,
    text: string,
    color: string,
    damage: boolean
  ): Slot {
    let slot = this.slots.find((s) => s.owner === null)
    if (!slot) {
      slot = this.slots[this.cursor]
      this.cursor = (this.cursor + 1) % MAX_SLOTS
    }
    slot.mesh.material.visible = !damage
    if (damage) {
      const popup = (slot.popup ??= new WorldText(
        document.createElement('div')
      ))
      const el = popup.element
      el.className = 'damage-number'
      el.textContent = text
      el.style.color = color
      this.numbers.add(slot)
    } else {
      this.removeNumber(slot)
      if (slot.text !== text) {
        this.setText(slot, text)
        slot.text = text
      }
      slot.mesh.material.color.set(color)
    }
    slot.owner = owner
    slot.mesh.visible = true
    return slot
  }

  renderDamage(
    dom: HTMLElement,
    camera: THREE.Camera,
    size: { width: number; height: number }
  ) {
    for (const { mesh, popup } of this.numbers) {
      if (!popup) continue
      const el = popup.element
      if (el.parentNode !== dom) dom.appendChild(el)
      popup.fade(mesh.material.opacity)
      popup.place(mesh, camera, size)
    }
  }

  private removeNumber(slot: Slot) {
    if (this.numbers.delete(slot)) slot.popup?.element.remove()
  }

  private setText(slot: Slot, text: string) {
    const { geometry, material } = slot.mesh
    const { texture, glyphs } = this.atlas
    const { position, uv } = geometry.attributes
    let width = 0
    let numeric = text.length > 0 && text.length <= MAX_GLYPHS
    for (let i = 0; numeric && i < text.length; i++) {
      const glyph = glyphs.get(text[i])
      if (glyph) width += glyph.width
      else numeric = false
    }
    const scale =
      (numeric ? Math.min(1, (CANVAS_W - OUTLINE_PX * 2) / width) : 1) /
      PIXELS_PER_UNIT
    const count = numeric ? text.length : 1
    material.map = numeric ? texture : this.drawLabel(slot, text)
    let x = -(numeric ? width : CANVAS_W) / 2
    const halfWidth = (numeric ? CELL_W : CANVAS_W) / 2
    const halfHeight = (CANVAS_H * scale) / 2
    for (let i = 0; i < count; i++) {
      const glyph = numeric ? glyphs.get(text[i])! : FULL_LABEL
      const center = x + glyph.width / 2
      const left = (center - halfWidth) * scale
      const right = (center + halfWidth) * scale
      const j = i * 4
      position.setXYZ(j, left, halfHeight, 0)
      position.setXYZ(j + 1, left, -halfHeight, 0)
      position.setXYZ(j + 2, right, halfHeight, 0)
      position.setXYZ(j + 3, right, -halfHeight, 0)
      const { u, v, u2, v2 } = glyph
      uv.setXY(j, u, v)
      uv.setXY(j + 1, u, v2)
      uv.setXY(j + 2, u2, v)
      uv.setXY(j + 3, u2, v2)
      x += glyph.width
    }
    position.needsUpdate = true
    uv.needsUpdate = true
    geometry.setDrawRange(0, count * 6)
  }

  // Item names may include glyphs outside the atlas.
  private drawLabel(slot: Slot, text: string) {
    if (!slot.fallback) {
      const canvas = document.createElement('canvas')
      canvas.width = CANVAS_W
      canvas.height = CANVAS_H
      slot.fallback = createTextTexture(canvas)
    }
    const ctx = slot.fallback.image.getContext('2d')!
    ctx.clearRect(0, 0, CANVAS_W, CANVAS_H)
    ctx.font = FONT
    const width = ctx.measureText(text).width
    const maxWidth = CANVAS_W - OUTLINE_PX * 2
    if (width > maxWidth) {
      ctx.font = `${Math.floor((PX_FONT * maxWidth) / width)}px sans-serif`
    }
    drawOutlinedText(ctx, text, CANVAS_W / 2, CANVAS_H / 2, STYLE)
    slot.fallback.needsUpdate = true
    return slot.fallback
  }

  free(slot: Slot) {
    this.removeNumber(slot)
    slot.owner = null
    slot.mesh.visible = false
  }

  private createSlot(): Slot {
    const material = new MeshBasicNodeMaterial()
    material.map = this.atlas.texture
    material.transparent = true
    material.depthWrite = false
    material.depthTest = false
    const mesh = new THREE.Mesh(createGeometry(), material)
    mesh.renderOrder = 4
    mesh.visible = false
    mesh.frustumCulled = false
    this.group.add(mesh)
    return {
      mesh,
      owner: null,
      life: 0,
      yOffset: 0,
    }
  }
}

export const damageTextPool = new DamageTextPool()

export interface DamageTextInfos {
  damage?: PlayerDamageInfo
  regen?: PlayerDamageInfo
  gold?: PlayerGoldInfo
}

export function formatDamageLabel(
  damage: Pick<PlayerDamageInfo, 'hit' | 'damage' | 'critical' | 'effective'>
): { text: string; color: string } {
  if (!damage.hit) {
    return { text: translate('combat.missLabel'), color: '#a0aec0' }
  }
  if (damage.critical && damage.effective) {
    return { text: `${damage.damage}!`, color: '#ffe066' }
  }
  if (damage.critical) {
    return { text: `${damage.damage}!`, color: '#ffbf47' }
  }
  if (damage.effective) {
    return { text: `${damage.damage}`, color: '#ff8c42' }
  }
  return { text: `${damage.damage}`, color: '#ff4d4d' }
}

export class DamageTextEmitter {
  private slots: Slot[] = []
  private lastDamageTrigger = 0
  private lastRegenTrigger = 0
  private lastGoldTrigger = 0

  update(
    deltaTime: number,
    baseX: number,
    baseY: number,
    baseZ: number,
    camera: THREE.Camera,
    infos: DamageTextInfos,
    yOffset: number,
    hitOffset = yOffset
  ) {
    const { damage, regen, gold } = infos
    if (damage && damage.trigger !== this.lastDamageTrigger) {
      this.lastDamageTrigger = damage.trigger
      const label = formatDamageLabel(damage)
      this.spawn(
        label.text,
        label.color,
        damage.hit ? hitOffset : yOffset,
        damage.hit
      )
    }
    if (regen && regen.trigger !== this.lastRegenTrigger) {
      this.lastRegenTrigger = regen.trigger
      this.spawn(`+${regen.damage}`, '#48bb78', yOffset)
    }
    if (gold && gold.trigger !== this.lastGoldTrigger) {
      this.lastGoldTrigger = gold.trigger
      this.spawn(
        translate('currency.copperGained', { amount: gold.amount }),
        '#f6c453',
        yOffset
      )
    }
    if (this.slots.length === 0) return
    let live = 0
    for (const slot of this.slots) {
      // Stolen by the pool while we were not looking
      if (slot.owner !== this) continue
      slot.life -= deltaTime
      if (slot.life <= 0) {
        damageTextPool.free(slot)
        continue
      }
      this.slots[live++] = slot
      slot.mesh.material.opacity = Math.min(1, slot.life * 2)
      slot.mesh.position.set(baseX, baseY, baseZ)
      slot.mesh.quaternion.copy(camera.quaternion)
      slot.mesh.translateY(slot.yOffset + (LIFE_S - slot.life) * RISE_M_PER_S)
    }
    this.slots.length = live
  }

  dispose() {
    for (const slot of this.slots) {
      if (slot.owner === this) damageTextPool.free(slot)
    }
    this.slots.length = 0
  }

  /** Whether any of its labels is still on screen. */
  get active(): boolean {
    return this.slots.length > 0
  }

  spawn(text: string, color: string, yOffset: number, damage = false) {
    const slot = damageTextPool.acquire(this, text, color, damage)
    slot.life = LIFE_S
    slot.yOffset = yOffset
    slot.mesh.material.opacity = 1
    if (!this.slots.includes(slot)) this.slots.push(slot)
  }
}
