import type * as THREE from 'three'

const MIN_WEIGHT = 1e-4

export function transitionMixerAction(
  activeActions: Set<THREE.AnimationAction>,
  newAction: THREE.AnimationAction,
  fadeSeconds: number,
  options?: {
    preserveLoopTime?: boolean
    beforeFadeOut?: (action: THREE.AnimationAction) => void
  }
) {
  const mixer = newAction.getMixer()
  const outgoing: Array<{ action: THREE.AnimationAction; weight: number }> = []
  let outgoingSum = 0

  for (const action of activeActions) {
    if (action.getMixer() !== mixer) {
      activeActions.delete(action)
      continue
    }
    if (action === newAction) continue
    const weight = action.enabled ? action.getEffectiveWeight() : 0
    if (weight <= MIN_WEIGHT) {
      action.stop()
      activeActions.delete(action)
      continue
    }
    outgoing.push({ action, weight })
    outgoingSum += weight
  }

  const existingWeight =
    activeActions.has(newAction) && newAction.enabled
      ? newAction.getEffectiveWeight()
      : 0
  const reusing = existingWeight > MIN_WEIGHT

  if (!reusing || !options?.preserveLoopTime) newAction.reset()
  newAction.enabled = true
  newAction.paused = false

  if (outgoing.length > 0 && fadeSeconds > 0) {
    const scale = reusing ? existingWeight : outgoingSum
    for (const { action, weight } of outgoing) {
      options?.beforeFadeOut?.(action)
      action.setEffectiveWeight(weight / scale)
      action.fadeOut(fadeSeconds)
    }
    if (reusing) newAction.setEffectiveWeight(1)
    else newAction.fadeIn(fadeSeconds)
  } else {
    for (const { action } of outgoing) {
      action.stop()
      activeActions.delete(action)
    }
    newAction.setEffectiveWeight(1)
  }

  newAction.play()
  activeActions.add(newAction)
}
