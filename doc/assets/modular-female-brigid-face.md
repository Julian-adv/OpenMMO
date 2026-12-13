# 브리기드 얼굴

[정면 원화](../../assets/modular_human_female_01/faces/tripo_brigid_v1/face-closeup-v1.png) · [생성 프롬프트](../../assets/modular_human_female_01/faces/tripo_brigid_v1/face-closeup-v1-prompt.txt)

2026-12-13에 Codex ImageGen으로 생성했다. ChatGPT Pro 20x를 사용했으며 OpenAI 생성 출력물 이용 조건을 따른다. 기존 mature 얼굴에 단발과 여관 주인 의상을 적용한 게임 모델 미리보기를 참고했다. 둥근 볼과 눈가에 웃음주름이 있는 40대 초반 여관 주인을 그렸다.

원화 SHA-256 `2c637be31c1f725dadfe406e9b013d72e6a8d2d5d3ea744f9184cb8f226d0511`

## 3D 제작

2026-12-13에 Codex ImageGen(ChatGPT Pro 20x)으로 원화의 머리카락과 의상을 제거한 [두상](../../assets/modular_human_female_01/faces/tripo_brigid_v1/face-bald-v1.png)을 만들었다. [프롬프트](../../assets/modular_human_female_01/faces/tripo_brigid_v1/face-bald-v1-prompt.txt)와 두상은 원화와 같은 이용 조건을 따른다.

Tripo Studio 개인 계정 크레딧을 사용했다. MCP 응답에는 구독 등급이 표시되지 않았다. [Tripo 이용 조건](https://developers.tripo3d.ai/en/terms)이 적용된다.

- 모델 생성은 `tripo_image_to_model`, HD v3.5-20261108, 표준 형상, 삼각형 20,000개 목표, PBR, detailed, delight 설정을 사용했다.
- 작업 ID는 `01a26e4b-9a71-76ae-ba2e-b72927d5a4bc`, 모델 ID는 `01a26e4d-0c42-7ae0-994b-e4c1c1fd89ac`이다.
- GLB 내보내기 ID는 `01a26e4d-ab08-752c-9ba8-c13bab26b365`다. 원본과 같은 폴더에 요청과 결과를 `request.json`, `task.json`, `export.json`으로 기록했다.

## 피팅과 재생성

`tools/decode-tripo-glb.mjs`로 `raw_meshopt.glb`를 해제했다. Tripo가 부품 목록을 제공하지 않아 Smart Low Poly로 부품을 지정할 수 없었다. 리깅 전의 정적 두상에 glTF Transform의 weld와 simplify(MeshoptSimplifier, ratio 0.49, error 0.002, lockBorder true)를 적용해 삼각형 19,880개를 9,738개로 줄였다. 그 결과인 `model_url.glb`에서 아래 명령으로 게임용 얼굴을 재생성한다.

```sh
.venv/bin/python tools/fit-female-ranger-face.py --face brigid
node tools/prepare-female-custom-face.mjs --face brigid
node tools/prepare-female-custom-face.mjs --face brigid --size 512
```

- 눈동자와 속눈썹은 얼굴 텍스처에 포함되어 있다. 눈 색상을 고정하고 홍채와 속눈썹을 따로 붙이는 단계를 생략했다. 미소와 웃음주름은 기본 표정이다.
- 두상을 0.282배로 맞추고 1.552m에서 공통 목에 연결했다. 목 아래 절단면의 색이 묻지 않도록 1.54m 이상에서 색을 샘플링했다. 단발은 좌우 폭을 4% 늘리고 앞으로 2.5mm 이동했다.
- 단발과 여관 주인 복장을 착용한 상태에서 숨긴 부분 포함 47,317개, 표시되는 삼각형 29,616개다. 얼굴 8,715개, 목 372개, 몸체 4,800개, 머리카락 2,436개, 의상 13,293개다. 무기와 망토는 없다. 표시량은 모듈형 캐릭터의 권장 범위를 초과한다.
- [근접 모델](modular-female-brigid-face-runtime.json)과 [게임 모델](modular-female-brigid-face-runtime-512.json)은 같은 형상과 65개 본을 쓴다. 텍스처는 각각 1024와 512 해상도다.
- `data-src/npcs.csv`의 `chef`에만 적용한다. 미리보기 경로는 `/modular-character-preview.html?character=female&face=brigid&top=innkeeper&bottom=innkeeper&boots=innkeeper&hair=bob&camera=face`다.
