# 남색 메이드복 (Fenna)

인력 사무소 공식 메이드 Fenna와 플레이어가 착용하는 세 번째 메이드 의상이다. 절차와 피팅 방식은 [검은 메이드복](modular-female-maid-tripo.md)과 [분홍 메이드복](modular-female-pink-maid-tripo.md)을 따른다. 2026-12-04.

## 구성 (사용자 승인 2026-12-04)

- 머리: 기존 검은 메이드복의 흰 머리띠 `maid_helmet`을 그대로 쓴다.
- 상의: 흰 레이스 깃에 얇은 검은 리본을 맨 긴팔 남색 메이드 상의. 아이보리 단추 블라우스, 흰 주름 어깨 프릴, 퍼프 어깨에서 손목까지 이어지는 짙은 남색 긴 소매와 흰 레이스 커프스. 긴 소매이므로 장갑 파츠는 두지 않고 맨손을 드러낸다.
- 하의: 흰 허리띠, 짧은 짙은 남색 주름 치마, 흰 레이스 속치마, 주름 달린 흰 앞치마, 뒤의 큰 흰 리본.
- 신발: 윗단에 레이스를 댄 비치는 어두운 허벅지 스타킹과 발목 스트랩·버클이 달린 붉은 밑창 검은 에나멜 스틸레토.
- 가터 끈: 흰 끈 네 줄, 금속 걸쇠.

## 원화 — 2026-12-04

Antigravity 내장 `image-generator` 서브에이전트, 2026-12-04. 파일은 `assets/items/female_navy_maid_outfit/concepts/`. 디자인은 사용자 제공 참고 사진 `reference.jpg`에서 의상만 가져와 전신 파란 마네킹(`mannequin-*.png`)과 키그린 스타킹 시안(`keyed-*-v1.png`) 위에 편집했다.

| 파일 | SHA-256 | 바탕 |
| --- | --- | --- |
| `top-front-v1.png`, `top-back-v1.png` | `06fe066c…`, `8f826cd2…` | 전신 마네킹 `mannequin-front.png`, `mannequin-back.png` (긴팔 손목 포함) |
| `skirt-front-v1.png`, `skirt-back-v1.png` | `1fe3c3bd…`, `61333f46…` | 전신 마네킹 `mannequin-front.png`, `mannequin-back.png` |
| `boots-front-v1.png`, `boots-side-v1.png`, `boots-back-v1.png` | `eb53483a…`, `b8dd62dd…`, `afc6b486…` | 키그린 스타킹 시안 `keyed-*-v1.png`에 발목 스트랩과 버클 추가 |

`sheet-v1.png`, `boots-sheet-v1.png`은 모아보기 시트다.

## Tripo 생성 — 2026-12-04

Tripo Studio MCP (`tripo_multiview_to_model`, Smart Mesh `Nexus-v2.0-20260801`, triangles, `face_limit: 20000`, `pbr: true`, `texture_quality: detailed`, `delight: true`), 개인 Tripo Studio 계정 크레딧. [Tripo 이용 조건](https://developers.tripo3d.ai/en/terms). Meshopt 압축 원본(`raw_meshopt.glb`)을 `tools/decode-tripo-glb.mjs`로 해제해 `model_url.glb`를 만들었다.

| 폴더 | 시점 | 작업 ID | 모델 ID | `model_url.glb` | Triangles |
| --- | --- | --- | --- | --- | ---: |
| `tripo_top_v1` | front, back | `01a23d70-c403-76a3-936a-562f91eab2f3` | `01a23d72-13fc-7936-a419-ff26898631cb` | `3a330524…` | 20,018 |
| `tripo_skirt_v1` | front, back | `01a23d70-e3d4-74f5-9673-b2d088787c93` | `01a23d72-4bab-720a-9d2f-11b89e4482f4` | `be8c27bb…` | 19,317 |
| `tripo_boots_v1` | front, left, back | `01a23d72-3929-79c3-8019-f3f3821cec0b` | `01a23d73-79d5-717b-809b-9a7b9362aad5` | `8b1d77d6…` | 20,603 |

## 분리

```bash
.venv/bin/python tools/split-female-navy-maid.py
```

- 짙은 남색 천은 `B < 130` 영역에 몰려 있고 밝은 하늘색 마네킹은 `B > 170`, `R - B < -47`이므로 `B < 130` 텍셀은 마네킹 판정에서 제외하고 `MANNEQUIN_BLUE = -50`, `cloth_stays = True`로 경계 파먹힘을 막았다.
- 상의: 배율 1.848, 평균 13.3mm, 9,464 triangles.
- 치마: 배율 1.835, 평균 7.8mm, 1.25m 위 수영복 등 끈 조각 제거, 6,179 triangles.
- 스타킹과 구두: 배율 1.836, 평균 11.1mm, `green` 키컬러 분리, 6,300 triangles(양쪽 발목 스트랩과 버클 포함).

## 피팅

[피팅 스크립트](../../tools/blender-scripts/fit_female_outfit.py)의 `navy_maid` 항목. 배율 1, `on_heels`.

| 부위 | 출력 | Triangles | 가린 몸체 삼각형 |
| --- | --- | ---: | ---: |
| 상의 | `top/fitted_v1/top_female_navy_maid.glb` | 9,464 | 6,101 |
| 치마 | `bottom/fitted_v1/bottom_female_navy_maid.glb` | 5,586 | 1,572 |
| 스타킹과 발목끈 구두 | `boots/fitted_v1/boots_female_navy_maid.glb` | 6,300 | 3,532 |

- 상의: 긴팔이라 `hide_bones = ARMS`, `clip_sleeve = dict(inset=.01)`, `align_sleeves = True`로 손목 커프스까지 맞췄고 맨손이 자연스럽게 드러난다. 허리 아래쪽은 `taper_waist`로 치마 흰 허리띠 안쪽에 깔끔하게 들어가게 했고, 목 절단 평면(`hide_neck`, `level = .38`)으로 접힌 깃 아래 목만 가린다.
- 치마: `maid` 치마의 `robe` 물리·다리 충돌체와 속 껍질 제거(`drop_lining`, `near = .06`, `below = 1.12`, `layer = 250`)를 물려받고, `shape_skirt(top=1.15, length=.60, waist_r=.13, front_flare=.45, side=.82, center_y=.01)`로 앞치마·앞폭 들뜸을 뒤폭과 대칭인 직선 A라인으로 당기면서 스타킹 윗단과 가터 걸쇠가 살짝 보이도록 길이를 줄여(`hem_height_m = .85`) 맞췄다. 관통 검증 결과 `sit_idle` 0/0, `walk` 2/0, `run` 51/5이다.
- 대기·착석 팔 자세: `tools/bake-female-skirt-seat.mjs`가 착석 클립과 함께 `navy_maid`용 서 있는 대기 클립(`idle1`–`idle5`, `stand_pose2`–`4`, `weight_shift`, `yawn`)도 `sit_skirt.glb`에 구워 팔꿈치를 허리 뒤쪽으로 자연스럽게 당기고 허리띠 아래 앞치마 위에서 양손의 손가락 끝만 가볍게 교차하도록 보정한다(손목이 안으로 과하게 꺾이지 않도록 아래팔 진행 방향을 따라 정렬, 앞치마 전방 최소 여유 1.2cm 이상). `PlayerModel.svelte`, `CharacterPreview.svelte`, `client/src/previews/female-base.ts`가 착용 시 해당 클립을 적용한다.
- 스타킹과 구두: `lower_shoe = .0188`로 밑창 높이를 `maid_boots`와 0.1mm 이내(`-0.0702m` vs `-0.0703m`)로 맞췄고, 키그린 스타킹은 커피색(`STOCKING_COLOURS['coffee']`, 거칠기 0.9)으로 염색, 밑창은 붉은색(`(0.74, 0.05, 0.06)`), 굽 기둥 371정점을 강체 고정했다. 동작 관통 0.

## 가터 끈

`tools/blender-scripts/build_female_maid_garters.py -- --outfit navy_maid`가 `garters/fitted_v1/garters_female_navy_maid.glb`를 만든다. 흰 끈 네 줄과 금속 걸쇠, 448 triangles. 메이드 치마(`maid`, `pink_maid`, `navy_maid`)와 메이드 스타킹(`maid`, `pink_maid`, `navy_maid`)을 함께 입을 때 스타킹에 맞는 가터가 표시된다(`femaleCharacter.ts`).

## 게임 연결

- 런타임 파츠: `tools/prepare-female-knight.mjs --part navy_maid_{top,bottom,boots,garters}` → `client/public/models/characters/modular_female/navy_maid_{top,bottom,boots,garters}.glb`.
- 아이템 `navy_maid_top`, `navy_maid_pants`, `navy_maid_boots`: 리네아 옷가게(`clothier`)에서 판매(1골드 50실버, 1골드 50실버, 1골드; 머리띠는 `maid_helmet`). 아이콘과 바닥 모델은 `export_outfit_items.py --outfit navy_maid --texture-size 512`.
- `data-src/npcs.csv`의 Fenna: `maid_helmet;navy_maid_top;navy_maid_pants;navy_maid_boots` 착용.
- 남성 몸체에는 `FEMALE_ONLY_MODEL`로 여성 전용 처리된다.
- 미리보기 `/modular-character-preview.html?character=female&top=navy_maid&bottom=navy_maid&boots=navy_maid&helmet=maid&hair=ponytail`.
