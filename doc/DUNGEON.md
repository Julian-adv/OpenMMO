# Dungeon System — 층과 Y의 권위 모델

던전에서 **누가 층을 정하고 누가 Y를 정하는가**를 다룬다. 지형 생성과 맵 포맷은
[MAP_DESIGN.md](MAP_DESIGN.md), 몬스터 배치는 [NPC_MONSTER_AI.md](NPC_MONSTER_AI.md), 보스 상자 규칙은 [DUNGEON_REWARD.md](DUNGEON_REWARD.md)에 있다.

[티어 5 던전과 필드 레이드 연계 설계](TIER5_FIELD_RAID.md): 던전 상자의 아뮬렛을 착용해 효과를 받거나 제단에 봉헌해 테라클래시를 소환하는 미구현 디자인 초안.

## Skeleton Crypt — 티어 4

- 입구: `world(-1064, 0.95, 4248)`, 서쪽 도로를 향하는 입구(`entranceDir=w`). 20층, 최종 보스 `skeleton_knight`(레벨 27·HP 350).
- `spawnGroup=skeleton`, `depthOffset=4`, `levelCap=27`을 사용한다(Bone Ossuary와 동일 난이도). 모두 선공형이다.
  - 1–5층: `skeleton_weak`·`skeleton`(가중치 2:1).
  - 6–10층: `skeleton`·`skeleton_warrior`(2:1).
  - 11–15층: `skeleton`·`skeleton_warrior`(1:3).
  - 16–20층: `skeleton_warrior`(레벨 27). 보스 `skeleton_knight`는 20층에 한 마리(레벨 27).
- `dungeons.csv`의 `spawnGroup=skeleton`과 `dungeon_spawns.csv`의 `group`으로 전용 몬스터 풀을 연결한다. 빈 그룹은 기존 던전의 공용 풀이다.
- 5·10·15·20층 문에 각각 `skeleton_key_5/10/15/20`을 사용한다. 각 문 바로 앞 네 층에서 기존 확률(몬스터 5%, 잡동사니 1%)로 열쇠를 얻는다.
- 최종 상자: 확정 보상 없음, 전용 롤 `breastplate`·`great_sword` 각 50%·`crypt_warbow` 20%, `plate_helmet`·`plate_gauntlets` 각 30%, 하위 티어 장비 각 10%, 10,000–30,000c. 20층 열쇠를 포함해 소지한 해당 던전 열쇠를 소모한다. 캐릭터별 게임 하룻밤 1회이며 보스 생사는 무관하다.
- 기사 처치 칭호: `skeleton_slayer`, 단독 처치 `skeleton_slayer_solo`.
- 입구 주변 60m 미만은 Reserved, 150m 이내는 Crown 기본 규칙을 따른다. 편집된 토지 등급 파일은 기본값을 덮으므로 `tools/reserve-dungeon-land.mjs`로 해당 구획만 갱신한다. 소유지와 150m 범위가 겹치면 중단하며 기존 Reserved와 범위 밖 편집은 유지한다.

운영 반영 시 서버 정지 중 최신 `land_plots`를 JSON으로 추출하고 아래 명령을 실행한다. `--apply`를 빼면 미리보기이며, 적용 시 원본 백업을 남긴다. 개발 토지 등급 파일 전체를 운영으로 복사하지 않는다.

```sh
node tools/reserve-dungeon-land.mjs --dungeon skeleton_crypt --ownership /tmp/owned-plots.json --apply
```

`dungeons.csv`에 아직 없는 장소는 `--dungeon` 대신 `--x=X --z=Z --label NAME`으로 같은 규칙을 적용한다(음수 좌표 때문에 `=`로 붙인다). 등록 전이라 기본값에 링이 없으므로, 등급 파일이 없는 지역은 서버 기본값(지도 라벨·던전 입구 링)으로 새 파일을 만든 뒤 예약을 더한다. 파일이 생기면 그 지역은 이후 기본값 변경을 따르지 않으니, 나중에 입구 좌표가 바뀌면 `--dungeon`으로 다시 실행한다.

## Bone Ossuary — 티어 4

- 입구: `world(-1880, 1.35, 4280)`, 남향(`entranceDir=s`). Aldermark 북서쪽 약 614m, 80×80m 범위 지형은 0.55–1.70m로 입구 높이 − 1m 이상이다. 20층, 최종 보스 `skeleton_knight`.
- `spawnGroup=skeleton`, `depthOffset=4`, `levelCap=27`로 Skeleton Crypt와 동일한 난이도 구성을 공유한다.
- 5·10·15·20층 문에 전용 열쇠 `ossuary_key_5…20`을 사용한다(기존 열쇠 아이콘·모델 재사용).
- 최종 상자: Skeleton Crypt와 독립된 밤당 1회 상자이며, 확정 보상 없이 전용 롤 `breastplate`·`great_sword` 각 50%·`crypt_warbow` 20%, 티어 4 공용 풀·하위 티어 이월, 10,000–30,000c.
- `r-02_+04` 지역에 들어가므로 운영 반영 시 최신 `land_plots` 추출본으로 `node tools/reserve-dungeon-land.mjs --dungeon bone_ossuary --ownership /tmp/owned-plots.json --apply`를 실행한다.

## Sundered Bastion — 티어 5

설계는 [TIER5_FIELD_RAID.md](TIER5_FIELD_RAID.md). 1단계(던전 본체)만 구현했다.

- 입구: `world(-1950, 1.1, 5456)`, 남향(`entranceDir=s`). 25층, 최종 보스 `barkan`(레벨 30·HP 600·guard 36·피해 7d12). 모델은 `barkan.glb`이며 기준 높이 2.5m·스케일 1이다. 이동·추적은 Orc Walk로 3.0m/s이며, 오른손에 룬 블레이드를 장착한다. 평타·사망은 기존 Mixamo 동작을 옮긴 임시 모션이다. 15초마다(첫 시전은 교전 6초 뒤) 평타 대신 룬 검격을 쓴다. 검을 들어 올리는 동안 정면을 고정하고, 2.55초에 검이 옆으로 지나갈 때 전방 90°(±45°)·4m 안의 플레이어에게 명중 굴림 없이 평타 피해 ×5를 준다. 시전(4.2초) 중에는 경직되지 않고, 끝난 뒤 평타 쿨다운(2.8초) 동안은 반격할 틈이 있다. 규칙은 `shared/src/monster_ai/skill.rs`.
- 입구 주변 80×80m 범위의 지형은 모두 입구 높이 − 1m 이상이어야 한다. 서버는 이 범위에서 `입구 높이 − 4m × 층` ±2.5m를 그 층으로 판정하므로, 낮은 지면은 지하로 취급된다. 그래서 경사지가 아닌 평지에 둔다.
- 몬스터는 `data-src/dungeon_spawns.csv`의 `bastion` 그룹이다. 모든 던전의 스폰은 이 파일에서 그룹·몬스터·깊이 범위별 행으로 정의하므로, 같은 몬스터를 던전마다 다른 깊이에 둘 수 있다. 모두 선공형이다.
- 층수 상한은 `MAX_FLOORS`(30)이고, `floors`가 비어 있는 던전의 무작위 층수 범위 `MIN_DRAWN_FLOORS..=MAX_DRAWN_FLOORS`(5–20)는 기존 배치를 지키기 위해 그대로 둔다. 깊이 보정 몬스터 레벨 상한은 25다.
- 5·10·15·20·25층 문에 `bastion_key_5…25`. 아이콘·모델은 기존 열쇠를 재사용한다.
- 최종 상자: 확정 보상 없음, 전용 롤(`chestRolls`) `rune_blade` 20%·`earth_amulet` 10%, 티어 5 확률 보상(`ring_of_protection` 20%)과 하위 티어 장비, 12,500–37,500c.
- 바르칸 처치 칭호: `barkan_slayer`, 단독 처치 `barkan_slayer_solo`.

## Thieves' Den — 티어 4

- 입구: `world(-862, 1.2, 3822)`, 서쪽 도로를 향한다(`entranceDir=w`). Skeleton Crypt에서 북동쪽으로 약 470m. 20층, 최종 보스 `thief_king`(레벨 25·HP 350·guard 32).
- 보스 모델은 2.1m `monsters/thief_king.glb`다. 동작 6종과 오른손 단검 파지를 GLB에 구웠고 2초마다 단검으로 찌른다(`dagger_stab`)([애셋 기록](assets/monsters.md)).
- 몬스터는 `den` 그룹이다. 기존 모델에 Skeleton Crypt 같은 층 몬스터의 레벨·guard·명중·피해를 입힌 변형이다. 무기와 드롭은 원래 몬스터를 따른다.
  - 1–5층: Kobold Cutpurse(`kobold_cutpurse`). 잊힌 망자 수치(레벨 8·HP 40·guard 14·2d6).
  - 6–10층: Hobgoblin Thug·Gnoll Stalker. Skeleton 수치(레벨 16·guard 20·명중 +20·3d6). Stalker는 출혈 공격을 유지한다.
  - 11–15층: Thug·Stalker와 Bugbear Enforcer를 3:2. Enforcer는 Skeleton Warrior 수치(레벨 20·guard 24·3d6).
  - 16–20층: Enforcer.
- 5·10·15·20층 문에 `den_key_5…20`. 아이콘·모델은 기존 열쇠를 재사용한다.
- 최종 상자: `breastplate`·`cutthroat_dirk` 확정, `plate_helmet`·`plate_gauntlets` 각 30%, 하위 티어 장비 각 10%, 10,000–30,000c. `great_sword`는 Skeleton Crypt·Bone Ossuary 전용 롤이라 여기서는 나오지 않는다.
- 처치 칭호: `thief_king_slayer`, 단독 처치 `thief_king_slayer_solo`.

## Shadow Guild — 티어 5

- 입구: `world(-2384, 1.05, 5962)`, 남향(`entranceDir=s`). Sundered Bastion에서 도로를 따라 남서쪽으로 약 670m. 25층, 최종 보스 `shadow_master`(레벨 30·HP 600·guard 36). 보스 모델은 [애셋 기록](assets/monsters.md)을 참고한다.
- 몬스터는 `guild` 그룹이다. Sundered Bastion 같은 층 몬스터의 수치를 입힌 변형이고, 층별 비율도 같다.
  - Stone Golem 자리: Orc Bruiser(레벨 10·guard 17·2d10).
  - Lizardfolk 자리: Lizardfolk Assassin(같은 수치).
  - Cyclop 자리: Ogre Smuggler(레벨 15·guard 20·3d8).
  - Skeleton 자리: Thug·Stalker. Skeleton Warrior 자리: Enforcer.
- 5·10·15·20·25층 문에 `guild_key_5…25`.
- 최종 상자: 확정 보상 없음, 전용 롤 `shadowfang`·`shadow_bow` 각 20%, 티어 5 확률 보상(`ring_of_protection` 20%), 하위 티어 장비 각 10%(`cutthroat_dirk`·`great_sword`·`crypt_warbow` 포함), 12,500–37,500c. `rune_blade`와 `earth_amulet`은 Sundered Bastion 전용 롤이라 나오지 않는다([DUNGEON_REWARD.md](DUNGEON_REWARD.md)).
- 처치 칭호: `shadow_master_slayer`, 단독 처치 `shadow_master_slayer_solo`.

두 입구 모두 80×80m 범위 전체가 입구 높이 − 1m 이상이다(Thieves' Den 0.3–1.75m, Shadow Guild 0.7–1.5m). 2026-11-01 운영 `land_plots` 기준으로 150m 안에 소유지가 없었고, 운영에는 두 지역(`r-01_+03`, `r-03_+05`)의 토지 등급 파일이 없어 등록하면 기본 링이 적용된다. 배포 때 최신 추출로 `--dungeon thieves_den`과 `--dungeon shadow_guild`를 다시 돌린다.

## Blackvein Mine — 티어 5

[제안 이슈 #204](https://github.com/Julian-adv/OpenMMO/issues/204)의 최소판이다. 맵은 기존 생성기를 쓰고, 몬스터는 기존 모델에 제안서의 이름을 붙인 대역이다.

- 입구: `world(-1884, 1.2, 6360)`, 서쪽 도로를 향한다(`entranceDir=w`). Shadow Guild에서 북동쪽으로 약 640m, 동쪽 산맥이 시작되는 기슭이다. 25층, 최종 보스 `mine_foreman`(Rampaging Foreman, 레벨 30·HP 600·guard 36).
- 80×80m 범위는 0.55–1.95m다. 2026-11-03 운영 `land_plots` 기준 가장 가까운 소유지는 446m 밖이고, 이 범위의 운영 지형 타일은 개발과 같다. 배포 때 최신 추출로 `--dungeon blackvein_mine`을 돌린다.
- 몬스터는 `mine` 그룹이고 5층마다 한 종이다. 수치는 Sundered Bastion 같은 층 몬스터를 따른다.
  - 1–5층: Lingering Miner(광부 잔존자, `mine_remnant`). 전용 모델과 곡괭이, Stone Golem 수치.
  - 6–10층: Crystallized Miner(결정화 광부, `mine_crystal`). Orc 모델, Cyclop 수치.
  - 11–15층: Twisted Miner(뒤틀린 광부, `mine_twisted`). Troll 모델, Skeleton 수치. 출혈 공격을 유지한다.
  - 16–20층: Veinfused(광맥 융합체, `mine_veinfused`). Stone Golem 모델, Skeleton Warrior 수치.
  - 21–24층: Deep Predator(심층 포식자, `mine_predator`). SCP-939 모델, Skeleton Warrior 수치.
  - 25층: 보스만 나온다. 서버는 마지막 층에 한해 빈 스폰 표를 허용한다.
  - 보스: Cyclop 모델, Shadow Master 수치.
- 5·10·15·20·25층 문에 `mine_key_5…25`. 아이콘·모델은 기존 열쇠를 재사용한다.
- 최종 상자: 확정 보상 없음, 전용 롤 `foreman_pickaxe` 20%, 티어 5 확률 보상(`ring_of_protection` 20%)과 하위 티어 장비, 12,500–37,500c.
- 채굴: 곡괭이가 가방이나 손에 있으면 광석 더미·수정 무리를 캔다. 캘 때마다 `miner_pickaxe`는 20%, `foreman_pickaxe`는 40% 확률로 광석이 나온다(`server/src/game_state/mining.rs`).
- 처치 칭호: `foreman_slayer`, 단독 처치 `foreman_slayer_solo`.
- 맵은 `layoutStyle=mine` 생성기다(`shared/src/dungeon/gen/mine.rs`). 비어 있으면 기존 방 생성기를 쓴다.
  - 일반 층: 도착 방에서 작은 방 2–3개를 거쳐 계단 방까지 이어지는 긴 2칸 통로. 이어지는 방의 중심은 맨해튼 거리 18칸 이상 떨어진다.
  - 5·10·15·20층: 도착 방에서 갈림목 방으로, 갈림목에서 넓은 작업장 셋으로 통로가 갈린다. 내려가는 계단은 그중 한 곳에만 있고, 몬스터가 3마리 더 나온다.
  - 25층: 일반 층처럼 이어지다 넓은 최심부 작업장에서 끝나며, 보스와 상자가 있다.
  - 통로는 이어 주는 두 방 말고 다른 방을 지나거나 스치지 않고, 다른 통로와는 둘이 함께 닿는 방 2칸 안에서만 만난다. 그래서 방 사이에 갈림길이 생기지 않는다.
  - 지상 입구만 계단이고, 지하 층 사이는 모두 승강기다.
- 제안서에서 남은 것: 전용 몬스터·보스 모델.

### 승강기

- 4×4칸이고 마주 보는 두 면이 열린다(`along_z`면 남북, 아니면 동서). 나머지 두 면은 울타리다. 위치는 `StairShaft { lift: true }`이며 두 층이 같은 칸을 쓴다(`shared/src/dungeon/lift.rs`).
- 레버는 두 층에 하나씩, 남쪽(동서로 열리면 서쪽) 끝 모서리 옆 칸에 있다. 2.5m 안에서 당기면 1.5초 뒤 출발해 3초 동안 한 층을 움직인다. 승강기가 다른 층에 있으면 불러온다. 움직이는 동안 당기면 거절한다.
- 상태는 서버가 가진다(`LiftState`, `server/src/game_state/lift.rs`). `Upper → BoardingUpper → DescendingUpper → DescendingLower → Lower` 순서이고 올라갈 때는 반대다. 바뀔 때마다 `DungeonLift`를 두 층의 주변 플레이어에게 보낸다. 기본값은 위층이며 재시작하거나 미로가 바뀌면 위층으로 돌아간다.
- 탑승자의 층은 이동 중간에 바뀐다. 도착할 때 바꾸면 아래로 내려간 캐릭터가 위층 바닥에 가려진다. 서버의 Y는 층 바닥 높이 그대로이고, 움직이는 높이는 클라이언트가 `floorHeightAt`에서 더한다.
- 승강기가 없는 층의 4×4칸은 전부 막힌다. 움직이는 동안에는 테두리만 막혀 안에서 걸을 수 있다.
- 승강기가 출발하면 그 위의 몬스터를 가까운 출입구 밖으로 옮긴다. 진입 중이거나 남은 경로가 승강기를 지나는 몬스터는 다음 AI 틱에 서버가 마지막으로 확정한 위치에서 경로를 다시 계산한다.
- 길찾기는 승강기를 건너지 않는다. 에이전트 클라이언트는 다른 층으로 갈 때 승강기까지 걸어가 레버를 당기고 탄다(`ride_lift`, `agent-client/src/driver/walk.rs`).
- 승강기가 없는 칸에 저장된 캐릭터가 재접속하면 승강기 앞 칸에서 시작한다.


## Garden of Stone — 티어 6

설계와 진행 상황은 [STONE_GARDEN.md](STONE_GARDEN.md)에 있다.

- 입구: `world(-1836, 1.05, 6844)`, 서향. 30층, 최종 보스 `medusa`(레벨 45·HP 25,000·guard 40). 기술은 응시(`stone_gaze`)와 꼬리 휘두르기(`tail_sweep`)다.
- `dungeons.csv`의 `depthOffset=20`, `levelCap=45`, `placeBonus=34:4`로 일반 몬스터가 1층 L28에서 29층 L42까지 오르고, 명중 보너스는 34에서 4층마다 1씩 오른다. 세 칸을 비운 던전은 기존 규칙을 따른다.
- 몬스터는 `garden` 그룹이다.
  - 1–5층: Temple Guardian(`garden_guardian`, Stone Golem 모델)과 Buried Digger(`garden_digger`, Skeleton Warrior 모델).
  - 6–10층: Waking Statue(`garden_statue`).
  - 11–15층: Stonescale Serpent(`garden_serpent`), 독.
  - 16–20층: Half-Turned Excavator(`garden_excavator`).
  - 21–29층: Serpent Handmaiden(`garden_handmaiden`, 돌의 손길)과 Stonebreaker(`garden_breaker`, 내려찍기).
  - 30층: 메두사만 나온다. `layoutStyle=hall`이라 끝 방이 23×23 기둥 방이다(2×2 암반 기둥 12개).
- 5층마다 문에 `garden_key_5…30`. 30층 열쇠가 금색이다.
- 최종 상자: 티어 5 확률 보상에 전용 롤 `ring_of_teleport_control` 5%.

## Hall of Echoes — 레벨업 전용

가라스 왕의 전사들이 기억의 환영과 겨루던 수련장이다. 환영은 쓰러지면 사라지고 아무것도 남기지 않는다. 경험치를 많이 주는 대신 아이템과 골드가 나오지 않는다.

- 입구: `world(-872, 0.85, 3520)`, 남향(`entranceDir=s`). 앨더마크에서 북북동쪽으로 약 1.36km, 남동쪽 도로에서 약 36m다. 3층이며 입장 레벨 제한과 보스가 없다.
- 80×80m 범위는 0.4–1.35m, 앞마당은 0.6–1.05m다. 운영 읽기 API 기준으로 150m 안에 배치된 물건이 없고 가장 가까운 소유지는 359m 밖이다. `r-01_+03` 지역이므로 배포 때 최신 추출로 `--dungeon echo_hall`을 돌린다.
- `layoutStyle=crystal`(`shared/src/dungeon/gen/crystal.rs`): 자줏빛 수정동굴이다. 층마다 한 변 18–22칸인 방 6개가 한 줄로 이어지고 문과 갈림길이 없다. 벽가의 수정 무리(`cave_crystal`, 2×2칸)는 길을 막지만 캐거나 부술 수 없다.
- 1층 입구만 계단이고, 층 사이는 아래의 이동 수정으로 오간다. 방 사이 통로에 문이 없다.
- 도착 방을 뺀 다섯 방에 10마리씩, 층마다 50마리다. 먼저 공격하지 않고 맞으면 반격한다. 모델은 기존 것을 쓴다.
  - 1층: Orc Echo(`echo_orc`, 레벨 26·guard 26), 처치 XP 1,772.
  - 2층: Ogre Echo(`echo_ogre`, 레벨 33·guard 34), 처치 XP 2,845.
  - 3층: Golem Echo(`echo_golem`, 레벨 40·guard 42), 처치 XP 4,162.
- `respawnSecs=15`: 죽은 자리는 15초 뒤 다시 찬다. 사람 수에 따라 바뀌는 다른 던전의 재생성 시간 대신 쓴다. 이 값이 있는 던전만 5초마다 채우므로 실제로는 15–20초다. 나머지는 30초마다 그대로다. 시체도 15초에 사라진다.
- `placeBonus=36:2`로 명중 보너스는 1층 36, 2·3층 37이다.
- `xpPercent=250`은 이 던전에서 잡은 몬스터의 처치 XP를 2.5배로 한다. 피해 비율·파티·식사 보너스를 나누기 전에 곱한다. 빈칸은 100이다.
- `noLoot=true`는 아래를 모두 막는다.
  - 처치: 무기, 몬스터 드롭, 월드 드롭, 던전 열쇠. 몬스터 종류가 아니라 죽은 장소로 판정한다.
  - 층 구성: 최종 상자, 보스, 통·나무상자·소품 상자, 광석 더미, 캘 수 있는 수정 무리를 생성 결과에서 뺀다. 다른 던전의 미로는 달라지지 않는다.
- 플레이어가 직접 내려놓은 물건은 다른 던전과 같다.
- 처치 수를 캐릭터마다 세고 10,000마리에 칭호를 준다([TITLES.md](TITLES.md#던전-처치-수-칭호)).

시간당 XP는 레벨 40 혼자 사냥 기준 약 535k로 계산된다(기존 최고 Garden of Stone 179k). 실제 사냥으로 잰 값이 아니다. 같은 계산으로 시간당 약 128마리, 칭호까지 약 78시간이다. 한 층이 내주는 수는 시간당 약 1만 마리라 사람이 몰려도 몬스터가 모자라기 어렵다.

### 이동 수정

- `StairShaft { crystal: true }`이며 2×2칸을 막는다. 두 층이 같은 칸을 쓴다(`shared/src/dungeon/crystal.rs`).
- 수정을 누르면 `UseDungeonCrystal { entrance_id, depth }`를 보낸다. `depth`는 두 층 중 위층이다. 서버는 살아 있는지, 두 층 중 하나에 있는지, 수정 중심에서 2.5m 안인지 확인하고 반대편 수정 앞 칸으로 옮긴다(`server/src/game_state/crystal.rs`). 도착은 `PlayerTeleported`로 알린다. 한 사람이 2초에 한 번만 쓸 수 있다.
- 길찾기는 수정을 건너지 않는다. 에이전트 클라이언트는 수정까지 걸어가 누른다(`use_crystal`, `agent-client/src/driver/walk.rs`).

## 리셋과 재접속

- 게임 내 일몰마다 접속 중인 던전 참가자는 경고 후 해당 던전의 지상 입구로 이동한다.
- 오프라인 캐릭터도 같은 규칙을 따른다. 위치와 함께 저장한 `dungeon_epoch`보다 현재
  `night_epoch`가 크면, 재접속 시 원래 던전 입구에서 시작한다. 같은 주기 안의 재접속은
  저장 위치를 유지하며, 서버 재시작만으로 퇴장시키지는 않는다.
- 리셋 경고 중 저장에는 퇴장이 완료된 이전 주기를 사용한다. 경고를 듣고 로그아웃해도
  퇴장을 피할 수 없다. 로그인과 퇴장 처리는 세션 잠금으로 순서를 보장한다.
- 주기 기록이 없는 기존 지하 캐릭터는 첫 재접속 시 입구로 이동한다. 체력·소지품과
  파티 소환 규칙은 변경하지 않는다.

## 밤마다 바뀌는 미로

`dungeons.csv`의 `nightlyLayout=true`인 던전은 일몰 리셋 때 미로를 새로 그린다. 지금은 모든 던전에 켰다.

- 레이아웃은 `(입구 id, 변형 번호)`로 정해진다(`generate_dungeon_variant`). 변형 0은 기존 고정 미로이고, 켜지 않은 던전은 항상 0이다.
- 지상 입구 통로와 층수는 입구 id에서만 나오므로 변형이 달라져도 그대로다. 달라지는 것은 각 층의 방·통로·소품·스폰 위치·상자 위치다.
- 변형 번호는 서버가 `night_epoch`에서 뽑는다(`server/src/game_state/dungeon_layout.rs`). 후보를 최대 16개까지 차례로 생성해 층수가 고정 미로와 같고 지상에서 상자까지 걸어갈 수 있는 첫 번째를 쓴다. 전부 실패하면 그 밤은 고정 미로를 쓰고 WARN을 남긴다. 같은 밤에는 재시작해도 같은 미로다.
- 서버는 접속 시 전체 목록을, 교체 시 전원에게 `DungeonLayoutVariants`를 보낸다(프로토콜 150). 웹 클라이언트와 에이전트 클라이언트는 받은 번호로 레이아웃과 통행 격자를 다시 만든다.
- 미로와 통행 격자는 리셋 경고 동안 미리 만든다. 그다음 런타임 잠금 한 번 안에서 모든 층의 사람과 살아 있는 몬스터를 꺼내고 미로를 바꾼다. 잠금을 놓은 뒤 꺼낸 사람을 입구로 올리고 몬스터를 지운다. 그 사이 누가 들어오면 새 미로로 들어간다. 층 런타임·부서진 소품·열린 상자·내부 문 상태·관심 구독·통행 격자를 새 미로 기준으로 바꾸고, 지하에 남은 바닥 아이템은 지운다. 지상 입구 문 상태는 유지한다.
- 생성과 검증은 `spawn_blocking`에서 돈다. release 빌드 기준 5층 약 2ms, 25층 약 12ms다.
- `dungeons.csv`는 레이아웃 지문 입력이다. `nightlyLayout`을 켜거나 끌 때마다 배포된 에이전트 클라이언트는 업데이트 전까지 접속이 거절된다. 밤마다 바뀌는 변형 자체는 지문과 무관하다.
- 같은 밤 안에서 미로가 달라지는 재시작이 있다: `nightlyLayout`을 켜는 배포, 미로 생성기를 고친 배포. 그때 지하에 있던 캐릭터가 재접속했는데 저장 칸이 암반이거나 소품·상자로 사방이 막혀 있으면 입구로 올려 보낸다(`rehydrate_dungeon_player`).

## 모델

- **층은 서버가 들고 있는 상태다.** 클라이언트는 `PlayerFloorChanged`로 요청할 뿐이고,
  바뀌는 경로는 계단 게이트를 통과한 전이와 [승강기](#승강기)뿐이다.
- **Y는 `(층, XZ)`에서 계산하는 파생값이다.** 층 하나의 지면은
  `entrance.y - depth × DUNGEON_FLOOR_HEIGHT`로 평평하고, 계단 shaft 안에서만 램프로
  기울어진다. 클라이언트가 보낸 Y는 던전에서 항상 서버 계산값으로 덮어쓴다
  (`resolve_dungeon_floor` → `verdict.y`).
- **거절은 지오메트리 게이트만 한다.** Y가 어긋난다고 이동이나 층 전이를 거절하지 않는다.

Y를 거절 근거로 쓰지 않는 이유는 그것이 층을 가려주지 못하기 때문이다. 계단 shaft의 램프는
**위아래 두 층이 공유하는 지오메트리**다. 8층의 `down_shaft`와 9층의 `up_shaft`는 같은
사각형이고, 그 안에서 `floor_height_at`은 어느 depth로 물어도 같은 램프 높이를 돌려준다.
층이 갈라지는 것은 shaft 밖뿐이다.

서버 이동이 벽을 따라 미끄러지면 실제 도착 XZ와 충돌 판정에 사용한 층으로 `ground_y_for_floor`를 다시 구한다. 막힌 대각선 이동의 보간 Y를 적용해 계단 아래로 내려앉는 것을 방지한다. 미끄러짐 중 거의 전진하지 못하는 경로는 [이동 재동기화](MOVEMENT_SYNC.md)로 비우고 다시 계획한다.

이동 중 새 경로를 받았을 때 서버가 아직 계단 중간이면, 새 첫 경유점까지 필요한 연결 경로를 서버 A*로 다시 구한다. 계단참 경유점이 빠져 옆벽으로 직진하는 것을 방지한다. 연결 중 클라이언트의 층 알림이 도착해도 서버 높이를 먼저 다른 층으로 옮기지 않는다.

```
x=-1594.7  d8=-34.08  d9=-34.08   ← shaft 안: 두 층이 같은 램프
x=-1589.7  d8=-30.95  d9=-30.95
x=-1588.7  d8=-30.95  d9=-34.95   ← shaft 밖: 여기서 갈라진다
```

## 계단 게이트

층 전이 요청은 네 조건을 모두 만족해야 한다(`resolve_dungeon_floor`).

1. 얕은 쪽이 지하 또는 지상이다.
2. 두 층이 **정확히 인접**하다. 건너뛰기가 없다.
3. 전이를 실은 이동 구간이 `FLOOR_CHANGE_LEG_MAX`(shaft 길이의 두 배) 이내다.
4. 그 구간이 연결 shaft의 footprint(여유 `SHAFT_CHANGE_MARGIN` 1셀)를 **실제로 지난다**.

하나라도 어긋나면 `floor change A -> B off the stairs` 경고와 함께 거절하고, 클라이언트에는
`PositionCorrected`로 권위 층을 돌려준다. 클라이언트는 이 메시지의 `floor_level`을
`dungeonManager.syncFromFloorLevel`로 반영한다 — 반영하지 않으면 거절당한 층을 계속
렌더링하며 매 프레임 재요청한다.

## 왜 이렇게 바꿨나

원래는 층 전이에 Y 일치까지 요구했다(`FLOOR_Y_TOLERANCE` 2.5m). 두 사고가 그 검사에서
나왔다.

- **2026-08-19**: 계단을 내려가는 순간 저장 Y가 아직 떠나는 층을 가리켜 전이가 거절되고,
  플레이어가 이전 층에 붙잡혀 새 층의 브로드캐스트를 받지 못했다. 보스방 문이 열리지 않던
  증상의 원인이다.
- **2026-08-23**: 위 수정("떠나는 층의 지면과 맞으면 수용") 이후에도 한 플레이어에게서
  23시간에 49건이 남았다. shaft 안에서는 떠나는 층과 도착 층의 계산값이 **같은 값**이라
  그 구제가 성립하지 않았다. 램프 한 구간의 높이차가 4.0m인데 허용치가 2.5m라, 램프를
  오르는 중에는 어느 층과도 맞지 않는 구간이 생긴다.

두 번째 사고에서 확인한 사실이 하나 더 있다. 검사에 쓰이던 "reported" Y는 클라이언트가
보낸 값이 아니라 **서버 자신의 저장 Y**였다(`update_player_floor`이 저장 위치를 `from`과
`to` 양쪽에 넘긴다). 그 값은 이동 시뮬레이션이 웨이포인트 사이를 선형 보간해 써넣고 이전
판정이 스냅해 덮어쓴 결과라, 램프의 평지–경사–평지 프로파일과 어긋난다. 즉 서버가 자기
시뮬레이션 오차를 근거로 정상 전이를 거절하고 있었다.

변조 방어는 이 검사 없이도 남는다. 계단 게이트가 "인접 층, 짧은 구간, shaft 위"로 묶고,
Y는 어차피 서버 계산값으로 덮어쓰므로 원하는 높이를 주장해 얻을 것이 없다.

## 남은 관측

평지(shaft 밖)에서 저장 Y가 층 지면에서 한 층 높이 이상 벗어나면 `Y drift` 경고를 남긴다.
거절하지는 않는다. 서버 위치가 자기가 들고 있는 층에서 떠내려간 신호이므로, 위 두 사고를
잡아낸 관측점을 유지하는 용도다.
