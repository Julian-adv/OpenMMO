# 여관의 수프 (잃은 경험치 되찾기)

이슈 214. [사망 페널티](COMBAT.md)는 해당 레벨 구간의 15%다. [회복 시간과 메이드 일당 산정 근거](MAID_BALANCE.md)에서 사냥과 휴식의 손익분기점, 레벨별 시간, 영지 수프 효과를 비교한다.

- 깨어난 뒤 10분 안에, 싸우기 전에 메이드가 내온 수프를 먹으면 버프가 붙는다.
- 여관 수프로 실제 손실의 60%까지 회복한다. 사망 직전 레벨이 낮을수록 빠르다. 침대에 누우면 회복 속도가 20% 빨라진다.
- 전투가 시작되면(공격하든 맞든) 버프가 끝나고, 그때까지 돌려받은 것만 남는다. 나머지는 사라진다.

## 회복 시간

수프를 먹은 순간부터 잰다. 레벨이 떨어져도 사망 직전 레벨을 쓴다. 싸우지 않으면 마을을 돌아다녀도 회복한다.

- 10레벨 이하는 여관 수프로 침대 밖에서 5분 24초, 침대에서 4분 30초에 60%를 회복한다.
- 42레벨 이상은 각각 60분, 50분이 걸린다.
- 영지 수프는 같은 자세에서 여관 수프의 1.5배 속도로 65%까지 회복한다.

[레벨별 시간표와 계산식](MAID_BALANCE.md#2-레벨별-회복-시간은-어떻게-정했나)에 두 수프의 시간과 사냥 기록을 사용한 검증 방법을 정리했다.

## 쌓아 두기

- 사망 시 실제로 깎인 양(`old_xp − new_xp`, 30% 복구선과 NPC 최저 레벨 보정 뒤의 값)을 `banked_xp`에 둔다. 공식 NPC는 등록하지 않아 쌓이지 않는다.
- 한 번의 죽음에 한 번의 버프다. 수프를 먹기 전에 또 죽으면 앞의 몫은 사라지고 마지막 죽음의 몫만 남는다(누적하지 않음, 2026-12-02 결정).
- 죽음은 전투이므로 진행 중이던 버프도 끝난다.

## 수프를 먹을 기한

2026-12-03 결정([MAID_HIRE.md](MAID_HIRE.md) "수프를 먹을 기한"). 기한이 없으면 사냥을 계속하다 편한 때에 수프를 먹을 수 있어 긴장이 없고, 크게 다쳐 깨어나 곧바로 간호를 받는다는 이야기와도 맞지 않는다.

- 깨어난 순간(부활 또는 부활 부적, `start_soup_clock`)부터 10분(`SOUP_EAT_WINDOW_MS`) 안에 수프를 먹어야 버프가 시작된다. 기한은 실제 시각(`eat_by_ms`)으로 재고 접속을 끊어도 흐른다. 죽은 채로는 흐르지 않는다.
- 깨어난 뒤 수프 전에 `last_combat_at`이 찍히면(치든 맞든) 몫이 사라진다.
- 기한이 지나거나 먼저 싸운 몫은 1초 틱(`tick_xp_recovery`)에서 지운다. 그 뒤에 먹는 수프는 포만도만 채운다.

## 수프

- `inn_soup`(든든한 수프, food). 상점에서 팔지 않고 메이드의 서빙으로만 나온다.
- 효과는 items.csv `effects`의 `souprecovery` 토큰(`ItemEffect::SoupRecovery`)이다. 메이드가 의자나 침대에 내온 접시(`EatMeal`)로 먹을 때만 확인하므로, 가방에서 먹는 길은 없다. 먹으면 `banked_xp`가 새 버프의 기준량이 된다. 쌓인 것이 없으면 포만도만 오른다.
- 테이블 식사(`ServeMeal`/`EatMeal`, [HUNGER.md](HUNGER.md) "여관 식사")를 침대로 넓혔다. `Meal.seat_object_id`가 의자나 침대 id다. 침대에 놓는 자리는 1.8m 안의 협탁(`nightstand`) 위, 협탁이 없으면 침대 위 엉덩이 옆(발끝 원점 기준 로컬 (0.32, −1.1), 높이 0.58)이다.

[영지 메이드](MAID_HIRE.md)가 구호 침상에 내온 `maid_soup`의 효과는 `souprecovery:65`다. 서버는 저장한 `SoupBuff.cap` 값 65로 영지 수프를 구분한다. 상한을 바꿀 때는 속도 판정과 기존 저장값도 함께 확인한다.

## 메이드

- 쌓인 경험치가 있는 사람이 병실 침대(`respawn.bedIds`, `in_sickbed`)에 들면, 부활이든 나중에 스스로 누운 것이든, 서버가 근처 메이드에게 층과 관계없이 `SickBedGuest { player_id, name, bed_id }`를 보낸다(`call_sickbed_maids`, 공간 격자로 찾음).
- 침대에 수프가 없으면 1분마다 다시 부른다(`tick_sickbed_calls`). 메이드가 자고 있거나 다른 심부름 중이거나 agent-client가 재시작해 알림을 놓쳐도 결국 수프가 온다.
- 메이드 드라이버(agent-client)는 알림을 받으면 여관 1층 주방 조리대에 들렀다가 `sickroom.json`의 그 침대 곁으로 가서 수프를 놓는다. 이 서빙은 드라이버가 하고 LLM은 말만 한다. 수프 심부름 중에는 새 알림으로 끊기지 않는다.
- 식탁 손님이 수프를 청하면 메이드 LLM이 `serve`로 내온다. 이 경로는 LLM 판단에 달려 있다.
- 메이드 두 명의 낮잠 시간(코콜리 13~16시, 미리엘 1~4시)은 겹치지 않는다.

## 버프

- 매초 침대 밖과 침대에서 여관 수프는 각각 50과 60, 영지 수프는 75와 90을 진행량에 더한다. 진행량이 `xp::inn_soup_bed_secs`에 도달할 때마다 손실의 1%p씩 회복하고 나머지를 다음 지급에 쓴다.
- 지급량은 `xp::soup_recovered_by`로 계산한 누적 회복량의 차이다. 각 누적값에서 소수점을 버린다. 처치 경험치와 같은 경로를 거쳐 레벨업 시 HP도 다시 굴린다.
- 접속을 끊으면 회복이 멈춘다. 재접속하면 마지막으로 지급한 퍼센트부터 다시 시작한다. 전투로 끝난 회복은 재개할 수 없다.

## 저장

- 메모리는 `GameState.xp_recovery`(잠금 순서 `player_characters` 바로 뒤). 적립·버프 지급 모두 `player_characters`와 함께 잡아 XP와 어긋나지 않는다.
- `characters`의 `recover_banked_xp`, `recover_eat_by_ms`, `recover_death_level`, `recover_buff_base_xp`, `recover_buff_cap`, `recover_buff_minutes`에 저장한다. `recover_buff_minutes`는 지급한 퍼센트다. 사망 레벨이 없는 기존 데이터는 레벨 0으로 기록하고 42레벨 이상의 시간을 적용한다.

## 알림과 기록

- `XpGained.source`가 `Kill { monster_id }`·`DeathPenalty`·`InnRecovery` 중 하나다. `xp_amount`는 u64.
- `XpRecoveryUpdate { soup_xp, soup_secs_left, buff_xp_left, buff_secs_left, ended }`를 본인에게만 보낸다. `soup_xp`는 먹기 전 여관 수프 기준 예상 회복량(60%), `soup_secs_left`는 수프를 먹을 남은 시간(죽은 동안 0). `buff_secs_left`는 현재 자세 기준 남은 초다. 접속, 사망, 부활, 수프 섭취, 침대 출입, 경험치 지급, 회복 종료 시 보낸다. `ended`는 `BuffCombat`(버프 중 전투)·`CombatBeforeSoup`·`SoupLapsed`.
- 서버 로그: `inn recovery: soup buff on N lost XP`, `inn recovery: combat ended the soup buff at m% of C%, N XP not returned`, `inn recovery: soup buff complete`, `inn recovery: soup window lapsed, N XP lost`, `inn recovery: combat before soup, N XP lost`. 개별 지급은 처치 XP처럼 따로 로그를 남기지 않는다. 경험치 이상치 점검 때 이 줄로 회복분을 뺀다.
- 프로토콜 v191. 메이드에게 가던 층 너머 `PlayerRespawned` 알림은 `SickBedGuest`로 바뀌었다.

## UI와 안내

- 상태 줄 배지(`BuffIndicator`의 버프 배지와 같은 모양): 수프 전 "🍲 회복 수프 9분", 버프 중 "🍲 회복 기간 37분". 남은 시간은 1초마다 줄고 0초에 멈춘다. 툴팁에 규칙을 적는다.
- 부활 창은 수프를 먹을 기한과 되찾을 수 있는 경험치, 이동 중 회복과 전투 시 중단을 안내한다.
- 채팅(전투 탭): "여관에서 경험치 N을 되찾았습니다.", 버프가 전투로 끊기면 "전투가 시작되어 수프의 기운이 사라졌습니다.", 먹기 전에 싸우거나 기한이 지나면 그 까닭과 함께 "되찾을 수 없게 되었습니다."
- agent-client 플레이어 이벤트 `[InnRecovery]`, `[XP] +N won back at the inn`. system_prompt.txt와 openmmo-mcp instructions.md에 한 줄씩. 메이드 지시문(`cocoly`·`miriel` `instance.txt`)에 수프와 그 효과.

## 에셋

- `inn_soup.glb`·아이콘, `nightstand.glb`(가구). 기록은 [assets/items.md](assets/items.md)·[assets/props.md](assets/props.md).
- 협탁 배치는 에디터에서 한다. 놓기 전까지 병실 수프는 침대 위에 놓인다.
