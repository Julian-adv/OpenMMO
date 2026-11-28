import { writable } from 'svelte/store'

export const cameraDistance = writable(0)
export const cameraResetNonce = writable(0)

export const requestCameraReset = () => {
  cameraResetNonce.update((nonce) => nonce + 1)
}

export const cameraYawResetNonce = writable(0)

export const requestCameraYawReset = () => {
  cameraYawResetNonce.update((nonce) => nonce + 1)
}
