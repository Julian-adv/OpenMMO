import {
  Vector3,
  WebGPUCoordinateSystem,
  type Camera,
  type Object3D,
} from 'three'

type Viewport = { width: number; height: number }
const projected = new Vector3()

export function playerHitHeight(
  camera: Camera,
  viewportHeight: number,
  nameHeight: number,
  localLift: number,
  hasTitle: boolean
) {
  const unit = (camera.projectionMatrix.elements[5] * viewportHeight) / 2
  if (unit <= 0) return nameHeight + 0.04
  // Keep the hit above the nameplate when its fonts reach their minimum size.
  const nameLine = Math.max(15, 0.3 * unit) * 1.12
  const nameTop = Math.max(nameLine / 2, nameLine + 2 - 0.26 * unit)
  const title = hasTitle ? Math.max(12, 0.19 * unit) * 1.12 : 0
  const halfHit = Math.max(12, 0.25 * unit) / 2
  const clearance = localLift + nameTop + title + halfHit + 3
  return Math.max(
    nameHeight + 0.04,
    nameHeight * camera.matrixWorld.elements[5] + clearance / unit
  )
}

export class WorldText {
  private x = NaN
  private y = NaN
  private unit = NaN
  private opacity = NaN

  constructor(readonly element: HTMLElement) {
    element.hidden = true
  }

  fade(opacity: number) {
    if (opacity === this.opacity) return
    this.element.style.opacity = String(opacity)
    this.opacity = opacity
  }

  place(
    anchor: Object3D,
    camera: Camera,
    { width, height }: Viewport,
    offset = 0
  ) {
    const el = this.element
    for (let node: Object3D | null = anchor; node; node = node.parent) {
      if (!node.visible) {
        if (!el.hidden) el.hidden = true
        return
      }
    }

    const p = projected
      .setFromMatrixPosition(anchor.matrixWorld)
      .project(camera)
    const near = camera.coordinateSystem === WebGPUCoordinateSystem ? 0 : -1
    if (p.z < near || p.z > 1 || Math.abs(p.x) > 1.5 || Math.abs(p.y) > 1.5) {
      if (!el.hidden) el.hidden = true
      return
    }

    const unit =
      (camera.projectionMatrix.elements[5] * height * anchor.scale.y) / 2
    const x = Math.round(((1 + p.x) * width) / 2)
    const y = Math.round(((1 - p.y) * height) / 2 - offset * unit)
    const styleUnit = Math.round(unit * 4) / 4
    if (styleUnit !== this.unit) {
      el.style.setProperty('--unit', `${styleUnit}px`)
      this.unit = styleUnit
    }
    if (this.x !== x || this.y !== y) {
      el.style.translate = `${x}px ${y}px`
      this.x = x
      this.y = y
    }
    if (el.hidden) el.hidden = false
  }
}
