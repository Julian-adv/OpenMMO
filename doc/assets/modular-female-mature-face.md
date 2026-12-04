# 여성 성숙한 얼굴 (`mature`) — 네 번째 여성 얼굴

2026-12-04. [시크 얼굴](modular-female-chic-face.md)과 같은 절차로 만든 네 번째 여성 얼굴이다. 인력 사무소 매니저 Hortensia와 캐릭터 생성 화면(`Face 4` / `얼굴 4`)에서 사용한다.

## 원화 (`assets/modular_human_female_01/faces/tripo_mature_v1/`)

Antigravity 내장 `image-generator` 서브에이전트, 2026-12-04.

- `face-closeup-v1.png` (`3eca3f4e…`) **[미사용]**: 40대 후반~50대 초반 인상. 사용자 요청으로 조금 더 젊게 조정.
- `face-closeup-v2.png` (`c3edebc0…`): 30대 후반~40대 초반의 차분하고 우아한 성숙미. 사용자 승인.
- `face-bald-v1.png` (`4aebbaf5…`): `v2`에서 머리카락과 옷을 제거한 Tripo 입력용 민머리 두상. 피부 톤·구도는 `tripo_ranger_v1/face-bald-v1.png` 기준.

## 3D

Tripo Studio MCP (`tripo_image_to_model`, Smart Mesh `Nexus-v2.0-20260801`, triangles, `face_limit: 10000`, `pbr: true`, `texture_quality: detailed`, `delight: true`), 개인 Tripo Studio 계정 크레딧. [Tripo 이용 조건](https://developers.tripo3d.ai/en/terms).

- 작업 ID: `01a240a8-ba08-7606-bd78-ca3a82a4a261`
- 모델 ID: `01a240aa-4281-79dc-b9ab-fdfa07fd787e`
- `model_url.glb` (`88a92a6f…`): 10,147 triangles, PBR 3맵 (`raw_meshopt.glb`에서 `tools/decode-tripo-glb.mjs`로 해제).

## 피팅 (`tools/fit-female-ranger-face.py --face mature`)

- 균일 스케일 `0.291`, 이동 `[-0.002, 1.6556, 0.013]`m. 턱·정수리 높이를 `chic`과 맞추고 목 경계(`1.552m`) 중심을 몸체 목에 정렬했다(최대 이동 `16.3mm`, 이음매 가중치 완화 175정점).
- 원본 ORM 금속성 평균이 `0.48`, 거칠기 평균이 `0.51`로 번들거려 `metallic: 0.04`, `roughness_min: 0.62`로 몸체 피부와 같은 무광 질감으로 보정했다.
- `round_pupil: 0.34`, `lashes_on_lids: true`로 원형 동공과 가닥 속눈썹(좌 43·우 42가닥)을 적용했다.
- 출력 `base_mature.glb` (`e71a3c50…`, 머리 9,819 + 몸체 15,721 + 속눈썹 230 triangles), 기록 `fitting.json`.

## 게임 연결

- `shared/src/character.rs`에 `FaceStyle::Mature` 추가(여성 전용), 프로토콜 `192`로 상향(`shared/src/lib.rs`).
- 런타임 파츠: `node tools/prepare-female-custom-face.mjs --face mature [--size 512]` → `face_mature.glb`(1024² WebP, 812KB, `6acb4a8e…`), `face_mature_512.glb`(512² WebP, 717KB, `86a5f14b…`).
- 눈색 원 `MATURE_FEMALE_EYE`: `x: [0.0315, 0.0318]`, `y: 1.6899`, `radius: [0.0061, 0.0047]`.
- 헤어 보정: `client/src/lib/data/femaleHairFits.json`의 `mature` 항목(두피 전방 오프셋 +2.0~2.2cm 반영).
- 썸네일: `client/src/assets/character-appearance/female-face-mature.png` (`render_female_hair_thumbnail.py`로 단발 512² 렌더 후 128² 축소).
- `data-src/npcs.csv`의 Hortensia(`maid_manager`)에 `face = mature` 적용.
- 미리보기: `/modular-character-preview.html?character=female-face&face=mature`.
