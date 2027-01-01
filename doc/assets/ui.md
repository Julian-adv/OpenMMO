# UI Assets

## Fonts

- **Noto Sans KR** — [Google Fonts](https://fonts.google.com/noto/specimen/Noto+Sans+KR), [SIL Open Font License 1.1](https://github.com/google/fonts/blob/main/ofl/notosanskr/OFL.txt); copyright 2014–2021 Adobe, reserved font name “Source”. Added 2026-09-22 for the character selection UI, HTML character cards, and rename dialog. Loaded through the Google Fonts CSS API at weights 400, 500, 600, and 700 with `display=swap`; font binaries are hosted by Google Fonts.

## Icon

- Pet food and carry warning icons in `PetBubbleIcon.svelte` — original inline SVG paths drawn with OpenAI Codex (ChatGPT Pro 20x), 2027-01-01. Project-owned under the PolyForm Noncommercial License 1.0.0.
- ORKEA cart remove icon — [Heroicons v2.2.0, 24px outline `trash`](https://github.com/tailwindlabs/heroicons/blob/v2.2.0/optimized/24/outline/trash.svg), Tailwind Labs, Inc.; MIT license, added 2026-09-19. Inline SVG in `FurnitureBasket.svelte`, white with a transparent background. License included at `client/public/licenses/heroicons-MIT.txt`.
- https://icon-sets.iconify.design/fa6-solid/people-group/
- https://icon-sets.iconify.design/icon-park-solid/backpack/
- https://icon-sets.iconify.design/fa6-solid/handshake-simple/ — social corner button in GameHud.svelte
- https://icon-sets.iconify.design/fa6-solid/face-smile/ — Emotes entry in the social flyout, GameHud.svelte
- GitHub mark (octicon mark-github, MIT) — inline SVG in LoginScreen.svelte
- **[미사용]** Chat expand/collapse filled icons — Font Awesome Free 6.7.2 by Fonticons, Inc., [circle-chevron-right](https://github.com/FortAwesome/Font-Awesome/blob/6.x/svgs/solid/circle-chevron-right.svg) and [circle-chevron-down](https://github.com/FortAwesome/Font-Awesome/blob/6.x/svgs/solid/circle-chevron-down.svg); [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), free tier, added and replaced 2026-09-06 with outline icons.
- Chat expand/collapse outline icons — original inline SVG circles and chevrons authored with OpenAI Codex in `ChatPanel.svelte`; workspace-provided tier (exact tier not exposed), 2026-09-06; project-owned, no external source. Transparent fill with strokes matching the surrounding text colors, displayed at 16px.
- Chat translation dropdown chevrons — original SVG chevrons authored with OpenAI Codex as CSS backgrounds in `ChatPanel.svelte`; workspace-provided tier (exact tier not exposed), 2026-09-06; project-owned, no external source. Right when closed, down when open, displayed at 12px.

## Login screen

- `client/public/landing/{village,inn,world,dungeon}-{640,960}.webp` — 로그인 화면 슬라이드용 게임 스크린샷. 2026-11-03 로컬 dev 서버에서 jake5로 접속해 xvfb 위 Chrome(WebGPU)으로 1920×1080 캡처하고 HUD를 숨겼다. 16:9로 잘라 640/960px WebP(q70/q72)로 저장했으며, 장당 19–86KB다. 프로젝트 자체 화면이라 외부 라이선스가 없다.
- 배경(밤하늘·두 달·산·성)과 금빛 타이틀은 `LoginBackdrop.svelte`의 캔버스와 SVG 그라데이션으로 그려 이미지 파일이 없다. 로그인 화면은 2026-11-03부터 `textures/flowerx4.png`를 쓰지 않는다(풀 셰이더는 계속 사용).

## Skill icons

- `client/public/icons/skills/healing-prayer.png` — 치유의 기도(Healing Prayer) Priest 스킬·퀵슬롯 아이콘. 원래 `radiance.png`로 만든 Radiance 조명 버프 아이콘이며, 2026-10-30 사용자 결정으로 치유의 기도로 옮겼다. Radiance는 새 아이콘을 그릴 때까지 이 파일을 함께 쓴다. 생성 기록: OpenAI Codex built-in ImageGen, workspace-provided tier (정확한 등급은 도구에서 공개되지 않음), 생성 2026-09-13. 프로젝트용 생성 이미지이며 OpenAI 서비스 약관의 출력물 이용 조건에 따른다. 기존 Double Slash와 공통 생성 프롬프트의 은백색·옅은 아이보리 붓선 스타일을 사용했다. 사용자가 공격 스킬로 오인할 수 있다고 지적한 원형 궤적을 제거하고, 검은 바탕 위에 빛 문양 하나만 남겼다. [생성·수정 프롬프트](radiance-icon-prompt.txt).
- `client/public/icons/skills/dagger-double-slash-v2.png` — Double Slash 단검 2연격 스킬 아이콘. OpenAI Codex built-in ImageGen edit, workspace-provided tier (exact tier not exposed), generated 2026-09-13; project-owned generated asset, 별도 CC 라이선스 지정 없음. 아래 v1을 참고하여 38px 퀵슬롯용으로 잔선을 줄이고 두 궤적을 분리하며 단검을 크게 만든 버전이다. 검은 배경, 은백색·옅은 아이보리 단색의 거친 빛 붓선과 짧은 잔광을 유지한다. 생성 PNG를 그대로 보관하고 스킬 목록과 공용 퀵슬롯에서 함께 사용한다. [실제 수정 프롬프트](dagger-icon-refinement-prompt.txt).
- **[미사용·시안 보관]** `doc/images/skills/dagger-double-slash-v1.png` — 사용자가 선택한 최초 아이콘. OpenAI Codex built-in ImageGen, workspace-provided tier (exact tier not exposed), generated 2026-09-13; project-owned generated asset, 별도 CC 라이선스 지정 없음. 작은 슬롯에서 선이 복잡하게 보이는 문제로 같은 날 v2로 교체했다.
- 최초 스타일 참고: 사용자가 제공한 [리니지M 인벤 스킬 DB](https://lineagem.inven.co.kr/db/skill/) 아이콘 스크린샷. 외부 참고 이미지의 권리는 원 권리자에게 있으며, 해당 이미지는 게임 에셋에 포함하지 않는다. 이후 생성에는 위 프로젝트 생성 이미지를 기준으로 사용한다.
- [스킬 아이콘 생성 프롬프트](skill-icon-prompts.md) — 기준 이미지, 공통 스타일 프롬프트, Double Slash와 방패 강타 예시, 수정 요청 문구.

## World map

- `client/public/textures/ui/world-map/dark-wood.webp` — OpenAI Codex built-in ImageGen, workspace-provided tier (exact tier not exposed), 2026-08-24; user target image used as the style reference; project-owned generated asset. Shipped as 768² WebP q88 (2026-08-26): the source 1254² PNG was 2.0 MB but is only drawn as a 220 px button tile and a 52 px header bar
- `client/public/textures/ui/world-map/ornate-frame.webp` — OpenAI Codex built-in ImageGen edit, workspace-provided tier (exact tier not exposed), 2026-08-24; user target image used as the style reference, then ffmpeg color-keyed to restore real alpha transparency; project-owned generated asset. Shipped as 1254² WebP q90 (2026-08-26), same resolution as the 1.3 MB source PNG
- Settlement crest marker + player self-marker — hand-authored inline SVG in WorldMapDialog.svelte (OpenAI Codex, 2026-08-24), original shapes with no external source

## Instrument UI

- `client/public/textures/ui/instrument/mandolin-ornament.webp` — OpenAI Codex built-in ImageGen, workspace-provided tier (exact tier not exposed), 2026-08-30; project-owned generated asset. Source 1983×793 PNG, color-keyed, cropped, and scaled to a transparent 1600×323 WebP for the free-play HUD
- **[미사용·삭제]** `client/public/textures/ui/instrument/mandolin-emblem.webp` — OpenAI Codex built-in ImageGen using the mandolin ornament as a material and palette reference, workspace-provided tier (exact tier not exposed), 2026-08-30; project-owned generated asset. Source 1254² PNG, background-keyed and scaled to a transparent 256² WebP; removed from the free-play HUD in favor of clean negative space, then deleted from the repository on 2026-08-30

## Party UI design mockups

- `doc/design/party-ui/openmmo-current-game.jpg` — local OpenMMO gameplay capture from `localhost:10004`, 2026-08-05
- `doc/design/party-ui/concept-a-compact-tactical.png` — OpenAI Codex built-in ImageGen image edit/composite, workspace-provided tier (exact tier not exposed), 2026-08-05
- **[미사용]** `doc/design/party-ui/concept-a-v2-class-icon-leading-no-hp-numbers.png` — OpenAI Codex built-in ImageGen precise-object edit using a preview of the project-owned party class icons, workspace-provided tier (exact tier not exposed), 2026-08-05; replaced by exact SVG composites
- `doc/design/party-ui/concept-b-portrait-cards.png` — OpenAI Codex built-in ImageGen image edit/composite, workspace-provided tier (exact tier not exposed), 2026-08-05
- `doc/design/party-ui/concept-c-horizontal-combat-strip.png` — OpenAI Codex built-in ImageGen image edit/composite, workspace-provided tier (exact tier not exposed), 2026-08-05
- Inputs for the three mockups: the local gameplay capture and the existing `female_knight.png`, `ranger.png`, `female_priest.png`, and `rogue.png` character concept assets
- `doc/design/party-ui/concept-01-fixed-column.png` — deterministic local composite using the gameplay capture, project character concepts, and exact party SVG assets; project-owned, 2026-08-05
- **[미사용]** `doc/design/party-ui/concept-02-portrait-badge.png` — deterministic local composite using the gameplay capture, project character concepts, and exact party SVG assets; replaced by the inset-icon revision, project-owned, 2026-08-05
- `doc/design/party-ui/concept-02-portrait-inset-red-hp.png` — deterministic local composite using the gameplay capture, project character concepts, and exact party SVG assets; icon-only portrait inset with red HP bars, project-owned, 2026-08-05
- `doc/design/party-ui/concept-03-icon-tile.png` — deterministic local composite using the gameplay capture, project character concepts, and exact party SVG assets; project-owned, 2026-08-05
- `doc/design/party-ui/concept-04-class-rail.png` — deterministic local composite using the gameplay capture, project character concepts, and exact party SVG assets; project-owned, 2026-08-05
- `doc/design/party-ui/concept-05-portrait-side-tab.png` — deterministic local composite using the gameplay capture, project character concepts, and exact party SVG assets; project-owned, 2026-08-05

## Chat panel examples

- `doc/design/chat-panel/expanded.png` — local OpenMMO gameplay capture supplied by the contributor, showing the expanded chat panel; project-owned, 2026-09-05
- `doc/design/chat-panel/collapsed.png` — local OpenMMO gameplay capture supplied by the contributor, showing the collapsed chat panel; project-owned, 2026-09-05

## Party class icons

- `client/public/icons/party/class-knight.svg` — original OpenMMO vector asset authored with OpenAI GPT Image 2, ChatGPT Pro tier, 2026-08-05; project-owned
- `client/public/icons/party/class-barbarian.svg` — original OpenMMO vector asset authored with OpenAI GPT Image 2, ChatGPT Pro tier, 2026-08-05; project-owned
- `client/public/icons/party/class-caveman.svg` — original OpenMMO vector asset authored with OpenAI GPT Image 2, ChatGPT Pro tier, 2026-08-05; project-owned
- `client/public/icons/party/class-valkyrie.svg` — original OpenMMO vector asset authored with OpenAI GPT Image 2, ChatGPT Pro tier, 2026-08-05; project-owned
- `client/public/icons/party/class-ranger.svg` — original OpenMMO vector asset authored with OpenAI Codex, workspace-provided tier (exact tier not exposed), 2026-08-05; project-owned
- `client/public/icons/party/class-priest.svg` — original OpenMMO vector asset authored with OpenAI GPT Image 2, ChatGPT Pro tier, 2026-08-05; project-owned
- `client/public/icons/party/class-rogue.svg` — original OpenMMO vector asset authored with OpenAI GPT Image 2, ChatGPT Pro tier, 2026-08-05; project-owned
- `client/public/icons/party/class-bard.svg` — original OpenMMO mandolin vector asset authored with OpenAI Codex, workspace-provided tier (exact tier not exposed), 2026-08-06; project-owned
- `client/public/icons/party/leader-crown.svg` — original OpenMMO vector asset authored with OpenAI Codex, workspace-provided tier (exact tier not exposed), 2026-08-05; project-owned

## NPC 거래 초상화

- `client/public/portraits/karl.webp` — 경비병 Karl 초상화; OpenAI ChatGPT 이미지 생성, ChatGPT Pro tier, 2026-06-12; project-owned. 원본(배경 있는 1122×1402 PNG)은 `../images/characters/karl-portrait.png`; 배포본은 커밋 edf3acd7의 배경 제거된 1122² PNG를 축소한 것 (원본에서 어떻게 정사각형으로 다듬었는지는 기록 없음)
- `client/public/portraits/rica.webp` — 상인 Rica 초상화; OpenAI ChatGPT 이미지 생성, ChatGPT Pro tier, 2026-06-10; project-owned. 원본(배경 있는 1300×1210 PNG)은 `../images/characters/rica-portrait.png`, 배경 제거·정사각 크롭한 1210² PNG는 커밋 aa29e30f에 남아 있다 (비율 왜곡 없음)
- `client/public/portraits/wick.webp` — 야간 상인 Wick의 거래 창 초상화; OpenAI ChatGPT 이미지 생성, ChatGPT Pro tier, 2026-08-27; project-owned. 원본(배경 있는 1122×1402 PNG)은 `../images/characters/wick-portrait.png`; 배포본은 그 위쪽 정사각 크롭(`crop=1122:1122:0:0`)을 배경 제거한 것
- `client/public/portraits/chef.webp` — 브리기드 식사비 계산창 초상화. 2026-12-13 OpenAI Codex ImageGen, ChatGPT Pro 20x. [브리기드 얼굴 원화](modular-female-brigid-face.md)와 [여관 주인 복장](modular-female-innkeeper-parts.md) 미리보기를 참고했다. OpenAI 생성 출력물 이용 조건을 따른다. 투명 배경 512² WebP q88.
- `client/public/portraits/miriel.webp` — 여관 메이드 Miriel의 거래 창 초상화; 2026-09-02 추가, 생성 도구·등급 미기록(원본 메타데이터에는 Paint.NET 5.1.12 편집 흔적만 있음); project-owned. 원본(배경 제거된 1230² PNG)은 `../images/characters/miriel-portrait.png`; 배포본은 512² WebP q88, alpha 유지, 비율 그대로
- `client/public/portraits/cocoly.webp` — 여관 메이드 Cocoly의 거래 창 초상화; 2026-09-02 추가, 생성 도구·등급 미기록(원본 메타데이터에는 Paint.NET 5.1.12 편집 흔적만 있음); project-owned. 원본(배경 제거된 1056² PNG)은 `../images/characters/cocoly-portrait.png`; 배포본은 512² WebP q88, alpha 유지, 비율 그대로
- `client/public/portraits/steward.webp` — 영지 관리인 Aldwin의 거래 창 초상화; 사용자 제공 OpenAI ChatGPT 생성 이미지, ChatGPT Pro x20 등급, 생성 2026-09-07(제공 파일명 기준); project-owned. 원본은 `../images/characters/steward-portrait.png`에 보관(1337×1177 PNG, alpha 포함). 배포본은 512×451 WebP q88, alpha와 원본 비율 유지(2026-09-07 등록). `traderId=steward`로 자동 연결
- `client/public/portraits/estate_architect.webp` — 영지 건축가 Rowan의 거래 창 초상화; 사용자 제공 OpenAI ChatGPT 생성 이미지, ChatGPT Pro x20 등급, 생성 2026-09-07(제공 파일명 기준); project-owned. 제공 파일 `doc/images/characters/ChatGPT Image 2026년 9월 7일 오후 03_31_23.png`는 `../images/characters/estate-architect-portrait.png`로 이름을 바꿔 원본 보관(1222×1287 PNG, alpha 포함). 배포본은 512×539 WebP q88, alpha와 원본 비율 유지(2026-09-07 등록). `traderId=estate_architect`로 자동 연결
- `client/public/portraits/grida.webp` — ORKEA 점원 Grida의 상점 창 상반신 초상화. OpenAI Codex built-in ImageGen, ChatGPT Pro x20 등급(사용자 확인), 생성 2026-09-20. 프로젝트용 생성 이미지이며 OpenAI 서비스 약관의 출력물 이용 조건에 따른다. [기존 원화](../images/characters/grida-concept.png)를 얼굴·머리·의상 참조로 사용했고 원화 출처와 라이선스는 [캐릭터 문서](characters.md#grida--그리다--orkea-점원-2026-09-20)에 기록되어 있다. 생성 원본은 `../images/characters/grida-portrait.png`(1254² RGBA PNG)로 보관. 배포본은 원본 상단 2/3(1254×836)을 크롭한 512×341 WebP q88이며 실제 투명 alpha를 유지한다(`crop=1254:836:0:0,scale=512:341:flags=lanczos`, 2026-09-20 수정). `traderId=grida`로 자동 연결. [실제 생성 프롬프트](grida-portrait-prompt.txt).

- `client/public/portraits/tobin.webp` — 낚시꾼 Tobin의 상점 창 초상화. OpenAI Codex built-in ImageGen 편집, ChatGPT Pro 20x, 2026-09-21. 프로젝트용 생성 이미지이며 OpenAI 서비스 약관의 출력물 이용 조건에 따른다. [기존 토빈 원화](../images/characters/tobin-concept.png)의 얼굴·표정·모자·복장을 유지해 가슴까지의 구도로 다듬고 배경을 제거했다. 원화 출처와 라이선스는 [캐릭터 문서](characters.md#tobin--토빈--강가의-낚시꾼-2026-09-21) 참조. 가장자리 정리 편집을 거친 최종 생성 원본은 [tobin-portrait.png](../images/characters/tobin-portrait.png)(1254² RGBA PNG)로 보관한다. 게임용은 512² WebP q88, alpha와 비율 유지(`scale=512:512:flags=lanczos`). `traderId=tobin`으로 자동 연결. [실제 편집 프롬프트](tobin-portrait-prompt.txt).

- `client/public/portraits/ysolde.webp` — 고고학자 이졸데(Ysolde)의 거래 창 상반신 초상화. OpenAI Codex built-in ImageGen(`codex exec`, codex-cli 0.164.0), **ChatGPT Pro 20x**, 생성 2026-11-08. OpenAI 생성 출력물 이용 조건 적용. [이졸데 원화](../images/characters/ysolde-concept.png)를 얼굴·머리·의상 참조로 사용했다(원화 출처는 [캐릭터 문서](characters.md#ysolde--이졸데--부서진-요새-앞-고고학자-2026-10-24)). 생성 원본은 `../images/characters/ysolde-portrait.png`(1254² RGBA PNG, SHA-256 `bfc25e49…`). 배포본은 원본 상단을 어깨까지 크롭(1254×700)한 512×286 WebP q88, 알파 유지(`crop=1254:700:0:0,scale=512:286:flags=lanczos`, 사용자 요청). `traderId=ysolde`로 자동 연결. [실제 생성 프롬프트](ysolde-portrait-prompt.txt).
- `client/public/portraits/clothier.webp` — 재봉사 리네아(Linnea)의 거래 창 상반신 초상화. OpenAI Codex built-in ImageGen(`codex exec`, codex-cli 0.164.0), **ChatGPT Pro 20x**, 생성 2026-11-16. OpenAI 생성 출력물 이용 조건 적용. 얼굴은 여성 순찰자 얼굴 원화 `assets/items/female_ranger_outfit/tripo_head_v1/face-closeup-v2.png`, 상의는 여성 순찰자 원화 `assets/items/female_ranger_outfit/concepts/front-v1.png`를 참조로 썼고(출처는 [얼굴 제작 기록](modular-female-ranger-face.md)), 머리는 게임 설정대로 검은 단발(`bob`, `#1a1614`)로 바꿨다. 생성 원본은 `../images/characters/linnea-portrait.png`(1254² RGBA PNG, SHA-256 `2a1cf5be…`). 배포본은 원본 상단을 가슴 위까지 크롭(1254×780)한 512×318 WebP q88, 알파 유지(`crop=1254:780:0:0,scale=512:318:flags=lanczos`, 사용자 요청). `traderId=clothier`로 자동 연결. [실제 생성 프롬프트](linnea-portrait-prompt.txt).

세 장 모두 512² WebP q88(알파 유지)로 축소해 배포한다 (2026-08-27) — 비율은 건드리지 않고 크기만 줄인다. `TradeWindow.svelte`가 폭 160px로 그리므로 1122~1210² 원본은 3배 넘게 과했다. 합계 4.8MB → 194KB. 파일명이 곧 `traderId`라 `/portraits/{traderId}.webp` 규칙으로 자동 해석된다 (새 초상화 추가 시 코드 변경 불필요).

## Skill icons

- `client/public/icons/skills/guardian-ward.png` — Guardian Ward (검의 수호) 능력 및 퀵슬롯 아이콘. OpenAI Codex built-in ImageGen, workspace-provided tier (정확한 등급은 도구에서 공개되지 않음), 생성 2026-09-13. 프로젝트를 위해 생성한 이미지이며 OpenAI 서비스 약관의 출력물 이용 조건에 따른다. 기존 Double Slash 아이콘/생성 프롬프트를 스타일 기준으로 사용했다. 검은 바탕, 옅은 금빛 방패와 보호 궤적, 짧은 빛 번짐. [실제 생성 프롬프트](guardian-ward-icon-prompt.txt). PNG는 게임 Git 저장소에서 직접 관리한다.
- `client/public/icons/skills/true-aim.png` — True Aim 어빌리티·퀵슬롯 아이콘. OpenAI Codex built-in ImageGen, workspace-provided tier (정확한 등급은 도구에 공개되지 않음), 생성 2026-09-13. 프로젝트용 생성 이미지이며 OpenAI 서비스 약관의 출력물 이용 조건에 따른다. 기존 Double Slash 아이콘을 스타일 참조로 사용한 검은 바탕의 은백색 조준 문양. [실제 생성 프롬프트](true-aim-icon-prompt.txt).
- `client/public/icons/skills/rage.png` — 광폭화(Rage) Barbarian 스킬·퀵슬롯 아이콘. OpenAI Codex built-in ImageGen, ChatGPT Pro 20x, 생성 2026-10-29. 프로젝트용 생성 이미지이며 OpenAI 서비스 약관의 출력물 이용 조건에 따른다. Double Slash v2를 스타일 참조로 첨부했다. 검은 바탕에 은백색 단색으로 비스듬히 든 양손 도끼와 아래에서 솟는 분노의 붓선. 같은 프롬프트 틀로 만든 시안 두 개 중 사용자가 선택했다. [실제 생성 프롬프트](rage-icon-prompt.txt).
- `client/public/icons/skills/primal-roar.png` — 야성의 포효(Primal Roar) Caveman 스킬·퀵슬롯 아이콘. 광폭화 시안으로 함께 생성한 포효하는 얼굴이며, 사용자가 이 스킬 아이콘으로 골랐다(2026-10-29). 생성 도구·등급·날짜·조건은 위 광폭화와 같다. [실제 생성 프롬프트](primal-roar-icon-prompt.txt).
- `client/public/icons/skills/valhalla-charge.png` — 발할라의 돌격(Valhalla Charge) Valkyrie 스킬·퀵슬롯 아이콘. OpenAI Codex built-in ImageGen(Codex CLI 0.162.1), ChatGPT Pro 20x, 생성 2026-10-29. 프로젝트용 생성 이미지이며 OpenAI 서비스 약관의 출력물 이용 조건에 따른다. Double Slash v2를 스타일 참조로 첨부했다. 검은 바탕에 은백색 단색으로 앞으로 찌르는 창, 창날 밑의 작은 날개, 뒤로 끌리는 속도 붓선. 같은 프롬프트로 만든 시안 두 개 중 창날이 또렷한 쪽을 골랐다(다른 시안은 자루 끝 깃 때문에 화살처럼 보였다). [실제 생성 프롬프트](valhalla-charge-icon-prompt.txt).
- `client/public/icons/skills/battle-hymn.png` — 전투의 찬가(Battle Hymn) Bard 스킬·퀵슬롯 아이콘. OpenAI Codex built-in ImageGen(Codex CLI 0.162.1), ChatGPT Pro 20x, 생성 2026-10-30. 프로젝트용 생성 이미지이며 OpenAI 서비스 약관의 출력물 이용 조건에 따른다. Double Slash v2를 스타일 참조로 첨부했다. 검은 바탕에 은백색 단색으로 비스듬히 놓인 만돌린과 위로 흐르는 노래 붓선, 음표 두 개. 같은 프롬프트로 만든 시안 두 개 중 음표와 몸통 붓선이 더 굵어 38px에서 또렷한 쪽을 골랐고, 다른 시안은 사용자 요청으로 2026-10-31 삭제했다. 그전에는 만돌린 아이템 그림을 임시로 썼다. [실제 생성 프롬프트](battle-hymn-icon-prompt.txt).

## 캐릭터 생성 외형 아이콘 — 2026-10-05

`client/src/assets/character-appearance/`의 PNG 4장은 기존 게임용 모듈형 남성
모델을 로컬 Chromium/Three.js에서 미리 촬영한 128×128 투명 배경 이미지다.
캐릭터 생성 화면의 96×96 버튼에서 사용하며, 실행 중에는 촬영하지 않는다.
Vite가 이미지 파일을 번들에 포함하고 내용 해시를 붙인다.

| 파일 | 촬영한 모델과 선택값 |
| --- | --- |
| `face-default.png` | `base.glb`, 기본 얼굴·머리 없음; 두 선택 버튼에서 재사용 |
| `face-rugged.png` | `base_rugged.glb`, 각진 얼굴·머리 없음 |
| `hair-crop.png` | `base.glb` + `hair_crop.glb`, 기본 얼굴·짧은 머리 |
| `hair-wavy-bone.png` | `base.glb` + `hair_wavy_bone.glb`, 기본 얼굴·웨이브 장발 |

원본은 `client/public/models/characters/modular_male/`의 현재 게임용 GLB다.
출처·라이선스는 [기본 모듈형 남성](modular-human-male-01.md)과
[각진 얼굴·웨이브 헤어](modular-rugged-face-wavy-hair.md)의 기록을 따른다.
기존 프로젝트 자산의 렌더 결과이며, 별도 AI 생성이나 유료 호출은 없다.
촬영은 장비 높이 보정 후 머리 영역의 월드 경계를 기준으로 정사영 카메라를
배치하고, ACES 톤 매핑·반구광·따뜻한 정면 방향광을 적용했다.
각진 얼굴은 `face_neck_bridge` 영역의 목 연결 메시도 함께 표시한다.
이 메시를 숨긴 최초 촬영본은 턱과 몸체 사이가 끊겨 보여 최종 PNG로 대체했다.
PNG는 게임 Git 저장소에서 직접 관리한다.

여성 헤어 3장(2026-11-05)은 `tools/blender-scripts/render_female_hair_thumbnail.py`로 바인드 자세의
`female-base.glb`에 헤어 원본 GLB를 얹어 Blender EEVEE(AgX, 노출 −0.5)로 512²를 렌더하고,
PIL LANCZOS로 128²로 줄였다. 같은 명령으로 픽셀까지 같은 PNG가 나온다.

| 파일 | 헤어 원본 |
| --- | --- |
| `female-hair-bob.png` | `assets/modular_human_female_01/hair/tripo_knight_bob_v1/fitted_v1/hair_female_knight_bob.glb` |
| `female-hair-long.png` | `assets/modular_human_female_01/hair/tripo_long_side_v3/fitted_v1/hair_female_long_side.glb` (2026-11-11 교체) |
| `female-hair-long-bangs.png` | `assets/modular_human_female_01/hair/tripo_long_bangs_v2/fitted_v1/hair_female_long_bangs.glb` (2026-11-11) |
| `female-hair-long-wavy.png` | `assets/modular_human_female_01/hair/tripo_rica_wavy_v1/fitted_v1/hair_female_long_wavy.glb` (2026-11-16, 순찰자 얼굴 몸체로 렌더) |
| `female-hair-twintail.png` | `assets/modular_human_female_01/hair/tripo_twintail_v1/fitted_v1/hair_female_twintail.glb` (2026-11-19, 순찰자 얼굴 몸체로 렌더) |
| `female-hair-ponytail.png` | `assets/items/female_ranger_outfit/hair/fitted_v1/hair_female_ranger.glb` |

출처·라이선스는 [여성 몸체](modular-human-female-01.md)와 각 헤어 기록을 따른다. 별도 AI 생성이나 유료 호출은 없다.
