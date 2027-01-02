import { MathUtils, type SkinnedMesh } from 'three'
import { pulse } from '../../src/lib/components/game-scene/wildlife/motion'
import { placeFoot, tiltLeg } from './leg'
import { foreleg, hindleg, placeToes } from './rabbitHop'

export const rabbitDeathDuration = 1.2

export function rabbitDeath(mesh: SkinnedMesh, phase: number) {
  const { bones } = mesh.skeleton
  const [body, head, tail] = bones
  const [eyes, nearEar, farEar] = head.children
  const ease = (start: number, end: number) =>
    MathUtils.smoothstep(phase, start, end)
  const recoil = ease(0.02, 0.16) - ease(0.21, 0.38)
  const buckle = ease(0.23, 0.39)
  const sink = ease(0.3, 0.52)
  const roll = ease(0.32, 0.61) ** 1.5
  const settle = ease(0.61, 0.83)
  const bounce = pulse(phase, 0.61, 0.7, 0.83)
  const pitch = -0.56 * recoil + 0.24 * (buckle - ease(0.37, 0.58))
  body.rotation.x = pitch
  body.position.y = 0.035 * recoil - 0.05 * sink - 0.11 * Math.sin(pitch)
  body.position.z = -0.095 * recoil - 0.16 * Math.sin(pitch)

  // Place the paws before rolling onto the near hind foot.
  const reach = ease(0.22, 0.37)
  const lift = ease(0, 0.16) - reach
  const kick = pulse(phase, 0.55, 0.68, 0.87)
  const extend = 0.65 * ease(0.48, 0.64) + 1.35 * kick
  placeFoot(
    bones,
    foreleg,
    foreleg.footY + 20 * lift - 3.2 * roll + 4 * bounce,
    foreleg.footZ + 9 * reach - 5 * settle + 4 * bounce,
    1.15 * lift + 0.36 * roll - 0.6 * bounce
  )
  placeFoot(
    bones,
    hindleg,
    hindleg.footY - 4 * extend + 7 * kick,
    hindleg.footZ - 8 * extend,
    0.8 * extend
  )

  tiltLeg(bones, foreleg, -0.52 * ease(0.36, 0.62) + 0.27 * bounce)
  tiltLeg(bones, hindleg, -0.13 * ease(0.51, 0.81) + 0.36 * kick)
  placeToes(bones)

  const tilt = 1.68 * roll - 0.2 * settle - 0.35 * bounce
  body.rotation.set(pitch, 0, tilt, 'ZXY')
  body.position.x =
    0.075 * (Math.cos(tilt) - 1) - body.position.y * Math.sin(tilt)

  const drop = ease(0.44, 0.65) ** 2
  const nod = pulse(phase, 0.65, 0.73, 0.86)
  head.position.x -= 0.043 * drop + 0.012 * settle - 0.028 * nod
  head.rotation.set(
    -0.32 * recoil + 0.42 * buckle - 0.24 * drop - 0.18 * nod,
    -0.24 * recoil - 0.17 * drop,
    -0.38 * (roll - drop)
  )
  const close = ease(0.1, 0.32)
  eyes.scale.y = 1 - 0.95 * close
  eyes.position.z -= 0.003 * close ** 3
  const sweep = ease(0.04, 0.19) - ease(0.22, 0.44)
  nearEar.rotation.x = -0.82 * sweep - 1.08 * ease(0.43, 0.76)
  nearEar.rotation.z = 0.32 * sweep + 0.28 * ease(0.56, 0.84)
  farEar.rotation.x = -0.6 * sweep - 0.93 * ease(0.5, 0.88) + 0.38 * nod
  farEar.rotation.z = -0.36 * sweep + 0.61 * ease(0.62, 0.96)
  tail.rotation.x = 0.85 * recoil - 0.36 * sink + 0.6 * kick

  mesh.updateMatrixWorld(true)
  mesh.computeBoundingBox()
  body.position.y -= mesh.boundingBox!.min.y
}
