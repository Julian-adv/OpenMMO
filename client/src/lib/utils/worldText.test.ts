import { Group, OrthographicCamera, WebGPUCoordinateSystem } from 'three'
import { expect, it, vi } from 'vitest'
import { playerHitHeight, WorldText } from './worldText'

it('keeps hits above titles and the local health bar at low zoom', () => {
  const camera = new OrthographicCamera(-10, 10, 10, -10)
  camera.zoom = 0.35
  camera.updateProjectionMatrix()
  const unit = 17.5
  const hit = playerHitHeight(camera, 1000, 2.5, 8, true)
  const barTop = (2.5 - 0.3) * unit + 8
  expect(hit * unit - barTop).toBeGreaterThan(16 + 13 + 6)
})

it('tracks the projected anchor and hides labels clipped by the camera or parent', () => {
  const camera = new OrthographicCamera(-4, 4, 3, -3, 1, 11)
  camera.coordinateSystem = WebGPUCoordinateSystem
  camera.updateProjectionMatrix()
  const anchor = new Group()
  const parent = new Group().add(anchor)
  parent.position.set(1, 0, -4)
  anchor.scale.setScalar(0.5)
  parent.updateMatrixWorld()
  const style = { setProperty: vi.fn(), translate: '' }
  const el = { hidden: false, style } as unknown as HTMLElement
  const label = new WorldText(el)
  const place = () =>
    label.place(anchor, camera, { width: 800, height: 600 }, -0.04)
  place()
  expect(el.hidden).toBe(false)
  expect(style.translate).toBe('500px 302px')
  expect(style.setProperty).toHaveBeenCalledWith('--unit', '50px')
  place()
  expect(style.setProperty).toHaveBeenCalledOnce()

  parent.visible = false
  place()
  expect(el.hidden).toBe(true)
  parent.visible = true
  camera.zoom = 2
  camera.updateProjectionMatrix()
  place()
  expect(el.hidden).toBe(false)
  expect(style.translate).toBe('600px 304px')
  expect(style.setProperty).toHaveBeenLastCalledWith('--unit', '100px')

  for (const z of [-0.5, -12]) {
    parent.position.z = z
    parent.updateMatrixWorld()
    place()
    expect(el.hidden).toBe(true)
  }
})
