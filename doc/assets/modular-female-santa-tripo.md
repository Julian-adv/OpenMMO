# 산타 복장 (여성)

사용자가 준 무대 의상 사진(얼굴은 흐리게 가림. 실제 인물 사진이라 공개 HF에 올리지 않고 `~/assets_original/female_santa_outfit/reference.png`에만 둔다)에서 복장만 가져온 여성 의상이다. 2026-12-01. 절차는 [메이드복](modular-female-maid-tripo.md)을 따른다. 파일은 `assets/items/female_santa_outfit/`, 미리보기는 `preview.png`.

## 구성 (사용자 승인 2026-12-01)

- 머리: 빨간 벨벳 머리띠, 토끼 귀(안쪽 흰색), 호랑가시 장식. 단발 위에 얹힌 채로 생성했다.
- 상의: 끈 없는 빨간 벨벳 코르셋, 얇은 흰 퍼 가슴선, 따로 떨어진 오프숄더 소매 띠, 등 끈 조임.
- 하의: 2~3단 프릴 미니스커트, 밑단 아래 빨간 튤.
- 신발: 무릎 아래 검은 레이스업 스틸레토 부츠. 밑창과 굽 안쪽만 빨갛다.
- 장갑 없음.

| 부위 | 생성 | 출력 | Triangles |
| --- | --- | --- | ---: |
| 머리띠 | `tripo_multiview_v2` | `helmet/fitted_v1/helmet_female_santa.glb` | 446 |
| 상의 | `tripo_top_v1` | `top/fitted_v1/top_female_santa.glb` | 3,457 |
| 치마 | `tripo_skirt_v1` | `bottom/fitted_v1/bottom_female_santa.glb` | 9,959 |
| 부츠 | `tripo_multiview_v2` | `boots/fitted_v1/boots_female_santa.glb` | 2,734 |

합계 16,596 triangles, 몸체는 따로다.

## 원화

OpenAI Codex built-in ImageGen(`codex exec -s read-only -i ...`), ChatGPT Pro 20x. 파일과 프롬프트(`*-prompt.txt`)는 `concepts/`. 마네킹은 `render_concept_base.py --mannequin`(Cycles 렌더, 생성 아님)이다.

- 전신: `front-v2`부터 사용자 요청으로 귀 길이·밑창 색을 고쳐 `front-v4`·`back-v5`가 됐다. 긴 귀가 들어갈 자리를 위해 렌더를 (512, 1476) 중심으로 85% 줄였다(`*-s85.png`); Codex에게 맡기면 몸을 제멋대로 줄였다.
- 머리띠·부츠 생성 입력: 기본 단발을 마네킹 파란색으로 씌운 렌더(`bob-mannequin-*.png`, `--wear .../hair_female_knight_bob.glb`) 위의 `front-v6`, `side-v1`(얼굴이 화면 왼쪽 → `left`), `back-v6`. 옆면과 머리카락은 사용자 제안이다. 앞뒤 두 장만 넣은 첫 생성은 굽 기둥이 둘, 치마가 앞뒤로 납작, 머리띠가 V자로 나와 지웠다(작업 `01a22ffb-d0d9-7c4b-84b8-6fa145cdbcf4`).
- 상의: 퍼 띠가 가슴을 너무 가린다는 사용자 의견으로 흉상 마네킹(`bust-*.png`) 위에 퍼를 반 높이로 낮춰 상의만 그렸다(`top-*-v1`).
- 치마: 피팅된 산타 상의를 입힌 마네킹을 통째로 파랗게 렌더하고(`topped-mannequin-*.png`, 사용자 제안) 그 위에 치마만 그렸다(`skirt-*-v1`). 허리띠 윗단이 코르셋 V자 아랫단 밑으로 들어간다. 전체 생성물의 치마는 코르셋 밑에 숨는다고 보고 만들어져 윗단이 거칠었고, 자르고 밀어 넣어도 치마만 입으면 톱니가 남았다.

## Tripo 생성 (Studio MCP)

hd v3.1-20260211, PBR, detailed 텍스처, 삼각형. 기록은 각 폴더의 `generation.json`.

| 폴더 | 시점 | 작업 ID | face_limit | 출력 |
| --- | --- | --- | ---: | ---: |
| `tripo_multiview_v2` | front, left, back | `01a23006-f150-7e27-a9e9-e7b1a7fafdf5` | 20,000 | 19,650 |
| `tripo_top_v1` | front, left, back | `01a23035-898c-7229-a0c3-3f0c0c35aecf` | 8,000 | 7,574 |
| `tripo_skirt_v1` | front, left, back | `01a23257-89b0-7cd2-94fa-345a54b517e6` | 20,000 | 19,082 |

GLB는 EXT_meshopt_compression이라 gltf-transform의 `dequantize()`로 풀어 `model_url.glb`로 둔다.

## 분리

- 머리띠·부츠: `tools/split-female-santa-outfit.py`. 정렬 대상은 몸체와 단발이다. 양손 끝 폭으로 배율 1.995를 고정하고 회전만 맞췄다(평균 11.4mm, 95% 24.8mm). 이 생성의 코르셋과 치마는 쓰지 않는다.
- 상의: `split-female-maid-top.py assets/items/female_santa_outfit/tripo_top_v1`(평균 12.9mm).
- 치마: `split-female-guard-skirt.py assets/items/female_santa_outfit/tripo_skirt_v1 1.3`(배율 1.843, 평균 10.5mm). 이어서 `tools/clip-female-santa-skirt.py`가 코르셋 아랫단 곡선 1.5cm 위에서 삼각형을 쪼개 허리띠를 잘라 `trimmed.glb`를 만든다. 허리띠 앞 옆이 모서리로 끝나 대기 자세에서 날개처럼 들렸다(사용자 지적). 넓적다리 가중치를 엉덩이로 옮기거나 띠 전체를 치마 흔들림에 맡겨서는 없어지지 않았다.

## 피팅

[피팅 스크립트](../../tools/blender-scripts/fit_female_outfit.py)의 `santa` 항목. 형태는 바꾸지 않았다.

- 상의: 어깨를 드러낸 예복 설정. 등 퍼가 등에서 떠 있어 퍼 안쪽 피부가 가려진 것으로 계산돼 배경이 톱니 구멍으로 보였다(사용자 지적). 가슴선 피부 자르기(`clip_edge`)를 전체 폭으로 넓히고, 맨살 이웃이 둘 이상이고 바깥쪽에 옷이 없는 숨김 삼각형은 보이게 한다(`notches`, 피팅 스크립트에 추가).
- 상의·치마 모두 평면 자르기(`clip_hem`)를 쓰지 않는다. V자 아랫단에 평면을 맞추니 한쪽만 입으면 배 피부가 띠 모양으로 뚫렸다(사용자 지적). 치마 윗단의 피부도 곡선을 따라 자른다.
- 치마: 왼쪽 앞 허리에서 코르셋과 허리띠 사이로 살이 보여 1.2cm 올렸다(`offset_z`). 허리띠 안쪽 벽이 엉덩이 살 밖으로 나와 검붉은 조각과 속옷이 보여(사용자 지적) `drop_lining`으로 지운다. 1.06m 아래는 건드리지 않는다(`above`, 피팅 스크립트에 추가): 제한이 없으면 허벅지 쪽 튤까지 지워 구멍이 났다. 메이드 치마의 종 모양 리그를 쓴다.
- 부츠: 발만 본으로 숨긴다. 정강이 본까지 숨기자 무릎에 피부 구멍이 났다.
- 새 코르셋은 짙은 진홍, 치마는 밝은 빨강이라 색이 조금 다르다.

미리보기 `/modular-character-preview.html?character=female&top=santa&bottom=santa&boots=santa&helmet=santa`. 대기·뒤·옆·걷기·달리기, 상의만·치마만, 단발·긴 앞머리·트윈테일·긴 웨이브 위 머리띠를 확인했다.

## 게임 연결 — 2026-12-02

- 아이템 `santa_helmet`, `santa_top`, `santa_pants`, `santa_boots`: 리네아 옷가게에서 판다. 값은 메이드복과 같게 50실버, 1골드 50실버, 1골드 50실버, 1골드(사용자 요청). 장갑은 없다.
- 게임용 부위는 `prepare-female-knight.mjs --part santa_top`(…`_bottom`, `_boots`, `_helmet`), 아이콘과 바닥 모델은 `export_outfit_items.py --outfit santa --texture-size 512`.
- 여성 전용 옷이라 남성 몸체에는 기본 옷이 보인다(`FEMALE_ONLY_MODEL`). 머리띠는 헤어를 가리지 않는다.
- 미리엘과 코콜리가 겨울 행사 동안 입는다([계절 장식](../SEASONAL_PROPS.md#npc-계절-옷)). dev 게임에서 두 사람이 산타 복장을 입고, `/season winter off`에 메이드복으로, `default`에 다시 산타 복장으로 갈아입는 것을 봤다.

## 남은 일

- 앉기·수면 자세는 보지 않았다.
- HF 업로드와 `assets.lock` 갱신은 하지 않았다.
