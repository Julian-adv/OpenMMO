# 브리기드의 여관 주인 복장

2026-12-13에 OpenAI Codex 내장 ImageGen으로 생성했다. 구독 등급은 ChatGPT Pro 20x이며 OpenAI 생성 출력물 이용 조건을 따른다.

[정면 원화](../../assets/items/female_innkeeper_outfit/concepts/front-v1.png) · [프롬프트와 SHA-256](modular-female-innkeeper-parts-sources.json)

청록색 드레스에 린넨 앞치마를 두르고 착용자 기준 오른쪽에 동전 주머니, 왼쪽에 객실 열쇠를 찬다. 앞치마 주머니에는 세이지 잎을 수놓았다.

## 제작과 연결

2026-12-13에 Blender 5.2.0 LTS에서 [리카의 피팅 원본](modular-female-shopkeeper-tripo.md)을 복제했다. 리카의 원본은 2026-11-16에 유료 Tripo API 크레딧으로 생성했으며 [Tripo 이용 조건](https://developers.tripo3d.ai/en/terms)을 따른다. 이번 작업에 새 Tripo 호출은 없었다.

- 기존 UV와 리깅, 몸체 가림 정보를 유지했다. 청록 조끼와 두 줄 앞치마 무늬는 셰이더로 만들고 두 달 브로치와 세이지 자수는 정면 원화에서 투영해 색상 맵에 구웠다. 동전 주머니와 열쇠는 리카의 메시를 썼다.
- 치마 폭을 밑단으로 갈수록 넓혔다. 첫 부츠 시안은 굽이 가늘었다. 좌우 굽의 중심을 따로 잡아 폭을 넓히고 높이를 줄였다. 여성 공통 발 자세 30°와 기존 부츠 통은 유지했다.
- 상의 6,174개, 하의 4,819개, 부츠 2,300개로 의상 삼각형은 총 13,293개다. 게임에서는 장착할 때 해당 부위만 불러온다.
- NPC `chef`가 `innkeeper_top`, `innkeeper_pants`, `innkeeper_boots`를 착용한다. 상점 판매 목록은 바꾸지 않았다.

## 재생성

저장소 루트에서 실행한다. 원본과 결과물의 해시는 [제작 기록](modular-female-innkeeper-parts-sources.json)에 있다.

```sh
blender -b --python-exit-code 1 -P tools/blender-scripts/build_innkeeper.py -- top bottom boots
for part in top bottom boots; do
  node tools/prepare-female-knight.mjs --part "innkeeper_$part"
done
blender -b --python-exit-code 1 -P tools/blender-scripts/export_outfit_items.py -- --outfit innkeeper --texture-size 512 --icon-rotation -78 0 0 --turn 12
```

## 동작 검수

리카의 치마는 허벅지 각도를 밑단까지 적용해 앉으면 앞으로 뻗고 걸을 때 과하게 들렸다. 두 치마는 기존 여섯 본을 허벅지와 무릎, 밑단의 앞뒤에 배치했다. 골반을 기준으로 양 무릎과 발목의 위치를 읽어 각 높이에서 앞뒤 이동량을 따로 계산한다.

파츠 미리보기에서 대기, 앉기, 걷기, 달리기를 확인했다. 달릴 때 뒷굽이 튀어나와 뒷단이 발목 높이를 따라 움직이게 했다. 손과 옷, 의자와 옷의 충돌은 계산하지 않는다. 걷는 도중 손이 치마 옆에 묻힐 수 있다.

`/modular-character-preview.html?character=female&top=innkeeper&bottom=innkeeper&boots=innkeeper&hair=bob`

[브리기드 동작](../../assets/items/female_innkeeper_outfit/preview-innkeeper.png) · [리카 동작](../../assets/items/female_innkeeper_outfit/preview-shopkeeper.png)

미리보기에서 브리기드의 머리색은 게임 색상에 가깝게 조정했다. 전력으로 달릴 때는 발을 덮기 위해 뒷단이 크게 부풀며 일부 자세에서 굽이 살짝 보일 수 있다.
