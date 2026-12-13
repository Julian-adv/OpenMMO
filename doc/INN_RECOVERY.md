# 여관의 수프 (잃은 경험치 되찾기)

이슈 214. 사망 페널티(현재 레벨 구간 15%, [COMBAT.md](COMBAT.md) "죽음 페널티")는 그대로 두고, 여관 메이드의 수프로 잃은 경험치의 일부를 돌려준다.

- 깨어난 뒤 10분 안에, 싸우기 전에 메이드가 내온 수프를 먹으면 버프가 붙는다.
- 버프가 있는 동안 1분마다 잃은 경험치의 1%를 돌려준다. 60분이면 60%로 끝난다. 침대에 누워 있으면 1.2배 빨라 50분에 끝난다.
- 전투가 시작되면(공격하든 맞든) 버프가 끝나고, 그때까지 돌려받은 것만 남는다. 나머지는 사라진다.

죽음은 여전히 아프다. 최소 40%는 영영 잃고, 나머지도 죽은 뒤 한 시간을 조심해야 돌아온다. 50레벨 이후 곡선은 일부러 크게 둔 것이라 페널티 상한은 두지 않는다(2026-12-02 결정). 여관에 10분 머무르게 하던 앞 안은 같은 날 폐기했다.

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
- 효과는 items.csv `effects`의 `souprecovery` 토큰(`ItemEffect::SoupRecovery`)이다. 공식 NPC가 의자나 침대에 내온 접시(`EatMeal`)로 먹을 때만 확인하므로, 가방에서 먹는 길은 없다. 먹으면 `banked_xp`가 새 버프의 기준량이 된다. 쌓인 것이 없으면 포만도만 오른다.
- 테이블 식사(`ServeMeal`/`EatMeal`, [HUNGER.md](HUNGER.md) "여관 식사")를 침대로 넓혔다. `Meal.seat_object_id`가 의자나 침대 id다. 침대에 놓는 자리는 1.8m 안의 협탁(`nightstand`) 위, 협탁이 없으면 침대 위 엉덩이 옆(발끝 원점 기준 로컬 (0.32, −1.1), 높이 0.58)이다.

영지 구호 침상에서 영지 메이드가 내온 `maid_soup`는 같은 규칙에 상한만 65%다(`souprecovery:65`, `SoupBuff.cap`, [MAID_HIRE.md](MAID_HIRE.md)).

## 메이드

- 쌓인 경험치가 있는 사람이 병실 침대(`respawn.bedIds`, `in_sickbed`)에 들면, 부활이든 나중에 스스로 누운 것이든, 서버가 근처 메이드에게 층과 관계없이 `SickBedGuest { player_id, name, bed_id }`를 보낸다(`call_sickbed_maids`, 공간 격자로 찾음).
- 침대에 수프가 없으면 1분마다 다시 부른다(`tick_sickbed_calls`). 메이드가 자고 있거나 다른 심부름 중이거나 agent-client가 재시작해 알림을 놓쳐도 결국 수프가 온다.
- 메이드 드라이버(agent-client)는 알림을 받으면 여관 1층 주방 조리대에 들렀다가 `sickroom.json`의 그 침대 곁으로 가서 수프를 놓는다. 이 서빙은 드라이버가 하고 LLM은 말만 한다. 수프 심부름 중에는 새 알림으로 끊기지 않는다.
- 식탁 손님이 수프를 청하면 메이드 LLM이 `serve`로 내온다. 이 경로는 LLM 판단에 달려 있다.
- 메이드 두 명의 낮잠 시간(코콜리 13~16시, 미리엘 1~4시)은 겹치지 않는다.

## 버프

- `SoupBuff { base_xp, minutes, tenths, since_ms }`. 1초 틱(`tick_xp_recovery`)마다 시간을 쌓고(`player_characters`는 1분이 차는 틱에만 잡는다), 1분이 찰 때마다 `xp::soup_recovered_by(base, m) − soup_recovered_by(base, m−1)`(= 기준량의 1%, 내림 누적)을 처치 경험치와 같은 경로로 넣는다. 레벨이 다시 오르면 레벨업 HP 굴림도 똑같이 일어난다.
- 장소는 상관없다. 침대(`is_bed`, 여관·영지·구호 침상 모두)에 누워 있는 동안은 시간이 1.2배로 흐른다(`SOUP_BED_RATE_PERCENT`). 진행은 0.1초 단위로 쌓는다. 버프가 시작된 뒤(`since_ms`) `last_combat_at`이 찍히면 끝난다. `last_combat_at`은 내가 공격할 때와 몬스터에게 공격받을 때 찍힌다.
- 접속을 끊으면 멈추고 다시 접속하면 이어진다. 분 단위 진행만 저장하므로 끊긴 그 1분은 처음부터 다시 센다. 접속 직후 `since_ms`를 새로 잡아 접속 전 전투는 세지 않는다.
- 끊긴 뒤 남은 몫은 사라진다. 다시 수프를 먹어 이어 받게 하면 결국 60%를 다 받게 되어 전투로 끊긴다는 긴장이 없어지기 때문이다.

## 저장

- 메모리는 `GameState.xp_recovery`(잠금 순서 `player_characters` 바로 뒤). 적립·버프 지급 모두 `player_characters`와 함께 잡아 XP와 어긋나지 않는다.
- DB는 `characters.recover_banked_xp`·`recover_eat_by_ms`·`recover_buff_base_xp`·`recover_buff_minutes`이고 다른 캐릭터 상태와 같은 저장(`CharacterSaveData.xp_recovery: XpRecoverySave`)에 실린다.

## 알림과 기록

- `XpGained.source`가 `Kill { monster_id }`·`DeathPenalty`·`InnRecovery` 중 하나다. `xp_amount`는 u64.
- `XpRecoveryUpdate { soup_xp, soup_secs_left, buff_xp_left, buff_secs_left, ended }`를 본인에게만 보낸다. `soup_xp`는 수프 버프가 끝까지 가면 돌려줄 양(60%), `soup_secs_left`는 수프를 먹을 남은 시간(죽은 동안 0). 접속할 때, 죽을 때, 깨어날 때, 수프를 먹을 때, 매분, 끝날 때. `ended`는 `BuffCombat`(버프 중 전투)·`CombatBeforeSoup`·`SoupLapsed`.
- 서버 로그: `inn recovery: soup buff on N lost XP`, `inn recovery: combat ended the soup buff at minute m of 60, N XP not returned`, `inn recovery: soup buff complete`, `inn recovery: soup window lapsed, N XP lost`, `inn recovery: combat before soup, N XP lost`. 매분 지급은 처치 XP처럼 따로 로그를 남기지 않는다. 경험치 이상치 점검 때 이 줄로 회복분을 뺀다.
- 프로토콜 v191. 메이드에게 가던 층 너머 `PlayerRespawned` 알림은 `SickBedGuest`로 바뀌었다.

## UI와 안내

- 상태 줄 배지(`BuffIndicator`의 버프 배지와 같은 모양): 수프 전 "🍲 여관 수프 9분"(먹을 기한, 1초마다 줄어듦), 버프 중 "🍲 회복 기간 37분". 툴팁에 규칙을 적는다.
- 부활 창: "깨어난 뒤 10분 안에, 싸우기 전에 여관 메이드가 가져다주는 수프를 먹고 한 시간 동안 싸우지 않으면 경험치를 최대 N까지 되찾을 수 있습니다."
- 채팅(전투 탭): "여관에서 경험치 N을 되찾았습니다.", 버프가 전투로 끊기면 "전투가 시작되어 수프의 기운이 사라졌습니다.", 먹기 전에 싸우거나 기한이 지나면 그 까닭과 함께 "되찾을 수 없게 되었습니다."
- agent-client 플레이어 이벤트 `[InnRecovery]`, `[XP] +N won back at the inn`. system_prompt.txt와 openmmo-mcp instructions.md에 한 줄씩. 메이드 지시문(`cocoly`·`miriel` `instance.txt`)에 수프와 그 효과.

## 에셋

- `inn_soup.glb`·아이콘, `nightstand.glb`(가구). 기록은 [assets/items.md](assets/items.md)·[assets/props.md](assets/props.md).
- 협탁 배치는 에디터에서 한다. 놓기 전까지 병실 수프는 침대 위에 놓인다.
