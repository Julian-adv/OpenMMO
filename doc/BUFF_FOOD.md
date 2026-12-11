# 버프 요리

여관 요리사 Brigid가 파는 요리 7종. 먹으면 한 시간 동안 능력치 하나가 오른다. 포만도를 채우는 기존 음식([HUNGER.md](HUNGER.md))과 달리 값이 비싸고, 사냥 전에 골라 먹는 준비물이다. HUNGER.md의 "확장안: 요리별 스탯 버프"를 구현한 것이며, 시한 효과의 틀은 [DEBUFF.md](DEBUFF.md)를 그대로 쓴다.

## 요리

| 아이템 | 이름 | 버프 id | 효과 |
|--------|------|---------|------|
| `hunters_roast` | 사냥꾼의 통구이 | `meal_might` | 명중한 무기 공격의 피해 +2 |
| `ironpot_stew` | 무쇠솥 스튜 | `meal_guard` | 방어(guard) +2 |
| `swiftfoot_curry` | 날랜발 카레 | `meal_swift` | 이동 속도 ×1.1 |
| `firepepper_skewers` | 불고추 꼬치 | `meal_fervor` | 공격 속도 ×1.1 |
| `moonberry_tart` | 달딸기 타르트 | `meal_depth` | 최대 마나 ×1.2 |
| `honey_herb_porridge` | 꿀 약초죽 | `meal_flow` | 마나 자연 회복량 ×1.5 |
| `sages_banquet` | 현자의 정식 | `meal_insight` | 몬스터 처치 경험치 ×1.1 |

- 모두 기본가 **5골드**(`basePrice` 50000), 무게 0.8, 중첩 가능, `nutrition` 300. 물가 지수와 CHA 흥정은 다른 상인 소비재와 같이 적용된다([PRICING.md](PRICING.md), [ECONOMY.md](ECONOMY.md)).
- 지속시간은 **현실 1시간**(3600초)이다. 기존 디버프의 `durationSecs`가 모두 현실 초이고, 5골드짜리 효과가 게임 시간 1시간(현실 7.5분)이면 값에 맞지 않는다.
- 요청의 "에너지"는 이 게임의 마나(MP)로 읽었다. 스프린트의 연료는 포만도라 별도의 에너지 스탯이 없다.

## 규칙

- **한 번에 하나.** 일곱 버프는 `group=meal`이라 항상 하나만 유지된다. 다른 요리를 먹으면 앞의 버프가 사라지고 새 버프가 한 시간으로 시작한다. 같은 요리를 다시 먹으면 남은 시간을 더하지 않고 한 시간으로 되돌린다. 일곱 개를 모두 겹치면 5골드가 아니라 35골드짜리 상시 버프가 되어 고레벨의 기본 준비물이 되므로, 무엇을 먹을지 고르게 했다.
- **배가 불러도 먹는다.** 일반 음식은 포만도가 가득이면 거절되고 소비되지 않지만, 버프 요리는 버프가 목적이라 포만도 1000에서도 먹는다. 넘치는 `nutrition`은 버려진다.
- **죽어도, 접속을 끊어도 남는다.** 디버프는 사망·접속 종료 때 사라지지만 `lasting=true`인 식사 버프는 남는다. 남은 시간은 캐릭터 행(`lasting_buff`, `lasting_buff_secs`)에 저장되고 재접속 때 그 시간부터 이어진다. 접속해 있지 않은 동안에는 시간이 흐르지 않는다. 5골드를 내고 서버 재배포나 한 번의 죽음으로 잃게 하지 않기 위해서다.
- 다른 효과와는 곱하거나 더한다. 이동·공격 속도는 쇠약·식중독·취기·전투의 찬가와 같은 배수 계산에 들어가고, 피해 +2는 능력치 보정·강화·격노 보너스와 더해지며, 방어 +2는 장비·수호의 보호막 위에 더해진다.
- 공식 NPC와 에이전트 플레이어는 배고픔 항목이 없어 버프도 받지 않는다(DEBUFF.md의 면제와 같다).
- 여관 수프의 경험치 회복([INN_RECOVERY.md](INN_RECOVERY.md))과는 별개다. 현자의 정식은 처치 경험치에만 곱해지고 수프가 돌려주는 경험치에는 붙지 않는다.

## 수치 근거

- **피해 +2**: 철검이 1d8(평균 4.5)이므로 저레벨에서는 눈에 띄고, 2d6 이상 무기에 강화가 붙는 고레벨에서는 비중이 준다. Barbarian의 격노가 `3 + 레벨/10`에 방어 페널티를 지고 얻는 값이라 그보다 낮게 잡았다.
- **방어 +2**: 명중 판정이 d20이라 몬스터의 명중 확률이 10%p 줄어든다. 방패 강화 두 단계에 해당한다.
- **이동·공격 속도 ×1.1**: 맥주 한 잔(tipsy)의 ×1.1, 전투의 찬가 ×1.08과 같은 크기다. 서버의 이동 검증과 공격 간격(`scaled_attack_interval_ms`)이 같은 배수를 읽는다.
- **최대 마나 ×1.2**: 올림한다. WIS 10·레벨 1(15)이면 18, 레벨 50 마법사(194)면 233이다.
- **마나 회복 ×1.5**: 16초마다 `mana_regen_amount`가 1~9라 올림하면 1→2, 3→5, 7→11이다. 저레벨에서 체감이 크다.
- **처치 경험치 ×1.1**: 천분율 정수로 계산해 올림한다(100 → 110, 1 → 2). 파티 분배 뒤 각자의 몫에 본인 버프만 적용한다. 한 시간 사냥량의 10%가 5골드의 값을 하는지는 레벨에 따라 다르며, 운영 수치를 보고 조정한다.

## 요리사

- 레지스트리 id `chef`, 이름 Brigid(브리지드), 여관 1층에 선다(`agent-client/data/npcs/chef/`). 일반 식사 서빙은 기존대로 메이드가 맡고, Brigid는 버프 요리만 판다. 버프 요리는 `useDebuff`가 있어 `meal::is_servable`에서 빠지므로 메이드의 식탁 서빙 메뉴에 오르지 않는다.
- `merchants.csv`에 `chef` 행, `npcs.csv`에 `merchant` 클래스 행이 있다. 매입률은 여관 메이드와 같은 35%다.
- 운영 서버에 세우려면 agent-client 설정에 `[[npcs]] id = "chef"`(계정 `npc_chef`)를 추가해야 한다(`config.toml.example`).
- 서 있는 자리 (-1445.3, 1.3, 4749.4)는 Miriel의 자리와 식탁 사이 동선 위로 골랐다. 실제 배치물과 겹치는지는 게임 안에서 확인하지 못했다.

## 구현

- **데이터**: `data-src/debuffs.csv`에 `damageBonus`, `guardBonus`, `maxManaMult`, `manaRegenMult`, `xpMult`, `lasting`, `buff` 열을 추가했다. 요리는 `items.csv`의 `useDebuff` 열로 버프를 가리킨다. 확률 100이라 항상 걸린다.
- **서버**: 버프는 `HungerData.debuffs`에 디버프와 함께 담긴다(`server/src/game_state/debuff.rs`).
  - 피해: `combat.rs`의 무기 공격 피해 보정에 `hunger_damage_bonus`를 더한다.
  - 방어: `effective_stats`가 `hunger_guard_bonus`를 더한다. 캐릭터 창의 방어 수치에도 반영된다.
  - 마나: 재생 틱이 시작할 때 `hunger_mana_mults`로 버프가 있는 사람만 추려 두고, 잠금을 겹쳐 잡지 않는다. 버프가 끝나 최대치가 줄면 현재 마나도 그만큼 잘린다.
  - 경험치: `grant_monster_kill_xp`가 `boost_kill_xp`로 각자의 배수를 적용한다.
  - 사망: `clear_debuffs`가 `lasting`인 것만 남긴다.
  - 저장: `lasting_buff_for_save`가 남은 초를 캐릭터 저장 데이터에 싣고, 접속 때 `restore_lasting_buff`가 되돌린다. 저장된 초는 정의의 지속시간을 넘지 못한다.
- **와이어**: 새 메시지는 없다. 버프는 기존 `DebuffUpdate`로, 속도 배수는 `HungerUpdate`로, 최대 마나는 `ManaUpdate`로 간다. `PROTOCOL_VERSION`은 올리지 않았다.
- **브라우저**: `debuffs.json`의 `buff` 값으로 식사 버프를 디버프 목록에서 빼고(`visibleDebuffs`), HUD의 버프 배지와 캐릭터 상태 탭의 초록 카드로 보여 준다(`visibleMealBuffs`). 이름과 설명은 5개 언어 로케일의 `debuff.meal_*`에 있다.
- **agent-client**: `[Buff] Meal buff: …` 이벤트로 효과와 남은 분을 알린다. `look full`의 마을 장소 목록에 Brigid's Kitchen이 있다.

## 에셋

새 모델과 아이콘은 만들지 않았다. 기존 음식의 아이콘·월드 모델을 임시로 함께 쓴다(치킨 카레가 치킨 라이스의 것을 쓰는 것과 같은 방식).

| 요리 | 아이콘 | 월드 모델 |
|------|--------|-----------|
| 사냥꾼의 통구이 | `jerky.png` | `jerky.glb` |
| 무쇠솥 스튜, 꿀 약초죽 | `inn_soup.png` | `inn_soup.glb` |
| 날랜발 카레, 현자의 정식 | `chicken_rice.png` | `chicken_rice.glb` |
| 불고추 꼬치 | `grilled_trout.png` | `jerky.glb` |
| 달딸기 타르트 | `cheese_wedge.png` | `cheese_wedge.glb` |

전용 원화·모델이 생기면 `items.csv`의 `icon`·`worldModel`만 바꾸면 된다.

## 테스트

- `server/src/game_state/tests/buff_food_tests.rs`: 가격과 판매처, 배부른 상태의 섭취와 한 시간 만료, 교체와 갱신, 방어·공격 속도·마나·경험치 효과, 사망 후 유지, 저장과 복원, NPC 면제.
- `server/src/debuff_defs.rs`: 일곱 버프의 정의.
- `shared/src/xp.rs`, `shared/src/mana.rs`: 올림 계산.
- `client/src/lib/i18n/i18n.test.ts`: 버프와 디버프 목록의 분리, 5개 언어 아이템 문구.
