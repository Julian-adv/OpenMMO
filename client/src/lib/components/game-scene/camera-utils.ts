import * as THREE from 'three'
import { INITIAL_YAW } from '../../utils/camera-view'

export interface Vector3Like {
  x: number
  y: number
  z: number
}

export interface CameraOffset {
  x: number
  y: number
  z: number
}

export interface ViewportSize {
  width: number
  height: number
}

export const INITIAL_DISTANCE = 50
export const INITIAL_PITCH = Math.atan(1 / Math.sqrt(2))
export const ORTHOGRAPHIC_FRUSTUM_HEIGHT = 20
export const ORTHOGRAPHIC_FRUSTUM_VERTICAL_OFFSET = 0
export const ORTHOGRAPHIC_DEFAULT_ZOOM = 1
export const ORTHOGRAPHIC_MIN_ZOOM = 0.15
export const ORTHOGRAPHIC_MAX_ZOOM = 3
const WHEEL_ZOOM_STEP = 0.95

const ORTHOGRAPHIC_NEAR = 0.1
const ORTHOGRAPHIC_FAR = 500

/** OrbitControls polar angle (from +Y) of the isometric pitch. */
export const ISO_POLAR_ANGLE = Math.PI / 2 - INITIAL_PITCH

/** Offset `distance` from the aim point at the isometric pitch and `yaw`. */
export function cameraOffsetAtYaw(
  yaw: number,
  distance = INITIAL_DISTANCE
): CameraOffset {
  const horizontal = distance * Math.cos(INITIAL_PITCH)
  return {
    x: horizontal * Math.sin(yaw),
    y: distance * Math.sin(INITIAL_PITCH),
    z: horizontal * Math.cos(yaw),
  }
}

export const DEFAULT_CAMERA_OFFSET: CameraOffset =
  cameraOffsetAtYaw(INITIAL_YAW)

/** Back to the isometric pitch at `yaw`, keeping the distance. */
export function resetCameraRotation(
  camera: THREE.OrthographicCamera,
  playerPos: Vector3Like,
  yaw = INITIAL_YAW
): [number, number, number] {
  const distance = Math.hypot(
    camera.position.x - playerPos.x,
    camera.position.y - playerPos.y,
    camera.position.z - playerPos.z
  )
  return updateCameraWithOffset(
    camera,
    playerPos,
    cameraOffsetAtYaw(yaw, distance)
  )
}

export function updateOrthographicFrustum(
  camera: THREE.OrthographicCamera | undefined,
  viewportSize: ViewportSize
) {
  if (!camera) return

  const aspect =
    Math.max(1, viewportSize.width) / Math.max(1, viewportSize.height)
  const halfHeight = ORTHOGRAPHIC_FRUSTUM_HEIGHT / 2
  const halfWidth = halfHeight * aspect

  camera.left = -halfWidth
  camera.right = halfWidth
  camera.top = halfHeight - ORTHOGRAPHIC_FRUSTUM_VERTICAL_OFFSET
  camera.bottom = -halfHeight - ORTHOGRAPHIC_FRUSTUM_VERTICAL_OFFSET
  camera.near = ORTHOGRAPHIC_NEAR
  camera.far = ORTHOGRAPHIC_FAR
  camera.updateProjectionMatrix()
}

export function calculateCameraOffset(
  camera: THREE.OrthographicCamera | undefined,
  target: Vector3Like | null,
  defaultOffset: CameraOffset
): CameraOffset {
  if (!camera || !target) {
    return {
      x: defaultOffset.x,
      y: defaultOffset.y,
      z: defaultOffset.z,
    }
  }

  return {
    x: camera.position.x - target.x,
    y: camera.position.y - target.y,
    z: camera.position.z - target.z,
  }
}

export function updateCameraWithOffset(
  camera: THREE.OrthographicCamera,
  playerPos: Vector3Like,
  offset: CameraOffset
): [number, number, number] {
  camera.position.set(
    playerPos.x + offset.x,
    playerPos.y + offset.y,
    playerPos.z + offset.z
  )
  camera.lookAt(playerPos.x, playerPos.y, playerPos.z)

  return [playerPos.x, playerPos.y, playerPos.z]
}

export function applyWheelZoom(
  camera: THREE.OrthographicCamera | undefined,
  event: WheelEvent
) {
  if (!camera) return
  event.preventDefault()
  const factor = event.deltaY > 0 ? WHEEL_ZOOM_STEP : 1 / WHEEL_ZOOM_STEP
  camera.zoom = Math.max(
    ORTHOGRAPHIC_MIN_ZOOM,
    Math.min(ORTHOGRAPHIC_MAX_ZOOM, camera.zoom * factor)
  )
  camera.updateProjectionMatrix()
}

export function resetCameraToInitialState(
  camera: THREE.OrthographicCamera,
  playerPos: Vector3Like,
  cameraOffset: CameraOffset
): [number, number, number] {
  camera.position.set(
    playerPos.x + cameraOffset.x,
    playerPos.y + cameraOffset.y,
    playerPos.z + cameraOffset.z
  )
  camera.lookAt(playerPos.x, playerPos.y, playerPos.z)

  camera.zoom = ORTHOGRAPHIC_DEFAULT_ZOOM
  camera.updateProjectionMatrix()

  return [playerPos.x, playerPos.y, playerPos.z]
}
