# Sound Effect Assets

Short one-shot effects in `client/public/sounds/` (plain `.ogg`, not LFS).
All effects route through `sfxManager.ts` so the Settings SFX slider/mute
applies — never construct `Audio` elements elsewhere.

## 펫 울음소리

고양이는 Luke100000이 생후 8주인 반려묘를 녹음한 [Kitten meows](https://freesound.org/people/Luke100000/sounds/476918/)를 사용한다.
2019-07-16에 Freesound에 [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/)으로 공개됐다.
2027-01-01에 [고음질 MP3 미리듣기](https://cdn.freesound.org/previews/476/476918_3211895-hq.mp3)에서 고음이 약한 울음을 골라 시작 40 ms와 끝 140 ms에 페이드를 넣었다.

강아지와 까마귀 효과음은 2027-01-01에 OpenAI Sound로 생성했다. 프로젝트의 ChatGPT 구독 등급은 Pro 20x이며 OpenAI 출력물 이용 조건을 따른다.
고양이 녹음 MP3와 강아지·까마귀 원본 WAV, 생성 프롬프트는 `assets/sfx/pet-calls-2027-01-01/`에 보관했다.

| 파일 | 소리 | 원본 구간 | 음량 조정 |
| --- | --- | --- | --- |
| `pet-kitten.ogg` | 야옹 한 번 | `476918_3211895-hq.mp3` 18.34~19.06초 | −3 dB |
| `pet-puppy.ogg` | 멍멍 두 번 | 0.42~1.04초 | 0 dB |
| `pet-crow.ogg` | 까깍 두 번 | 0.48~1.32초 | +7.5 dB |

강아지와 까마귀는 100 Hz 하이패스 필터를 적용하고 시작 16 ms와 끝 65 ms에 페이드를 넣었다.
세 파일 모두 모노 44.1 kHz OGG Vorbis q5로 저장했다. 재생할 때마다 속도를 96~104% 범위에서 무작위로 정한다.

## 영지 수호전 뿔나팔

`war-horn.ogg`는 도발의 뿔나팔 네 등급이 함께 쓰는 한 번의 낮고 긴 나팔음이다.
2026-11-28에 ElevenLabs Sound Effects API의 Starter 유료 플랜으로 생성했다. [ElevenLabs 유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform)
`tools/gen-death-sfx.py`의 `war_horn` 프롬프트로 2.4초를 요청했다(influence 0.65, 1회).
원본은 `assets/sfx/war-horn-2026-11-28/war_horn-1.mp3`다. 끝 무음을 잘라 2.15초로 줄이고 마지막 70ms를 페이드아웃한 뒤 −5dB, 모노 44.1kHz OGG Vorbis q5로 저장했다.

## 영지 수호전 실패

`defense-lost.ogg`는 수호전이 실패할 때(깃발 함락·전멸·시간 초과) 울리는 짧은 단조 징글이다.
2026-11-28에 ElevenLabs Sound Effects API의 Starter 유료 플랜으로 생성했다. [ElevenLabs 유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform)
`tools/gen-death-sfx.py`의 `defense_lost` 프롬프트(하프·호른 단조 징글)는 사용자가 덜 암울하다고 해서, 첼로·장례 호른·낮은 드론의 `defense_lost_dark` 프롬프트로 3초를 세 번 다시 요청했고(influence 0.6) 사용자가 2번을 골랐다.
원본은 `assets/sfx/defense-lost-2026-11-28/defense_lost_dark-2.mp3`다. 2.7초에서 자르고 마지막 150ms를 페이드아웃한 뒤 −5dB, 모노 44.1kHz OGG Vorbis q5로 저장했다.

## Fishing

- fishing-cast.ogg — original synthesis by the contributor (band-passed noise
  sweep, no sampled material); owned outright, contributed under the CLA
- fishing-splash.ogg — `splash_03` from [40 CC0 water splash & slime SFX](https://opengameart.org/content/40-cc0-water-splash-slime-sfx) by rubberduck (CC0)
- fishing-plop.ogg — `bubble_02` from the same pack (CC0)
- fishing-reel.ogg — ratchet built from 4× `click_004` layered at 55 ms, [Kenney Interface Sounds](https://kenney.nl/assets/interface-sounds) (CC0)
- fishing-snap.ogg — `pluck_001` from [Kenney Interface Sounds](https://kenney.nl/assets/interface-sounds) (CC0)
- fishing-catch.ogg — `jingles_PIZZI06` from [Kenney Music Jingles](https://kenney.nl/assets/music-jingles) (CC0)

Everything below the cast sound is CC0 as credited. All six are trimmed,
peak-normalized to ≈ −3 dB, with a short tail fade.

## Dungeon

- dungeon-drip.ogg, dungeon-drip-2.ogg — [오콘스 — 물방울 떨어지는 소리, Water dripping sound](https://www.youtube.com/watch?v=6gEs_tJpkIY).
  영상 설명에서 연결한 [공식 블로그의 원본 MP3](https://blog.naver.com/ocons_sound/224177366898)에서
  각각 158.556~158.796초(2분 38.56초 부근), 68.932~69.332초(1분 8.93초 부근)를
  직접 추출해 2026-09-18 적용. 물방울이 떨어질 때마다 두 음원 중 하나를 50:50 확률로 선택.
  라이선스: 제작자의 무료 편집·사용 허가. 공식 블로그는 출처 표기를 권장하며
  음원 단독 재배포·판매를 금지함. 2026-09-18 설명·블로그 확인, CC0로 취급하지 않음.
  출처 표기: Music provided by 오콘스 - 오디오 콘텐츠 스튜디오 — 물방울 떨어지는 소리, Water dripping sound.
  AI 생성·유료 도구 사용 없음. 추출 원음과 출처·가공 메타데이터는
  `assets/sfx/dungeon-drip-ocons-2026-09-18/`의
  `ocons_6gEs_tJpkIY_158.556-158.796.wav`, `ocons_6gEs_tJpkIY_68.932-69.332.wav`
  및 각각 같은 이름의 `.json`에 보관.
  `node tools/gen-dungeon-drip.mjs`로 두 음원을 재생성. 모노 변환, 시작 1 ms와
  끝 페이드(첫 음원 40 ms, 둘째 음원 80 ms)를 적용.
  첫 120 ms RMS를 −21 dB로 정규화하되 인코딩 전 피크는 0.75 이하로 제한.
  실제 디코딩 피크는 각각 −3.05 dB·−4.60 dB, 첫 120 ms RMS는 −21.14 dB·−21.04 dB.
  EQ·압축·인공 리버브 없이 원래 물소리의 음색과 감쇠를 보존.
  각각 0.24초·0.4초, 44.1 kHz 모노 Ogg Vorbis q5, 게임 재생 볼륨 0.7.
  두 음원을 미리 로드하며, 플레이어와의 거리에 따라 감쇠하고 10 m 밖에서는 재생하지 않음.
  던전 이탈 시 두 음원의 재생을 모두 중지.
- **[미사용]** 로컬 후보 폴더 `sfx-candidates/dungeon-drip-reference-2026-09-18/`의
  `terre-asmr_HWFv0Jr6s28_15.896-16.156.wav` —
  [Terre ASMR 영상](https://www.youtube.com/watch?v=HWFv0Jr6s28)에서 2026-09-18 추출한 이전 후보.
  재사용 라이선스 미확인. 허가가 명시된 오콘스 음원으로 교체했으며 HF에 동기화하지 않음.
- **[미사용]** `assets/sfx/dungeon-drips-2026-09-18/`의
  `dungeon-drip-wet-stone_take1`~`take4` — 이전 AI 생성 후보·사용 원본.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-09-18 생성,
  Starter 유료 플랜(API 구독 조회로 확인),
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  `eleven_text_to_sound_v2`, 1초, 총 40크레딧. take 1·2는 `prompt_influence=0.7`,
  take 3·4는 0.6. 생성·가공 기록 JSON 4개도 사용자 요청으로 2026-10-09 삭제했다.
- **[미사용]** 같은 폴더의 `dungeon-drip-stone_take1`~`take4` 및
  `unused-percussive-drip.ogg` — 타격음이 강했던 이전 후보·게임용 음원.
  위와 동일한 ElevenLabs Starter 라이선스·생성일 적용. 0.7초, 총 28크레딧.
  take 1·2는 `prompt_influence=0.85`, take 3·4는 0.75. 생성·가공 기록 JSON 4개도 사용자 요청으로 2026-10-09 삭제했다.
- **[미사용]** `assets/sfx/dungeon-drips-2026-09-17/`의
  `dungeon-drip_take1_2026-09-17.mp3` 및 `dungeon-drip_take2_2026-09-17.mp3` —
  이전 물웅덩이 낙수음 후보와 사용 원본. ElevenLabs Starter 유료 플랜으로
  2026-09-17 생성, 위 유료 플랜 상업 이용 라이선스 적용.
  `eleven_text_to_sound_v2`, 0.7초, `prompt_influence=0.75`, 총 14크레딧.
  take 1·2의 생성 기록 JSON도 사용자 요청으로 2026-10-09 삭제했다.
- **[미사용]** 2026-09-17 폴더의 `unused-procedural-drip.ogg` 및
  `unused-procedural-generator.mjs` — 2026-09-17 직접 절차적 합성한 이전 버전.
  외부 샘플·생성 API 없음(유료 도구/플랜 해당 없음), [프로젝트 라이선스](../../LICENSE) 적용.

위 2026-09-17·18 미사용 후보의 MP3, 이전 OGG 2개와 절차적 생성 스크립트는
2026-10-09 삭제했다. 해당 후보들의 생성·가공 기록 JSON 10개와 빈 폴더도 사용자 요청으로 삭제했다.
현재 사용하는 오콘스 원음 WAV·출처 JSON·재생성 스크립트는 보존한다. [삭제 목록·해시](cleanup-2026-10-09.json).

## Weather

- rain-drops-loop.ogg — 약한 비와 비가 시작할 때 사용하는 독립 빗방울 레이어.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-09-13 직접 생성.
  Starter 유료 플랜(API 구독 조회로 확인),
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  `eleven_text_to_sound_v2`, 24초, `prompt_influence=0.65`, `loop=true`, 1테이크.
  `tools/gen-death-sfx.py --takes 1 --duration 24 --influence 0.65 --loop rain_drops`로 생성.
  원본과 생성 메타데이터는 `~/assets_original/sfx/rain-drops-loop_take1_2026-09-13.mp3`
  및 같은 이름의 `.json`에 보관. 44.1 kHz 스테레오 Ogg Vorbis q5로 변환,
  +2.443669 dB로 인코딩 전 피크 −3 dB 정규화, 양끝 5 ms 페이드로 반복 경계 클릭 방지.
  프롬프트: "Very light rain beginning: sparse tiny raindrops softly tapping leaves
  and dry earth. Delicate irregular ticks and pits, distinct individual
  droplet impacts with quiet gaps. Natural close-up foley, steady sparse
  density, seamless loop, otherwise silent background. No flowing water,
  stream, trickling, runoff, gurgling, puddle splashes, continuous wash
  or hiss, heavy rain, wind, thunder, birds, voices, music or metallic taps."
- rain-loop.ogg — the calmest stretch (505–545 s) of [AMB Rain Loop 2](https://opengameart.org/content/amb-rain-loop-2) by Kresiek The Furry (CC0), an outdoor GoPro rain recording; made seamlessly loopable with a 3 s self-crossfade (37 s loop). Used only for stronger rain, blending in above intensity 0.45.
- thunder-distant.ogg — `sfx100v2_thunder_01` from [100 CC0 SFX #2](https://opengameart.org/content/100-cc0-sfx-2) by rubberduck (CC0), unmodified; variety comes from a randomized playback rate, low-pass cutoff, and volume

All weather sounds route through `rainAmbienceManager.ts` (WebAudio loops
and thunder scheduling), following the SFX volume/mute settings. At intensity
≤ 0.45, only the droplet loop contributes to the rain ambience. Above 0.45,
a smoothstep crossfade gradually replaces it with the original recording,
reaching the original rain volume at intensity 1. Both layers fade with weather
changes and are attenuated indoors.

## Combat

- armored-bone-hit.ogg — 일반 스켈레톤·Forgotten Dead의 묵직한 피격음 (`metal` / `wood` → `bone`).
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-09-15 직접 생성.
  Starter 유료 플랜(API 구독 조회로 확인),
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  `eleven_text_to_sound_v2`, 0.7초, `prompt_influence=0.75`, 첫 생성의 1번 후보 사용.
  두 프롬프트로 총 4개 후보를 생성했으며 38크레딧 사용.
  선택한 프롬프트는 `tools/gen-death-sfx.py`의 `armored_bone_hit`에 기록.
  원본과 생성·가공 메타데이터는 `assets/sfx/skeleton-hits-2026-09-15/`의
  `armored-bone-hit_candidate1_2026-09-15.mp3` 및 같은 이름의 `.json`에 보관.
  **[미사용]** `candidate2`~`candidate4`의 MP3와 동명 생성 기록 JSON은 사용자 요청으로 2026-10-09 삭제했다.
  클리핑 없이 float PCM으로 가공하며 재생 속도·피치를 0.88배로 낮추고,
  55 Hz 하이패스·250 Hz 저음 +4 dB·1.8 kHz 고음 −5 dB·3.8 kHz 로우패스를 적용.
  0.5초, 시작 2 ms·끝 70 ms 페이드, 인코딩 전 피크 −3 dB, 44.1 kHz 모노 Ogg Vorbis q5.
- metal-hit.ogg — **[미사용]** 기존 금속 갑옷 피격음. 2026-09-15 `bone-hit-heavy.ogg`로 교체.
  ElevenLabs Sound Effects API, Starter 유료 플랜으로 2026-09-12 직접 생성.
  유료 플랜 상업 이용 라이선스 적용. `tools/gen-death-sfx.py`의 `metal_hit`,
  0.7초·prompt_influence 0.6·1테이크. 이전 원본 `assets/skeleton_warrior/sfx/metal-hit.mp3`는 2026-10-09 삭제했다.
  44.1 kHz 모노 Ogg q5, 피크 −3 dB, 100 ms 테일 페이드로 가공.
- bone-hit-heavy.ogg — 해골 워리어·나이트의 갑옷 피격음 (`metal` / `wood` → `metal`).
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-09-15 직접 생성.
  Starter 유료 플랜(API 구독 조회로 확인),
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  `eleven_text_to_sound_v2`, 0.7초, `prompt_influence=0.7`, 2개 후보 중 1번 사용, 총 14크레딧.
  프롬프트는 `tools/gen-death-sfx.py`의 `bone_hit_heavy`에 기록.
  원본과 생성·가공 메타데이터는 `assets/sfx/skeleton-hits-2026-09-15/`의
  `bone-hit-heavy_take1_2026-09-15.mp3` 및 같은 이름의 `.json`에 보관.
  **[미사용]** `take2`의 MP3와 동명 생성 기록 JSON은 사용자 요청으로 2026-10-09 삭제했다.
  float PCM으로 가공하며 재생 속도·피치를 0.9배로 낮추고, 65 Hz 하이패스·220 Hz 저음 +3.5 dB·
  2.2 kHz 고음 −3 dB·5 kHz 로우패스를 적용. 첫 100 ms RMS를 기존보다 5 dB 높게 맞춤.
  0.42초, 시작 2 ms·끝 65 ms 페이드, 44.1 kHz 모노 Ogg Vorbis q5, 디코딩 피크 −6.09 dB.
- bone-hit.ogg — **[미사용]** 기존 뼈 피격음. 2026-09-15 `armored-bone-hit.ogg`로 교체.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-09-12 생성
  (Starter 유료 플랜, 직접 생성; [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform)).
  `tools/gen-death-sfx.py`의 `bone_hit`, 0.7초·prompt_influence 0.6·2테이크 중 2번 사용.
  원본은 `~/assets_original/sfx/bone-hit_take2_2026-09-12.mp3`에 보관.
  디코딩 피크 초과를 막기 위해 float PCM에 −7 dB를 먼저 적용한 뒤 `tools/trim-sfx.py`로
  0.24초·60 ms 테일 페이드·피크 −3 dB·44.1 kHz 모노 Ogg q5로 가공.
  프롬프트: "A single close-up impact on a dry skeleton ribcage: a hard hollow bone clack
  followed immediately by a very short brittle rattle of loose bones knocking together.
  Tight, dry, crisp game combat hit, under one second. One strike only, no music, no voice,
  no flesh, no metal ringing, no reverb."
- sword-leather.ogg, sword-miss3.ogg — predate this file; provenance not
  recorded here. Mapped in `data/material-impact-sounds.json`.
- sword-flesh4.ogg — **[미사용]** replaced by sword-flesh5.ogg on 2026-11-07
  (it sounded like hitting a rubber ball). Sword cutting into a fleshy monster (`metal` → `flesh`:
  ogre, troll, scp939), generated with [ElevenLabs Sound
  Effects](https://elevenlabs.io/sound-effects) via the API on 2026-08-22
  (Starter tier, own generation; original
  `sword-flesh4.ogg_take5_2026-08-22.mp3` kept in `~/assets_original/sfx/` on
  pc5090; prompt: "A sword blade cutting deep into a huge fleshy monster: a
  heavy wet meaty thud with a thick tearing of flesh. Impact only, no voice,
  no music."). Take 5 of a 0.7 s request, kept full length with a 100 ms tail
  fade, peak-normalized to −3 dB, 44.1 kHz mono.
  2026-08-24 오거 타격음이 너무 커서 게인 ×0.9 (−0.9 dB, peak −2.5 dB) — flesh 재질 전부에 걸린다.
- sword-flesh5.ogg — a fist punching a hanging side of raw beef, used for
  every `metal` → `flesh` hit (ogre, troll, scp939, the mine's flesh monsters)
  since 2026-11-07. Generated with [ElevenLabs Sound
  Effects](https://elevenlabs.io/sound-effects) via the API on 2026-11-07
  (Starter tier, own generation), `tools/gen-death-sfx.py` `meat_punch`, 0.7 s,
  prompt_influence 0.6, take 1 of 3; blade words were left out of the prompt
  because they pulled in a metallic ring. Original kept at
  `~/assets_original/sfx/sword-flesh5_meat-punch-take1_2026-11-07.mp3` on
  pc5090. +6 dB into a limiter at −4.4 dB, cut to 0.55 s with a 100 ms tail
  fade; mean −14.8 dB (sword-flesh4 −14.0 dB), peak −1.7 dB, 44.1 kHz mono ogg
  q5. Prompt: "A heavy fist punching a hanging side of raw beef in a cold room:
  one deep, muffled, wet meaty impact with a dense low thump and a slight
  squish, short and solid. Boxing-movie foley, one hit, under one second. No
  slap, no clap, no metal, no ring, no rubber, no bounce, no drum, no voice, no
  grunt, no music, no reverb."
- sword-stone.ogg — sword striking a stone golem (`metal` → `stone`),
  generated with [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects)
  via the API on 2026-08-22 (Starter tier, own generation; original
  `sword-stone.ogg_take9_2026-08-22.mp3` kept in `~/assets_original/sfx/` on
  pc5090; prompt: "A steel sword blade striking a stone golem: a hard metallic
  clang ringing off solid rock with a short spray of stone chips and grit.
  Impact only, no voice, no music."). Take 9 of a 0.7 s request, kept full
  length with a 100 ms tail fade, peak-normalized to −3 dB, 44.1 kHz mono.

- sword-flesh.ogg, sword-flesh2.ogg, sword-miss.ogg, sword-miss2.ogg —
  **[미사용]** earlier takes, removed 2026-08-19.
- sword-flesh3.ogg — **[미사용]** replaced by sword-flesh4.ogg on 2026-08-22.

## 늑대 하울링

`wolf-howl.ogg`는 늑대 한 마리가 길게 우는 4.1초짜리 효과음이다.
2027-01-01에 [ElevenLabs Sound Effects API](https://elevenlabs.io/sound-effects)의
Starter 유료 플랜으로 생성했다. [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform)를 따른다.
`eleven_text_to_sound_v2`로 후보 8개를 생성해 총 395크레딧을 사용했다.

`wolf-howl-5.mp3`의 첫 0.72초는 그대로 두고 이후 구간은 음높이를 유지한 채 1.18배속으로 줄였다.
1.3kHz 부근을 2.5dB 높이고 마지막 0.68초에 페이드아웃을 적용했다.
컴프레서와 페이드를 적용해 −18.5 LUFS, 44.1kHz 모노 Ogg Vorbis q5로 저장했다.
**[미사용]** 첫 버전은 `wolf-howl-4.mp3`의 도입부와 `wolf-howl-2.mp3`의 뒷부분을 이었다.
원본과 가공 기록은 `assets/sfx/wolf-howl-2027-01-01/`의 MP3와 `generation.json`에 보관했다.

## 야생동물의 공격이 빗나갈 때

2027-01-01에 OpenAI Sound로 생성했다. ChatGPT Pro 20x 구독으로 만들었으며 OpenAI 출력물 이용 조건을 따른다.
원본 WAV와 생성·가공 기록(`generation.json`)은 `assets/sfx/wildlife-miss-2027-01-01/`에 보관했다.

| 동물 | 게임 파일 | 소리 | 길이 |
| --- | --- | --- | --- |
| 늑대 | `wolf-miss.ogg` | 낮게 한 번 짖는 소리 | 0.21초 |
| 여우 | `fox-miss.ogg` | 높고 짧은 경고음 | 0.17초 |
| 멧돼지 | `boar-miss.ogg` | 거친 콧소리 | 0.34초 |
| 곰 | `bear-miss.ogg` | 낮게 으르렁거리는 소리 | 0.68초 |
| 악어 | `crocodile-miss.ogg` | 턱을 탁 닫는 소리 | 0.26초 |

각 소리를 한 번씩 잘라 음높이와 음량을 조정하고 모노 44.1 kHz Ogg Vorbis q5로 저장했다.
근접 공격이 빗나가면 타격 시점에 거리에 따라 음량을 줄이고 재생 속도를 95~105% 사이에서 무작위로 정한다.
암사슴, 수사슴, 토끼는 빗나갈 때 소리를 내지 않는다.

## 야생동물 사망음

2027-01-01에 [ElevenLabs Sound Effects API](https://elevenlabs.io/sound-effects)의
Starter 유료 플랜으로 생성했다. [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform)를 따른다.
`eleven_text_to_sound_v2`로 후보 39개를 생성해 총 354크레딧을 사용했다.
원본 MP3와 생성·가공 기록(`generation.json`)은 `assets/sfx/wildlife-2027-01-01/`에 보관했다.

| 동물 | 게임 파일 | 원본 | 길이 |
| --- | --- | --- | --- |
| 토끼 | `rabbit-death.ogg` | `rabbit-3.mp3` | 0.52초 |
| 암사슴 | `doe-death.ogg` | `doe-1.mp3` | 0.56초 |
| 수사슴 | `stag-death.ogg` | `ss-deer-snort.mp3`, `buck-1.mp3` | 0.54초 |
| 멧돼지 | `boar-death.ogg` | `boar-1.mp3` | 0.58초 |
| 여우 | `fox-death.ogg` | `fox-3.mp3` | 0.40초 |
| 늑대 | `wolf-death.ogg` | `rottweiler-1.mp3`, `whine-2.mp3` | 0.46초 |
| 곰 | `bear-death.ogg` | `bear-1.mp3` | 1.19초 |
| 악어 | `crocodile-death.ogg` | `crocodile-1.mp3` | 0.85초 |

44.1kHz 모노 Ogg Vorbis q5로 저장했다. `data-src/monsters.csv`의 `deathSound`로 연결해 마지막 타격 때 재생한다.

수사슴은 kvgarlic이 녹음한 [흰꼬리사슴의 경계 콧소리](https://freesound.org/people/kvgarlic/sounds/816601/)
([CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/), [BHH 발췌본](https://bhhyouthhuntersacademy.com/hunting-animal-sounds))에
ElevenLabs로 만든 `buck-1.mp3`를 −17dB로 겹쳤다.
**[미사용]** 수사슴의 이전 두 사망음은 `stag-2.mp3`와 음을 낮춘 `doe-1.mp3`였다.

늑대는 로트와일러의 첫 울음을 90% 속도로 0.25초간 재생하고, 0.15초부터 셰퍼드의 가는 울음을 겹쳤다.
**[미사용]** `wolf-1.mp3`는 사람 목소리처럼, `canine-1.mp3`는 작은 개처럼 들려 교체했다.

## Monsters

- skeleton-death.ogg — 스켈레톤 사망 시 뼈가 파사삭 부서져 바닥에 흩어지는 소리.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-09-12 생성
  (Starter 유료 플랜, 직접 생성; [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform)).
  `tools/gen-death-sfx.py`의 `skeleton_death`, 1.5초·prompt_influence 0.6·2테이크 중 2번 사용.
  원본은 `~/assets_original/sfx/skeleton-death_take2_2026-09-12.mp3`에 보관.
  디코딩 피크 초과를 막기 위해 float PCM에 −7 dB를 먼저 적용한 뒤 `tools/trim-sfx.py`로
  1.25초·100 ms 테일 페이드·피크 −3 dB·44.1 kHz 모노 Ogg q5로 가공.
  프롬프트: "A dry skeleton suddenly crumbling into a loose pile of bones: an immediate brittle
  crack followed by a fast cascading clatter of many small hollow bone fragments,
  a crisp papery crunch and skittering rattle as the pieces scatter and settle on
  a stone floor. One short continuous collapse, starting immediately and fading
  naturally to silence. Close, dry game sound effect, no voice, no music, no flesh,
  no metal, no glass, no explosion, no reverb."

- kobold-death.ogg — kobold death groan, generated with
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) on
  2026-08-22 (free tier, own generation; original
  `The_short_groan_a_ko_#4-1787326141343.mp3` kept in `~/assets_original/sfx/`
  on pc5090; prompt: "The short groan a kobold makes when it dies"). The
  original holds two takes; only the first (0.60–1.05 s) is kept, with a
  150 ms tail fade, peak-normalized to −3 dB, resampled 48→44.1 kHz.

- goblin-death.ogg — goblin death cry (used by both goblin and goblin_boss),
  generated with [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects)
  on 2026-08-22 (free tier, own generation; original
  `The_sound_of_a_gobli_#2-1787399405795.mp3` kept in `~/assets_original/sfx/`
  on pc5090; prompt: "The sound of a goblin dying from an opponent's sword
  during battle"). Trimmed to 0.62 s (trailing silence) with a 90 ms tail fade,
  peak-normalized to ≈ −3 dB, resampled 48→44.1 kHz.

The eleven cries below were generated with [ElevenLabs Sound
Effects](https://elevenlabs.io/sound-effects) via the API on 2026-08-22
(Starter tier, own generations). Each original mp3 is kept on pc5090 as
`~/assets_original/sfx/<ogg name>_take<N>_2026-08-22.mp3`; each ogg is cut
to the length given with a 100 ms tail fade, peak-normalized to −3 dB, 44.1
kHz mono.

- orc-death.ogg — orc. Take 9, 1.0 s request trimmed to 0.55 s. "The short,
  guttural death roar of an orc warrior cut down by a sword in battle"
- orc-female-death.ogg — female orc. **2026-08-24 재생성** — 첫 버전(take 1, "The short
  death cry of a female orc warrior struck down by a sword in battle")이 남자
  오크와 거의 같은 음높이였다. 오크 묘사를 넣으면 계속 남성 톤이 나와서 프롬프트를
  "A woman's very short, sharp, high-pitched death scream, a single shrill
  feminine cry less than half a second long, cut off instantly as a sword
  strikes her down. Clearly a female human-like voice, high soprano pitch, no
  growl, no male voice, no music."로 바꾸고 0.6 s·prompt_influence 0.6으로
  5테이크 뽑아 take 5 채택 (스펙트럼 중심 3.6 kHz, 이전 1.8 kHz). 0.5 s에서
  100 ms 테일 페이드. 원본 `orc-female-death_take5hi2_2026-08-24.mp3`.
  2026-09-15 재생 음량 조정: 조정 전 파일 기준 −10 dB (게인 약 ×0.3162).
- hobgoblin-death.ogg — hobgoblin. **2026-08-24 재생성** — 첫 버전("harsh,
  barking death cry")이 개 짖는 소리처럼 들려서 "The harsh, guttural death cry
  of a hobgoblin soldier felled by a sword: a rough snarling humanoid war-cry
  choking off as he falls. Voice only, no dog, no barking, no animal, no
  music."(0.8 s·influence 0.6)으로 4테이크 뽑아 take 2 채택, 0.7 s에서 100 ms
  테일 페이드. 원본 `hobgoblin-death_take2_2026-08-24.mp3`
- gnoll-death.ogg — gnoll. Take 1, 1.0 s request trimmed to 0.85 s. "The
  yelping, hyena-like death howl of a gnoll cut down in battle"
- bugbear-death.ogg — bugbear. Take 2, 1.0 s request trimmed to 0.70 s. "A big
  shaggy bear-like goblin monster's death cry: a snarling guttural growl
  breaking into a pained yelp as it is cut down. Animal voice only, no drums,
  no percussion, no music."
- ogre-death.ogg — ogre. Take 4, 1.0 s request trimmed to 0.90 s. "A huge
  brutish ogre monster's deep guttural death groan, a hoarse animal voice
  choking off as it collapses from a sword wound. Voice only, no horns, no
  music." 2026-08-24 너무 커서 게인 ×0.9 (−0.9 dB, peak −3.4 dB).
  2026-09-15 재생 음량 조정: 조정 전 파일 기준 −10 dB (게인 약 ×0.3162).
- troll-death.ogg — troll. Take 6, 0.6 s request trimmed to 0.50 s. "The
  drawn-out, rasping death roar of a troll dying from a deep sword wound"
- stone-golem-death.ogg — stone golem. Take 1, 1.0 s request trimmed to 0.65
  s. "A stone golem crumbling apart, grinding rock and falling rubble as it
  dies"
- orc-boss-death.ogg — orc chieftain (orc_boss). Take 2, 1.0 s request trimmed
  to 0.70 s. "The furious, booming death roar of a massive orc chieftain
  falling in battle"
- ogre-boss-death.ogg — ogre warlord (ogre_boss). Take 9, 0.6 s request
  trimmed to 0.55 s. "A giant ogre warlord monster's deep roaring death cry, a
  massive hoarse beast voice breaking into a groan as it falls. Voice only, no
  horns, no music."
- scp939-death.ogg — scp939. Take 4, 0.6 s request trimmed to 0.45 s. "The
  wet, distorted death shriek of a fleshy eyeless monster, unnatural and
  wrong"

The two below were generated in the [ElevenLabs Sound
Effects](https://elevenlabs.io/sound-effects) web UI on 2026-08-25 (free tier,
own generations), each a single take of a 1.0 s request. Both were folded to
mono, resampled 48→44.1 kHz, given a 100 ms tail fade and peak-normalized to
−3 dB. The originals are `~/Downloads/cyclop_death.mp3` and
`lizardfolk_death.mp3` on the mac — not yet filed under `~/assets_original/sfx/`
like the rest.

- cyclop-death.ogg — cyclop. Trimmed to 0.70 s (the cry stops at 0.68 s).
  "Deep growl, Voice only, no horns, no music."
- lizardfolk-death.ogg — lizardfolk. Trimmed to 0.90 s (the cry stops at
  0.89 s). "small dragon growl with a little snake sound, Voice only, no
  horns, no music."

- **[미사용]** `ogre-death-original-then-half.ogg`, `orc-female-death-original-then-half.ogg`
  — 위 오거·여자 오크 원음의 임시 비교본. 원음과 동일한 출처·라이선스·생성 정보를
  적용하며 새 AI 생성 없이 편집했다. 2026-09-15 청취 비교 후 삭제.

## Players

- player-hurt-female.ogg — female character's cry when a hit lands on her (any
  class), generated with
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) on
  2026-08-22 (free tier, own generation; original
  `A_female_warrior_let_#1-1787398743608.mp3` kept in `~/assets_original/sfx/`
  on pc5090; prompt: "A female warrior lets out a short groan after being
  struck by an opponent's sword during battle"). Trimmed to 0.24 s (trailing
  silence) with a 70 ms tail fade, peak-normalized to −3 dB, resampled
  48→44.1 kHz.

- player-hurt-male.ogg — male counterpart, same generator and date (original
  `A_male_warrior_lets__#3-1787399204599.mp3` kept alongside; same prompt with
  "female" → "male"). Trimmed to 0.50 s (trailing silence) with an 80 ms tail
  fade, peak-normalized to ≈ −3 dB, resampled 48→44.1 kHz.

- player-death-female.ogg — the cry a female character lets out as she is
  struck down; every player nearby hears it. Take 5, 0.7 s request trimmed to
  0.68 s. "A young female warrior's short agonized death scream as a sword
  strikes her down, a single piercing cry cut off abruptly as she falls. Human
  voice only, no music, no reverb."
- player-death-male.ogg — male counterpart. Take 4, 1.2 s request trimmed to
  1.00 s. "A young male warrior's short agonized death scream as a sword
  strikes him down, a single hoarse cry cut off abruptly as he falls. Human
  voice only, no music, no reverb."

Both were generated and processed exactly like the monster cries above.

- level-up.ogg — 레벨업 이펙트와 함께 재생 (본인 1.0배, 15 m 안의 다른 플레이어 0.5배).
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-10-17 직접 생성.
  Starter 유료 플랜(API 구독 조회로 확인),
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  2.5초, `prompt_influence=0.5`. 세 프롬프트로 9개 후보 생성(총 225크레딧) 후
  첫 프롬프트의 take 1 사용. 프롬프트는 `tools/gen-death-sfx.py`의 `level_up`에 기록
  (부드러운·중간 톤 프롬프트는 미채택).
  원래 고음이 날카로워, 고음을 깎은 신호에서 시작해 0.45초에 걸쳐 고음 −12 dB 셸빙 신호로
  크로스페이드하고 0.25초 페이드인을 줬다. 피크 −3 dB 정규화, 끝 300 ms 페이드,
  44.1 kHz 스테레오 Ogg Vorbis q5. 원본과 정확한 ffmpeg 필터 체인은
  `~/assets_original/sfx/level-up_take1_2026-10-17.mp3` 및 같은 이름의 `.json`에 보관.

- coin-jackpot.ogg — 잭팟 코인 더미(5,000동 이상)를 주운 본인에게만 재생.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-10-17 직접 생성.
  Starter 유료 플랜,
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  2초, `prompt_influence=0.6`. 네 프롬프트로 14개 후보 생성(총 200크레딧) 후
  `tools/gen-death-sfx.py`의 `jackpot_tada` take 3 사용 (두 박자 "타-다"; 한 번만 치는
  `jackpot_fanfare`와 나머지는 미채택).
  1.4초로 자르고 끝 300 ms 페이드, 피크 −3 dB, 44.1 kHz 스테레오 Ogg Vorbis q5.
  원본과 필터 체인은 `~/assets_original/sfx/coin-jackpot_tada-take3_2026-10-17.mp3` 및 같은 이름의 `.json`에 보관.

- key-drop.ogg — 던전 열쇠가 가방에 들어올 때 얻은 본인에게, 루트로 떨어질 때 근처 플레이어에게 재생 (플레이어가 버린 열쇠는 제외).
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-10-17 직접 생성.
  Starter 유료 플랜,
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  2초, `prompt_influence=0.5`. 두 프롬프트로 6개 후보 생성 후
  `tools/gen-death-sfx.py`의 `key_drop_arcane` take 2 사용 (`key_drop_mystery`는 미채택).
  1.8초로 자르고 끝 300 ms 페이드, 피크 −3 dB, 44.1 kHz 스테레오 Ogg Vorbis q5.
  원본과 필터 체인은 `~/assets_original/sfx/key-drop_take2_2026-10-17.mp3` 및 같은 이름의 `.json`에 보관.

## Props

- crate-break.ogg — sword hitting a wooden crate, generated with
  [Verse8](https://create.verse8.io/?chat=jksong3%2F3d-sword-box-interaction)
  on 2026-08-19 ([original ogg](https://agent8-games.verse8.io/0x11e0427b8e50fcb8deda5fde7395c208018a7b89/mcp-uploads/static-assets/audio-548d2c36-7909-4673-ac67-e6d509b3ab33.ogg),
  own generation, paid credits). The original has two hits; only the second
  (1.70–2.60 s) is kept, with a 150 ms tail fade and −3 dB gain to match
  sword-leather's impact level.
- chest-open.ogg — wooden chest lid opening, generated with
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) on
  2026-08-19 (free tier, own generation; original
  `The_sound_of_an_old__#3-1787144916360.mp3` kept in `~/assets_original/sfx/`
  on pc5090; prompt: "The sound of an old treasure chest slowly creaking as it
  opens"). Trimmed to 0.95 s (trailing silence) with a 150 ms tail fade,
  −3 dB gain, resampled 48→44.1 kHz. Replaces a Verse8 take from the same day.
- coin-spill.ogg — gold coins pouring out of the chest, generated with
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) on
  2026-08-19 (free tier, own generation; original
  `The_sound_of_hundred_#2-1787144560968.mp3` kept in `~/assets_original/sfx/`
  on pc5090; prompt: "The sound of hundreds of gold coins slithering out of a
  treasure chest"). Trimmed to 1.8 s (trailing silence) with a 150 ms tail fade,
  −1.5 dB gain, resampled 48→44.1 kHz.
- pickaxe-ore.ogg — 곡괭이로 광석을 캐는 소리. 검은맥 광산 채굴 중 스윙마다 재생한다.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-11-05 직접 생성. Starter 유료 플랜,
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  1.0초. 첫 프롬프트 `pickaxe_ore`(`prompt_influence=0.5`) 3개는 고음 위주라 껍질이 부서지는 소리 같다는
  사용자 평으로 미채택. 더 둔탁하게 쓴 `pickaxe_ore_thud`·`pickaxe_ore_chunk`(`prompt_influence=0.6`) 3개씩 중
  사용자가 `pickaxe_ore_chunk` take 2를 골랐다(처음엔 `pickaxe_ore_thud` take 3을 골랐다가 바꿈). 후보 9개 총 약 90크레딧. 프롬프트는 모두 `tools/gen-death-sfx.py`에 기록.
  모노 다운믹스, 앞 무음 −40 dB 기준 제거, 끝 무음 −38 dB 기준 트림, 마지막 60 ms 페이드, 피크 −3 dB 정규화,
  모노 44.1 kHz OGG Vorbis q5, 0.4초. 게임 재생 볼륨 0.5.
  스윙 시작 600 ms 뒤(`player_anim_timing.csv`의 `mining_swing_impact`, 빌린 `great_sword_slash`의 내려찍는 순간)에 재생.
  원본과 처리 기록은 `assets/sfx/pickaxe-ore-2026-11-05/`의 `pickaxe-ore_chunk-take2_2026-11-05.mp3` 및 같은 이름의 `.json`에 보관.

- statue-shatter.ogg, amphora-shatter.ogg — 돌의 정원에서 석화된 모험가 석상(상자 자리)과 항아리(통 자리)가 부서지는 소리. 다른 던전은 `crate-break.ogg` 그대로다(`DUNGEON_TEMPLE_THEME.breakSounds`).
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-11-24 직접 생성. Starter 유료 플랜,
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  프롬프트 `statue_shatter`·`amphora_shatter`(1.2초, `prompt_influence=0.4`) 각 3개 중 사용자가 둘 다 take 1을 골랐다.
  앞 무음 −40 dB 제거 후 석상은 0.55초에서 자르고 120 ms 페이드(자동 컷은 굴러떨어지는 소리를 잘랐다), 항아리는 −38 dB 자동 컷 0.7초에 60 ms 페이드. 모노, 피크 −3 dB, 44.1 kHz OGG Vorbis.
  원본과 처리 기록은 `assets/sfx/garden-shatter-2026-11-24/`.

- petrify.ogg — 플레이어가 돌로 굳는 순간의 소리(떠도는 눈, 뱀 시녀, 광산 십장의 석화와 응시로 죽어 석상이 될 때).
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-11-22 직접 생성. Starter 유료 플랜,
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  프롬프트 `petrify`(1.5초, `prompt_influence=0.4`) 3개 중 사용자가 take 2와 비교해 take 1을 골랐다.
  1.2초에서 자르고 끝 150 ms 페이드, 모노, 피크 −3 dB, 44.1 kHz OGG Vorbis. `PlayerPetrifiedToggled`가 켜질 때 재생.
  원본과 처리 기록은 `assets/sfx/petrify-2026-11-22/`.

- wood-step-1.ogg ~ wood-step-4.ogg — 나무 바닥(나무 다리, 나무 마루, 나무 계단)을 걷는 발소리.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-11-22 직접 생성. Starter 유료 플랜,
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  프롬프트 `wood_footsteps`(4초, `prompt_influence=0.4`)로 걷는 소리 3개를 만들고 take 2에서 걸음 네 개를 잘라 냈다.
  걸음마다 300 ms, 끝 60 ms 페이드, 모노, 피크 −6 dB, 44.1 kHz OGG Vorbis. 움직이는 동안 이동 클립의 발 디딤 간격(걷기 0.52초·조깅 0.42초·달리기 0.32초)마다 하나씩 무작위로 재생.
  원본과 처리 기록은 `assets/sfx/wood-step-2026-11-22/`.

- cart-roll.ogg, cart-crash.ogg — 검은맥 광산 철로 수레가 굴러가는 소리와 멈출 때 부딪히는 소리.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-11-06 직접 생성. Starter 유료 플랜,
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  `cart_roll`(4초) 3개와 `cart_crash`(1.2초) 3개, 총 약 156크레딧. 사용자가 `cart_roll` take 2를 골랐고,
  그 끝에 저절로 들어간 충돌음을 부딪히는 소리로 쓴다. 나머지 후보와 `cart_crash` 프롬프트는 지웠다.
  2.6초에서 잘라 앞부분(2.6초)은 굴러가는 소리, 뒷부분(0.76초)은 충돌음. 모노, 피크 −3 dB, 44.1 kHz OGG Vorbis q5.
  수레가 움직이기 시작할 때 굴러가는 소리를 틀고(구르는 시간이 2.6초를 넘으면 반복), 도착 순간에 끊으며 충돌음을 낸다.
  거리 16 m까지 줄어들며 들린다. 원본과 처리 기록은 `assets/sfx/cart-2026-11-06/`.

## World

- dungeon-roar.ogg — the roar that wakes far below when sunset resets the
  dungeons, generated with
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) on
  2026-08-21 (free tier, own generation; original
  `The_sound_of_monster_#3-1787310281519.mp3` kept in `~/assets_original/sfx/`
  on pc5090; prompt: "The sound of monsters waking up and howling deep within
  the dungeon"). Trimmed to 4.64 s with a 150 ms tail fade, −3 dB gain,
  resampled 48→44.1 kHz. Terraclash's Earth Roar borrowed it until
  `terraclash-roar.ogg` replaced it the same day (2026-10-22).

## Terraclash

필드보스 테라클래시의 평타·원거리 평타·스킬, 깨어남·잠듦·사망 효과음 9종.
[ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-10-22 직접 생성.
Starter 유료 플랜(API 구독 조회로 확인),
[유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
`eleven_text_to_sound_v2`, 프롬프트마다 3테이크씩 24개 생성, 총 511크레딧
(스킬 5종 366, 깨어남·잠듦·사망 145).
프롬프트는 `tools/gen-death-sfx.py`의 `terraclash_*`에 기록.
고른 원본과 생성·가공 메타데이터는 `assets/sfx/terraclash-2026-10-22/`의
`<이름>_take<n>_2026-10-22.mp3` 및 같은 이름의 `.json`에 보관.
고르지 않은 16개는 로컬 `sfx-candidates/terraclash-2026-10-22/`에만 있고 HF에 동기화하지 않음.
모두 float PCM으로 가공해 모노 44.1 kHz, 인코딩 전 피크 −3 dB, Ogg Vorbis q5.
테이크는 엔벨로프·대역 에너지로 골랐다(사람이 들어 보고 고른 것이 아님).

- terraclash-slam.ogg — 평타·원거리 평타 내려찍기. take 2, 1.2초·`prompt_influence=0.7`.
  0.85초로 자르고 끝 100 ms 페이드. take 1은 80 Hz 이하 서브 저음만 0.4초 이어져 작은 스피커에서 안 들리고,
  take 3은 0.5초 무음 뒤 고음 위주라 제외. `monsters.csv`의 `attackSound`로 지정하며
  휘두를 때마다 `attackImpactDelay`(1400 ms) 뒤에 재생, 빗나가도 같은 소리라 칼바람 소리는 내지 않는다.
- terraclash-eruption.ogg — 원거리 평타·지진 표식에서 현무암이 솟는 소리. take 3, 1.5초·0.7.
  1.2초로 자르고 끝 150 ms 페이드. 저중역이 가장 두꺼운 테이크.
  표식이 터지는 프레임에 재생하며, 같은 프레임에 여러 표식이 터져도(지진 9개) 한 번만 낸다.
  진형 파괴의 용암 웅덩이는 강타 소리가 덮으므로 내지 않는다.
- terraclash-roar.ogg — 대지의 포효(최후 발악 5연속 포함). take 2, 3.5초·0.65.
  2.5초로 자르고 끝 100 ms 페이드. 80–200 Hz가 중심인 가장 낮은 포효.
  처음 0.3초에 걸쳐 커지므로 포효 순간보다 300 ms 먼저 재생.
- terraclash-smash.ogg — 진형 파괴 강타. take 3, 2.5초·0.7.
  1.8초로 자르고 끝 200 ms 페이드. 충격 뒤 0.9초쯤 파편 소리가 한 번 더 있는 테이크. 강타 순간(2.8초)에 재생.
- terraclash-quake.ogg — 지진 전조. take 3, 3.5초·0.6.
  세 테이크 모두 처음이 가장 크고 줄어들어서, 저음 비중이 가장 큰 take 3을
  앞 0.45초를 잘라 내고 **거꾸로 뒤집어** 3.03초 동안 커지는 소리로 만들었다. 끝 40 ms 페이드.
  끝나는 순간이 지진 타격(3.5초)과 맞도록 시전 0.47초에 재생하고, 이어서 분출음이 난다.

- terraclash-wake.ogg — 봉헌 뒤 모형이 깨지며 보스가 일어나는 소리. 직접 합성한 5.3초:
  quake take 3의 0.45–2.45초를 뒤집은 진동(+6 dB, 시작 300 ms 페이드)이 2초 동안 커지고,
  2.0초에 `terraclash_shell_burst` take 2(2.5초·0.7, 앞 2.0초)의 껍질 붕괴,
  2.8초에 포효(roar take 2, −6 dB)가 겹친다. 붕괴가 모형이 무너지는 순간(`wake_in_ms` 2000)과 맞는다.
  합성 기록은 `terraclash-wake_composed_2026-10-22.json`. 봉헌 메시지를 받을 때 재생.
- terraclash-sleep.ogg — 실패한 레이드에서 보스가 땅속으로 가라앉는 소리. take 2, 3.5초·0.65.
  3.3초로 자르고 끝 300 ms 페이드. 저음만 있는 take 1보다 바위 갈리는 중역이 있는 테이크.
  가라앉기 시작할 때(정지 3초 뒤) 재생.
- terraclash-death.ogg — 처치 시 신음과 무너짐. take 2, 4초·0.65. 끝 400 ms 페이드.
  처음 2.2초 동안 가장 오래 버티는 테이크. `monsters.csv`의 `deathSound`, 마지막 타격 때 재생.
  이전에는 `stone-golem-death.ogg`를 썼다.
- terraclash-crumble.ogg — 쓰러진 몸이 바위와 흙먼지로 터지는 소리. shell_burst take 2의 앞 2.0초,
  끝 300 ms 페이드. 사망 2.5초 뒤 부서지는 순간(`CRUMBLE_BURST_MS`)에 재생.

경로는 데이터에 둔다. 평타·원거리 평타·깨어남·잠듦·부서짐은 `monsters.csv`의
`attackSound`·`rangedAttackSound`·`wakeSound`·`sleepSound`·`crumbleSound`, 포효·강타·지진 전조와
지진 표식의 분출음은 `effects/monster-skills.ts`의 `sound`·`marks.sound`.
재생은 `sfxManager.ts`의 `playMonsterSound`·`playMonsterDeathSound`를 거친다.
깨어남·잠듦은 근처에 모형이 보일 때만 나고, 1초 이상 늦게 시작한 효과에서는 내지 않는다.
거리 감쇠는 없다(다른 몬스터 소리와 같음). `?character=terraclash` 캐릭터 미리보기에서
동작을 고르면 게임과 같은 시점에 소리가 난다(1배속일 때만).

## Bow

- bow-draw.ogg, bow-release.ogg — 활 시위를 당기는 소리와 화살이 떠나는 소리, generated with
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) on 2026-09-04
  (free tier, own generation; 원본 `bow-draw.mp3`·`bow-release.mp3`를
  `~/assets_original/sfx/`에 보관, 48 kHz 스테레오 mp3 각 1.0초).
  `tools/trim-sfx.py` 규격으로 가공: 모노 44.1 kHz, 80 ms 테일 페이드, 피크 ≈ −3 dB, ogg q5.
  draw는 원본을 0.52초에서 자른 뒤(0.59초·0.72초의 짧은 transient 두 개는 별도 release 파일과 겹친다)
  draw는 0.52초, release는 0.35초(감쇠 끝까지, +5.0 dB 정규화).
  draw를 늘이지 않고 **늦게 튼다** — `player_ranged_draw`(460 ms)에 시작해 시위를 놓는
  순간(`player_ranged_impact` 780 ms)에는 아직 울리는 중이고 그 직후 잦아든다.
  길이를 맞추려고 `atempo`로 늘여 봤지만
  0.55배는 시간축을 뭉개서 음이 둔해진다. 소리를 늘이지 말고 시작을 미룰 것.
  `sfxManager.ts`의 `BOW_SOUNDS`가 참조한다: draw는 스윙 시작, release는 화살이 떠나는 프레임.

## Abilities

- primal-roar-male.ogg, primal-roar-female.ogg — 야성의 포효 시전자의 외침. 시전자 성별로 고른다.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-10-29 직접 생성. Starter 유료 플랜.
  1.2초, `prompt_influence=0.5`. 성별마다 3개씩 6개 후보 생성(총 48크레딧) 후 사용자가 둘 다 take 1을 골랐다.
  프롬프트는 `tools/gen-death-sfx.py`의 `primal_roar_male`·`primal_roar_female`에 기록.
  끝 무음만 −40 dB 기준으로 잘라 남 0.85초·여 1.02초, 마지막 80 ms 페이드. 꼬리를 0.55초·0.90초로 짧게 끊은 판도
  들어 봤지만 사용자가 원래 길이를 골랐다. 피크 −3 dB 정규화, 모노 44.1 kHz OGG Vorbis q5. 게임 재생 볼륨 0.6.
  원본과 필터 체인은 `assets/sfx/primal-roar-2026-10-29/`의 `primal-roar-{male,female}_take1_2026-10-29.mp3`
  및 같은 이름의 `.json`에 보관.
  `AbilityUsed`를 받은 뒤 800 ms 늦게 재생해 시전 동작에서 양팔을 벌리는 순간에 맞춘다. 같은 층 20 m 안에서 들린다.

- healing-prayer.ogg — 치유의 기도 효과음. 회복·언데드 피해 모두 `HealingPrayed`마다 한 번 재생한다.
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-10-30 직접 생성. Starter 유료 플랜,
  [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  1.2초, `prompt_influence=0.5`. 두 프롬프트로 3개씩 6개 후보 생성(총 72크레딧) 후 사용자가
  `tools/gen-death-sfx.py`의 `healing_prayer_glow` take 1을 골랐다. 더 따뜻한 `healing_prayer_chime` 세 후보는 미채택.
  모노 다운믹스 후 끝 무음 −40 dB 기준 트림(잘린 부분 없음), 피크 −3 dB 정규화, 마지막 80 ms 페이드,
  모노 44.1 kHz OGG Vorbis q5, 1.2초, −16.1 LUFS. 게임 재생 볼륨 0.25로 가디언 와드보다 약 5 dB 작게 들리고,
  같은 층 시전자 20 m 안에서 들린다. 원본과 필터 체인은
  `assets/sfx/healing-prayer-2026-10-30/`의 `healing-prayer_glow-take1_2026-10-30.mp3` 및 같은 이름의 `.json`에 보관.
  미채택 후보 5개의 원본은 사용자 요청으로 2026-10-30 삭제했다.

- battle-hymn-1.ogg, battle-hymn-2.ogg, battle-hymn-3.ogg — 전투의 찬가 행진곡. Bard가 찬가를 시작할 때
  서버가 셋 중 하나를 골라 `BattleHymnStarted`로 알리고, 10초 연주 동안 Bard 위치에서 재생한다.
  [ElevenLabs Music](https://elevenlabs.io/music-api) API(`POST /v1/music`, `music_v1`)로 2026-10-30 직접 생성.
  Starter 유료 플랜, [유료 플랜 상업 이용 라이선스](https://help.elevenlabs.io/hc/en-us/articles/13313564601361-Can-I-publish-the-content-I-generate-on-the-platform) 적용.
  `tools/gen-death-sfx.py --music`의 `battle_hymn_march` 프롬프트(전쟁 북·군악 스네어 위의 만돌린 팡파르, 120 BPM, 보컬 없음)로
  4개 후보를 생성(총 250크레딧)했고, 사용자가 take 1·3·4를 골라 무작위로 쓰기로 했다. take 2는 미채택.
  10초를 요청했지만 API가 길이를 무시해 19.04초 파일(연주 13~16초 뒤 무음)이 나왔다.
  앞 10초만 쓰고 마지막 0.8초 페이드, 가장 작은 take 1에 맞춰 −16.9 LUFS로 낮춤(take 3 −2.8 dB, take 4 −0.4 dB),
  스테레오 44.1 kHz OGG Vorbis q4. battle-hymn-1은 take 1, battle-hymn-2는 take 3, battle-hymn-3은 take 4다.
  take 3은 처음 약 2초가 작게 시작한다. 원본과 필터 체인은 `assets/sfx/battle-hymn-2026-10-30/`의
  `battle-hymn-march_take{1,3,4}_2026-10-30.mp3` 및 같은 이름의 `.json`에 보관.
  미채택 take 2의 원본은 사용자 요청으로 2026-10-31 삭제했다.

- guardian-ward.ogg — Guardian Ward 방패 버프 발동음. 사용자가 제공한
  `Heavy_shield_buff_ca_#4-1789246371152.mp3`를 사용한다. 출처·생성일·요금제는
  사용자 확인: ElevenLabs Sound Effects, Starter, 2026-09-13.
  라이선스는 생성 당시 ElevenLabs Starter 플랜의 생성물 이용 약관을 따른다.
  원본은 사용자 PC의 Downloads에 보관한다.
- 원본 48 kHz 스테레오 MP3의 전체 1.00초를 유지하고 모노 44.1 kHz, OGG Vorbis q5로 변환했다.
  마지막 80 ms를 페이드아웃했다. float PCM 기준 디코딩 피크가 +3.674 dB여서,
  정수 PCM으로 잘리기 전에 −6.674 dB를 적용해 약 −3 dB 피크로 정규화했다.
- `sfxManager.ts`의 공용 오디오 풀·SFX 볼륨·음소거를 사용한다.
  서버 `AbilityUsed` 이벤트로 게임 VFX가 시작될 때 시전당 한 번 재생한다.
  같은 층에서 시전자 20 m 이내의 클라이언트가 듣는다. 파티원 수만큼 중복 재생하지 않으며,
  장착 조건·쿨타임으로 거절된 사용 요청이나 버프 타이머 갱신만으로 재생하지 않는다.

## Family merger

- merger-bells-1.ogg, merger-bells-2.ogg, merger-bells-3.ogg — 가문 합병식 성립 종소리.
  `MergerCelebrated`를 받은 주변 플레이어에게 세 타종을 무작위 순서로, 앞 타종 시작 1~2초 뒤에 다음 타종을 겹쳐 재생한다
  (`playMergerBells`, 사용자 결정 2026-11-12).
  [ElevenLabs Sound Effects](https://elevenlabs.io/sound-effects) API로 2026-11-12 직접 생성. Starter 유료 플랜,
  유료 플랜 상업 이용 라이선스 적용. `tools/gen-death-sfx.py`의 `merger_bell_strike` 프롬프트(큰 청동 교회 탑 종을
  한 번 치는 소리, 6초, influence 0.6)로 후보 3개를 만들어 take 1·2·3을 각각 1·2·3번 파일에 쓴다.
  `tools/gen-merger-bells.py`가 타종 하나마다 1.35초 간격 6번의 느린 타종을 만든다(짝수 번째는 장3도 낮춘 종).
  각 11.5초, 모노 44.1 kHz OGG Vorbis q5, −18 LUFS, 게임 재생 볼륨 0.45.
  원본과 기록은 `assets/sfx/merger-bells-2026-11-12/`. 가산 합성본, 여러 종을 한 번에 생성한 후보 9개,
  세 타종을 1초 시차로 미리 섞은 파일은 미채택.
