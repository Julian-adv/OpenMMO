//! Shared types and protocol between the Rust server, agent-client, and
//! the WASM web client. Definitions are split by concern across small
//! sibling modules and re-exported here so external callers can keep
//! using flat `onlinerpg_shared::Position` paths regardless of where the
//! type now lives.

pub mod ability;
pub mod bookmark;
pub mod bridge;
pub mod celestial;
pub mod character;
pub mod debuff;
pub mod door;
pub mod dungeon;
pub mod entity;
pub mod estate_storage;
pub mod family;
pub mod fence;
pub mod field_boss;
pub mod fishing;
pub mod fnv;
pub mod furniture;
pub mod furniture_shop;
pub mod grass_format;
pub mod housing;
pub mod hunger;
pub mod interest;
pub mod inventory;
pub mod land;
pub mod landscaping;
pub mod maid;
pub mod mail;
pub mod mana;
pub mod meal;
pub mod mercenary;
pub mod messages;
pub mod monster_ai;
pub mod monster_body;
pub mod moon;
pub mod mount;
pub mod mount_movement;
pub mod notice_board;
pub mod occupancy;
pub mod pathfinding;
pub mod pet;
pub mod pricing;
pub mod reach;
pub mod respawn;
pub mod salon;
pub mod schedule;
pub mod seasonal;
pub mod shelter;
pub mod skills;
pub mod stall;
pub mod tales;
pub mod terrain_files;
pub mod text;
pub mod tip_hat;
pub mod tree_format;
pub mod weather;
pub mod world;
pub mod worldgen;
pub mod xp;

/// File name of the NPC auth token inside the server's `--state-dir`
/// (default `data/`). agent-client reads `../data/<this>` as its zero-config
/// fallback; a deploy that moves `--state-dir` must hand agent-client the
/// token explicitly via `npc_token` in config.toml.
pub const NPC_TOKEN_FILENAME: &str = "npc_token";

/// Wire protocol version, sent in `ClientMessage::ClientInfo` and checked for
/// exact equality by the server. Bump it whenever a message shape or its
/// meaning changes: clients we cannot redeploy (agent-clients on other
/// machines) must be refused with an "update me" notice rather than left to
/// fail at a random later message. See `doc/REMOTE_AGENT_CLIENT.md`.
/// v6: attack-rejection ack.
/// v7: trained skills (SkillsUpdate/SkillXpGained) + fishing
///     (cast/bite/struggle messages) — see `doc/FISHING.md`.
/// v8: fishing struggle rounds replaced by continuous FishingFight beats.
/// v9: `Player.main_hand` + PlayerMainHandChanged equipment broadcast.
/// v10: party (PartyInvite/PartyRespond/PartyLeave, PartyState snapshots).
/// v11: party positions poll (RequestPartyPositions → PartyPositions) for
///      world-map member markers.
/// v12: equip slots hands/back/shirt (doc/ITEM_TIERS.md 선행 작업 #1).
/// v13: party summoning scroll (PartySummonReceived → PartySummonRespond).
/// v14: a monster's loot spawns when the killing blow lands, so
///      GroundItemSpawned no longer carries source_monster_id.
/// v15: DungeonDiscoveries snapshot for per-character world-map markers.
/// v16: hunger (HungerUpdate) + campfires (Campfire* / Grill*) — doc/HUNGER.md.
/// v17: PartyPositions pushed server-side on relocation (was a poll answer)
///      and now includes the recipient; clients filter themselves.
/// v18: party chat (PartyChat → PartyChatMessage).
/// v20: `/play_music` picks a BGM track and nearby clients play it along
///      (PlayerMusicStarted).
/// v21: PlayerMusicStarted carries `elapsed_secs` and is re-sent to players
///      entering earshot of a running performance.
/// v22: GroundItem carries `dropped_by` and GroundItemRemoved
///      `picked_up_by`, so a busker knows who left the coins at its feet —
///      and who took them.
/// v23: friends (FriendRespond/FriendRemove/RequestFriendsOnline →
///      FriendList/FriendsOnline/FriendRequestReceived); FriendList is
///      pushed at login, so older builds must not connect.
/// v24: merchant stalls (`/lay_stall`/`/pack_stall` →
///      StallPlaced/StallAppeared/StallRemoved); GameState carries `stalls`.
/// v25: declined trade offers (DeclineTrade → TradeDeclined), so an NPC
///      stops pushing trade windows at a player who waved one off.
/// v26: PartyMember carries hp/max_hp/class, PartyVitals pushes member
///      health, and PartyKick/PartyPromote (leader kick + handover).
/// v27: GroundItem carries `quantity`, so a dropped stack lands as one pile,
///      and GroundItemQuantityChanged reports a pile someone took part of.
/// v28: tip hats (the `tip_hat` item → TipHatPlaced/TipHatAppeared/
///      TipHatRemoved, ClientMessage::TipHat); GameState carries `tip_hats`.
/// v29: debuffs (DebuffUpdate) replace HungerUpdate's `poisoned_ms` —
///      doc/DEBUFF.md.
/// v30: player-to-player trading (doc/TRADE.md) — PlayerTradeRequest/
///      AtStall/Respond/SetOffer/Lock/Unlock/Confirm/Cancel and
///      PlayerTradeRequested/RequestResult/Update/Ended/Error.
/// v31: `Player.back` + PlayerBackChanged, so nearby clients render a
///      wearer's cape.
/// v32: `Character.equipment`, so character select renders each character's
///      weapon, off-hand and cape.
/// v35: DungeonReset, sent before the sunset reset puts each occupant out so
///      the client can play the roar.
/// v36: `XpGained.monster_id` names the kill the XP came from, so the client
///      can hold the gain until that monster starts going down.
/// v37: SpawnMonsterRequest/RequestSpawnMonster are gone — the server places
///      ambient monsters itself, keyed to distance walked
///      (doc/REPEAT_FARMING.md).
/// v38: RenameCharacter + CharacterRenameRequired/CharacterRenamed, so a
///      character whose name later lands on the banned list is renamed at
///      character select instead of being let in.
/// v39: level thresholds moved to the doc/LEVEL_CURVE.md table. No message
///      changed; a stale bundle would draw XP gauges on the old curve.
/// v40: `Player.wet` + PlayerWetToggled, so nearby clients can draw wet
///      footprints behind a soaked player (doc/DEBUFF.md).
/// v41: `ShopState.price_index_percent`, the merchant price index on
///      consumable buy prices (doc/PRICING.md).
/// v42: `PricingNotice` for NPC clients (price index, trend, next meeting)
///      and the `"meeting"` schedule condition.
/// v43: `FriendEntry.class`, so the friend panel can draw class icons.
/// v44: `WallVariant::WithDoubleDoor` ("double-door"); stale clients cannot
///      decode houses that use it.
/// v45: `ClientMessage::WorldReady` ends the entry grace that shields a
///      player until their scene is drawn; an older server cannot decode it.
/// v46: titles — `Player.title`, `Character.titles`/`active_title`,
///      `ClientMessage::SetActiveTitle`; an older server cannot decode it.
/// v47: `Player.object_id` rides the wire (bed occupied on respawn, for the
///      inn maid's bedside visit); the array grew, so older builds cannot
///      decode `Player`.
/// v48: `PlayerInteractionChanged.object_id` — which chair/bed was taken,
///      so the maid's table spots key on the placement id; the array grew,
///      so older builds cannot decode it.
/// v50: `ServerMessage::Recital` (`/recite` verses shown as a bubble only,
///      doc/HEROIC_TALES.md); an older client cannot decode it.
/// v51: table meals — `Meal`, `ServeMeal`/`EatMeal`/`ClearMeal`,
///      `MealPlaced/Appeared/Eaten/Removed`, `GameState.meals` (doc/HUNGER.md);
///      an older client cannot decode a served plate.
/// v52: live instrument performance (`StartInstrument`/`InstrumentNotes` and
///      the corresponding nearby-player start/note broadcasts).
/// v53: `PlayerAttacked.ammo_item_def_id` — which round a ranged shot spent,
///      so the arrow drawn in flight is the one that left the quiver.
/// v54: Land Deed preview, confirmed claims, and registration results.
/// v55: Land claim previews include the reason a plot cannot be claimed.
/// v56: Land tax account state, deposits, and withdrawals.
/// v57: persistent cell-edge fences, placement mode and inventory recovery.
/// v58: estate landscaping tools, permanent palettes and terrain updates.
/// v59: fractional landscaping radii for one-cell brush widths.
/// v60: player house-scroll placement preview and authoritative placement.
/// v61: persistent estate storage chests with atomic, weight-limited transfers.
/// v62: estate editor tabs can request an authenticated landscaping mode.
/// v63: horse mounting state and mount changes.
/// v64: mounted steering and PlayerMountTurn cancels travel at the server position.
/// v65: mounted arc movement and explicit mount steering cancellation.
/// v66: bold fishing bonus chance and second-fish outcome.
/// v67: pre-rolled trophy fights replace the second-fish bonus.
/// v68: consignment stalls replace the stall entry to player trades.
/// v69: persistent item locks and SetItemLocked.
/// v70: mounted reverse recovery and authoritative recovery progress;
///      `ServerMessage::WeatherSync` (seed, bias and sector tag for the
///      regional rain cells, doc/WEATHER_SYSTEM.md); an older client cannot
///      decode it.
/// v71: Guardian Ward ability, cooldowns, buff snapshots and VFX events.
/// v72: per-strike damage rolls and skipped dagger strikes.
/// v74: Radiance toggle and visible-player lighting state.
/// v75: targeted abilities and private True Aim mark updates.
/// v76: distinct out-of-range ability rejection.
/// v77: Double Slash cooldown snapshots on login.
/// v78: server-wide rain overrides in WeatherSync.
/// v79: owner-only ManaUpdate and Guardian Ward's MP cost.
/// v80: revisioned world subscriptions, full terrain snapshots and resync.
/// v82: Grass payloads store per-cell counts (GR04).
/// v83: terrain file manifests and direct binary downloads.
/// v84: mounts carry a kind instead of a bool.
/// v85: server-only monster AI; remove ownership and client control messages.
/// v86: relative keyboard travel, stationary turns and backward movement.
/// v87: ORKEA checkout and editable estate decorations.
/// v88: moving placed estate furniture.
/// v89: showroom selections notify the furniture clerk.
/// v90: movement samples and acknowledged authoritative movement resync.
/// v91: targeted Auscultation and private inspection results.
/// v92: FishingFight carries the angler's stance for reel animation.
/// v93: permanent learned skills replace skill XP and levels.
/// v94: teleport departure and arrival effects.
/// v95: teleport scroll requests follow the client's departure animation.
/// v96: system and trade messages include optional localization metadata.
/// v97: server-approved XZ click paths and movement progress.
/// v98: server-driven keyboard and mounted movement.
/// v99: authoritative furniture interaction positions.
/// v100: player stalls accept buy orders alongside sale listings.
/// v101: tip hats accept optional song requests delivered to the performer.
/// v102: rain cells drift with the seasonal wind, change size and dry in the lee of ridges.
/// v103: winter cells fall as snow, and WeatherSync can force snow.
/// v104: remove unused NpcRelocate and ModifyRoom requests.
/// v105: remove unused RequestDungeonDoors and DungeonDoorsState messages.
/// v106: remove the TorchToggle debug request.
/// v107: unify dropping bag items and equipped gear under DropItems.
/// v108: unify teleport scroll use under UseItem.
/// v109: unify Double Slash requests under UseAbility.
/// v110: stack stackable buyback units into one BuybackEntry with a quantity.
/// v111: equipped armor in player snapshots and character previews.
/// v112: server-validated pickup of items within 2 meters.
/// v113: account character IDs for shared estate editing.
/// v114: scheduled, cancellable character deletion.
/// v115: saved character face and hairstyle.
/// v116: saved hair and eye colors.
/// v117: selectable ranger face and hair.
/// v118: server-driven player auto-attacks.
/// v119: transient global announcements via `/announce`.
/// v120: per-IP operator notices that stay until confirmed.
/// v121: effective INT in EffectiveStatsUpdated.
/// v122: nearby PlayerLeveledUp celebration.
/// v123: telegraphed monster skills (`MonsterSkillStarted`).
/// v124: gear max HP bonus in EffectiveStatsUpdated.
/// v125: `InvisibilityChanged` for the invisibility cloak wearer.
/// v126: offering altars (`InspectAltar`/`OfferAtAltar`, `AltarStatus`,
/// `FieldRaidNotice`).
/// v127: `FieldBossWaking`, `FieldBossSleeping`, the raid reward in
/// `FieldRaidNotice`, `MonsterGroundStrike`, Terraclash's skills and their
/// marked spots, and `MonsterSkillStruck` in place of a `MonsterAttackedPlayer`
/// per skill victim.
/// v128: raid tokens in `FieldRaidNotice`.
/// v129: player critical hits and effective critical strike chance.
/// v130: Barbarian Rage (`AbilityId::Rage`, `PlayerRageToggled`).
/// v131: Caveman Primal Roar (`AbilityId::PrimalRoar`, `TempHealthUpdate`,
/// `MonsterStunned`).
/// v132: Valkyrie Valhalla Charge (`AbilityId::ValhallaCharge`, `PlayerCharged`,
/// `MonsterSlowed`, `PlayerAttacked.charge`, `AbilityRejectReason::TooClose`/`Blocked`).
/// v133: Priest Healing Prayer (`AbilityId::HealingPrayer`, `HealingPrayed`,
/// `AbilityRejectReason::FullHealth`/`NotUndead`); other players' HP is hidden
/// unless the viewer wears a stethoscope.
/// v134: Bard Battle Hymn (`AbilityId::BattleHymn`, `BattleHymnStarted`,
/// `AbilityRejectReason::Interrupted`).
/// v135: `GroundItem.claimed_by` and `GroundItemClaimEnded`, so clients refuse
/// another player's loot before reaching for it.
/// v136: female `HairStyle::Bob`/`Long`/`Ponytail`; female appearance colors are kept.
/// v137: `MonsterHealthUpdate`, so stethoscope wearers see monster HP;
/// pickaxe mining (`MineDungeonProp`, `MiningStarted`, `MiningEnded`) and
/// rail carts (`PushDungeonCart`, `DungeonCartPushed`, `CartStruckPlayer`);
/// `Player.petrified` + `PlayerPetrifiedToggled` and the `crystal_eruption`
/// skill.
/// v138: `PartyState.loot_shared` and `PartySetLoot` (`/party loot`).
/// v139: custom female face and original hair and eye texture colors.
/// v140: village notice boards (`OpenNoticeBoard`, `ReadNoticePost`,
/// `WriteNoticePost`, `WriteNoticeComment`; `NoticeBoard`, `NoticePostView`,
/// `NoticeBoardRefused`).
/// v142: mail (`OpenMailbox`, `ReadMail`, `SendMail`, `DeleteMail`; `Mailbox`,
/// `MailLetter`, `MailSent`, `MailRefused`, `MailNotice`).
/// v143: writers remove their own notices (`RemoveNoticePost`,
/// `NoticePostRemoved`, refusal `not_yours`).
/// v144: families (`CreateFamily`, `InviteToFamily`, `RespondFamilyInvite`,
/// `LeaveFamily`, `DissolveFamily`, `KickFamilyMember`, `SetFamilyMemberRank`,
/// `TransferFamilyHead`, `ClaimFamilyHead`, `SetFamilyRank`, `RenameFamily`,
/// `AttachEstateToFamily`, `DepositFamilyEstate`; `FamilyState`,
/// `FamilyInviteReceived`, `PlayerFamilyChanged`), `Player.family` and
/// `Character.family`.
/// v145: female `HairStyle::LongBangs`.
/// v146: family chat (`FamilyChat`, `FamilyChatMessage`), family chests
/// (`EstateChestState.can_withdraw`/`family`, `RequestFamilyStorageLog`,
/// `FamilyStorageLog`) and family boards (`NoticeBoardRef` replaces the
/// notice messages' `object_id`; refusals `not_family`, `no_family_rank`).
/// v147: family seats (`SetFamilySeat`, `FamilyInfo.seat_estate_id`, the
/// Scroll of Family Return), family emblems (`SetFamilyEmblem`, `SetFamilyCapeEmblem`,
/// `FamilyInfo.emblem_*`/`my_cape_emblem`,
/// `EstateChest.family_id`/`emblem`) and merges (`ProposeFamilyMerge`,
/// `RespondFamilyMerge`, `FamilyMergeProposal`).
/// v148: family names on whispers (`WhisperMessage.from_family`/`to_family`),
/// party chat (`PartyChatMessage.from_family`), party rosters
/// (`PartyMember.family`) and friends
/// (`FriendEntry.family`, `OnlineFriend.family`).
/// v150: `DungeonLayoutVariants` names the maze each nightly-redrawn dungeon
/// currently has (doc/DUNGEON.md).
/// v151: one `ToggleDoor { door }` and one `DoorState { door, is_open }` for
/// house, dungeon and object doors, addressed by `door::DoorId`; replaces
/// `ToggleDungeonDoor`, `ToggleObjectDoor`, `DungeonDoorState`,
/// `DungeonDoorToggled` and `DoorToggled`.
/// v152: `MergerCelebrated`, the nearby petals and bells of a sworn merger.
/// v153: object door ids carry a door index (`object:{rx}:{rz}:{object}:{door}`)
/// so one object can have side doors besides its entrance.
/// v154: `OfferMergerPledge`/`MergerPledgeOffered`, `InspectFamilyEmblem`/
/// `FamilyEmblemShown`, and the kept emblem and target head in `FamilyMergeProposal`.
/// v155: `PlayerMoveGoal.client_position`, where the sender believes it stands (x, z).
/// v157: `Player.rank`, an official NPC's rank shown after its name;
/// `OfferImpound`/`ImpoundOffered`, the guard captain opening the reclaim window.
/// v158: `PatrolScout`/`PatrolScouted` and `PatrolStrike`/`PlayerSwung`, a guard
/// walking up to a road fence and striking it before the sweep.
/// v160: `PatrolBreakOut`/`PatrolBrokeOut`, a penned-in guard forfeiting the
/// fences around it or being sent back to town.
/// v161: female `HairStyle::LongWavy`.
/// v162: NPC outfits: `OfferOutfit`/`QueryOutfit`/`RespondOutfitOffer`,
/// `OutfitOffered`/`OutfitStatus`.
/// v163: `PatrolSeizure.furniture`/`houses`, `ImpoundedItem.enchant`; the patrol
/// no longer warns, so `warned` left `PatrolScouted` and `PatrolSweepResult`.
/// `PatrolShovel`/`PatrolShovelled`/`PlayerShovelled`/`RoadSnowCleared`, guards
/// shovelling snow off the road. `WeatherSync.snow_laid`.
/// v164: female `HairStyle::Twintail`.
/// v165: female `FaceStyle::Elegant`.
/// v166: `ChangeAppearance`/`AppearanceChangeResult`/`PlayerAppearanceChanged`, the
/// hair salon.
/// v167: `SalonError::Asleep`.
/// v168: `ShoutMessage` (`!` chat).
/// v169: day recruits of the guard: `PatrolRollCall`/`PatrolRollCalled`, `OfferWatchShift`,
/// `WatchShiftVisit`/`WatchOffered`/`WatchShiftAccept`, `WatchRackUse`,
/// `WatchRackOpen`/`WatchRackState`/`WatchRackMove`/`WatchRackSettle`, `WatchShiftQuit`,
/// `WatchToolUse` and `WatchDuty`.
/// v170: `JoinDance` and `PlayerDanceSync`: join a nearby dance in step.
/// v172: the `stone_gaze` and `tail_sweep` monster skills, `MonsterSkillReflected` and
/// `DungeonStatues`.
/// v173: `MonsterStared`.
/// v174: `Monster::dormant` and `MonsterDormant`.
/// v175: `AdminFollowChanged`, the admin `/follow`.
/// v176: `SummonPartyMember`: a summoning scroll calls one chosen member.
/// v177: `WatchAccount`, `WatchWaiting`, `WatchTarget`: watching the account's character.
/// v178: `WatchPlaying` and `AuthSuccess.playing`: login no longer takes over a
/// session in the world until the player enters or edits a character.
/// v179: `Player.off_hand` and `PlayerOffHandChanged` replace `torch_on` and
/// `PlayerTorchToggled`, so others see shields as well as torches.
/// v180: `Player.gear` and one `PlayerGearChanged` replace the per-slot gear
/// fields and messages.
/// v181: operator schedules for seasonal events: `QuerySeasonalEvents`/`SetSeasonalEvent`,
/// `SeasonalEvents` and `ObjectRegionsChanged`.
/// v185: `RequestRespawn { place }`, `RequestRespawnOptions`/`RespawnOptions` and
/// `SetShelterAccess`, `EstateChest.shelter` (doc/RESPAWN_POINT.md).
/// v186: `WarHornBlown` plays the summoner's horn for nearby players.
/// v190: NPC outfit offers removed (`OfferOutfit`, `QueryOutfit`,
/// `RespondOutfitOffer`, `OutfitOffered`, `OutfitStatus`).
/// v191: inn recovery — `XpGained.source` replaces `monster_id`, `xp_amount`
/// is u64, `XpRecoveryUpdate`, and meals serve beds (`seat_object_id`);
/// `PlayerMoveGoal.y`, the clicked storey; `XpRecoveryUpdate.soup_secs_left`
/// and `ended`, the soup's ten minutes after waking; the maid office
/// (`Maid*` messages, `TakeMaidSoup`, `OfferMaidDesk`, `MaidPosting`),
/// `Meal.seat_kind` and `SickBedGuest.estate_id` (doc/MAID_HIRE.md).
/// v192: female `FaceStyle::Mature`.
/// v193: `MaidDutyView` carries `estate_id`, `shift`, `on_shift`, `on_estate`.
/// v194: maid uniform wardrobe lending (`ItemInstance.lent`, `MaidDutyView.uniform`, `UniformWardrobe*`).
/// v196: `WatchMarker`: spectator clicks forward a coordinate marker to the watched session.
/// v197: `WatchCamera`: spectator camera yaw synced to the watched session.
/// v198: `DungeonPropBroken.player_id`: broadcast the breaker so nearby clients and `?watch` swing.
/// v199: `DeleteCharacter.confirm_name`; low-level characters answer with `CharacterDeleted`.
/// v200: hiring office mercenaries (`Mercenary*` messages, doc/MERCENARY_HIRE.md).
/// v201: `PartyMember.level`.
/// v202: `PlayerAttacked.effective` for weapon weakness bonus hits.
/// v203: FishingCasted includes the angler position and Escaped carries a reason.
/// v204: PayInnBill settles table service with the inn cook.
/// v205: direct table orders from the inn maids' shop.
/// v206: preview the inn bill before payment.
/// v207: Brigid has a dedicated face.
/// v208: Inn orders and bills identify the selected dish.
/// v209: companion pets.
/// v210: shelter meals, affinity and pet hunger.
/// v211: PlayerMoveGoal carries optional chase_monster_id and stop_range.
/// v212: mine lifts (`PullDungeonLift`, `DungeonLift`, `DungeonLiftFloor`).
/// v213: ground bundles and private contents.
/// v214: keep bundle expiry times on the server.
pub const PROTOCOL_VERSION: u32 = 214;

/// Fingerprint of the dungeon layout generator this build compiled, stamped by
/// `build.rs`. Layouts never travel the wire — both sides generate them from
/// the entrance id — so a stale generator desyncs without changing any message
/// shape, which `PROTOCOL_VERSION` cannot see. See the layout fingerprint
/// section of doc/REMOTE_AGENT_CLIENT.md.
pub const LAYOUT_VERSION: &str = env!("LAYOUT_VERSION");

/// Marks the fingerprint inside a client version string. Riding the string
/// rather than a new `ClientInfo` field is deliberate: rmp_serde encodes
/// structs as positional arrays, so a 4th field makes the server fail to
/// decode an older client's `ClientInfo` at all — and that path only logs,
/// leaving the client refused in silence instead of told to update.
const LAYOUT_TAG: &str = "+layout.";

/// Client version string with this build's fingerprint appended, e.g.
/// `0.1.0+layout.1f3c...`.
pub fn stamp_layout_version(client_version: &str) -> String {
    format!("{client_version}{LAYOUT_TAG}{LAYOUT_VERSION}")
}

/// The fingerprint a client stamped, or `None` from a build predating the
/// stamp — itself a mismatch worth refusing. Stops at the next `+` so the
/// suffix stays a tag list a sibling fingerprint could join.
pub fn layout_version_of(client_version: &str) -> Option<&str> {
    client_version
        .rsplit_once(LAYOUT_TAG)
        .and_then(|(_, tail)| tail.split('+').next())
}

/// Whether a client reported this build's fingerprint. Self-reported like the
/// rest of `ClientInfo`, and that is fine: lying only buys the liar the desync
/// this gate prevents.
pub fn layout_version_matches(client_version: &str) -> bool {
    layout_version_of(client_version) == Some(LAYOUT_VERSION)
}

/// WebSocket close code sent when the handshake is refused (wrong protocol
/// version, or traffic before `ClientInfo`). Lives outside the serialized
/// message shape on purpose: a client too old to understand a new message can
/// still read a close code, so this is the one signal that reaches a stale
/// build and tells it to stop reconnecting. Never renumber it.
pub const CLOSE_CODE_PROTOCOL_MISMATCH: u16 = 4001;

/// WebSocket close code sent when a source IP opens sessions faster than
/// `conn_limit` allows. Unlike a protocol refusal this is transient, so
/// clients should keep retrying on their normal backoff.
pub const CLOSE_CODE_RATE_LIMITED: u16 = 4002;

/// WebSocket close code sent when the client's world disagrees with the
/// server's mid-session (dungeon walls only its build generated, undecodable
/// messages). Clients should reload, not reconnect: the same build lands in
/// the same disagreement.
pub const CLOSE_CODE_CLIENT_DESYNC: u16 = 4004;

/// WebSocket close code sent when the server drops a connection for going
/// quiet — no login inside the unauth grace period, or no heartbeat in game.
/// Transient like a rate limit, so clients retry on their normal backoff; the
/// point is that they learn the server closed them and why, instead of reading
/// a bare TCP FIN and having to guess whether the path died.
pub const CLOSE_CODE_IDLE_TIMEOUT: u16 = 4003;

#[cfg(target_arch = "wasm32")]
mod wasm_api;

pub use character::{
    AppearanceColor, Character, CharacterAppearance, CharacterAttributes, CharacterClass,
    FaceStyle, Gender, HairStyle, VisibleEquipment,
};
pub use entity::{Monster, MonsterLifecycle, MonsterState, Player, PlayerId, Siege};
pub use messages::{
    deserialize_client_msg, deserialize_server_msg, serialize_client_msg, serialize_server_msg,
    ActiveDeal, AttackRejectReason, ClientMessage, DealKind, InstrumentNoteEvent, ServerMessage,
    TeleportPhase, INSTRUMENT_BATCH_MS, INSTRUMENT_MAX_EVENTS_PER_BATCH, INSTRUMENT_NOTE_COUNT,
};
pub use world::{
    closing_speed_xz, ray_circle_entry, shortest_world_delta_x, wrap_world_x, GameDateTime,
    NoSpawnZone, Position, EVENT_DELIVERY_RADIUS, MAX_MOVE_TARGET_DISTANCE, PLAYER_MOVE_SPEED,
    SHOUT_RADIUS, WORLD_MAX_X, WORLD_MIN_X, WORLD_WIDTH_X,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn roundtrip_client_message() {
        let msg = ClientMessage::PlayerMoveGoal {
            request_id: 7,
            x: 1.0,
            z: 3.0,
            y: Some(4.0),
            sprinting: true,
            stop_at_entrance: true,
            client_position: Some([0.5, 2.5]),
            chase_monster_id: Some("m1".to_string()),
            stop_range: Some(1.75),
        };
        let bytes = serialize_client_msg(&msg).unwrap();
        let decoded = deserialize_client_msg(&bytes).unwrap();
        assert!(matches!(
            decoded,
            ClientMessage::PlayerMoveGoal {
                request_id: 7,
                x: 1.0,
                z: 3.0,
                y: Some(4.0),
                sprinting: true,
                stop_at_entrance: true,
                client_position: Some([0.5, 2.5]),
                chase_monster_id: Some(ref id),
                stop_range: Some(1.75),
            } if id == "m1"
        ));
    }

    #[test]
    fn roundtrip_unit_variant() {
        let msg = ClientMessage::RequestRespawnOptions;
        let bytes = serialize_client_msg(&msg).unwrap();
        let decoded = deserialize_client_msg(&bytes).unwrap();
        assert!(matches!(decoded, ClientMessage::RequestRespawnOptions));
    }

    #[test]
    fn roundtrip_respawn_place() {
        use crate::respawn::RespawnPlace;
        let msg = ClientMessage::RequestRespawn {
            place: RespawnPlace::Nearby { estate_id: 7 },
        };
        let bytes = serialize_client_msg(&msg).unwrap();
        assert!(matches!(
            deserialize_client_msg(&bytes).unwrap(),
            ClientMessage::RequestRespawn {
                place: RespawnPlace::Nearby { estate_id: 7 }
            }
        ));
    }

    #[test]
    fn roundtrip_stall_buy_orders() {
        for message in [
            ClientMessage::SetStallBuyOrder {
                item_def_id: "scroll_of_enchant_weapon".into(),
                quantity: 3,
                enchant: 0,
                unit_price: 500,
            },
            ClientMessage::RemoveStallBuyOrder { order_id: 82 },
            ClientMessage::SellToStall {
                stall_id: 42,
                order_id: 82,
                instance_id: 91,
                quantity: 2,
            },
        ] {
            let bytes = serialize_client_msg(&message).unwrap();
            let decoded = deserialize_client_msg(&bytes).unwrap();
            assert_eq!(
                serde_json::to_value(message).unwrap(),
                serde_json::to_value(decoded).unwrap()
            );
        }
        let message = ServerMessage::StallState {
            stall_id: 42,
            owner_name: "Sella".into(),
            sign: "Scrolls wanted".into(),
            owned: false,
            listings: vec![],
            buy_orders: vec![crate::stall::StallBuyOrder {
                order_id: 82,
                item_def_id: "scroll_of_enchant_weapon".into(),
                quantity: 3,
                enchant: 0,
                unit_price: 500,
            }],
        };
        let bytes = serialize_server_msg(&message).unwrap();
        let decoded = deserialize_server_msg(&bytes).unwrap();
        assert_eq!(
            serde_json::to_value(message).unwrap(),
            serde_json::to_value(decoded).unwrap()
        );
    }

    #[test]
    fn roundtrip_dagger_skill_messages() {
        let request = ClientMessage::UseAbility {
            ability: crate::ability::AbilityId::DaggerDoubleSlash,
            monster_id: Some("m1".to_string()),
            target_player_id: None,
        };
        let bytes = serialize_client_msg(&request).unwrap();
        assert!(matches!(deserialize_client_msg(&bytes).unwrap(),
            ClientMessage::UseAbility {
                ability: crate::ability::AbilityId::DaggerDoubleSlash,
                monster_id: Some(monster_id),
                target_player_id: None,
            } if monster_id == "m1"));
        for message in [
            ServerMessage::AbilityCooldowns {
                cooldowns: vec![crate::ability::AbilityTimer {
                    ability: crate::ability::AbilityId::DaggerDoubleSlash,
                    remaining_ms: 7000,
                }],
            },
            ServerMessage::DaggerDoubleSlashStarted {
                player_id: 1.into(),
                monster_id: "m1".to_string(),
                cooldown_ms: 10000,
            },
            ServerMessage::DaggerDoubleSlashRejected {
                monster_id: "m1".to_string(),
                reason: "dagger_required".to_string(),
                cooldown_ms: 0,
            },
            ServerMessage::DaggerDoubleSlashSkipped {
                player_id: 1.into(),
                monster_id: "m1".to_string(),
                strike: 2,
                reason: "target_defeated".to_string(),
            },
            ServerMessage::PlayerAttacked {
                player_id: 1.into(),
                monster_id: "m1".to_string(),
                hit: true,
                roll: 20,
                damage: 17,
                critical: true,
                ammo_item_def_id: None,
                dagger_strike: Some(1),
                charge: false,
                effective: true,
            },
        ] {
            let bytes = serialize_server_msg(&message).unwrap();
            let decoded = deserialize_server_msg(&bytes).unwrap();
            assert_eq!(format!("{decoded:?}"), format!("{message:?}"));
        }
    }

    #[test]
    fn roundtrip_weather_sync() {
        for (rain_override, snow_override) in [
            (None, false),
            (Some(0.0), false),
            (Some(0.4), false),
            (Some(1.0), false),
            (Some(0.6), true),
        ] {
            let bytes = serialize_server_msg(&ServerMessage::WeatherSync {
                seed: 42,
                bias: 1.0,
                sectors_tag: "0123456789abcdef".into(),
                rain_override,
                snow_override,
                snow_laid: false,
            })
            .unwrap();
            match deserialize_server_msg(&bytes).unwrap() {
                ServerMessage::WeatherSync {
                    seed,
                    bias,
                    sectors_tag,
                    rain_override: decoded_override,
                    snow_override: decoded_snow,
                    ..
                } => {
                    assert_eq!(seed, 42);
                    assert_eq!(bias, 1.0);
                    assert_eq!(sectors_tag, "0123456789abcdef");
                    assert_eq!(decoded_override, rain_override);
                    assert_eq!(decoded_snow, snow_override);
                }
                other => panic!("Wrong variant: {other:?}"),
            }
        }
    }

    #[test]
    fn roundtrip_live_instrument_messages() {
        let events = vec![
            InstrumentNoteEvent {
                note: 0,
                offset_ms: 0,
            },
            InstrumentNoteEvent {
                note: 21,
                offset_ms: 249,
            },
        ];

        let bytes = serialize_client_msg(&ClientMessage::InstrumentNotes {
            events: events.clone(),
        })
        .unwrap();
        match deserialize_client_msg(&bytes).unwrap() {
            ClientMessage::InstrumentNotes { events: decoded } => assert_eq!(decoded, events),
            other => panic!("Wrong variant: {other:?}"),
        }

        let bytes = serialize_server_msg(&ServerMessage::PlayerInstrumentNotes {
            player_id: PlayerId::from(7),
            position: Position {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
            floor_level: -2,
            events: events.clone(),
        })
        .unwrap();
        match deserialize_server_msg(&bytes).unwrap() {
            ServerMessage::PlayerInstrumentNotes {
                player_id,
                position,
                floor_level,
                events: decoded,
            } => {
                assert_eq!(player_id, PlayerId::from(7));
                assert_eq!((position.x, position.y, position.z), (1.0, 2.0, 3.0));
                assert_eq!(floor_level, -2);
                assert_eq!(decoded, events);
            }
            other => panic!("Wrong variant: {other:?}"),
        }
    }

    #[test]
    fn roundtrip_server_message_with_hashmap() {
        let players = vec![Player {
            id: 1.into(),
            name: "Test".to_string(),
            position: Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            rotation: 0.0,
            level: 1,
            health: 10,
            max_health: 10,
            class: CharacterClass::Knight,
            gender: Gender::default(),
            appearance: Default::default(),
            is_official_npc: false,
            radiance_on: false,
            raging: false,
            floor_level: 0,
            object_type: None,
            gear: Default::default(),
            object_id: None,
            last_combat_at: 0,
            drank_at: 0,
            client_kind: Default::default(),
            mount: None,
            pet: None,
            ready_at: 0,
            invulnerable: false,
            invisible: false,
            max_health_bonus: 0,
            max_health_per_level: 0,
            temp_health: 0,
            wet: false,
            petrified: false,
            title: None,
            family: None,
            rank: None,
        }];
        // A monster with every Option None guards the wire format itself:
        // rmp_serde encodes structs as positional arrays, so any field that
        // fails to serialize (e.g. a future `skip_serializing_if`) shifts
        // the later fields and breaks this real serialize/deserialize path.
        let mut monsters = HashMap::new();
        monsters.insert(
            "m1".to_string(),
            Monster {
                id: "m1".to_string(),
                monster_type: "slime".to_string(),
                position: Position {
                    x: 1.0,
                    y: 0.0,
                    z: 1.0,
                },
                rotation: 0.0,
                state: MonsterState::Idle,
                health: 8,
                max_health: 8,
                floor_level: 0,
                level_override: None,
                aggressive: true,
                dormant: true,
                scale: None,
                lifecycle: MonsterLifecycle::Ambient,
                last_attack_at: 0,
                siege: None,
            },
        );
        let msg = ServerMessage::GameState {
            players,
            monsters,
            ground_items: Vec::new(),
            campfires: Vec::new(),
            stalls: Vec::new(),
            tip_hats: Vec::new(),
            meals: Vec::new(),
        };
        let bytes = serialize_server_msg(&msg).unwrap();
        let decoded = deserialize_server_msg(&bytes).unwrap();
        match decoded {
            ServerMessage::GameState {
                players, monsters, ..
            } => {
                assert_eq!(players.len(), 1);
                assert_eq!(players[0].id, PlayerId::from(1));
                let m = &monsters["m1"];
                assert_eq!(m.level_override, None);
                assert!(m.aggressive);
            }
            _ => panic!("Wrong variant"),
        }
    }

    const ALL_CLASSES: &[CharacterClass] = &[
        CharacterClass::Knight,
        CharacterClass::Barbarian,
        CharacterClass::Caveman,
        CharacterClass::Valkyrie,
        CharacterClass::Ranger,
        CharacterClass::Samurai,
        CharacterClass::Monk,
        CharacterClass::Priest,
        CharacterClass::Archaeologist,
        CharacterClass::Healer,
        CharacterClass::Rogue,
        CharacterClass::Wizard,
        CharacterClass::Tourist,
        CharacterClass::Bard,
        CharacterClass::Merchant,
        CharacterClass::Guard,
        CharacterClass::Maid,
    ];

    #[test]
    fn character_class_str_roundtrip() {
        for class in ALL_CLASSES {
            let s = class.as_str();
            let back: CharacterClass = s.parse().expect("parse should accept as_str output");
            assert_eq!(&back, class, "roundtrip failed for {s}");
        }
    }

    #[test]
    fn character_class_from_str_rejects_unknown() {
        assert!("".parse::<CharacterClass>().is_err());
        assert!("nonexistent".parse::<CharacterClass>().is_err());
        assert!("Knight".parse::<CharacterClass>().is_err());
    }

    #[test]
    fn only_operator_classes_are_unselectable() {
        for class in ALL_CLASSES {
            let expected = !matches!(
                class,
                CharacterClass::Merchant | CharacterClass::Guard | CharacterClass::Maid
            );
            assert_eq!(
                class.is_player_selectable(),
                expected,
                "{} selectability",
                class.as_str()
            );
        }
    }

    #[test]
    fn character_class_hit_die_is_valid_polyhedron() {
        for class in ALL_CLASSES {
            let d = class.hit_die();
            assert!(
                matches!(d, 4 | 6 | 8 | 10 | 12 | 20),
                "class {:?} has non-standard hit die d{}",
                class,
                d
            );
        }
    }

    #[test]
    fn stat_adjustments_sum_to_zero() {
        // Balanced classes: the six adjustments must net to zero so no class
        // gains or loses total stat points before the 72-rebalance step.
        for class in ALL_CLASSES {
            for gender in [Gender::Male, Gender::Female] {
                let adj = class.stat_adjustments(gender);
                let sum: i32 = adj.iter().map(|v| *v as i32).sum();
                assert_eq!(
                    sum, 0,
                    "class {:?} gender {:?} adjustments sum to {} (expected 0): {:?}",
                    class, gender, sum, adj
                );
            }
        }
    }

    #[test]
    fn stat_adjustments_gender_variants_differ_only_where_expected() {
        // Knight, Barbarian, and Caveman have gendered splits; all others ignore gender.
        let gendered = [
            CharacterClass::Knight,
            CharacterClass::Barbarian,
            CharacterClass::Caveman,
        ];
        for class in ALL_CLASSES {
            let male = class.stat_adjustments(Gender::Male);
            let female = class.stat_adjustments(Gender::Female);
            if gendered.contains(class) {
                assert_ne!(
                    male, female,
                    "class {:?} expected gendered adjustments",
                    class
                );
            } else {
                assert_eq!(
                    male, female,
                    "class {:?} should have identical adjustments for both genders",
                    class
                );
            }
        }
    }

    #[test]
    fn no_spawn_zone_contains_inside_and_boundary() {
        let zone = NoSpawnZone {
            min_x: -10.0,
            min_z: -5.0,
            max_x: 10.0,
            max_z: 5.0,
        };
        assert!(zone.contains(0.0, 0.0));
        assert!(zone.contains(-10.0, -5.0));
        assert!(zone.contains(10.0, 5.0));
        assert!(zone.contains(-10.0, 5.0));
        assert!(zone.contains(10.0, -5.0));
        assert!(!zone.contains(-10.1, 0.0));
        assert!(!zone.contains(10.1, 0.0));
        assert!(!zone.contains(0.0, -5.1));
        assert!(!zone.contains(0.0, 5.1));
    }

    #[test]
    fn no_spawn_zone_degenerate_point_zone() {
        // A zero-area zone still matches its single point.
        let zone = NoSpawnZone {
            min_x: 3.0,
            min_z: 7.0,
            max_x: 3.0,
            max_z: 7.0,
        };
        assert!(zone.contains(3.0, 7.0));
        assert!(!zone.contains(3.0001, 7.0));
    }

    #[test]
    fn roundtrip_all_server_messages() {
        let messages = vec![
            ServerMessage::AuthError {
                message: "bad".to_string(),
            },
            ServerMessage::PlayerLeft {
                player_id: 1.into(),
            },
            ServerMessage::PlayerDisappeared {
                player_id: 1.into(),
            },
            ServerMessage::MonsterDead {
                monster_id: "m1".to_string(),
                dropped_weapon_item_def_id: Some("goblin_sword".to_string()),
            },
            ServerMessage::PlayerAttacked {
                player_id: 1.into(),
                monster_id: "m1".to_string(),
                hit: true,
                roll: 18,
                damage: 5,
                critical: false,
                ammo_item_def_id: None,
                dagger_strike: None,
                charge: false,
                effective: false,
            },
            ServerMessage::EffectiveStatsUpdated {
                guard: 13,
                cha: 10,
                int: 11,
                max_hp_bonus: 0,
                critical_chance_percent: 10,
            },
            ServerMessage::Kicked {
                player_id: 1.into(),
                reason: "test".to_string(),
            },
            ServerMessage::ServerNotice {
                message: Some("restart soon".to_string()),
            },
            ServerMessage::ServerNotice { message: None },
            ServerMessage::ServerAnnouncement {
                message: "전부 재접속 부탁드립니다".to_string(),
            },
            ServerMessage::OperatorNotice {
                message: "fix your cache".to_string(),
            },
        ];
        for msg in messages {
            let bytes = serialize_server_msg(&msg).unwrap();
            let decoded = deserialize_server_msg(&bytes).unwrap();
            // Just verify it roundtrips without error
            assert!(!format!("{:?}", decoded).is_empty());
        }
    }

    #[test]
    fn retired_monster_control_requests_are_rejected() {
        for message in [
            serde_json::json!({"MonsterMove": {
                "monster_id": "m1", "position": {"x": 0, "y": 0, "z": 0},
                "rotation": 0, "state": "idle", "target_position": {"x": 0, "y": 0, "z": 0}
            }}),
            serde_json::json!({"MonsterAttack": {"monster_id": "m1", "target_player_id": 1}}),
        ] {
            let bytes = rmp_serde::to_vec(&message).unwrap();
            let error = deserialize_client_msg(&bytes).unwrap_err();
            assert!(error.to_string().contains("unknown variant"), "{error}");
        }
    }
}
