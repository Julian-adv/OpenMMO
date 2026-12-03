# Animation Assets

공용 Mixamo 동작 FBX는 `assets/animations/`에 모으고, 단검·대검·인챈트 동작은 같은 폴더의 `dagger/`, `great_sword/`, `enchant_armor/`, `enchant_weapon/`에 보관한다. 캐릭터 리깅 원본과 나머지 전용 애니메이션은 각 제작 폴더에 유지한다. 통합 작업본 `assets/all_animation.blend`는 내부 상대경로를 보존하기 위해 기존 위치에 둔다.

## Modular Human Male 01 — Baked Animation Preview (2026-09-28)

- Final files and restoration: [asset guide](modular-human-male-01.md).
  `animations/animations.glb` contains seven clips: `idle1`, `walk`, `run`, `jump`,
  `combat_idle`, `slash1`, and `dying`. The retained version includes the 2026-09-29 refinements.
- Source: existing Adobe Mixamo game packs and the user-provided palms-down rig,
  `Idle (11).fbx`, confirmed 2026-09-28. Free service; the [Mixamo license record](characters.md#license)
  applies. Original download date was not recorded. Three.js processing adds no generation cost.
  Source hashes and provenance are in the [source record](modular-human-male-01-sources.json).
- The baked file contains the reference hierarchy and animation tracks without meshes,
  textures, skins, or equipment tracks. The preview validates the rig, reference transforms,
  and processing stage, then plays the clips directly. Do not retarget, reground, or apply
  finger corrections again. Apply the model-root rest sole offset once.
- `hand-grips.json` supplies rig-specific sword attachment transforms and walking keyframes;
  these tracks crossfade with the body. The finger profile is used when preparing additional
  game clips, including the missing pinky tracks in the shared locomotion rig.
- Walk grounding was sampled at 120 Hz. Jump uses a constant 0.4343 m downward hip offset,
  preserving its timing, relative trajectory, and joint rotations. Run retains its existing motion.
- `combat_idle` shoulders follow the requested final `slash1` pose while preserving breathing
  and wrist transforms. `idle1` uses the combat grip on the right-hand fingers, spreads the
  right/left arms by 7.5°/2°, and shifts the sword attachment about 22 mm toward the palm.
  Some glove overlap remains; final visual acceptance of all combinations is still pending.
- Game output: nine packs with 51 clips in `client/public/models/characters/modular_male/animations/`.
  Reproduce those packs with `node tools/prepare-modular-character.mjs` using the retained
  final animation and profile. Idle 2–5 reuse corrected idle 1; riding skips grounding.
- Historical checks covered clip reimport, skinning, assembly, transitions, and browser controls.
  Comparison animations, screenshots, reports, and one-off baking/check scripts were removed
  on 2026-09-29 at the user's request. The prior HF revision is recorded in the asset guide.
- **[미사용]** The earlier forward-palm Mixamo rig and Meshy 24-bone trial were not adopted.
  The Meshy trial used Premium, 2026-09-28, task `01a0e679-0cd5-7095-9b8c-27cc9a9dedf2`,
  5 credits. Its original ownership terms and hashes remain in the source record.

## Modular Torch Grip and Footwear Grounding (2026-10-03)

- The user reported open fingers on both hands during torch idle and boots sinking
  into a house floor. The retargeted torch clips retained rest rotations for most fingers.
- `hand-grips.json` now stores a shared two-hand torch grip for `torch_idle1`,
  `torch_idle2`, `torch_walk`, and `torch_run`. The right hand uses the approved
  sword grip; the left fingers curl around the torch and the thumb closes the grip.
  The preparation tool fills missing finger tracks and bakes the pose into the offhand pack.
- Torch idle and walk use sole grounding sampled at 120 Hz. Run keeps its vertical
  arc with a constant offset. All four clips include 2 mm clearance for footwear deformation.
- Runtime footwear offsets are measured in the bind pose when assembling the model.
  Equipment changes select the matching offset without resetting the animated skeleton.
  This corrects the roughly 1 cm sinking observed after switching to barbarian boots.
- Source and license remain the existing Adobe Mixamo packs and modular rig recorded above.
  There are no new generated assets or paid generation calls. Only the modular offhand
  animation pack and the hand profile are updated; the shared source pack is retained.
- Validation: five footwear variants × four clips × 25 poses stayed above the floor,
  with at least 0.53 mm clearance. Run retained 9.7–11.6 cm vertical variation.
  The 108 wrist, arm, leg, and torso rotation tracks remained identical. GLB validation
  reported zero errors or warnings; the Chromium comparison rendered without page errors.
  The 45 related tests, frontend type checks, and lint passed.
- Reproduce the animation output with `node tools/prepare-modular-character.mjs --pack offhand`.

The user's follow-up screenshot exposed a separate house-floor height mismatch. The server
uses the slab center for local player positions, while the rendered 10 cm slab has its top
5 cm higher. The earlier pose comparison used a flat plane and missed this difference.
`PlayerModel.svelte` now aligns the local player's display height to the nearby house surface,
using the current floor level. This also covers stair ramps without changing server positions.
Remote players already resample the surface height; mounts and boats keep their existing placement.
The actual wooden slab comparison measured the barbarian sole 48.77 mm below its top before
the correction and 1.23 mm above it afterward. First- and second-storey slab regression tests,
48 related tests, type checks, and lint passed. The browser comparison reported no page errors.

The torch handle ended inside the closed left fist. Its modular male attachment now uses
the hand-local offset `(0.025, 0.08, 0.012)` metres, exposing the handle below the little
finger and moving it 12 mm out of the palm. Gameplay and character preview share this
placement for both torch variants. A Chromium comparison checked both sides of the grip;
all four torch clips retained the attachment across four sampled poses each, and the flame
tip followed the handle. Other rigs and offhand props kept their previous placement.

## Dagger Double Slash (2026-09-13)

- Source: Adobe [Mixamo](https://www.mixamo.com/), confirmed by the contributor
  on 2026-09-13 for `Stable Sword Inward Slash.fbx` and
  `Stable Sword Outward Slash.fbx`. Originals are preserved in
  `assets/animations/dagger/`; both contain a `mixamo.com` action and a 67-bone rig.
  License: Adobe/Mixamo terms. Adobe's [Mixamo FAQ](https://helpx.adobe.com/creative-cloud/faq/mixamo-faq.html)
  permits royalty-free use in personal, commercial, and nonprofit game projects.
  Mixamo is free; no AI generation. The original download date was not recorded.
- Derived pack: `client/public/models/animations/dagger_preview.glb`,
  containing `dagger_inward` (53/24 seconds) and `dagger_outward` (49/24 seconds).
  Built with `tools/blender-scripts/build_dagger_preview.py -- --source assets/animations/dagger`
  through Blender, using the existing combat armature. Horizontal root motion is
  removed; the existing animation packs and source blend are unchanged.
- Runtime: `PlayerModel.svelte` loads this separate pack for dagger weapons,
  retargets and grounds it for the active character, and builds the combined
  `dagger_double_slash` clip with `daggerSkillAnimation.ts`.
  Inward frames 22–36 and outward
  frames 16–29 (zero-based, 24 fps) are timed and blended into 0.82 seconds.
  Server strike times are 0.190s and 0.425s, shared through
  `data-src/player_anim_timing.csv`. The standalone preview emits no damage.
- Character and weapon reuse the existing rogue and dagger assets. Both VFX
  variants are procedural Three.js geometry/shaders authored in this repository
  on 2026-09-13; no external texture or generated bitmap is used. They follow
  the sampled blade path with different widths, lifetimes, and particles.
  Selected variant A is implemented in-game by `dagger-blade-trail.ts`, using
  a thin teal trail sampled from the equipped blade and a WebGPU-compatible
  additive material. Variant B remains only in the comparison preview.
- Distribution: the two FBXs and derived GLB are submitted through
  [asset contribution PR #11](https://huggingface.co/datasets/jake-song-openmmo/onlinerpg-assets/discussions/11).
  `assets.lock` pins the publicly downloadable contribution commit
  `fb7731cf0899275486471696c55ea011d2641e2d`; all three downloads were verified
  against their SHA-256 hashes. Dataset-owner review and merge are pending.
  Rebuild the pack from the preserved FBX files when needed.
- Modular packs (2026-10-14): `client/public/models/characters/modular_male/animations/dagger_preview.glb`
  and the `modular_female` equivalent hold `dagger_inward` and `dagger_outward` on each modular rig.
  The game loads these per-rig packs; since 10/02 the missing files returned 404 and modular rogues lost the combo.
  They are retargeted and grounded from the old-rig pack above, as the other modular packs are.
  Reproduce with `node tools/prepare-modular-character.mjs --pack dagger_preview` and
  `node tools/prepare-female-knight.mjs --pack dagger_preview`. Clip durations stay 53/24 and 49/24 seconds.
  Animation only: no meshes or textures. Source and license are unchanged; no new generation.

## Skirt Seat (2026-12-03)

- 팩: `client/public/models/characters/modular_female/animations/sit_skirt.glb`. 여성 공용 `social`의 앉기 네 동작
  (`stand_to_sit`, `sit_idle`, `sit_talk`, `sit_to_stand`)을 치마 네 벌(maid, pink_maid, santa, ceremony)마다 굽은
  16동작과 부츠 보정 동반 동작이다. 이름은 `sit_idle@maid` 식이다. 새 생성이나 외부 소스는 없다.
- 이 치마들은 앉으면 허벅지를 피해 들려서 공용 동작의 손이 치마 속에 묻혔다(사용자 지적). 팔(위팔·아래팔·손)만
  두 마디 IK로 다시 풀어, 허벅지 위 10cm 안에 놓인 손이 그 자리 치마 윗면에 얹히게 한다(손 꼭짓점의 하위 5%가
  치마 윗면보다 2cm 아래, 손이 천을 누르는 정도). 허벅지 옆으로 내려간 손가락과 머리 위로 뜬 치마 자락은
  따지지 않는다. 앉아 있을 때 손이 최대 약 8cm 올라간다.
  손목은 공용 동작의 꺾임을 그대로 두어 손이 올라간 아래팔을 따라 돈다. 손 방향을 고정하면 손목이 꺾여
  부자연스러웠고, 절반만 남긴 판과 비교해 사용자가 이 판을 골랐다. 처음엔 손을 치마에서 6mm 띄웠고, 윗면에 맞춘 판도 떠 보여서 2cm 더 내렸다(사용자 지적).
- 런타임: 여성 캐릭터가 이 치마를 입고 있으면 앉기 동작을 이 팩에서 고른다(`femaleSeatedSkirt`). 바지·다른 하의는
  공용 동작 그대로다. `social` 팩은 동결이라 건드리지 않았다.
- 재생성: `node tools/bake-female-skirt-seat.mjs`(공용 `social` 또는 치마·몸 GLB가 바뀌면 다시 굽는다).

## Snow Shovelling (2026-11-18)

- 출처: Adobe [Mixamo](https://www.mixamo.com/) `Digging.fbx`. 사용자가 2026-11-18 내려받아 제공했고 원본은
  `assets/animations/shovel/Digging.fbx`에 보관한다(146프레임, 30fps, SHA-256 `081230f2…bd77`).
  라이선스는 다른 Mixamo FBX와 같은 Adobe/Mixamo 약관이다. 무료, AI 생성 아님.
- 팩: `client/public/models/animations/snow_dig.glb`, 클립 `snow_dig` 하나(4.83초, 전 구간). 수평 루트 이동(최대 12cm)을
  제거했다. `blender -b --python tools/blender-scripts/build_snow_dig.py`로 기존 전투 아마추어에 굽고 blend는 저장하지 않는다.
- 모듈형 팩: `characters/modular_{male,female}/animations/snow_dig.glb`
  (`prepare-modular-character.mjs --pack snow_dig`, `prepare-female-knight.mjs --pack snow_dig`).
- 런타임: 순찰대가 도로의 눈을 치울 때 `PlayerShovelled`를 받은 캐릭터가 서 있는 동안 한 번 재생한다
  ([도로 순찰대](../ROAD_PATROL.md#제설)). 손에 삽 모델은 없다. 게임 화면에서는 확인하지 않았다.

## Ore Cart Push (2026-11-06)

- Source: Adobe [Mixamo](https://www.mixamo.com/) `Push Stop.fbx` (65 bones, 79 frames at 30 fps),
  downloaded by the user on 2026-11-06 and kept in `assets/animations/push/`. The user picked it
  over Mixamo `Push` and `Push Start`, which were deleted.
  License: the Adobe/Mixamo terms recorded under Dagger Double Slash. No AI generation.
- Pack: `client/public/models/animations/cart_push.glb` with one clip, `cart_push`
  (frames 45–79, 34/30 s): the last shove, letting go, and standing up. Earlier frames
  walk while pushing and tread in place once root motion is removed, so they are cut.
  Horizontal hip motion is removed. Built with
  `blender -b --python tools/blender-scripts/build_cart_push.py` on the existing combat armature;
  the source blend is not saved.
- Modular packs: `characters/modular_{male,female}/animations/cart_push.glb`, from
  `node tools/prepare-modular-character.mjs --pack cart_push` and
  `node tools/prepare-female-knight.mjs --pack cart_push`.
- Runtime: `DungeonCartPushed` records the pusher (`cartPushStore.ts`), and `PlayerModel.svelte`
  plays the clip once while that player stands idle, for the pusher and onlookers alike.
  The pack loads on dungeon entry.

- 애니메이션 파이프라인/매핑 규칙 문서: [ANIMATION.md](../ANIMATION.md)
- 말의 애니메이션 출처·분할 구간: [Horse](animals.md#애니메이션-분할) (Sketchfab, CC BY 4.0).

## Mixamo Animations

- mixamo.com에서 받은 fbx를 blender에서 scale 10으로 임포트한다

- Medea By M. Arrebola https://www.mixamo.com/#/?page=1&query=&type=Character
- Walking https://www.mixamo.com/#/?page=1&query=walk&type=Motion%2CMotionPack
- Catwalk Walk Forward https://www.mixamo.com/#/?page=2&query=walk&type=Motion%2CMotionPack
- Standing Torch Walk Forward
- Catwalk Walking

- Run (허리구부리고) https://www.mixamo.com/#/?page=1&query=run&type=Motion%2CMotionPack
- Slow Run https://www.mixamo.com/#/?page=1&query=run&type=Motion%2CMotionPack
- Jogging https://www.mixamo.com/#/?page=1&query=jog&type=Motion%2CMotionPack

- Standing Idle https://www.mixamo.com/#/?page=1&query=idle&type=Motion%2CMotionPack
- Happy Idle
- Dwarf Idle
- Offensive Idle https://www.mixamo.com/#/?page=2&query=idle&type=Motion%2CMotionPack
- Sword And Shield Idle (combat_melee pack, `combat_idle`, 몬스터 `animAttackIdle` + 플레이어 스윙 사이 쿨다운)
  - 2026-08-15에 gnoll 스킨째 받은 FBX(`assets/animations/Sword And Shield Idle.fbx`, 57본, 새끼손가락 없음)를
    `import_mixamo_animation(..., target_armature_name="Armature_combat")`로 bake하고
    `export_animations.py -- --packs combat_melee`로 재export. 힙 흔들림 포함(bake_root_location 기본값).
    액션에 fake user를 켜지 않으면 저장 시 사라진다 (`import_mixamo_animation`은 켜지 않음).
    아주 잔잔한 숨쉬기 자세(머리 ~1cm)라 긴 쿨다운의 몬스터에는 "Offensive Idle" 같은 클립이 더 맞을 수 있다

- Sword and Shield Slash https://www.mixamo.com/#/?page=1&query=slash&type=Motion%2CMotionPack
- Zombie Attack ×2 (combat_melee pack, `claw1`/`claw2`, gnoll `animAttack` — 맨손 발톱 공격, 매 스윙마다 랜덤)
  - 2026-08-15 Mixamo, Without Skin(57본). `assets/animations/Zombie Attack.fbx`(140f, 양손 내려찍기) → `claw1`,
    `assets/animations/Zombie Attack (1).fbx`(80f, 오른손 휘두르기) → `claw2`.
    `import_mixamo_animation(..., target_armature_name="Armature_combat")`로 bake한 뒤 좀비 속도라 잘라내고
    빨리 감았다: claw1은 원본 12–75f를 ×1.5(43f, 1.43s), claw2는 1–56f를 ×1.4(40f, 1.33s)로 정수 프레임에 재샘플.
    두 클립 다 타격 시점이 ≈0.75–0.8s라 gnoll `attackImpactDelay` 750 / `attackDamageTextDelay` 850.
    1700ms 쿨다운보다 짧아 스윙 사이에 `combat_idle`이 잠깐 들어간다.

- 활 쏘기 (combat_ranged pack, `bow_shoot`, 원거리 무기 공격 — [COMBAT.md](../COMBAT.md) 원거리 전투)
  - Standing Aim Recoil https://www.mixamo.com/#/?query=standing+aim&type=Motion%2CMotionPack
    2026-09-04 Mixamo. `assets/animations/bow_shoot.fbx`(22f @30fps = 0.73s).
  - 이 FBX의 리그는 24본에 `Spine01`·`Spine02`·`neck`·`headfront` 같은 비표준 이름을 쓰고 척추가
    `Hips→Spine02→Spine01→Spine` 순서라 Mixamo 표준과 반대다. 이름이 아니라 계층 위치로 짝지어야 해서
    `import_mixamo_animation(..., bone_aliases=...)`로 33본 `Armature`에 bake했다 (23/33 매칭;
    손가락 본은 원본에 없어 rest 유지 — 시위를 쥐는 손가락 동작은 없다).
  - 액션이 둘(1프레임 `clip0|baselayer` 더미 포함) 들어온다. `import_mixamo_animation`은 프레임 폭이
    가장 넓은 것을 고르므로 그대로 두면 된다.
  - fake user를 켜서 `assets/all_animation.blend`에 저장한 뒤 `export_animations.py -- --packs combat_ranged`로 export.

- Standing React Small From Front 02 https://www.mixamo.com/#/?query=standing+react&type=Motion%2CMotionPack
  (combat_melee pack, `hit`, 플레이어 피격 리액션 + 공용 팩 몬스터 `animHit`)
  - 2026-08-23 Mixamo, Without Skin(65본), 24f/0.8s. `assets/animations/Standing React Small From Front 02.fbx`를
    `import_mixamo_animation(..., target_armature_name="Armature_combat")`로 bake하고
    (fake user를 켜야 저장된다) `export_animations.py -- --packs combat_melee`로 뽑은 도너에서
    `graft-glb-clip.py`로 `hit` 클립만 배포본 `combat_melee.glb`에 이식했다 — 기존 8개 클립과
    스켈레톤은 바이트 그대로다. Hips는 첫/끝 프레임이 같아 드리프트 없음.
  - 플레이어 쪽은 `PlayerModel.svelte`가 이 클립을 additive(`makeClipAdditive`, position 트랙 제거)로
    깔아 얹는다. 이동·공격 클립을 끊지 않고 상체만 움찔하게 하려는 것.

- Fishing Cast https://www.mixamo.com/#/?query=fishing&type=Motion%2CMotionPack (fishing pack, `fishing_cast`)
- Fishing Idle https://www.mixamo.com/#/?query=fishing&type=Motion%2CMotionPack (fishing pack, `fishing_idle`)
  - 두 fishing 액션의 `RightHand` 키에는 로컬 Z +40° 오프셋이 bake되어 있다 (탑다운
    카메라에서 로드가 시선 축과 겹쳐 안 보이던 것을 화면에 보이게 트는 각도).
    Mixamo에서 재임포트하면 오프셋이 사라지므로 다시 적용할 것.
  - 릴 조작 (2026-09-21): 자체 제작 `client/src/lib/utils/fishingReel.ts`가 기존 idle에
    양팔 IK를 더한다. 왼손은 `rod_grip`, 오른손은 회전하는 `reel_handle`을 잡는다.
    릴은 `reel_rotor`의 `reel_axis` 축으로 감기·풀기 방향에 맞춰 회전한다.
    오른손은 전완과 일직선이 되도록 손바닥까지 함께 IK로 풀고, 팔꿈치는 뒤쪽으로 유도한다.
    새 외부 애니메이션 소스·유료 생성 서비스 사용 없음. 자체 코드와 리깅에는
    저장소 LICENSE(PolyForm Noncommercial 1.0.0)를 적용하며 기존 Mixamo 동작은 기존 라이선스를 따른다.
  - 낚시 성공 연출 (2026-09-21): `fishingReel.ts`·`fishingCatch.ts`가 기존 idle 위에
    낚싯대 들어 올리기 → 오른손으로 줄 잡기 → 매달린 생선 들어 보이기를 3.6초 동안 적용한다.
    **[미사용]** 실제 캐릭터 포즈 검증용 GIF와 정지 화면 PNG는 2026-10-09 정리했다.
    자체 제작 절차적 동작이며 저장소 LICENSE(PolyForm Noncommercial 1.0.0)를 적용한다.

- Guitar Playing https://www.mixamo.com/#/?page=1&query=Guitar+Playing&type=Motion%2CMotionPack (social pack, `guitar_playing`)
  - 체중 이동이 있어 Hips location bake가 필요한 첫 클립이다.
    `graft-glb-clip.py`로 social 팩에 이어붙였다.

- Clapping https://www.mixamo.com/#/?query=clapping&type=Motion%2CMotionPack (social pack, `clap`, `/emote clap`)
  - Excited와 같은 방식: `assets/animations/Clapping.fbx`(버커니어 스킨, 33본)에서 리타겟 →
    `graft-glb-clip.py`로 이식.

- Twist Dance https://www.mixamo.com/#/?query=twist+dance&type=Motion%2CMotionPack (social pack, `twist`, `/emote twist`)
- Macarena Dance https://www.mixamo.com/#/?query=macarena&type=Motion%2CMotionPack (social pack, `macarena`, `/emote macarena`)
- Chicken Dance https://www.mixamo.com/#/?query=chicken+dance&type=Motion%2CMotionPack (social pack, `chicken`, `/emote chicken`)
  - 세 댄스 모두 Without Skin/30fps FBX를 social.glb 스켈레톤으로 리타겟 bake 후
    `graft-glb-clip.py`로 이식 (2026-08-14).

- Excited https://www.mixamo.com/#/?query=excited&type=Motion%2CMotionPack (social pack, `excited`, `/emote excited`)
  - 예외적으로 Without Skin이 아니라 night_merchant(버커니어) 스킨째 받은 FBX(`assets/animations/Excited.fbx`,
    손가락 본 없는 33본)에서 리타겟했다 — social 팩 스킨 조인트도 33개라 손실 없음.
    social.glb를 타겟 armature로 임포트해 retarget bake 후 `graft-glb-clip.py`로 이식.
    작업 blend: `~/assets_original/excited_social_work.blend`.

- Stand To Sit / Sitting Idle / Sitting Talking / Sit To Stand https://www.mixamo.com/#/?query=sit&type=Motion%2CMotionPack
  (social pack, `stand_to_sit` / `sit_idle` / `sit_talk` / `sit_to_stand` — 의자 `interaction: "sit"`)
  - 2026-08-30 Mixamo, Without Skin(65본)/30fps, `assets/animations/Stand To Sit.fbx` 등 4개를
    `import_mixamo_animation`으로 `Armature`에 bake(fake user)한 뒤 `all_animation.blend`에서
    손봤다: `stand_to_sit`는 끝 자세가 `sit_idle`보다 0.58m 뒤라 Hips를 -Y 0.58 이동(끝 = `sit_idle`
    첫 프레임), 네 클립 모두 Hips를 +Y 0.10 옮겨 등받이 쪽으로 붙였고, `sit_talk`는 44초짜리를 `sit_idle`과 가장 가까운 자세인 1–301f(10초)로 잘랐다.
    도너는 `export_animations.py`를 임시 팩으로 돌려 뽑고 `graft-glb-clip.py`로 4개를 이식했다
    (blend에 twist/macarena/chicken이 없어 social 팩 전체 재export는 막힌다).
  - 앉은 Hips 높이 0.584m, 의자 좌석 0.56m. 카탈로그 `interactOffset.y`는 눈으로 맞춘 값(0.03은
    엉덩이가 10cm 묻혔다) — 발끝은 그만큼 뜬다.

- Female Standing Pose ×3 https://www.mixamo.com/#/?query=standing+pose&type=Motion%2CMotionPack
  (social pack, `stand_pose2`/`stand_pose3`/`stand_pose4` — 메이드 클래스 idle + `/emote stand_pose2` 등 루프 이모트)
- Weight Shift https://www.mixamo.com/#/?query=weight+shift&type=Motion%2CMotionPack
  (social pack, `weight_shift`, `/emote weight_shift` — 루프 이모트)
- Yawn https://www.mixamo.com/#/?query=yawn&type=Motion%2CMotionPack (social pack, `yawn`, `/emote yawn` — 원샷 이모트)
  - 2026-08-31 Mixamo, Without Skin(65본)/30fps. `assets/animations/Female Standing Pose (2).fbx`→`stand_pose2` 식으로
    FBX 번호를 클립 이름에 유지. `import_mixamo_animation`으로 `Armature`에 bake(fake user).
    Standing Pose 3개는 2프레임짜리 정지 포즈라 두 번째 키를 180f로 밀어 6초 홀드로 늘렸다.
    도너는 임시 팩으로 export 후 `graft-glb-clip.py`로 5개를 social.glb에 이식 (sit 클립과 동일 절차).
  - 메이드 클래스는 기본 idle1–5 대신 이 5개를 랜덤 재생한다 (`animations.ts`의
    `CLASS_IDLE_CLIP_NAMES` 클래스→클립 테이블, `PlayerModel.svelte`의 `pickClassIdleClip` —
    같은 클립 연속 재생은 피하고, 첫 miss에 social 팩 로드를 시작한다).

- Annoyed Head Shake https://www.mixamo.com/#/?query=annoyed+head+shake&type=Motion%2CMotionPack (social pack, `shake_head`, `/emote shake_head` — 원샷 이모트)
  - 2026-10-17 Mixamo, 30fps, `assets/animations/Annoyed Head Shake.fbx`. `import_mixamo_animation`으로 `Armature`에 bake(fake user),
    도너 팩 export 후 `graft-glb-clip.py`로 social.glb에 이식. 77프레임(2.6초) 원본 그대로.
    플레이어 캐릭터용 팩은 `node tools/prepare-modular-character.mjs --pack social`과
    `node tools/prepare-female-knight.mjs --pack social`로 다시 만들었다 (기존 클립은 바이트 동일).
  - 무게 초과로 바닥 아이템을 들 수 없을 때 줍기 동작 대신 재생된다.

- Roar https://www.mixamo.com/#/?query=roar&type=Motion%2CMotionPack (social pack, `roar` — 야성의 포효 시전 동작)
  - 2026-10-29 Mixamo, Without Skin(65본)/30fps, `assets/animations/Roar.fbx`. `import_mixamo_animation`으로 `Armature`에 bake(fake user),
    원본 163프레임 중 16–80프레임(웅크림 → 발 구르기 → 양팔을 벌린 포효 → 상체를 숙여 내지르기)만 남겨 1프레임부터 시작하게 옮겼다.
    65프레임(2.17초). 처음엔 56프레임에서 잘랐으나 사용자 확인 후 80프레임까지 늘렸다. 숙인 채 이어지는 나머지(81–163)는 버렸다.
    80프레임에서 Hips가 원점에서 약 25cm 떨어져 있어, 끝나고 idle로 섞일 때 그만큼 미끄러진다.
    도너 팩 export 후 `graft-glb-clip.py`로 social.glb에 이식했다(99채널, 누락 없음). 플레이어 캐릭터용 팩은
    `node tools/prepare-modular-character.mjs --pack social`과 `node tools/prepare-female-knight.mjs --pack social`로 다시 만들었다.
  - 야성의 포효 `AbilityUsed`를 받으면 시전자 모델이 idle·자동 공격 중일 때 한 번 재생한다(`PlayerModel.playRoar`).
- Magic Heal (Mixamo, social pack, `heal` — 치유의 기도 시전 동작)
  - 2026-10-30 Mixamo, Without Skin(65본)/30fps, 사용자가 받은 `Magic Heal.fbx`를 `assets/animations/Magic Heal.fbx`로 옮겼다.
    `import_mixamo_animation`으로 `Armature`에 bake(fake user). 81프레임(2.7초)을 자르지 않고 그대로 쓴다.
    웅크린 자세에서 일어나 한 손을 앞으로 뻗어 손바닥을 펴고(약 1.0–1.7초) 다시 웅크린 자세로 돌아온다.
    중간에 Hips가 약 50cm 앞으로 나갔다가 마지막 프레임에 처음 위치로 돌아온다.
    도너 팩 export 후 `graft-glb-clip.py`로 social.glb에 이식했다(99채널, 누락 없음). 플레이어 캐릭터용 팩은
    `node tools/prepare-modular-character.mjs --pack social`과 `node tools/prepare-female-knight.mjs --pack social`로 다시 만들었다.
  - `HealingPrayed`를 받으면 시전자 모델이 idle·자동 공격 중일 때 한 번 재생한다(`PlayerModel.playHeal`).
    서버가 시전 중 스윙을 막지 않으므로 다음 자동 공격 스윙이 오면 그 스윙이 끊고 들어간다. 이동 중에는 생략된다.
- **[미사용]** Yelling Out, Standing Taunt Battlecry — 같은 날 Mixamo에서 함께 받은 포효 후보.
  `assets/animations/Yelling Out.fbx`, `assets/animations/Standing Taunt Battlecry.fbx`.

## Mixamo Animation Export Workflow

새 Mixamo 애니메이션을 offhand/locomotion 등의 pack에 추가할 때:

1. **Mixamo에서 FBX 다운로드**
   - Format: **FBX Binary**
   - Skin: **Without Skin**
   - FPS: **30**
   - Keyframe Reduction: **none**
   - 이동 동작은 반드시 **In Place** 체크 (Hips location이 bake되므로 그대로 두면
     캐릭터가 제자리를 벗어난다)

2. **Blender에서 import + retarget bake** (Text Editor/Python Console)

   ```python
   import sys
   sys.path.insert(0, r"C:\Users\jake\work\OnlineRPG\tools\blender-scripts")
   from import_mixamo_animation import import_mixamo_animation

   import_mixamo_animation(
       fbx_path=r"Y:\public\web_downloads\Standing Torch Walk.fbx",
       action_name="torch_walk",
   )
   ```

   배포 중인 팩에 클립 하나만 넣을 때는 아래 3~4단계 대신
   `python tools/graft-glb-clip.py 팩.glb 도너.glb 클립이름 출력.glb`를 쓴다
   ([ANIMATION.md](../ANIMATION.md) 참고).

3. **`export_animations.py`의 `EXPORT_PACKS`에 액션 이름 추가** (예: `offhand` pack에 `"torch_walk"`)

4. **Export 실행**

   ```bash
   blender assets/all_animation.blend --background --python tools/blender-scripts/export_animations.py
   # 바뀐 팩만: 나머지 GLB의 바이트(=assets.lock 해시)를 그대로 둔다
   blender assets/all_animation.blend --background --python tools/blender-scripts/export_animations.py -- --packs offhand
   ```

   또는 Blender 내부에서:

   ```python
   exec(open(r"C:\Users\jake\work\OnlineRPG\tools\blender-scripts\export_animations.py").read())
   ```

   Export script는 매 실행마다 `mixamorig:` 프리픽스를 fcurve에서 strip하고, 모든
   layered action의 슬롯 식별자를 대상 armature (`OBArmature`)에 맞게 재-바인딩한다.

5. **클라이언트 코드 연결** (새 애니메이션 타입인 경우)
   - `client/src/lib/types/animations.ts`의 `OffhandAnimationName`에 상수 추가
   - `client/src/lib/components/PlayerModel.svelte`에서 해당 상태에 클립 선택 로직 추가

## 팩에는 메쉬가 없다

배포되는 팩 GLB는 클립과 스켈레톤만 담는다. 런타임은 팩의 메쉬를 그리지 않고
클립(`PlayerModel.svelte`)과 리타게팅용 rest 포즈(`characterAnimationUtils.ts`)만 읽기
때문에, `tools/strip-animation-pack-mesh.py`가 export 직후 지오메트리·머티리얼·텍스처를
걷어낸다 (36.5MB → 2.4MB). 스킨 자체는 남긴다 — three의 GLTFLoader는 skinned mesh가
참조하는 노드만 `Bone`으로 만들기 때문에, 스킨을 지우면 리타게팅이 조용히 실패한다.

## all_animation.blend

모든 팩의 소스. 2026-08-13에 배포본에서 13개 클립을 역임포트해 5팩 전부를 재현할 수
있게 복구했다 (`pickup`, `guitar_playing`, `excited`, `clap`, `torch_idle1/2`,
`torch_walk`, `torch_run`, `dying`, `slash1`–`slash4`).

- 아마추어가 둘이다: 33본 `Armature`(locomotion/social/offhand/fishing)와 69본
  `Armature_combat`(combat_melee 전용, 손가락·눈·`mixamorigSleeve*` 포함). 둘 다 오브젝트
  transform은 identity, rest는 T-pose 직립(Hips z≈1.0)이다.
  - `Armature_combat`은 2026-08-15까지 오브젝트가 X -90°·scale 0.1이고 본이 10배로 구워져 있었고
    rest도 누워 있었다(배포본은 `Armature` 노드 scale 0.1 + 본 10배). 정규화하면서 transform을
    본에 굽고(`Armature.transform`), 6개 액션의 location 키를 ×0.1, rest를 세운 뒤 `Hips` 키를
    `rest_new⁻¹·rest_old·basis`로 재기준했다. 월드 포즈·클립 길이·리타게팅 결과는 정규화 전과 동일함을
    확인했다(three 리타게팅 하네스로 gnoll/knight 힙·발끝 좌표 비교). 정규화 전 blend 백업은
    보관하지 않는다 — 필요하면 HF에서 이전 리비전을 받을 것.
- 어느 팩도 참조하지 않는 잔재 액션: `torch_idle`(= `torch_idle1`),
  `run_down`, `run_sword`, `walk_female`, `walk_tough`, `mixamo.com*`.
- `walk_cat`은 여성 모듈형 리깅본의 전용 걷기 제작에 사용한다.
  [여성 캣워크 제작·검증 기록](modular-human-female-01.md)을 참고한다.
- `dying`은 2026-08-14에 힙을 4cm 내렸다 (시체가 지면에서 떠 있었다). blend와
  배포본 `combat_melee.glb` 양쪽에 반영돼 있으므로 재export해도 유지된다
  (blend는 `Armature_combat`의 `Hips` location[2]에 +0.04 — 정규화 전 단위로 +0.4, 배포본은
  `tools/shift-glb-clip-hips.py`). 이 오프셋은 캐릭터에만 듣는다 — 몬스터는
  로드할 때 클립을 다시 접지시키므로 (`groundRetargetedClips`) 상수 이동이 상쇄된다.

## Known Pitfalls

- **A-pose vs T-pose rest**: Mixamo 원본은 A-pose, 프로젝트 Armature는 T-pose. 리타게팅
  bake 없이 그대로 export하면 팔 등에 identity에 가까운 키프레임이 적용되어 T-pose로
  서 있는 자세가 나온다 (`import_mixamo_animation.py`가 이를 자동 처리).
- **Armature.001 바인딩**: FBX import는 항상 새 Armature.001에 연결된다. `Armature`에
  바인딩된 액션으로 만들려면 retarget bake 단계가 필수.
- **Hips location 스케일**: Mixamo는 센티미터 단위라 Hips pose location을 그대로 쓰면
  캐릭터가 수 km 밖으로 날아간다. `import_mixamo_animation.py`는 rest 대비 월드 변위를
  두 리그의 Hips rest 높이 비로 스케일해 bake한다. 제자리 클립에서 드리프트를 없애려면
  `bake_root_location=False`로 rest에 고정한다.
- **`bake_root_location=False`는 수직 성분까지 죽인다**: Hips가 rest 높이에 못 박히면
  다리가 땅에 닿지 못해 캐릭터가 공중에 뜬다. 걷기·달리기처럼 상하 바운스가 있는
  클립에는 절대 쓰지 말 것 (In Place FBX는 어차피 수평 드리프트가 없다).
  2026-08-14에 offhand 팩(`torch_walk` 5~13cm, `torch_run` 7~17cm, `torch_idle2` 0~6cm
  부양)이 이 문제로 확인되어 `tools/blender-scripts/ground_hips_curve.py`로 복원했다
  — 매 프레임 가장 낮은 발뼈를 `walk`의 접지 높이에 맞춰 Hips 수직 커브를 다시 키잉한다
  (체공 구간이 있는 `torch_run`은 `--shift`로 상수 오프셋만). 적용한 명령:

  ```bash
  blender assets/all_animation.blend --background \
      --python tools/blender-scripts/ground_hips_curve.py -- \
      --ground torch_walk,torch_idle2 --shift torch_idle1,torch_run \
      --clearance 0.007 --apply
  ```

  `--clearance 0.007`은 눈으로 맞춘 값이다: 지상 `walk`와 같은 높이로 접지시키면
  평평한 던전 바닥에서 발이 파묻혀 보인다 (지형은 굴곡·풀이 가려준다).
  델타는 기존 커브에 더해지므로 같은 명령을 다시 돌려도 결과가 같다.
  원본 Mixamo 커브가 필요하면 FBX를 다시 받아 `bake_root_location=True`로 재임포트할 것.

## Ranged Combat

- combat_ranged.glb — 클립 `bow_shoot` 하나 (22프레임 @30fps = 0.73초). 소스와 가공 내역은 위
  [Mixamo Animations](#mixamo-animations)의 "활 쏘기" 항목 참조. Mixamo 라이선스: 무료·로열티 없음·상업 OK,
  원본 파일 단독 재배포 금지 (characters.md License 표).
  33본 `Armature`에서 뽑는다 — offhand·fishing과 같이 런타임 리타게팅 없이 그대로 재생하는 팩이라서다.
  팩이 없으면 근접 slash로 폴백한다(`PlayerModel.svelte`).

## Riding

- `client/public/models/animations/riding.glb` — Blender에서
  직접 만든 기승 자세 `ride` (30fps, 4초 반복, 2026-09-08).
  2026-11-07부터 모듈형 남자 리그(`assets/modular_human_male_01/fitted/base.glb`)에서 만든다.
  이전 `knight.glb` 리그 결과와 비교해 리타게팅 후 관절 위치 차이는 5mm 이내다. 다리를 말 양옆으로 벌리고
  팔은 고삐를 잡는 방향으로 배치했으며, 엉덩이를 원점으로 옮겨 `RideSeat`에 맞춘다.
- 같은 날 고정 자세를 호흡 루프로 바꿨다. 척추 3개 본의 앞뒤 기울기 합계 ±2°,
  좌우 흔들림 합계 ±0.8°에 목·머리의 작은 반대 움직임을 더했다. 엉덩이와 다리의
  로컬 자세는 유지한다. 여자 로그의 머리 이동 폭 약 2.2cm, 손 약 2.8cm이며,
  남녀 기사와 함께 리타게팅 후 움직임·엉덩이 고정·루프 연결을 확인했다.
- 포즈는 자체 제작이며 AI 신규 생성은 없다. 소스 메시·리그는
  [모듈형 남자 캐릭터](modular-human-male-01.md)의 출처와 라이선스를 따른다.
  GLB에 리타게팅에 필요한 스킨 메시를 포함하며 재질·텍스처는 제외한다.
- packed 작업 파일: `assets/horse/rider.blend`.
  재현: `blender -b --python-exit-code 1 -P tools/blender-scripts/prepare_horse_mount.py -- --rider-only`.
- 기존 캐릭터 애니메이션 리타게팅 경로로 각 캐릭터에 적용한다. 브라우저에서
  남녀 기사 모델의 기승·달리기·하차를 확인했다. 말 자체 클립은 [animals.md](animals.md).

## Enchantment hold (2026-09-13)

- `client/public/models/animations/social.glb`에 `enchant_weapon`과 왼손 무기용 `enchant_weapon_left`를 추가했다. Blender 5.1.0에서 제작한 30fps·4초 고정 자세이며 강화 효과 동안 반복하고 기존 mixer의 0.3초 crossfade로 진입·해제한다.
- 척추와 허리를 직립으로 세우고 주손 팔을 어깨 바로 위로 편다. 반대 팔은 어깨 아래로 자연스럽게 내린다. 게임에서 관절을 계산하던 `EnchantWeaponPose`는 제거했다. 무기 소품의 장착 회전만 클립 가중치에 맞춰 보정한다.
- 목과 머리에 시선 회전을 나눠 검을 든 쪽으로 20° 돌리고 32° 위를 바라보도록 키프레임을 조정했다. 왼손 클립은 반대쪽을 바라본다.
- 출처: 기존 `assets/all_animation.blend`의 33본 `Armature`에 자체 제작한 키프레임. 리그와 작업용 메시의 Mixamo 라이선스는 위 항목과 [characters.md](characters.md)를 따른다. 신규 AI 이미지·모션 생성 및 유료 도구 사용은 없다. 작업 파일에는 외부 텍스처가 필요하지 않다.
- 편집 파일: `assets/animations/enchant_weapon/enchant_weapon.blend`. 원본 소셜 팩 스냅샷은 같은 폴더의 `social-source.glb`에 보존한다. `graft-glb-clip.py`로 새 클립만 이식하며, 기존 17개 클립의 키프레임 데이터와 스켈레톤이 그대로임을 확인했다. 런타임은 캐릭터별 리타게팅과 접지 보정 후 캐시한다.
- 재생성: `blender -b --python-exit-code 1 -P tools/blender-scripts/build_enchant_animation.py`.
- Blender에서 편집한 파일을 재내보내기: 같은 명령 뒤에 `-- --export-only`를 붙인다. 원본 `all_animation.blend`는 수정하지 않는다.

## Armor enchantment hold (2026-09-13)

- 출력: `client/public/models/animations/enchant_armor.glb`. `enchant_armor`와 왼손 무기용 대칭 자세 `enchant_armor_left`가 담긴 30fps·4초 고정 자세 팩이다. 강화 중 반복하며 기존 mixer가 0.3초 동안 진입·해제한다.
- 왼팔을 몸 옆에서 살짝 벌리고 팔꿈치를 굽혀 손바닥을 위로 연다. 검을 든 오른팔도 몸에서 살짝 벌리고 팔꿈치를 굽혀 받아들이는 느낌을 주며, 목과 머리는 열린 손 쪽으로 약간 기울인다. 이동·공격·상호작용·기승이 우선한다. 무기의 장착 회전은 내려든 자세에 맞춰 보정한다.
- 출처: 기존 `assets/all_animation.blend`의 33본 `Armature`에 자체 제작한 키프레임. Blender 5.2.0 LTS에서 2026-09-13 KST 제작. 리그와 작업용 메시의 Mixamo 라이선스는 위 항목과 [characters.md](characters.md)를 따른다. 신규 AI 모션 생성·유료 도구 사용은 없다.
- 참고: 사용자 제공 `codex-clipboard-0eb57ed9-770d-465f-bf89-80e3e7382b81.png`. 제작자·생성 도구·생성일·계정 등급·라이선스는 미제공이며, 자세 참고용으로만 사용하고 배포하지 않는다.
- 편집 파일: `assets/animations/enchant_armor/enchant_armor.blend`. 소스와 출력 GLB는 HF 관리 대상이다. 기존 `all_animation.blend`와 `social.glb`를 덮어쓰지 않는다.
- 재생성: `blender -b --python-exit-code 1 -P tools/blender-scripts/build_armor_enchant_animation.py`. 편집한 blend를 재내보낼 때는 `-- --export-only`를 붙인다.

## Great Sword (2026-09-12)

- 제공된 걷기 원본은 뒷걸음질 동작이므로 `great_sword_walk`의 키프레임 순서를 역전해 전진 걷기로 사용한다. 변환 스크립트에서 적용하며 원본 FBX는 보존한다.
- 사용자 제공 FBX: `Great Sword Idle (1).fbx`, `Great Sword Walk.fbx`, `Great Sword Run.fbx`, `Great Sword Slash.fbx`. 출처: Adobe Mixamo(사용자 확인, 2026-09-12). 라이선스 기록은 [characters.md의 Mixamo 항목](characters.md)을 따른다. 모델의 Pro 생성 출처와 구분한다.
- 원본은 `assets/animations/great_sword/`에 보존. `build_great_sword_animations.py`가 기존 `all_animation.blend`의 `Armature_combat`에 리타게팅하고 별도 작업 파일로 저장한다. 기존 애니메이션 팩은 변경하지 않는다.
- 출력: `client/public/models/animations/great_sword.glb`. `great_sword_idle` 7.542초, `great_sword_walk` 1.292초, `great_sword_run` 0.583초, `great_sword_slash` 1.250초(24fps 원본). 수평 루트 이동 제거, 수직 움직임 유지, 시작 프레임 0 정렬. 배포 팩의 캐릭터 메시·재질은 기존 exporter로 제거한다.
- 캐릭터별 리타게팅·지면 보정 후 대검에만 적용한다. Slash의 0.625초 타격 자세를 기존 근접 판정 0.540초에 맞춰 재생 시간을 조정한다(전체 약 1.08초). 종료 후 대검 Idle로 전환한다. 캐릭터 선택 화면도 같은 Idle을 사용한다.
- 재현: `blender -b --python-exit-code 1 -P tools/blender-scripts/build_great_sword_animations.py`. 원본 `all_animation.blend`를 덮어쓰지 않는다.

### 무기 타입별 연결

`data-src/items.csv`의 `weaponType`으로 `data-src/weapon_animations.csv`의 `id`를 조회한다. Great Sword는 `great_sword` 타입이며 같은 타입의 다른 아이템도 설정을 공유한다. 아이템 ID에 따른 애니메이션 분기는 없다.

- `pack`: models 기준 애니메이션 GLB 경로.
- `idle`, `walk`, `run`, `attack`: 상태별 클립 이름. 없는 상태·타입은 기존 공통 동작 사용.
- `attackImpactMs`: 원본 공격 클립의 타격 시점. 기존 근접 판정 시점에 맞춰 재생 시간을 조정한다.
- 손에 쥐는 기준 위치·회전은 이 표가 아니라 [handFits.json](../../client/src/lib/data/handFits.json)의 `type:<weaponType>` 항목이다(2026-11-06 이전).
- `offHandGripReach`: 양손 그립 간 거리(m)가 이 값 이내일 때 검의 손잡이(-X)를 현재 왼손 검지·엄지 사이로 향하게 보정한다. 손을 놓는 동작에서는 1.5배 거리까지 보정을 부드럽게 해제한다. 캐릭터 선택 화면과 게임에서 같은 보정을 적용하며, 해당 팩 이외의 동작에서는 기준 회전으로 돌아간다.

로컬·다른 플레이어·캐릭터 선택 화면은 같은 타입 설정을 사용한다. 양손 장비 제한은 애니메이션 타입과 독립적으로 items.csv의 `hands=2`에서 결정한다. 현재 전용 설정이 등록된 타입은 `great_sword`이며 나머지 타입은 기존 동작을 유지한다.

## Ysolde — Kneeling Excavation / 무릎 꿇고 발굴 (2026-10-24)

- 이졸데의 기존 65본 리그 위에서 프로젝트 자체 두 관절 IK로 무릎·발·팔을 배치한다. 오른손 15개 손가락 관절은 기존 공통 여성 캐릭터의 **강철 장검 `idle_armed`** 그립을 사용한다. 서로 다른 기준 손바닥·손가락 축을 보정하기 위해 손바닥의 해부학적 좌표계에서 각 손가락 마디 방향을 옮긴다(2026-10-25). IK 동작은 프로젝트와 같은 라이선스이며, 검 그립은 기존 Mixamo 파생 동작의 이용 조건을 따른다. 추가 유료 생성·Mixamo 다운로드는 없다. 캐릭터 모델의 Tripo 출처와 기존 동작 라이선스는 [characters.md](characters.md)를 따른다.
- `node tools/build-ysolde-excavation.mjs`와 `.venv/bin/python tools/pack-ysolde-excavation.py`로 재현한다. 원본 클립·최종 검증 기록은 `assets/npcs/ysolde/excavation/`에 보관한다.
- 게임 출력 `client/public/models/animations/ysolde_excavation.glb`: 이졸데 전용 `excavate` 반복 클립, **3.6초**, 약 **75KB**. 모델 메시·텍스처를 중복하지 않는다. 기존 내장 대기·걷기·달리기는 유지하고 전환 시 0.85초 동안 섞는다.
- 사용자 수정: 고개를 약 16cm 들어 올리고 상체 굽힘을 줄였다. 양 손목의 방향을 하완과 맞추고, 삽을 쥔 손은 검 그립을 따른다. 표시한 참고 그림처럼 삽날은 주먹 위쪽·앞쪽을 향한다. 삽끝 접지를 강제하지 않으며 하완 회전은 90° 이내로 제한한다. 기존 손목을 크게 꺾던 자세는 **[미사용]**이며 중간 백업은 사용자 요청으로 2026-10-25 정리했다.
- 검지 수정(2026-10-25): 검지 뿌리를 손끝 쪽으로 18mm 옮긴 캐릭터 리그를 기준으로 다시 제작했다. 강철 장검의 마디 방향을 그대로 옮겨도 검지가 자루에 파고들어 접힌 것처럼 보이던 부분을 해결했다. 관절 보정·원본 표면 유지 검사는 캐릭터 `generation.json`의 `rigging.index_root_correction`에 기록했다.
- 왼손 지지 자세(2026-10-25): 상체를 왼쪽·앞으로 기울이고 손가락을 편 왼손으로 땅을 짚는다. 왼손은 발굴 반복 중 같은 위치·방향을 유지하고, 팔꿈치는 두 관절 IK로 자연스럽게 굽힌다. 손바닥·엄지 밑동과 손가락의 실제 스킨 표면을 검사해 지면 여유를 맞췄다. 오른손 15개 손가락 트랙은 수정 전과 동일하다. 접촉 확인용 임시 화면은 정리하고 지면·손 위치 검증을 `validation.json`에 통합했다.
- 왼손 추가 수정(2026-10-25): 엄지를 검지 쪽으로 모으고 들린 각도를 줄였다. 손목 관절을 25mm 손 쪽으로 옮긴 리그에 맞춰 다시 제작했으며, 중지 밑동의 지지 위치를 기준으로 손바닥 위치를 유지한다. 형상 유지 검사는 캐릭터 `generation.json`의 `rigging.left_wrist_correction`에 기록했다. 변경 전 리그·동작·확대 화면은 사용자 요청으로 정리했다.
- 목·등 수정(2026-10-25): 등 윗부분의 굽힘을 20° 줄이고 목을 앞으로 기울여, 어깨 사이에 묻히던 머리를 이전보다 약 **4cm** 앞으로 뺐다. 오른쪽 어깨도 15° 내려 양손의 기존 위치를 유지한다. 머리의 숙임은 25°를 유지하고 목 뼈 길이는 늘리지 않는다. 109시점 비교에서 양손 위치 차이는 `1e-6m` 미만이며 오른손 손가락 트랙은 동일하다. 비교 수치는 `validation.json`의 `neck_comparison`에 통합하고 중간 비교 화면을 정리했다.
- 109시점 검사에서 발밑 최소 높이는 약 **1cm**, 지지 손의 최소 표면 높이는 **3mm**이며 왼손 위치 변화는 `1e-6m` 미만이다. 오른쪽 손목의 손바닥 방향과 하완 사이 각도는 1° 이내다. 삽끝 높이는 약 **27–38cm**, 순환 끝 위치 차이는 약 `8.1e-9m`다. 강철 장검 그립과 손바닥 기준 마디 방향의 최대 차이는 0.001° 미만이다. glTF Validator 오류·경고 0개(메시 없는 리그의 빈 노드는 정보 항목으로만 기록).
- `/modular-character-preview.html?character=ysolde&motion=excavate&camera=side`에서 발굴 동작을 바로 연다. 게임과 미리보기는 `ysoldeExcavation.ts`의 삽 부착·검 그립 처리를 공유한다. 측면·오른손 확대, 일시정지·구간 탐색·재생 속도, 삽 표시 전환을 지원한다. 페이지 검사 결과는 `validation.json`의 `browser`에 기록한다. 임시 검수 페이지·로그·비교 화면은 2026-10-25 정리했으며, 현재 개발 미리보기와 반복 검사 스크립트 두 개를 유지한다.
- 낮 순찰의 두 야외 구역에서 각각 65% 확률로 반경 1.25m 안의 새 위치를 뽑고, 도착하면 15–18초 발굴한다. 길이 막히면 발굴하지 않는다. 서버가 작업 자세를 주변 플레이어에게 전파하며, 일반 플레이어의 감정 표현 메뉴에는 추가하지 않는다. 발굴로 지형을 변경하거나 보상을 생성하지 않는다.

## Dagger Basic Thrust (2026-10-27)

- 출처: Adobe [Mixamo](https://www.mixamo.com/) `Stabbing.fbx`. 사용자가 2026-10-27
  제공했으며 원본은 `assets/animations/dagger/Stabbing.fbx`에 보관한다(65본, 65프레임, 30fps).
  라이선스는 위 두 베기 FBX와 같은 Adobe/Mixamo 약관이다. 무료, AI 생성 아님.
- 파생: `build_dagger_preview.py`가 `dagger_preview.glb`에 `dagger_stab`(54/24초)을 추가한다.
  팩은 기존 베기 클립의 출시 타이밍(53/24, 49/24초)에 맞춰 24fps로 내보낸다.
  수평 루트 이동은 제거한다. 원본은 손이 어깨보다 높게 올라가므로, 팔을 뻗는 정도에 비례해
  위팔을 어깨-손 각도 −8°(가슴 높이)로 내리고 손목을 15° 숙여 칼날을 지면과 평행하게 맞춘다.
  팔을 뻗은 채 멈추는 구간은 원본 17–26프레임을 잘라 약 0.2초로 줄였다. 회수가 약 1.1초에
  끝나 단검 공격 간격 1.2초(`items.csv` `attackIntervalMs`) 안에 들어온다.
  남녀 모듈형 팩은 `--pack dagger_preview`로 다시 만들었고,
  기존 `dagger_inward`·`dagger_outward` 값은 1e-6 이내로 유지된다.
- 단검 무기의 일반 공격은 `dagger_stab`이다. `weapon_animations.csv`의 단검 프로필이
  `dagger_preview.glb`를 쓰며 낡은 단검과 일반 단검에 동일하게 적용한다.
  손이 최대로 뻗기 직전인 13프레임(540ms)을 타격 시점으로 잡아 서버 평타 타이밍에 맞춘다.
- 단검은 `items.csv`의 `range`(리치)를 1.5m로 두어 일반 근접(2m)보다 가까이 다가가 공격한다.
  서버도 같은 리치로 판정한다(규칙은 `doc/COMBAT.md` 사거리 게이트).
- 평상시 대기·이동은 공통 동작을 유지한다. 찌르기 후 공격 간격에만 전투 대기로 복귀한다.
- 기존 `dagger_double_slash`는 별도 스킬 동작으로 유지한다. 남녀 모듈형 리그에서
  타격 시 손의 전방 진행, 어깨보다 낮은 손 높이, 수평 칼날을 `modularDaggerPack.test.ts`로 검사한다.
- 처음 만든 코드 기반 찌르기(`daggerStabAnimation.ts`, 커밋 전)는 이 FBX로 대체했다.

## Spear Thrust (2026-11-18)

- 출처: Adobe [Mixamo](https://www.mixamo.com/) `Bayonet Stab.fbx`. 사용자가 2026-11-18 제공했으며 원본은
  `assets/animations/spear/Bayonet Stab.fbx`에 보관한다(65본, 99프레임, 30fps, SHA-256 `927e3b8c…fa8b`).
  라이선스는 다른 Mixamo FBX와 같은 Adobe/Mixamo 약관이다. 무료, AI 생성 아님.
- 파생: `build_dagger_preview.py -- --source assets/animations/spear --pack spear`가
  `client/public/models/animations/spear.glb`에 `spear_thrust`(1.25초)를 만든다. 스크립트에 `--pack`을 넣었고,
  기본값으로 다시 만든 `dagger_preview.glb`는 해시가 그대로다.
  - 원본은 총검을 가슴 높이로 올려 찌른다. 뻗는 정도에 비례해 양쪽 위팔을 내려 두 손이 다 뻗었을 때
    17cm 낮아지게 했다(중단 찌르기, 사용자 요청).
  - 당기는 구간에서 양쪽 위팔을 더 뒤로 돌려 창을 더 뒤로 뺀다(사용자 요청). 가장 깊이 당겼을 때 오른손이
    원본보다 약 9cm 더 뒤에 온다(`THRUST_PULL`). 게임에서는 확인하지 않았다.
  - 원본 9–65프레임(당기기부터 자세 복귀까지)만 쓰고 0.54배 길이로 줄여, 다 뻗는 시점이 공통 타격 시점
    540ms에 온다. 수평 루트 이동은 제거해 제자리에서 몸을 낮추며 찌른다.
- 남녀 모듈형 팩은 `prepare-modular-character.mjs --pack spear`, `prepare-female-knight.mjs --pack spear`.
- `weapon_animations.csv`의 `spear` 프로필: 일반 공격 `spear_thrust`, 타격 540ms, `offHandGripReach` 0.6,
  `offHandAhead` true. 대검은 왼손이 오른손 뒤(자루 끝)를 잡지만 창은 왼손이 앞을 잡으므로, 무기의 +X(창끝)를
  왼손 쪽으로 돌리는 옵션을 새로 넣었다(`twoHandedGrip.ts`). 클립이 재생되는 동안만 적용된다.
- 대기 `spear_idle`(사용자 요청): 같은 스크립트가 blend 파일의 `idle1`을 복사해, 오른쪽 위팔은 내리고 아래팔을
  앞으로 수평이 되게 굽혀 팔꿈치를 직각으로 하고(처음 55° 위로 접은 것은 너무 접혔다는 사용자 의견으로 고침) 손을 돌려 창 자루(손 본의 X축)를 수직으로 세운다. 나머지 몸은 `idle1` 그대로다.
  프로필의 `restIdle`이 true라 이 대기는 쉴 때만 쓰인다. 공격 사이 자세는 공통 전투 대기이고, 이 대기 중에는
  왼손이 창을 잡지 않는다.
- 자루 끝이 땅에 닿게(사용자 요청) `handFits.json`의 리그별 `type:spear` 위치로 잡는 곳을 맞췄다: 남성 x 0.003,
  여성 x 0.037. `modularSpearPack.test.ts`가 두 리그에서 창이 수직이고 자루 끝이 바닥 5mm 안인지 검사한다. 찌를 때도 같은 곳을 잡는다.
- 모듈형 남녀 리그의 `spear_idle`은 blend에서 온 클립을 쓰지 않는다. 그 클립을 리타깃하면 다리와 발이 평소
  대기와 다르게 섰다(무릎이 굽고 상체가 뒤로 젖혀짐, 사용자 지적). 두 빌드 스크립트가 `spearRestClip.ts`로 각
  리그 자신의 `idle1`에서 오른팔 세 본만 같은 규칙으로 다시 풀어 팩에 굽는다. 나머지 몸은 `idle1`과 같다.
  팩의 blend판 `spear_idle`은 다른 리그용으로 남는다.
- 대기 중 손가락은 검을 쥘 때의 말아쥔 자세다(사용자 요청). 남성 `idle1`은 이미 검 쥐기 손가락을 담고 있고,
  여성은 `female-clip-bake.ts`의 `gripMotions`에 `spear_idle`을 넣었다. 자루가 손바닥 안에 오도록 잡는 위치의
  y·z를 남성은 검 손잡이 중심(0.119, 0.033), 여성은 단검 값(0.112, 0.02)으로 맞췄다.
- 이동 `spear_walk`, `spear_run`(사용자 요청): 공통 걷기·달리기에서는 손에 든 창이 팔과 함께 앞뒤로 크게 흔들렸다.
  각 리그의 걷기·달리기에서 오른팔만 다시 푼다(`spearRestClip.ts`). 손을 대기 때 손이 있던 자리(리그 기준)에
  두고 자루를 앞으로 30° 기울인다. 어깨에서 그 손까지 두 마디 IK로 팔을 풀어 팔꿈치는 뒤·아래로 가고,
  손은 자루가 허락하는 만큼 아래팔 방향을 따른다.
  - 손을 완전히 고정하고 12°만 기울인 판은 자이로스코프처럼 굳어 보였다(사용자 지적). 손이 맨손 이동 때 팔 흔들림의
    25%를 따라가고, 흔들림의 양 끝에서 자루가 기울기에서 ±6° 흔들린다(창끝이 손보다 늦게 따라온다).
  - 처음에는 팔 방향을 고정했다(아래팔 50° 위): 팔꿈치가 너무 접히고 손목이 꺾여 보였다(사용자 지적).
  - 대기 자세의 팔을 어깨에서 통째로 12° 뒤로 돌리는 안(사용자 제안)은 팔꿈치 직각·곧은 손목이 유지되지만,
    걷고 뛸 때 어깨가 내려가 자루 끝이 땅속 5–16cm까지 들어갔다. 그래서 손 높이를 고정하고 팔꿈치 각을 풀었다.
  - 테스트가 두 리그에서 기울기가 30°에서 8° 안이고 자루 끝이 바닥 3–30cm인지 검사한다. 이동 중에는 왼손이 창을 잡지 않는다.
  - 팩의 blend판 `spear_walk`·`spear_run`(다른 리그용)은 팔 방향 고정 방식 그대로다.
- 무기 종류가 spear인 모든 아이템(Spear, Watchman's Spear)과 플레이어·NPC에 적용된다.
- 개발 서버에서 남성 캐릭터가 창을 세워 들고 서 있는 것과 두 손으로 창을 잡고 고블린을 찌르는 것을 확인했다. 여성 캐릭터와 NPC 경비병의
  공격은 확인하지 않았다.
- 처음에는 단검의 `Stabbing.fbx`로 한 손 찌르기를 만들었고, 같은 날 이 FBX로 바꿨다.

## Modular Female Seated Leg-Cross / 다리 꼬고 앉기 (2026-12-04)

- 대상: 모든 `modular_female` 캐릭터(플레이어·NPC 공통, 인력 사무소 공식 메이드 포함).
- 출처: 기존 `assets/modular_human_female_01/rig_v1/female-base.glb`의 65본 리그와 `sit_idle` 0프레임 자세를 기준으로 Blender 5.2.0 LTS에서 자체 제작한 절차적 IK·키프레임 동작(30fps). 신규 AI 모션 생성·외부 유료 도구·Mixamo 다운로드 없음. 프로젝트 코드·에셋 라이선스를 따르며, 기반 리그의 라이선스는 [modular-human-female-01.md](modular-human-female-01.md)를 따른다.
- 소스·편집 파일: `assets/animations/female_sit_cross/female_sit_cross.blend` (임시 raw GLB는 OS 임시 디렉터리에 내보낸 뒤 베이크에 사용).
- 출력:
  - `client/public/models/characters/modular_female/animations/sit_cross.glb` (`sit_cross_enter` 1.50초, `sit_cross_idle` 6.00초 무한 루프, `sit_cross_exit` 1.50초 + `boots`/`shared_heel` 보정 트랙, Meshopt 압축, 약 111KB).
  - `client/public/models/characters/modular_female/animations/sit_skirt.glb`에 치마 착용 시 손 높이 보정판(`maid`, `pink_maid`, `santa`, `ceremony`)을 함께 굽는다.
- 치마 드레이프 보정: `client/src/lib/effects/robe-rig.ts`에서 중앙 앞 패널이 들릴 때 인접한 좌우 앞 패널로 장력을 55% 전달해 다리를 꼬았을 때 치마 중앙이 뾰족하게 들리지 않고 부드럽게 덮이게 했다.
- 클라이언트 재생: `PlayerModel.svelte`와 `sitSequence.ts`에서 `sit_idle` 루프 끝마다 45% 확률로 `sit_cross_enter` → `sit_cross_idle`(4~6회 반복, 24~36초 유지) → `sit_cross_exit` → `sit_idle` 순으로 전환해 기존 `sit_idle`(4.33초)·`sit_talk`(10.03초)보다 길게 유지된다.
- 재생성:
  1. `blender -b --python-exit-code 1 -P tools/blender-scripts/build_female_sit_cross.py`
  2. `node tools/bake-female-sit-cross.mjs`
  3. `node tools/bake-female-skirt-seat.mjs`
