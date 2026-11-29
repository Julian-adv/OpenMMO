import * as THREE from 'three'
import { PMREMGenerator, WebGPURenderer } from 'three/webgpu'
import { OrbitControls } from 'three/examples/jsm/controls/OrbitControls.js'
import { RoomEnvironment } from 'three/examples/jsm/environments/RoomEnvironment.js'
import { configureGLTFRenderer, loadGLB } from '../lib/utils/gltfCache'
import {
  loadCharacterAnimationPack,
  loadCharacterModel,
} from '../lib/utils/characterModel'
import {
  createCharacterModelRoot,
  findBoneByName,
  getGltfAnimations,
} from '../lib/utils/characterAnimationUtils'
import {
  CHARACTER_ANIMATION_PACK_PATHS,
  MODULAR_FEMALE_MODEL_PATH,
  MODULAR_MALE_MODEL_PATH,
} from '../lib/utils/modelPaths'
import { forearmLength, poseMainHandProp } from '../lib/utils/handProps'
import { FEMALE_BOOTS_PROPERTY } from '../lib/utils/femaleCharacter'

const BOWS = ['bow', 'crypt_warbow', 'shadow_bow'] as const
type Bow = (typeof BOWS)[number]
type Mode = 'held' | 'single' | 'lineup'

const host = document.getElementById('view')!
const status = document.getElementById('status')!
const play = document.getElementById('play') as HTMLButtonElement
const scrub = document.getElementById('scrub') as HTMLInputElement
const anim = document.getElementById('anim') as HTMLFieldSetElement
const bodyField = document.getElementById('body') as HTMLFieldSetElement
const radio = (name: string) =>
  (document.querySelector(`input[name=${name}]:checked`) as HTMLInputElement)
    .value

function bowPath(bow: Bow) {
  return `/models/weapons/${bow}.glb`
}

async function main() {
  const renderer = new WebGPURenderer({ antialias: true })
  renderer.setPixelRatio(Math.min(devicePixelRatio, 2))
  renderer.toneMapping = THREE.ACESFilmicToneMapping
  await renderer.init()
  configureGLTFRenderer(renderer)
  host.append(renderer.domElement)

  const scene = new THREE.Scene()
  scene.background = new THREE.Color('#172024')
  const pmrem = new PMREMGenerator(renderer)
  scene.environment = pmrem.fromScene(new RoomEnvironment()).texture
  scene.environmentIntensity = 0.6
  scene.add(new THREE.HemisphereLight('#e1ecf2', '#55605c', 1.6))
  const key = new THREE.DirectionalLight('#fff1e0', 2.6)
  key.position.set(-3, 6, 5)
  const fill = new THREE.DirectionalLight('#b1cbe8', 1.4)
  fill.position.set(3, 3, -4)
  scene.add(key, fill)
  const floor = new THREE.GridHelper(10, 20, '#3c4749', '#2c3639')
  scene.add(floor)

  const camera = new THREE.PerspectiveCamera(32, 1, 0.01, 60)
  const controls = new OrbitControls(camera, renderer.domElement)
  controls.enableDamping = true

  const loadBody = async (path: string) => {
    const gltf = await loadCharacterModel(path)
    const { modelRoot, clonedScene } = createCharacterModelRoot(gltf.scene)
    const pack = await loadCharacterAnimationPack(
      path,
      CHARACTER_ANIMATION_PACK_PATHS.combatRanged
    )
    const source = getGltfAnimations(pack).find((c) => c.name === 'bow_shoot')
    if (!source) throw new Error('bow_shoot 동작을 찾지 못했습니다.')
    const clip = source.clone()
    clip.tracks = clip.tracks.filter(
      (track) => !track.name.endsWith(`.${FEMALE_BOOTS_PROPERTY}`)
    )
    const mixer = new THREE.AnimationMixer(modelRoot)
    mixer.clipAction(clip).play()
    modelRoot.visible = false
    scene.add(modelRoot)
    return {
      path,
      root: modelRoot,
      hand: findBoneByName(clonedScene, 'LeftHand')!,
      forearm: forearmLength(modelRoot, 'LeftHand', `${path}:LeftHand`),
      mixer,
      clip,
    }
  }
  const bodies = {
    male: await loadBody(MODULAR_MALE_MODEL_PATH),
    female: await loadBody(MODULAR_FEMALE_MODEL_PATH),
  }
  let body = bodies.male

  const display = new THREE.Group()
  scene.add(display)
  let held: THREE.Object3D | null = null
  let playing = true
  let version = 0

  const frame = (
    target: THREE.Vector3,
    distance: number,
    dir: THREE.Vector3
  ) => {
    controls.target.copy(target)
    camera.position.copy(target).addScaledVector(dir.normalize(), distance)
    controls.update()
  }

  async function update(reframe: boolean) {
    const token = ++version
    const mode = radio('mode') as Mode
    const bow = radio('bow') as Bow
    const next = bodies[radio('body') as keyof typeof bodies]
    next.mixer.setTime(body.mixer.time)
    anim.disabled = mode !== 'held'
    bodyField.disabled = mode !== 'held'
    status.removeAttribute('data-error')
    status.textContent = '불러오는 중…'
    const list = mode === 'lineup' ? [...BOWS] : [bow]
    const models = await Promise.all(
      list.map(async (b) => (await loadGLB(bowPath(b))).scene.clone())
    )
    if (token !== version) return
    held?.removeFromParent()
    held = null
    display.clear()
    body.root.visible = false
    body = next
    body.root.visible = mode === 'held'
    floor.visible = mode === 'held'
    if (mode === 'held') {
      held = models[0]
      poseMainHandProp(held, 'bow', body.forearm, body.path)
      body.hand.add(held)
      if (reframe)
        frame(new THREE.Vector3(0, 1.1, 0), 4.2, new THREE.Vector3(1, 0.45, 1))
    } else {
      models.forEach((model, i) => {
        model.rotation.z = Math.PI
        model.position.y =
          (models.length - 1 - i) * 0.45 - ((models.length - 1) * 0.45) / 2
        display.add(model)
      })
      display.position.set(0, 1.2, 0)
      if (reframe)
        frame(
          new THREE.Vector3(0, 1.2, 0),
          mode === 'lineup' ? 3.2 : 2.2,
          new THREE.Vector3(0, 0.15, 1)
        )
    }
    status.textContent =
      mode === 'lineup'
        ? '위에서부터 기본 활, 지하묘지 전투활, 그림자 길드 활'
        : `${bowPath(bow)} 불러옴`
  }

  for (const input of document.querySelectorAll<HTMLInputElement>(
    'aside input[type=radio]'
  ))
    input.onchange = () => void update(input.name === 'mode').catch(fail)
  play.onclick = () => {
    playing = !playing
    play.textContent = playing ? '일시정지' : '재생'
  }
  scrub.oninput = () => {
    playing = false
    play.textContent = '재생'
    body.mixer.setTime(Number(scrub.value) * body.clip.duration)
  }

  const resize = () => {
    camera.aspect = host.clientWidth / Math.max(host.clientHeight, 1)
    camera.updateProjectionMatrix()
    renderer.setSize(host.clientWidth, host.clientHeight)
  }
  new ResizeObserver(resize).observe(host)
  resize()
  await update(true)

  const timer = new THREE.Timer()
  renderer.setAnimationLoop((time) => {
    timer.update(time)
    const dt = timer.getDelta()
    if (playing && body.root.visible) {
      body.mixer.update(dt)
      scrub.value = String(
        (body.mixer.time % body.clip.duration) / body.clip.duration
      )
    }
    controls.update()
    renderer.render(scene, camera)
  })
  document.body.dataset.ready = 'true'
}

function fail(error: unknown) {
  status.dataset.error = ''
  status.textContent = String(error instanceof Error ? error.message : error)
  console.error(error)
}

main().catch(fail)
