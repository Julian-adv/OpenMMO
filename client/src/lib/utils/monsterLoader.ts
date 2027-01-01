import { useLoader } from '@threlte/core'
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { MeshoptDecoder } from 'three/examples/jsm/libs/meshopt_decoder.module.js'
import { prepareWildlife } from '../components/game-scene/wildlife/model'
import { releaseGLTFParser } from './gltfCache'

// Threlte runs the transform only for the first request, including preloads.
export function useMonsterLoader() {
  const loader = useLoader(GLTFLoader, {
    extend: (loader) => loader.setMeshoptDecoder(MeshoptDecoder),
  })
  return (url: string) =>
    loader.load(url, {
      transform(gltf) {
        releaseGLTFParser(gltf)
        if (url.startsWith('/models/wildlife/')) {
          prepareWildlife(gltf.scene)
          gltf.parser.associations.clear()
        }
        return gltf
      },
    })
}
