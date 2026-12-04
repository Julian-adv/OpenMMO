# 인력 사무소 매니저 복장 (Hortensia)

인력 사무소 매니저 Hortensia(호르텐시아)와 플레이어가 착용하는 사무소 매니저 복장이다. 절차와 피팅 방식은 [남색 메이드복](modular-female-navy-maid-tripo.md)과 [잡화점 주인 의상](modular-female-shopkeeper-tripo.md)을 따른다. 2026-12-04.

## 구성 (사용자 승인 2026-12-04)

- 상의: 황동·버건디 브로치로 고정한 아이보리 하이칼라 주름 크라바트 블라우스, 딥 버건디 벨벳 라펠과 이너 조끼·더블 황동 단추를 갖춘 차콜 블랙 테일러드 스펜서 재킷, 아이보리 턴백 커프스(긴팔, 맨손).
- 하의: 검은 가죽 허리띠와 황동 사각 버클, 사무소 열쇠 2개·황동 인장 메달과 버건디 가죽 명부 파우치, 중앙 딥 버건디 맞주름과 밑단 버건디·황동 자수 띠가 들어간 발목 길이 차콜 블랙 A라인 롱스커트(앞치마 없음).
- 신발: 황동 아일릿과 안정적인 조각 굽·어두운 밑창을 갖춘 무광 검은 가죽 레이스업 앵클부츠. 장갑·투구 없음.

## 원화 — 2026-12-04

Antigravity 내장 `image-generator` 서브에이전트, 2026-12-04. 파일은 `assets/items/female_manager_outfit/concepts/`. 전신 캐릭터 시안(`character-front-v1.png`, SHA-256 `ad1a1999…`)으로 디자인을 확정한 뒤, 30° 하이힐 파란 마네킹(`mannequin-*.png`) 위에 부위별로 편집했다.

| 파일 | SHA-256 | 바탕 |
| --- | --- | --- |
| `top-front-v2.png`, `top-back-v1.png` | `38940224…`, `88ba3288…` | 전신 마네킹 `mannequin-front.png`, `mannequin-back.png` (허리단 보정으로 치마 벨트와 겹침 확보) |
| `skirt-front-v1.png`, `skirt-back-v1.png` | `af02a358…`, `a36a8f96…` | 전신 마네킹 `mannequin-front.png`, `mannequin-back.png` |
| `boots-front-v1.png`, `boots-side-v1.png`, `boots-back-v1.png` | `06db064a…`, `3cc07aa9…`, `b109f7f0…` | 전신 마네킹 `mannequin-front.png`, `mannequin-side.png`, `mannequin-back.png` |

`sheet-v1.png`, `boots-sheet-v1.png`은 모아보기 시트다. `top-front-v1.png`은 허리 중앙 V자 틈을 없애려 `top-front-v2.png`로 교체해 **[미사용]**이다.

## Tripo 생성 — 2026-12-04

Tripo Studio MCP (`tripo_multiview_to_model`, Smart Mesh `Nexus-v2.0-20260801`, triangles, `face_limit: 20000`, `pbr: true`, `texture_quality: detailed`, `delight: true`), 개인 Tripo Studio 계정 크레딧. [Tripo 이용 조건](https://developers.tripo3d.ai/en/terms). Meshopt 압축 원본(`raw_meshopt.glb`)을 `tools/decode-tripo-glb.mjs`로 해제해 `model_url.glb`를 만들었다.

| 폴더 | 시점 | 작업 ID | 모델 ID | `model_url.glb` | Triangles |
| --- | --- | --- | --- | --- | ---: |
| `tripo_top_v1` | front, back | `01a240a8-4eeb-7656-ae56-007d15beaad4` | `01a240a9-86dc-7aa7-b3bb-baeab1d656e3` | `fe453298…` | 19,919 |
| `tripo_skirt_v1` | front, back | `01a240a8-5509-7153-aa2f-272bdfda57a6` | `01a240a9-8686-7e7b-b380-e023980878ce` | `ddb34c67…` | 20,656 |
| `tripo_boots_v1` | front, left, back | `01a240a8-b5df-77de-bd7e-944782dae9f5` | `01a240a9-ed77-7e8d-b82f-469eb1eb9164` | `48d35a5f…` | 20,617 |

## 분리

```bash
.venv/bin/python tools/split-female-manager.py
```

- 밝은 하늘색 마네킹(`B > 170`)과 차콜 음영(`B < 130`)을 구분하기 위해 `DARK_BLUE_MAX = 130`, `MANNEQUIN_BLUE = -50`, `cloth_stays = True`로 분리했다.
- 상의: 배율 1.8358, 평균 7.3mm, 9,820 triangles (`7d82569c…`).
- 하의: 배율 1.8474, 평균 9.8mm, 1.25m 위 수영복 등 끈 조각(110 triangles) 제거, 6,927 triangles (`8b24670d…`).
- 앵클부츠: 배율 1.8515, 평균 5.9mm, 양쪽 합 7,584 triangles (`4abdeca5…`).

## 피팅

[피팅 스크립트](../../tools/blender-scripts/fit_female_outfit.py)의 `manager` 항목. 배율 1, `on_heels`.

| 부위 | 출력 | Triangles | 가린 몸체 삼각형 |
| --- | --- | ---: | ---: |
| 상의 | `top/fitted_v1/top_female_manager.glb` | 9,820 | 6,529 |
| 하의 | `bottom/fitted_v1/bottom_female_manager.glb` | 6,927 | 3,847 |
| 앵클부츠 | `boots/fitted_v1/boots_female_manager.glb` | 7,584 | 2,141 |

- 상의: 긴팔이라 `hide_bones = ARMS`, `clip_sleeve = dict(inset=.01)`, `align_sleeves = True`로 손목 커프스를 맞추고 맨손을 드러낸다. 선 깃은 `rigid_collar = 1.535`, `hide_neck(level=.55)`로 목 경계를 정리했다. 허리단이 이미 골반 위까지 내려오므로 `taper_waist`는 쓰지 않아 등 들뜸을 없앴다.
- 하의: `offset_y = .02`로 뒤쪽 골반·둔부 돌출을 없애고 `hide_bones = ('LeftUpLeg', 'LeftLeg', 'RightUpLeg', 'RightLeg')`를 적용했다. 발목 길이 롱스커트가 착석 시 허리 단일 힌지(`robe`)로 앞으로 뻣뻣하게 들리는 문제를 막기 위해 `robe` 대신 `long_skirt(hip=(.86, 1.04), knee=(.48, .68), side=.14)`로 골반→허벅지(`UpLeg`)→무릎→정강이(`Leg`) 및 좌우 중앙(`±14cm`) 가중치를 부드럽게 이어, 앉았을 때 무릎에서 아래로 자연스럽게 늘어지고 걸을 때도 중앙이 찢어지지 않게 했다.
- 앵클부츠: `hide_bones = FEET`, `rigid_post = .075`, `clip_hem`으로 종아리 절단을 맞췄다. 밑창 높이 `-0.0705m`로 기존 메이드 힐(`-0.0703m`)과 0.2mm 이내이며 동작 관통 0이다.

## 게임 연결

- 런타임 파츠: `tools/prepare-female-knight.mjs --part manager_{top,bottom,boots}` → `client/public/models/characters/modular_female/manager_{top,bottom,boots}.glb`.
- 아이템 `manager_top`, `manager_pants`, `manager_boots`: 리네아 옷가게(`clothier`)에서 판매(1골드 50실버, 1골드 50실버, 80실버). 아이콘과 바닥 모델은 `export_outfit_items.py --outfit manager --texture-size 512`.
- `data-src/npcs.csv`의 Hortensia(`maid_manager`): `manager_top;manager_pants;manager_boots` 착용, 얼굴 `mature`([제작 기록](modular-female-mature-face.md)).
- 남성 몸체에는 `FEMALE_ONLY_MODEL`로 여성 전용 처리된다.
- 미리보기 `/modular-character-preview.html?character=female&face=mature&top=manager&bottom=manager&boots=manager&hair=warrior`.
