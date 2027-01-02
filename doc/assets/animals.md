# Animal and Mount Assets

## Horse

- 모델: [Horse](https://sketchfab.com/3d-models/horse-6d0f9c1ce82f41048a282b6c47a50684)
- 제작자: [MAXDESIGN-3D (@MAXDESIGN)](https://sketchfab.com/MAXDESIGN)
- 라이선스: [Creative Commons Attribution 4.0 (CC BY 4.0)](https://creativecommons.org/licenses/by/4.0/).
  Sketchfab 모델 API에서 확인. 제작자·원본 링크·라이선스·변경 내용을 함께 표시한다.
- 게시일: 2021-07-11. 사용자 제공 및 게임용 가공: 2026-09-08.
- 제작 원본: `assets/horse/source/full.fbx`, `assets/horse/textures/{difuse,normal,Horse_PCB}.png`.
  `prepare_horse_mount.py`는 추출본을 직접 사용한다. 내용이 동일한 다운로드 ZIP `assets/horse.zip`은 사용자 요청으로 2026-10-10 삭제했다.
- 게임 모델: `client/public/models/mounts/horse.glb`.
- packed Blender 작업 파일: `assets/horse/horse.blend`.
- **[미사용]** 기승 비교 장면 `riding-preview.blend`와 기승·달리기 미리보기 PNG는 2026-10-09 정리했다. 기승 애니메이션 작업 파일 `assets/horse/rider.blend`는 보존한다.
- 게임 규칙: [MOUNTS.md](../MOUNTS.md). 고삐 아이템 출처는 [items.md](items.md).
- 기승 중 손과 입을 연결하는 고삐 줄은 자체 절차 생성(2026-09-08).
  `horseReins.ts`에서 갈색 재질·원통 구간으로 처진 곡선 두 가닥을 그린다.
  외부 모델·텍스처·AI 생성물은 없으며 저장소 라이선스를 따른다. 인벤토리 고삐 모델과는 별도다.

### 게임용 가공 (Blender 5.2.0 LTS)

기존 `knight.glb`와 함께 배치해 크기를 맞췄다. FBX 월드 좌표를 0.01배로 정규화하고,
메시·리그의 회전과 스케일을 적용하면서 본의 월드 포즈를 다시 베이크했다.
GLB 재임포트 시 idle 첫 프레임의 크기는 폭 0.636 × 길이 2.568 × 높이 2.062m,
발바닥 최저 높이는 약 0.002m다. 런타임에서 추가 확대하지 않는다.

- 메시 1개, 삼각형 14,646개. 원본은 Blender 임포트 정점 8,591개
  (Sketchfab 표기는 7,996개).
- 원본 48개 본 유지. `Spine2`에 비변형 본 `RideSeat`를 추가해 총 49개.
  기승점은 등 높이 약 1.64m에서 말의 몸통 움직임을 따라간다.
- 몸통 재질에 원본 `difuse.png` 2048²와 `normal.png` 1024²를 연결하고
  WebP q90으로 내장했다. roughness 0.85, specular 0.2, 발광 없음.
- 갈기·꼬리 `HorseHair`는 짙은 갈색 양면 재질. **[미사용]** `Horse_PCB.png`는
  별도 노멀 맵 변형으로 보존하며 게임에는 연결하지 않았다.
- 불필요한 FBX 보조 오브젝트와 빈 액션 제거. GLB에 외부 텍스처 URI나 비단위 스케일 없음.
- Blender 재임포트, 로컬 HTTPS 응답과 파일 바이트 일치, 실제 `PlayerModel`을 사용하는
  브라우저 미리보기에서 남녀 기사 탑승·달리기·하차를 확인했다.

### 애니메이션 분할

원본 `Root|Take 001|BaseLayer`는 30fps·Blender 1–938프레임에 여러 동작이 이어진
한 액션이다. 사용자 지정 구간을 기준으로 분할했다.
**Blender 프레임 = Sketchfab 뷰어 프레임 + 1**, 표의 양 끝 프레임을 포함한다.

| 클립 | Sketchfab 뷰어 | Blender | 용도 |
| --- | --- | --- | --- |
| `run` | 0–80 | 1–81 | 제자리 달리기, 약 20프레임 주기 |
| `walk` | 81–162 | 82–163 | 제자리 걷기 |
| `turn_right_180` | 163–277 | 164–278 | 180도 급회전, 게임 재생 시간 1초 |
| 중복 걷기 | 278–359 | 279–360 | 앞 걷기와 48개 본 위치가 동일해 제외 |
| `turn_right_90` | 360–435 | 361–436 | 90도 급회전, 게임 재생 시간 0.6초 |
| `idle` | 436–936 | 437–937 | 대기·고개 움직임·앞발 들기 |

GLB에는 중복 걷기를 제외한 원본 5개와 파생 좌회전 2개, 총 7개 클립을 포함한다.
원본의 추가 938프레임은 사용자 지정 끝 범위 밖이므로 제외했다.
게임에서는 속도에 따라 idle/walk/run을 전환하고 급회전 시 회전 클립을 재생한다.
2026-09-08, 자체 Blender 가공으로 `turn_left_90`·`turn_left_180`을 만들었다.
출처·라이선스는 동일한 MAXDESIGN-3D Horse, CC BY 4.0이며 새 AI 생성은 없다.
좌우 본을 교환하고 포즈를 모델의 X축으로 반전하되 각 본의 기준 축을 보정했다.
연결된 본의 위치 고정을 해제해 뒷발 끝까지 반전하며, 음수 모델 스케일은 사용하지 않는다.
네 회전 클립은 Hips의 수평 이동과 전체 yaw를 제거해 서버 방향과 중복 회전하지 않는다.
발·머리·안장 위치의 좌우 대칭과 Hips의 방향·수평 위치를 Blender에서 수치로 확인했다.

재현: `blender -b --python-exit-code 1 -P tools/blender-scripts/prepare_horse_mount.py`.
말만 재생성하려면 뒤에 `-- --horse-only`를 붙인다.
같은 스크립트가 별도의 캐릭터 기승 자세도 생성한다([animation.md](animation.md#riding)).

크레딧: “Horse” by MAXDESIGN-3D, [Sketchfab](https://sketchfab.com/3d-models/horse-6d0f9c1ce82f41048a282b6c47a50684),
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).
OnlineRPG용으로 크기·재질을 조정하고, 애니메이션을 분할하고, 기승점을 추가했다.

## 강아지

- 동물 보호소와 동행에 쓰는 스패니얼 믹스. 원화 `assets/pets/puppy/concept.png`는 2026-12-13 ChatGPT Pro 20x의 ImageGen으로 생성했다. 갈색 귀, 이마에서 주둥이로 이어지는 흰 무늬, 청록색 목줄과 황동 별 장식을 기준으로 삼았다.
- 메시, 털 텍스처, 리그, 애니메이션은 프로젝트에서 자체 제작했다. 외부 모델이나 모션은 쓰지 않았다. 저장소 라이선스를 따른다.
- Blender 5.2 LTS 원본 `assets/pets/puppy/puppy.blend`에 1024² 털 텍스처를 포함했다. 리그를 다시 만들 때는 같은 폴더의 메시·UV 데이터 `coat.npz`와 털 텍스처 `coat.png`를 함께 쓴다.
- 게임 모델 `client/public/models/pets/puppy.glb`는 폭 0.249m, 높이 0.617m, 길이 0.719m다. 원점은 지면, 전방은 +Z, 스케일은 1이다. WebP 털 텍스처와 눈·코·장식의 정점 색상을 쓴다.
- 메시 2개, 본 19개, 삼각형 총 11,484개. 몸과 털 8,170개, 표정과 장식 3,314개다. 얼굴 앞쪽 영역(삼각형 중심의 높이 0.4m 초과, Z 0.2m 초과, 좌우 0.09m 이내)에 3,869개를 배정했다.
- 30fps 기준 `idle` 96프레임, `walk` 24프레임, `run` 14프레임, `fetch` 18프레임이다. 클라이언트는 하나의 GLB를 캐시하고 개체별로 골격과 동작을 제어한다.
- 세 방향 원화와 Blender 렌더를 비교해 눈과 목줄 위치를 수정했다. 앞발과 주둥이가 겹치던 줍기 자세를 조정했다. 브라우저에서 게임 로더로 GLB를 불러와 네 동작과 전환을 확인했다.

## 고양이

고양이 모델링용 원화 `assets/pets/kitten/concept.png`는 2026-12-13 ChatGPT Pro 20x의 ImageGen으로 생성했다. 강아지 원화를 참고해 청록색 목줄과 황동 별 장식을 맞췄다. 회색 줄무늬, 흰 발과 꼬리 끝, 초록 눈이 특징이다. 저장소 라이선스를 따른다.

- 2026-12-13 Blender 5.2 LTS에서 메시·리그·동작을 자체 제작했다. 외부 모델이나 모션은 쓰지 않았다. `assets/pets/kitten/kitten.blend`에 1024² 털 텍스처를 포함했다. `coat.npz`는 메시와 UV, `coat.png`는 털 텍스처다.
- `client/public/models/pets/kitten.glb`는 폭 0.213m, 높이 0.550m, 길이 0.628m다. 원점은 지면, 전방은 +Z, 스케일은 1이다.
- 본 20개, 메시 2개, 삼각형 10,156개다. 몸과 털에 8,002개, 눈·수염·장식에 2,154개를 썼다. 얼굴 앞쪽(삼각형 중심의 높이 0.34m 초과, Z 0.2m 초과, 좌우 0.09m 이내)은 2,839개다.
- 30fps 기준 `idle` 96프레임, `walk` 24프레임, `run` 14프레임, `fetch` 18프레임이다. 양쪽 귀와 꼬리 세 마디를 독립적으로 움직인다. 줍기 동작에서 앞다리가 지면을 통과해 앞발 위치와 가슴 각도를 조정했고 게임 로더에서 동작 전환을 확인했다.

## 강아지와 고양이 재생성

머리 관절을 중심으로 귀와 얼굴을 포함한 머리 크기를 강아지는 90%, 고양이는 85%로 조정했다. 이 비율은 Blender에서 메시와 귀 관절 위치에 반영한다.

저장소 루트에서 실행한다. 강아지를 만들 때는 두 명령의 `kitten`을 `puppy`로 바꾼다.

```sh
uv pip install --python .venv/bin/python numpy scipy scikit-image fast-simplification xatlas Pillow
.venv/bin/python tools/blender-scripts/pet_mesh.py kitten
blender -b --python-exit-code 1 -P tools/blender-scripts/pet_rig.py -- kitten
```

## 까마귀

토끼를 대체할 보호소 펫의 원화 `assets/pets/crow/concept.png`는 2026-12-14 ChatGPT Pro 20x ImageGen으로 생성했다. 날개를 접은 성체 까마귀를 사선·정면·측면에서 그렸다. 검은 깃털에 청자색 광택을 넣고 오른쪽 발목의 청록색 띠에 황동 별 장식을 달았다. 저장소 라이선스를 따른다.

비행 원화 `assets/pets/crow/flight.png`는 2026-12-14 ChatGPT Pro 20x ImageGen으로 위 원화를 참고해 생성했다. 날개를 활짝 펼친 모습을 위에서 본 등 쪽과 아래에서 본 배 쪽으로 나눠 그렸다. 저장소 라이선스를 따른다.

- 2026-12-14 Blender 5.2 LTS에서 메시, 깃털 질감, 리그와 동작을 자체 제작했다. 저장소 라이선스를 따른다. 원본 `assets/pets/crow/crow.blend`에 512² 깃털 텍스처를 포함했다. 외부 모델과 모션은 쓰지 않았다.
- `client/public/models/pets/crow.glb`는 날개를 접었을 때 폭 0.200m, 높이 0.409m, 길이 0.550m다. 활공 시 양쪽 날개 끝 사이는 약 0.92m다. 지면 원점, 전방 +Z, 원본 스케일 1이다. 게임에서는 85% 크기(높이 약 0.35m)로 표시한다.
- 메시와 재질 각 1개, 본 49개, 삼각형 9,694개다. 얼굴 앞쪽(삼각형 중심 높이 0.31m 초과, Z 0.09m 초과)에 2,664개를 썼다. 정점 색상에 WebP 깃털 질감을 곱한다.
- 30fps 기준 지상 동작은 `idle` 108프레임, `preen` 66프레임, `fetch` 24프레임이다. `takeoff` 18프레임으로 이륙한 뒤 `fly` 10프레임, `glide` 42프레임, `dive` 36프레임을 이어 재생한다. `dive`는 급강하해 부리로 줍고 다시 상승한다. `land` 18프레임으로 착지한다. 비행 높이 0.62m는 동작에 포함되며 수평 이동은 호출 측에서 처리한다.
- 첫 모델에서 바깥 날개깃이 벌어져 폭과 겹침을 조정했다. 게임 로더에서 접힌 자세, 양쪽 날개와 꼬리의 펼침, 지상 줍기와 급강하를 확인했다. 보호소에서는 횃대에, 주인이 대기하면 왼쪽 어깨에 앉는다.
- 저장소 루트에서 `blender -b --python-exit-code 1 -P tools/blender-scripts/crow.py`로 원본과 GLB, 보호소 아이콘을 다시 만든다.

## 펫의 PBR 텍스처

2027-01-01에 [펫 텍스처 생성기](../../tools/blender-scripts/pet_surface.py)로 [노멀 맵과 음영·거칠기 맵](../../client/public/textures/pets/)을 자체 제작했다. 외부 텍스처를 쓰지 않았으며 저장소 라이선스를 따른다. 기본색과 무늬는 기존 GLB에서 읽는다.

- 고양이와 강아지는 768×768 맵을 쓴다. 원본 메시 좌표를 기준으로 등과 다리, 꼬리의 털 방향을 정했다. 강아지 귀는 곱슬거리는 털을 따라 결을 넣었다. 눈과 코, 목줄과 장식은 기존 재질을 유지한다.
- 까마귀는 512×512 맵을 쓴다. 몸의 솜털보다 날개와 꼬리의 깃대에 빛이 잘 비치게 했다. 부리와 발, 발목 장식에는 깃결이 없는 영역을 쓴다.
- [클라이언트](../../client/src/lib/utils/petModel.ts)는 같은 종의 펫끼리 두 맵을 공유한다. 두 번째 맵의 빨강 채널은 주변광 차폐에, 초록 채널은 거칠기에 쓴다.
- 메시의 UV나 깃털 무늬를 바꾸면 저장소 루트에서 `.venv/bin/python tools/blender-scripts/pet_surface.py`로 다시 생성한다. NumPy, SciPy, Pillow와 두 종의 `coat.npz`가 필요하다.

## 필드 야생동물

2027-01-01에 토끼, 암사슴, 수사슴, 멧돼지, 여우, 늑대, 곰, 악어를 종별 GLB로 변환했다. 기존 Three.js 제작 코드를 [제작 도구](../../client/scripts/wildlife/generate.ts)로 옮겼다. 모델, 텍스처, 동작과 생성한 GLB에는 저장소 라이선스를 적용한다.

- `client`에서 `npm run generate:csv && npm run generate:wildlife`를 실행하면 `public/models/wildlife/<종 ID>.glb`를 만든다. `npm run dev`와 `npm run build`도 공격 동작 길이를 측정하기 전에 이 파일들을 생성한다.
- [변환기](../../client/scripts/wildlife/encode.ts)는 메시 한 개와 골격, 기본색·노멀·거칠기 맵, `Idle`·`Walk`·`Run`·`Attack`·`Hit`·`Die` 동작을 파일마다 넣는다. 메시와 동작은 Meshopt로 압축한다. 정점 위치와 동작 키프레임은 32비트 실수로 유지한다. 정점 색상·노멀·UV·관절 가중치는 16비트로 저장하고 각 정점의 가중치 합을 1로 맞춘다.
- [텍스처 변환](../../client/scripts/wildlife/textures.ts)에서 기본색과 노멀 맵 해상도는 원본과 같다. UV 삼각형 둘레에 8픽셀 이상의 여백을 남기고 사용하지 않는 영역은 기본색을 블록 평균으로, 노멀을 평면으로 채운다. 기본색은 WebP 품질 92로 저장한다. 노멀은 중립값 128을 기준으로 12단위로 반올림한 뒤 무손실 WebP로 저장한다. 거칠기 맵은 암수 사슴과 멧돼지에 256×256, 나머지 다섯 종에 256×128을 사용하고 WebP 품질 90으로 저장한다.
- 2027-01-01 최적화로 8개 파일의 합계가 5.59MB에서 1.81MB로 줄었다. 배포용 gzip 레벨 6 기준으로는 5.06MB에서 1.34MB로 줄었다. 48개 동작에서 각각 11개 시점의 모든 정점을 비교했을 때 위치 차이는 최대 0.0034mm였다.
- glTF 정점 색상 범위에 맞춰 색상을 나누고 배수를 재질의 `extras.wildlifeColorScale`에 기록한다. 게임과 미리보기는 [로드 시](../../client/src/lib/components/game-scene/wildlife/model.ts) 밝기와 노멀 맵 방향을 복원한다. 암수 사슴의 GLB에는 각각 같은 맵을 넣고 게임에서는 한 세트를 공유한다.
- [테스트](../../client/scripts/wildlife/wildlife.test.ts)는 GLB를 게임과 같은 로더로 읽어서 원본 색상과 텍스처, 동작별 키프레임, 발 위치, 피격과 사망 자세를 검사한다.

2026-12-23에 토끼, 여우, 늑대, 곰, 악어의 메시와 골격, 동작을 Three.js로 자체 제작했다. 외부 모델이나 텍스처를 사용하지 않았으며 저장소 라이선스를 따른다.

- [모델](../../client/scripts/wildlife/models.ts)은 단면을 연결하고 정점 색상과 PBR 텍스처로 털과 비늘을 표현한다. 전방은 +Z, 지면은 Y=0이다. 치수는 cm로 입력하고 메시와 본을 만들 때 m로 변환한다.
- 토끼는 4,064개, 여우는 4,572개, 늑대는 8,956개, 곰은 6,964개, 악어는 6,752개의 삼각형으로 구성된다. 종별로 메시 데이터를 공유한다.
- 2027-01-01에 토끼·여우·늑대·악어의 [눈](../../client/scripts/wildlife/eyes.ts)을 각 종의 얼굴 곡면에 맞춰 다시 만들었다. 눈꺼풀과 홍채, 동공, 반사광을 한 표면에 넣고 눈꺼풀 가장자리를 피부에 묻었다. 여우의 눈썹은 털 맵으로 표현하고 악어의 눈두덩은 머리와 연결했다. 늑대는 사망 시 눈을 감으면 홍채가 가려진다. 모델과 텍스처 및 동작은 Three.js로 자체 제작했으며 저장소 라이선스를 따른다.
- 2026-12-24에 토끼의 앞다리와 뒷다리에 각각 세 관절을 추가했다. [점프 동작](../../client/scripts/wildlife/rabbitHop.ts)은 뒷발로 밀고 앞발부터 착지한다. 좌우 다리는 한 쌍씩 함께 움직인다. 토끼 눈은 얼굴 곡면에 맞춰 홍채와 동공을 안쪽으로 옮겼다.
- 2027-01-02에 토끼의 [사망 동작](../../client/scripts/wildlife/rabbitDeath.ts)을 Three.js로 자체 제작했다. 1.2초 동안 앞발을 높이 들고 뒤로 젖혔다가 옆으로 쓰러지며 뒷발을 한 번 뻗는다. 머리가 살짝 튀어 오른 뒤 양쪽 귀가 차례로 내려앉는다. 눈과 귀에 관절을 추가하고 점프에서 사망 동작으로 전환할 때 뒷발이 땅을 파고들지 않도록 발끝에 관절을 추가했다. 저장소 라이선스를 따른다.
- 2027-01-01에 여우의 귀 밑부분을 넓히고 귓바퀴를 오목하게 만들어 양옆으로 기울였다. 몸통과 꼬리의 표면과 털결을 연결하고, 꼬리 밑동은 몸통과 꼬리 관절이 함께 움직이도록 했다. Three.js로 자체 제작했으며 저장소 라이선스를 따른다.
- 2027-01-01에 여우의 [사망 동작](../../client/scripts/wildlife/foxMotion.ts)을 Three.js로 자체 제작했다. 상체를 뒤로 젖혔다가 앞발로 한 번 버티고, 뒷다리가 옆으로 돌면서 쓰러진다. 옆구리가 닿으면 뒷발과 앞발이 차례로 튀고 꼬리 끝이 마지막에 내려앉는다. 1.6초 동작과 수정한 골격은 저장소 라이선스를 따른다.
- 2027-01-01에 여우의 [달리기](../../client/scripts/wildlife/foxMotion.ts)를 Three.js로 자체 제작했다. [slowmotiongli의 붉은여우 촬영 영상](https://elements.envato.com/red-fox-vulpes-vulpes-adult-running-on-grass-norma-9UXTVG7) 5~8초 구간에서 허리를 굽혔다 펴는 모습과 앞발을 차례로 뻗는 시점을 참고했다. 한 주기에 1.48m를 이동한다. 영상은 게임에 포함하지 않았으며 동작과 골격은 저장소 라이선스를 따른다.
- 여우와 늑대의 [앞다리와 가슴](../../client/scripts/wildlife/shoulder.ts)은 하나의 표면으로 연결했다. 여우는 달릴 때 좌우 어깨가 각 팔꿈치를 따라 움직인다. 메시와 관절, 털 맵은 Three.js로 자체 제작했으며 저장소 라이선스를 따른다.
- 2027-01-02에 여우가 앞발을 거둘 때 양쪽 발목을 접도록 관절을 추가했다. 팔꿈치가 가슴을 뚫고 나오지 않도록 어깨 안쪽과 가슴의 메시를 다듬었다. 메시와 골격, 동작은 Three.js로 자체 제작했으며 저장소 라이선스를 따른다.
- 2026-12-24에 [늑대](../../client/scripts/wildlife/wolfModel.ts)의 골격과 눈을 수정하고 512×256 털 텍스처를 코드로 자체 제작했다. 늑대끼리 텍스처를 공유한다. [걷기와 달리기](../../client/scripts/wildlife/wolfMotion.ts)는 이동 거리에 맞춰 네 다리를 움직인다. 모델과 텍스처, 동작 모두 저장소 라이선스를 따른다.
- 2027-01-01에 늑대의 몸통과 꼬리를 하나의 표면으로 연결했다. 꼬리 뿌리에는 골반과 꼬리 관절의 영향을 나눠 주고 등의 털결을 꼬리까지 이어 그렸다. Three.js로 자체 제작했으며 저장소 라이선스를 따른다.
- 2027-01-01에 늑대의 아래턱 관절과 [하울링 동작](../../client/src/lib/components/game-scene/wildlife/wolfHowl.ts)을 Three.js로 자체 제작했다. 4.1초간 울음에 맞춰 가슴과 목을 펴고 입을 벌린다. 밤에는 가장 밝은 달 쪽으로 고개를 살짝 돌린다. 모델과 동작은 저장소 라이선스를 따른다.
- 2027-01-01에 [유라시아늑대 사진](https://commons.wikimedia.org/wiki/File:Eurasian_wolf_2.jpg)과 [회색늑대 정면 사진](https://commons.wikimedia.org/wiki/File:Canis_lupus_standing_in_snow.jpg)을 참고해 [늑대 모델](../../client/scripts/wildlife/wolfModel.ts)을 다듬었다. 팔꿈치 아래가 거의 수직이 되도록 앞다리를 세우고 양발을 조금씩 엇갈려 놓았다. 뺨과 목의 털, 귀 안쪽, 발가락, 꼬리와 [털 무늬](../../client/scripts/wildlife/mammalCoat.ts)를 수정했다.
- [눈밭을 달리는 늑대 영상](https://www.gettyimages.dk/detail/video/wolf-in-super-slow-motion-and-snowing-belarus-stock-footage/1313564684)의 11.6~14초 구간을 참고해 [달리기](../../client/scripts/wildlife/wolfMotion.ts)를 다시 만들었다. 양쪽 앞발목과 뒷발목에 관절을 추가했다. 앞발을 접어 거두고 뒷발로 지면을 밀면서 등을 편다. 달리기 한 주기는 2.04m이며 기존 이동 속도 3.6m/s에 맞춰 재생한다. 모델과 털 맵, 동작은 Three.js로 자체 제작했으며 저장소 라이선스를 따른다. 참고 사진과 영상은 게임에 포함하지 않았다.
- 2027-01-01에 양쪽 앞다리와 가슴이 겹치던 면을 제거하고 경계의 정점을 연결했다. 각 어깨는 팔꿈치와 앞발의 움직임에 따라 따로 움직인다. 가슴에서 다리까지 털결이 이어지도록 UV를 맞췄다. [테스트](../../client/scripts/wildlife/wildlife.test.ts)는 GLB의 가슴에서 양쪽 앞다리까지 삼각형이 이어지는지 확인한다.
- 2027-01-01에 늑대의 발등과 네 발가락을 한 표면으로 만들고 짧은 발톱을 추가했다. 바깥쪽 발가락은 가운데 두 발가락보다 짧게 만들었다. 위 영상의 32.9~34.1초 구간을 참고해 앞발을 거둘 때 발끝이 앞발목을 따라 뒤로 접히고 착지 전에 펴지도록 수정했다.
- 눈밭 영상의 31.5~34.6초 구간을 참고해 늑대가 달릴 때 두 앞발이 한 주기의 7/32 간격으로 착지하도록 조정했다. 먼저 디딘 발이 몸을 지탱하는 동안 반대쪽 앞발을 가슴 아래에서 앞으로 뻗는다. 기존 이동 속도에서 두 앞발의 착지 간격은 약 124ms다.
- 2026-12-24에 [곰의 달리기](../../client/scripts/wildlife/bearMotion.ts)를 자체 제작했다. 골반, 등, 어깨에 관절을 추가하고 네 다리를 각각 세 부분으로 나눴다. 달릴 때는 발을 모으며 등을 굽히고 뒷발로 밀면서 등을 편다. 저장소 라이선스를 따른다.
- 2026-12-24에 곰의 앞발톱과 [앞발 공격](../../client/scripts/wildlife/bearMotion.ts)을 자체 제작했다. 두 뒷발로 버티며 상체를 약 53도 세운 뒤 몸을 앞으로 숙이면서 오른쪽 앞발로 후려친다. 공격 시작 0.46초에 발끝이 정면을 지난다. 저장소 라이선스를 따른다.
- 2027-01-01에 성체 불곰을 기준으로 [곰 모델](../../client/scripts/wildlife/bearModel.ts)을 다시 만들었다. 어깨를 높이고 눈을 작고 깊게 배치했다. 주둥이와 아래턱, 귀 안쪽, 발가락과 발톱을 다듬었다. [털 맵](../../client/scripts/wildlife/bearCoat.ts)은 목과 뺨, 다리의 털 방향과 길이를 달리했다. [대기 동작](../../client/scripts/wildlife/bearMotion.ts)에 호흡, 냄새 맡기와 눈 깜박임을 넣었다. 기존 본 19개를 유지했고 GLB는 291,412바이트다.
- [옆모습](https://commons.wikimedia.org/wiki/File:GrizzlyBearJeanBeaufort.jpg), [정면](https://commons.wikimedia.org/wiki/File:Grizzly_Denali_Crop.jpg), [앞다리와 어깨](https://commons.wikimedia.org/wiki/File:Jasper_Dwayne_Reilander-4.jpg), [고개를 숙인 모습](https://commons.wikimedia.org/wiki/File:Grizzly_Bear_Fishing_Brooks_Falls.jpg) 사진을 비율과 털 방향 참고용으로만 사용했다. 사진은 게임에 포함하지 않았다. 모델과 텍스처, 동작은 Three.js로 자체 제작했으며 저장소 라이선스를 따른다.
- 2026-12-24에 [악어의 달리기](../../client/scripts/wildlife/crocodileMotion.ts)를 자체 제작했다. 어깨와 골반을 반대로 돌리고 꼬리 여섯 구간을 차례로 굽힌다. 대각선 방향의 두 발을 함께 디딘다. 눈두덩을 낮추고 홍채와 세로 동공을 안쪽으로 옮겼다. 저장소 라이선스를 따른다.
- 2026-12-24에 [악어 물기](../../client/scripts/wildlife/crocodileMotion.ts)를 자체 제작했다. 아래턱을 머리 관절에 연결하고 윗니와 아랫니가 엇갈리게 배치했다. 입을 약 60도 벌렸다가 공격 시작 0.36초에 닫는다. 저장소 라이선스를 따른다.
- 2026-12-24에 다섯 종을 [몬스터](../../data-src/monsters.csv)로 등록했다. 서버가 [출현 위치와 종류](../../server/src/game_state/wildlife.rs), 이동, 전투, 사망을 관리한다. 클라이언트는 서버가 보낸 상태에 맞춰 GLB에 저장된 [동작](../../client/scripts/wildlife/wildlife.ts)을 재생한다.

2026-12-31에 암사슴, 수사슴, 멧돼지의 [모델과 골격](../../client/scripts/wildlife/hoofedModel.ts), [동작](../../client/scripts/wildlife/hoofedMotion.ts)을 Three.js로 자체 제작했다. 외부 모델이나 텍스처를 사용하지 않았으며 저장소 라이선스를 따른다.

- 암사슴은 삼각형 4,756개, 수사슴은 5,476개다. 두 사슴 모두 꼬리 끝으로 갈수록 폭이 좁아지고 털결은 아래로 흐른다. 수사슴은 목의 털이 짙고 양쪽에 가지뿔이 있다.
- 2027-01-01에 [사슴의 피격 동작](../../client/scripts/wildlife/deerReactions.ts)을 Three.js로 자체 제작했다. 칼이나 화살이 닿으면 목을 젖히고 한쪽 앞발을 들며 나머지 세 발로 버틴다. 이동 중에는 보폭을 유지하면서 목만 움츠린다.
- 2027-01-01에 [사슴이 쓰러지는 동작](../../client/scripts/wildlife/deerReactions.ts)을 Three.js로 자체 제작했다. [수사슴의 피격 반응](https://elements.envato.com/deer-wound-7737VU5)에서 한쪽 앞다리로 버티는 자세를, [앉는 동작](https://elements.envato.com/deer-sit-down-left-view-QTZP42F)에서 앞다리와 뒷다리가 접히는 순서를 참고했다. 앞무릎이 먼저 닿고 엉덩이가 내려앉은 뒤 옆구리와 머리가 바닥에 닿는다. 옆구리가 닿는 순간 몸이 한 번 움찔하고, 머리와 위쪽 앞발, 뒷발 순으로 반동이 이어진다. 수사슴은 뿔이 지면에 닿도록 머리 각도를 조절했다. 참고 영상은 게임에 포함하지 않았으며 피격과 사망 동작은 저장소 라이선스를 따른다.
- 수사슴이 [반격할 때](../../data-src/behavior_trees.json)는 뒷발로 버티며 목을 낮춘 뒤 0.3초에 뿔을 앞으로 민다. 상대가 8m 밖으로 벗어나거나 4초 안에 공격할 수 없으면 추격을 포기한다.
- 멧돼지는 삼각형 4,312개다. 어깨가 높고 양쪽 엄니가 위로 휘었다. 공격할 때 뒷발을 딛고 머리를 낮춘 뒤 0.34초에 엄니로 들이받는다.
- 2027-01-01에 [멧돼지 털의 PBR 텍스처](../../client/scripts/wildlife/boarCoat.ts)를 Three.js로 자체 제작했다. 등과 옆구리, 얼굴, 다리의 털 방향과 길이를 달리하고 같은 털결로 512×512 기본색·노멀·거칠기 맵을 생성한다. 모든 멧돼지가 세 맵을 공유한다. 외부 텍스처를 사용하지 않았으며 저장소 라이선스를 따른다.
- 2027-01-01에 [PBR 맵 생성 코드](../../client/scripts/wildlife/surfaceMaps.ts)를 공유하도록 바꿨다. [토끼·여우·늑대·곰](../../client/scripts/wildlife/mammalCoat.ts)은 털의 길이와 방향을 부위별로 달리했다. [악어](../../client/scripts/wildlife/crocodileSkin.ts)는 등 비늘 중앙을 높이고 배 쪽은 평평하게 만들었다. 이 다섯 종은 각각 512×256 기본색·노멀·거칠기 맵을 공유하고, [암사슴과 수사슴](../../client/scripts/wildlife/hoofedCoat.ts)은 512×512 한 세트를 함께 쓴다. 눈과 코, 뿔과 발굽에는 털결을 넣지 않았다. Three.js로 자체 제작했으며 외부 텍스처 없이 저장소 라이선스를 따른다.
- 2027-01-01에 [멧돼지 동작](../../client/scripts/wildlife/boarMotion.ts)을 Three.js로 자체 제작했다. [숲에서 먹이를 찾는 모습](https://elements.envato.com/close-up-of-a-wild-boar-walking-in-the-forest-PUSQ6XR), [걸음걸이](https://elements.envato.com/wild-pig-teen-walking-in-slow-motion-R5ELW4X), [초지에서 달리는 모습](https://elements.envato.com/wild-boar-running-through-grass-in-slow-motion-wil-Z3C7LL9)을 참고했다. 멈추면 코로 땅을 훑고, 달릴 때는 꼬리를 들고 앞뒤 발을 엇갈려 디딘다. 피격 시 고개를 움츠린다. 치명타를 받으면 뒷발로 버티며 앞발을 들었다가 무릎부터 떨어진다. 몸통이 옆으로 넘어가며 한 번 튀고 뒷발이 뻗는다. 참고 영상은 게임에 포함하지 않았으며 제작한 동작은 저장소 라이선스를 따른다.
- 암사슴과 수사슴은 각각 본 18개, 멧돼지는 15개를 쓴다. 서버 이동 속도에 맞춰 보폭과 발굽의 접지 시간을 조절한다.
- 2026-12-31에 [암사슴과 수사슴의 달리기](../../client/scripts/wildlife/deerRun.ts)를 Three.js로 자체 제작했다. [눈밭의 사슴 무리](https://www.pexels.com/video/a-herd-of-deer-running-854687/)에서 머리와 목의 움직임을, [초지의 수사슴](https://www.pexels.com/video/a-deer-running-on-grassfield-5608093/)과 [산비탈의 사슴](https://www.pexels.com/video/aerial-footage-of-deer-running-on-a-mountain-9331381/)에서 발을 딛고 뛰어오르는 동작을 참고했다. 두 사슴 모두 머리와 양쪽 뒷발목에 관절을 추가했다. 수사슴은 목이 숙여질 때 머리를 반대로 기울여 뿔의 흔들림을 줄인다. 한 보폭은 2.72m이며 뒷발로 지면을 밀고 나면 네 발이 모두 뜬다. 영상은 게임에 포함하지 않았으며 제작한 동작은 저장소 라이선스를 따른다.
- 두 사슴은 걸을 때 반경 0.46m, 달릴 때 반경 1.55m의 [원호](../../shared/src/monster_ai/deer.rs)를 따라 돌다가 다음 경유지를 향해 직진한다. 서버와 클라이언트가 같은 함수를 써서 원호를 계산한다. 장애물이 가깝거나 회전할 공간이 부족하면 원래 경로를 따른다. [방향을 바꿀 때](../../client/src/lib/components/game-scene/wildlife/hoofedTurn.ts)는 고개가 먼저 돌아가고 몸통이 뒤따른다.
- 앞다리 단면의 중심을 어깨와 발굽을 잇는 직선에 맞췄다. 걷거나 달릴 때 앞발을 디디면 다리가 펴지고 발을 들면 접힌다. 얼굴 밖으로 돌출된 눈을 제거하고 [털 텍스처](../../client/scripts/wildlife/hoofedCoat.ts)에 눈꺼풀, 홍채와 동공을 그렸다. 암사슴과 수사슴은 텍스처를 공유한다.
- [암사슴 전신](https://commons.wikimedia.org/wiki/File:Red_deer_(Cervus_elaphus)_hind.jpg), [암사슴 얼굴](https://commons.wikimedia.org/wiki/File:Cervus_elaphus_(female).jpg), [수사슴](https://commons.wikimedia.org/wiki/File:Red_deer_stag.jpg), [멧돼지 전신](https://commons.wikimedia.org/wiki/File:Sus_scrofa_libycus.jpg), [멧돼지 정면](https://commons.wikimedia.org/wiki/File:Wild_Boar_frontal.jpg)과 [옆얼굴](https://commons.wikimedia.org/wiki/File:Wildschwein_Sus_scrofa.jpg) 사진으로 비율을 확인했다. 사진은 게임에 포함하지 않았다.

### 주요 서식지

| 동물 | 주요 서식지 | 행동 |
| --- | --- | --- |
| 토끼 | 풀이 짧은 초지, 숲과 고지대의 빈터 | 가까이 온 플레이어에게서 달아난다. |
| 암사슴 | 초지, 숲과 고지대 | [쉬면서 짧게 걷다가 멀리 이동할 때만 잠깐 뛴다.](../../shared/src/monster_ai/grazing.rs) 플레이어가 가까이 오거나 공격하면 달아난다. |
| 수사슴 | 초지, 숲과 고지대 | 평소에는 암사슴처럼 달아난다. 같은 플레이어가 10~18m를 뒤쫓으면 0.8초 동안 멈춰 돌아선다. 피해를 입으면 바로 반격한다. 한 번 뿔로 들이받고 다시 달아난다. |
| 멧돼지 | 숲과 고지대 | 가까이 온 플레이어를 엄니로 들이받는다. |
| 여우 | 초지, 키 큰 풀밭, 숲과 고지대 | 가까이에서 공격하고 체력이 낮으면 달아날 수 있다. |
| 늑대 | 숲과 고지대, 일부 초지 | 플레이어를 추격한다. |
| 곰 | 나무에서 9m 이내인 숲 또는 해발 90m를 넘는 고지대 | 가까이에서 공격한다. |
| 악어 | 따뜻한 저지대의 강변과 해안 | 가까이 온 플레이어를 추격한다. |

서버는 16m 격자의 좌표별 난수로 후보지를 정한다. 지형별 기본 선택 비율은 다음과 같다.

| 지형 | 토끼 | 여우 | 늑대 | 곰 | 암사슴 | 수사슴 | 멧돼지 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 평지 | 40% | 30% | 10% | 0% | 12% | 8% | 0% |
| 숲과 고지대 | 10% | 20% | 20% | 15% | 12% | 8% | 15% |

키 큰 풀밭에서 토끼가 선택되면 여우가 나온다. 수면과 높이 차가 1.5m 미만이고 6m 떨어진 곳에 물이 있는 저지대에서는 악어가 80% 확률로 우선한다.

플레이어가 접근하면 서버가 후보지의 지면과 주변 장애물, 마을 경계, 근처 몬스터 수를 확인한다. 같은 격자에는 동시에 한 마리만 생성한다. 주변 플레이어가 모두 떠나면 서버가 개체를 정리한다.

## 이전 원화와 대체 모델

**[미사용]** 토끼 모델링용 원화 `assets/pets/bunny/concept.png`는 2026-12-14 ChatGPT Pro 20x ImageGen으로 생성했다. 고양이 원화의 구도와 목줄을 참고해 크림색 성체 토끼를 사선·정면·측면에서 실사풍으로 그렸다. 저장소 라이선스를 따른다.

`client/src/lib/utils/petCompanion.ts`는 GLB 로드에 실패할 때만 Three.js 기본 도형으로 대체 모델을 만든다. 강아지와 고양이는 2026-12-11, 까마귀는 2026-12-14 자체 제작했으며 저장소 라이선스를 따른다.

[게임 규칙](../PETS.md)과 [보호소 아이콘](items.md)도 참고한다.
