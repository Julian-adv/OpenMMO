import { expect, it } from 'vitest'
import { Frustum, OrthographicCamera, Vector3 } from 'three'
import { treeInView } from './tree-visibility'

const camera = new OrthographicCamera(-5, 5, 5, -5, 0.1, 100)
const view = new Frustum().setFromProjectionMatrix(camera.projectionMatrix)
const shadow = new Vector3(1, -1, 0)

it('keeps trees touching the view and offscreen casters whose shadows reach it', () => {
  expect(treeInView(view, new Vector3(6, 0, -10), 1, shadow)).toBe(true)
  expect(treeInView(view, new Vector3(-20, 20, -10), 1, shadow)).toBe(true)
})

it('rejects trees when the shadow misses the view or is disabled', () => {
  expect(treeInView(view, new Vector3(-20, 0, -10), 1, shadow)).toBe(false)
  expect(treeInView(view, new Vector3(20, -20, -10), 1, shadow)).toBe(false)
  expect(treeInView(view, new Vector3(-20, 20, -10), 1, new Vector3())).toBe(
    false
  )
})
