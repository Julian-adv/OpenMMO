import type { PawnSort } from '../stores/pawnshopStore'
import type { RespawnPlace, ShelterAccess } from '../stores/respawnStore'
import type { MailboxRef } from '../stores/mailStore'
import type { NoticeBoardRef } from '../stores/noticeBoardStore'
import type { FamilyMergeTerms } from '../stores/familyStore'
import type { Emblem } from '../utils/familyEmblem'
import type { AbilityId } from '../data/abilities'
import type { MonsterData } from '../types/Monster'
import type { ClientEnvReport } from '../utils/clientEnvReport'
import type { FenceEdge } from '../terrain/fenceEdges'
import type { LandscapingTool } from '../terrain/landscaping'
import type { SeasonSchedule } from '../utils/seasonDates'

export type Position = {
  x: number
  y: number
  z: number
}

export type CharacterClass =
  | 'knight'
  | 'barbarian'
  | 'rogue'
  | 'caveman'
  | 'valkyrie'
  | 'ranger'
  | 'priest'
  | 'bard'
  | 'merchant'
  | 'guard'
  | 'maid'

export type Gender = 'male' | 'female'

export type CharacterAppearance = {
  face:
    | 'default'
    | 'rugged'
    | 'ranger'
    | 'custom'
    | 'elegant'
    | 'mature'
    | 'brigid'
  hair:
    | 'crop'
    | 'wavy_bone'
    | 'ranger'
    | 'none'
    | 'bob'
    | 'long'
    | 'ponytail'
    | 'long_bangs'
    | 'long_wavy'
    | 'twintail'
  hair_color?: string
  hair_color_original?: boolean
  eye_color?: string
  eye_color_original?: boolean
}

/** Someone turned to stone on a dungeon floor (shared `StatueView`). */
export type ServerStatue = {
  id: number
  name?: string | null
  look: ServerPlayer
  year: number
  month: number
  day: number
}

export type ServerPlayer = {
  id: number
  name: string
  position: Position
  rotation: number
  level: number
  health: number
  max_health: number
  class: CharacterClass
  gender: Gender
  appearance?: CharacterAppearance
  is_official_npc: boolean
  mount?: MountKind | null
  pet?: Pet | null
  radiance_on?: boolean
  raging?: boolean
  floor_level: number
  object_type?: string
  /** Placement id of the occupied chair/bed (v47); absent for emotes. */
  object_id?: number | null
  gear: VisibleEquipment
  /** Carrying the `wet` soaking — drives the footprint trail (doc/DEBUFF.md). */
  wet?: boolean
  /** Turned to stone by a boss skill (doc/DEBUFF.md `petrifies`). */
  petrified?: boolean
  /** Shown title id (doc/TITLES.md). */
  title?: string | null
  family?: string | null
  /** An official NPC's rank id (`rank.<id>`), shown where a family name would be. */
  rank?: string | null
}

export type ServerMonster = {
  id: string
  monster_type: string
  position: Position
  rotation: number
  state: MonsterData['state']
  health: number
  max_health: number
  /** 0 = overworld, 1..3 housing floors, negative = dungeon depth. Always
   *  sent by the server (shared Monster::floor_level). */
  floor_level: number
  /** Attacks on sight. */
  aggressive?: boolean
  /** Stands as stone until a player comes close or strikes it. */
  dormant?: boolean
  /** Model scale on top of its type's. */
  scale?: number | null
}

export type AccountCharacter = {
  deletion_due_at?: number | null
  id: number
  name: string
  created_at: number
  level: number
  xp: number
  max_hp: number
  attributes: CharacterAttributes
  class: CharacterClass
  gender: Gender
  appearance?: CharacterAppearance
  equipment?: VisibleEquipment
  titles?: string[]
  active_title?: string | null
  family?: string | null
  /** The family's label for this character's rank, such as 가주. */
  family_rank?: string | null
}

export const ARMOR_SLOTS = ['head', 'chest', 'pants', 'boots', 'hands'] as const

export type ArmorEquipment = Partial<
  Record<(typeof ARMOR_SLOTS)[number], string | null>
>

/** Equipped item def ids others see: character select and `Player.gear`. */
export type VisibleEquipment = {
  armor?: ArmorEquipment
  main_hand?: string | null
  off_hand?: string | null
  back?: string | null
  /** Dye on the worn cape, so a dyed cape looks dyed at character select. */
  back_color?: string | null
  /** Content hash of the print on it, for the same reason. */
  back_texture?: string | null
}

export type CharacterAttributes = {
  str: number
  dex: number
  con: number
  int: number
  wis: number
  cha: number
  guard: number
}

export type CharacterRollResult = {
  attributes: CharacterAttributes
  maxHp: number
}

export type RollCharacterStatsResult =
  | {
      ok: true
      attributes: CharacterAttributes
      maxHp: number
    }
  | {
      ok: false
      message: string
    }

// Serde externally tagged enum shapes
export type ClientMessage =
  | {
      PlayerMoveGoal: MoveGoal & { client_position: [number, number] | null }
    }
  | { PlayerMoveStop: { request_id: number } }
  | { PlayerMoveDirection: MoveDirection }
  | { PlayerFace: { rotation: number } }
  | {
      ClientInfo: {
        protocol_version: number
        client_kind: string
        client_version: string
      }
    }
  | {
      Authenticate: {
        google_id_token: string
      }
    }
  | {
      WatchAccount: {
        google_id_token: string
      }
    }
  | 'WatchPlaying'
  | {
      WatchMarker: {
        x: number
        y: number
        z: number
        floor_level: number
      }
    }
  | {
      WatchCamera: {
        yaw: number
      }
    }
  | {
      CreateCharacter: {
        character_name: string
        character_class: CharacterClass
        gender: Gender
        appearance?: CharacterAppearance
      }
    }
  | { DeleteCharacter: { character_id: number; confirm_name: string } }
  | { CancelCharacterDeletion: { character_id: number } }
  | { RenameCharacter: { character_id: number; new_name: string } }
  | { RollCharacterStats: { character_class: CharacterClass; gender: Gender } }
  | { EnterGame: { character_id: number } }
  | 'WorldReady'
  | { ChatMessage: { message: string } }
  | {
      StartPlayerAttack: {
        monster_id: string
        dagger_skill: boolean
        request_id: number
      }
    }
  | { StopPlayerAttack: { request_id: number } }
  | { SetPlayerAttackSkill: { request_id: number; dagger_skill: boolean } }
  | {
      UseAbility: {
        ability: AbilityId
        monster_id: string | null
        target_player_id: number | null
      }
    }
  | { RequestRespawn: { place: RespawnPlace } }
  | 'RequestRespawnOptions'
  | { SetShelterAccess: { furniture_id: number; access: ShelterAccess } }
  | { FishingCast: { position: Position } }
  | { FishingRespond: { action: FishingAction } }
  | 'FishingStop'
  | 'StartInstrument'
  | { InstrumentNotes: { events: InstrumentNoteWireEvent[] } }
  | { JoinDance: { target_id: number } }
  | { PlayerTradeRequest: { target_name: string } }
  | { OpenStall: { stall_id: number } }
  | 'CloseStall'
  | { SetStallSign: { sign: string } }
  | {
      ListStallItem: {
        instance_id: number
        quantity: number
        unit_price: number
      }
    }
  | { UnlistStallItem: { instance_id: number } }
  | { BuyFromStall: { stall_id: number; lines: StallBuyLine[] } }
  | {
      SetStallBuyOrder: {
        item_def_id: string
        quantity: number
        enchant: number
        unit_price: number
      }
    }
  | { RemoveStallBuyOrder: { order_id: number } }
  | {
      SellToStall: {
        stall_id: number
        order_id: number
        instance_id: number
        quantity: number
      }
    }
  | { PlayerTradeRespond: { requester_id: number; accept: boolean } }
  | {
      PlayerTradeSetOffer: {
        items: { instance_id: number; quantity: number }[]
        copper: number
      }
    }
  | { PlayerTradeLock: { revision: number } }
  | 'PlayerTradeUnlock'
  | { PlayerTradeConfirm: { revision: number } }
  | 'PlayerTradeCancel'
  | { PartyInvite: { target_name: string } }
  | { PartyRespond: { inviter_id: number; accept: boolean } }
  | { PartySummonRespond: { caster_id: number; accept: boolean } }
  | 'PartyLeave'
  | { PartyKick: { target_id: number } }
  | { PartyPromote: { target_id: number } }
  | { PartySetLoot: { shared: boolean } }
  | { PartyChat: { message: string } }
  | { FamilyChat: { message: string } }
  | 'RequestFamilyStorageLog'
  | { SetFamilyEmblem: { texture: string | null; color: string | null } }
  | { SetFamilyCapeEmblem: { show: boolean } }
  | { SetFamilySeat: { estate_id: number } }
  | {
      ProposeFamilyMerge: {
        head_name: string
        terms: FamilyMergeTerms
      }
    }
  | { RespondFamilyMerge: { proposer_id: number; accept: boolean } }
  | { ConfirmFamilyMerge: { accept: boolean } }
  | { InspectFamilyEmblem: { player_name: string } }
  | 'RequestPartyPositions'
  | { FriendRespond: { requester_id: number; accept: boolean } }
  | { FriendRemove: { name: string } }
  | { CreateFamily: { merchant_player_id: number; name: string } }
  | { InviteToFamily: { name: string } }
  | { RespondFamilyInvite: { inviter_id: number; accept: boolean } }
  | 'LeaveFamily'
  | { DissolveFamily: { merchant_player_id: number } }
  | { KickFamilyMember: { character_id: number } }
  | { SetFamilyMemberRank: { character_id: number; rank: number } }
  | { TransferFamilyHead: { character_id: number } }
  | 'ClaimFamilyHead'
  | { SetFamilyRank: { rank: number; label: string; permissions: number } }
  | { RenameFamily: { merchant_player_id: number; name: string } }
  | { AttachEstateToFamily: { attach: boolean } }
  | { DepositFamilyEstate: { estate_id: number; amount: number } }
  | 'RequestFriendsOnline'
  | { OpenDungeonChest: { entrance_id: string } }
  | {
      BreakDungeonProp: { entrance_id: string; depth: number; prop_id: number }
    }
  | {
      OpenDungeonProp: { entrance_id: string; depth: number; prop_id: number }
    }
  | {
      MineDungeonProp: { entrance_id: string; depth: number; prop_id: number }
    }
  | {
      PushDungeonCart: { entrance_id: string; depth: number; prop_id: number }
    }
  | {
      PullDungeonLift: { entrance_id: string; depth: number }
    }
  | {
      UseDungeonCrystal: { entrance_id: string; depth: number }
    }
  | { DebugTeleport: { position: Position } }
  | { DebugDropItem: { item_def_id: string } }
  | { DebugSetTime: { hour: number; minute: number } }
  | { DebugPreviewUi: { name: string } }
  | { DebugResetDungeonProps: { entrance_id: string } }
  | 'QuerySeasonalEvents'
  | { SetSeasonalEvent: { event: string; schedule: SeasonSchedule } }
  | { SetActiveTitle: { title: string | null } }
  | { ToggleDoor: { door: string } }
  | { InteractObject: { object_type: string; object_id: number } }
  | { InspectAltar: { object_id: number } }
  | { OfferAtAltar: { object_id: number } }
  | { OpenNoticeBoard: { board: NoticeBoardRef } }
  | { ReadNoticePost: { board: NoticeBoardRef; post_id: number } }
  | {
      WriteNoticePost: {
        board: NoticeBoardRef
        title: string
        body: string
        image: string | null
        position: [number, number] | null
      }
    }
  | { PeekNoticeBoard: { board: NoticeBoardRef } }
  | { OpenMailbox: { mailbox: MailboxRef } }
  | { ReadMail: { mailbox: MailboxRef; letter_id: number } }
  | { SendMail: { mailbox: MailboxRef; recipient: string; body: string } }
  | { DeleteMail: { mailbox: MailboxRef; letter_id: number } }
  | {
      WriteNoticeComment: {
        board: NoticeBoardRef
        post_id: number
        body: string
      }
    }
  | { RemoveNoticePost: { board: NoticeBoardRef; post_id: number } }
  | 'StopInteraction'
  | 'Heartbeat'
  | 'ResyncWorld'
  | { EquipItem: { instance_id: number } }
  | { SelectAmmo: { item_def_id: string | null } }
  | { UnequipItem: { slot: EquipSlot } }
  | { SetItemLocked: { instance_id: number; locked: boolean } }
  | { DropItems: { items: BagLineItem[] } }
  | 'PickupStarted'
  | { PickupItem: { instance_id: number } }
  | 'PickupNearbyItems'
  | { OpenBundle: { bundle_id: number } }
  | { CloseBundle: { bundle_id: number } }
  | {
      TakeFromBundle: {
        bundle_id: number
        version: number
        items: BagLineItem[] | null
      }
    }
  | { UseItem: { instance_id: number } }
  | { SaveBookmark: { name: string } }
  | { RenameBookmark: { id: number; name: string } }
  | { DeleteBookmark: { id: number } }
  | { TeleportToBookmark: { instance_id: number; bookmark_id: number } }
  | { SummonPartyMember: { instance_id: number; member_id: number } }
  | { AskBlessing: { npc_player_id: number } }
  | { BlessScrolls: { npc_player_id: number; quantity: number } }
  | {
      PlaceHouse: {
        instance_id: number
        origin: Position
        quarter_turns: number
      }
    }
  | { RemoveHouse: { house_id: string } }
  | { EditFence: { edge: FenceEdge; place: boolean } }
  | {
      StartLandscapingMode: {
        tool: LandscapingTool
      }
    }
  | {
      EditLandscape: {
        stroke: import('../terrain/landscaping').LandscapingStroke
      }
    }
  | {
      PlaceEstateChest: {
        instance_id: number
        position: Position
        rotation_deg: number
        floor_level: number
      }
    }
  | { OpenEstateChest: { chest_id: number } }
  | { StartEstateFurnitureMove: { furniture_id: number } }
  | {
      MoveEstateFurniture: {
        furniture_id: number
        expected_revision: number
        position: Position
        rotation_deg: number
        floor_level: number
      }
    }
  | { SetEstateFurnitureText: { furniture_id: number; text: string } }
  | { SelectFurnitureDisplay: { display_id: number } }
  | {
      CheckoutFurniture: {
        items: { display_id: number; quantity: number }[]
        expected_gold: number
        expected_total: number
      }
    }
  | {
      TransferEstateItems: {
        chest_id: number
        deposits: BagLineItem[]
        withdrawals: BagLineItem[]
        expected_revision: number
      }
    }
  | { RecoverEstateChest: { chest_id: number } }
  | { ViewEstateTrophy: { item_id: number } }
  | { LandAccount: { merchant_player_id: number } }
  | { ImpoundQuery: { npc_player_id: number } }
  | { ImpoundReclaim: { npc_player_id: number } }
  | { WatchShiftVisit: { npc_player_id: number } }
  | { WatchToolUse: { tool: 'spear' | 'shovel' } }
  | { WatchShiftAccept: { npc_player_id: number; sergeant: string } }
  | { WatchRackOpen: { object_id: number } }
  | {
      WatchRackMove: {
        object_id: number
        item_def_id: string
        take: boolean
        equip: boolean
      }
    }
  | { WatchRackSettle: { object_id: number } }
  | 'WatchShiftQuit'
  | { OrderInnMeal: { npc_player_id: number; item_def_id: string } }
  | { ViewInnBill: { npc_player_id: number } }
  | { PayInnBill: { npc_player_id: number } }
  | { MaidDeskVisit: { npc_player_id: number } }
  | { MaidApply: { npc_player_id: number; intro: string } }
  | 'MaidWithdraw'
  | {
      MaidOffer: {
        npc_player_id: number
        maid_character_id: number
        shift: 'Day' | 'Night'
        days: number
      }
    }
  | {
      MaidOfferRespond: {
        npc_player_id: number
        offer_id: number
        accept: boolean
      }
    }
  | { MaidEndContract: { contract_id: number } }
  | { TakeMaidSoup: { furniture_id: number } }
  | { UniformWardrobeOpen: { wardrobe_id: number } }
  | {
      UniformWardrobeMove: {
        wardrobe_id: number
        item_id: number
        take: boolean
        equip: boolean
      }
    }
  | { UniformWardrobeUse: { wardrobe_id: number } }
  | { MercenaryDeskVisit: { npc_player_id: number } }
  | {
      MercenaryApply: {
        npc_player_id: number
        hourly_rate: number
        intro: string
      }
    }
  | 'MercenaryWithdraw'
  | {
      MercenaryOffer: {
        npc_player_id: number
        mercenary_character_id: number
      }
    }
  | {
      MercenaryOfferRespond: {
        offer_id: number
        accept: boolean
      }
    }
  | { MercenaryEndContract: { contract_id: number } }
  | {
      MercenarySetStance: {
        contract_id: number
        stance: 'guard' | 'aggressive' | 'follow'
      }
    }
  | { ServeMeal: { seat_object_id: number; item_def_id: string } }
  | {
      ChangeAppearance: {
        npc_player_id: number
        appearance: CharacterAppearance
      }
    }
  | { OpenPawnshop: { npc_player_id: number } }
  | {
      BrowsePawnshop: {
        npc_player_id: number
        item_def_ids: string[]
        sort: PawnSort
        page: number
      }
    }
  | {
      ListPawnItem: {
        npc_player_id: number
        instance_id: number
        quantity: number
        price: number
      }
    }
  | {
      BuyPawnItem: {
        npc_player_id: number
        listing_id: number
        price: number
      }
    }
  | { WithdrawPawnItem: { npc_player_id: number; listing_id: number } }
  | { CollectPawnProceeds: { npc_player_id: number } }
  | { LandDeposit: { merchant_player_id: number; amount: number } }
  | { LandWithdraw: { merchant_player_id: number; amount: number } }
  | {
      UseLandDocument: {
        instance_id: number
        tile_x: number
        tile_z: number
        quadrant: number
      }
    }
  | { DyeCape: { instance_id: number; color: string } }
  | { ApplyCapeTexture: { instance_id: number; texture: string } }
  | { ReportCapeTexture: { player_id: number } }
  | { TipHat: { hat_id: number; amount: number; song: string | null } }
  | { EatMeal: { meal_id: number } }
  | { OpenShop: { merchant_player_id: number } }
  | { CloseShop: { merchant_player_id: number } }
  | { DeclineTrade: { merchant_player_id: number } }
  | { BuyItem: { merchant_player_id: number; item_def_id: string } }
  | { SellItem: { merchant_player_id: number; instance_id: number } }
  | { BuybackItem: { merchant_player_id: number; entry_id: number } }
  | { BuyItems: { merchant_player_id: number; items: TradeLineItem[] } }
  | { SellItems: { merchant_player_id: number; items: BagLineItem[] } }
  | { BuybackItems: { merchant_player_id: number; entry_ids: number[] } }
  | { EnvReport: ClientEnvReport }

export type InstrumentNoteWireEvent = {
  note: number
  offset_ms: number
}

/** One line of a batched `BuyItems` request: buy `qty` units of one item def. */
export type TradeLineItem = {
  item_def_id: string
  qty: number
}

/** One line of a batched `SellItems`/`DropItems` request: act on `qty` units
 *  of one bag stack. */
export type BagLineItem = {
  instance_id: number
  qty: number
}

export type EquipSlot =
  | 'head'
  | 'main_hand'
  | 'off_hand'
  | 'chest'
  | 'ear'
  | 'neck'
  | 'belt'
  | 'pants'
  | 'boots'
  | 'ring'
  | 'ring_left'
  | 'hands'
  | 'back'
  | 'shirt'

export type ItemInstance = {
  locked?: boolean
  lent?: boolean
  instance_id: number
  item_def_id: string
  quantity: number
  /** Weapon enchantment level (+N to attack and damage rolls). */
  enchant: number
  /** Dye on this cape (`#rrggbb`), overriding the def's `capeColor`. */
  cape_color?: string | null
  /** Content hash of the print on this cape. */
  cape_texture?: string | null
}

export type PlayerInventory = {
  bag: ItemInstance[]
  equipped: Partial<Record<EquipSlot, ItemInstance>>
  /** Which bag stack the next shot draws from. Ammunition is stackable and
   *  so cannot sit in an equip slot; this names the pile instead. */
  active_ammo?: string | null
}

export type EstateChest = {
  id: number
  estate_id: number
  owner_id: number
  item_def_id: string
  position: Position
  rotation_deg: number
  floor_level: number
  overdue: boolean
  revision: number
  text?: string | null
  /** The family that family furniture belongs to. */
  family_id?: number | null
  /** What a family banner shows while its estate stays with its family. */
  emblem?: Emblem | null
  /** The lasting id of the item that was placed. */
  item_id?: number | null
  /** Who may wake on it, for an aid cot. */
  shelter?: ShelterAccess | null
}

/** The defense behind one wall trophy. */
export type EstateTrophyRecord = {
  summoner: string
  defended_on: { year: number; month: number; day: number }
  defenders: string[]
}

export type EstateChestState = {
  chest_id: number
  item_def_id: string
  revision: number
  max_weight: number
  can_deposit: boolean
  can_withdraw: boolean
  /** A family chest: deposits and withdrawals follow the viewer's rank. */
  family: boolean
  items: ItemInstance[]
}

/** Trained-skill ids (shared `SkillId` wire strings). */
export type SkillId = 'fishing' | 'telepathy'

/** Shared `MountKind` wire strings (`Player::mount`). */
export type MountKind = 'horse' | 'rowboat'

/** Shared `PetKind` wire strings (`Player::pet`). */
export const PET_KINDS = ['puppy', 'kitten', 'crow'] as const
export type PetKind = (typeof PET_KINDS)[number]
export type Pet = {
  kind: PetKind
  name: string
  satiety: number
  hungry_seconds: number
}
export function petHungerKey(pet: Pet) {
  return pet.satiety <= 60 ? 'hunger.hungry' : null
}

export type ShelterState = {
  pet: Pet | null
  boarded: boolean
  affinity: number[]
  fed_kind: PetKind | null
}

/** Shared `FishingAction` wire strings (`ClientMessage::FishingRespond`).
 *  `hook` answers a bite; the rest are held stances during the fight. */
export type FishingAction = 'hook' | 'reel' | 'giveline' | 'hold'

/** Shared `FishState` wire strings (`ServerMessage::FishingFight`). */
export type FishState = 'running' | 'resting' | 'exhausted'

/** Shared `FishingOutcome` (`ServerMessage::FishingEnded`), in its
 *  externally-tagged serde shape. */
export type FishingOutcome =
  | {
      Caught: {
        item_def_id: string
        size_cm: number
        trophy: boolean
      }
    }
  | {
      Escaped:
        | 'TooEarly'
        | 'MissedBite'
        | 'NotHooked'
        | 'LineSnapped'
        | 'LooseLine'
        | 'TimedOut'
        | 'NoFish'
    }
  | 'Aborted'

export type Skills = {
  learned: SkillId[]
}

export type ServerGroundItem = {
  instance_id: number
  item_def_id: string
  position: Position
  floor_level: number
  /** Units in the pile; only stackable defs ever exceed 1. */
  quantity: number
  /** Carries a dropped weapon's enchantment across the drop/pickup cycle. */
  enchant: number
  /** The player who put it there, if one did; null for loot and world drops. */
  dropped_by: number | null
  /** Who alone may pick it up until GroundItemClaimEnded. */
  claimed_by: number | null
}

export type PlayerInteraction = {
  player_id: number
  object_type: string | null
  object_id: number | null
  position: Position
  rotation: number
  floor_level: number
}

export type ServerCampfire = {
  id: number
  position: Position
  floor_level: number
}

export type ServerStall = {
  id: number
  owner: number
  position: Position
  rotation: number
  floor_level: number
  owner_name: string
  /** Blank when the owner set none, is muted, or is blocked by the viewer. */
  sign: string
}

export type StallListing = {
  instance_id: number
  item_def_id: string
  quantity: number
  enchant: number
  unit_price: number
}

export type StallBuyLine = {
  instance_id: number
  quantity: number
}

export type StallBuyOrder = {
  order_id: number
  item_def_id: string
  quantity: number
  enchant: number
  unit_price: number
}

export type StallState = {
  stall_id: number
  owner_name: string
  sign: string
  listings: StallListing[]
  owned: boolean
  buy_orders: StallBuyOrder[]
}

export type ServerTipHat = {
  id: number
  owner: number
  owner_name: string
  position: Position
  rotation: number
  floor_level: number
  accepts_song_requests: boolean
}

/** Where an XpGained change came from. */
export type XpSource =
  | { Kill: { monster_id: string } }
  | 'DeathPenalty'
  | 'InnRecovery'

/** A dish the inn maid set in front of a seated or bedded guest. */
export type ServerMeal = {
  id: number
  item_def_id: string
  seat_object_id: number
  seat_kind: string
  for_player: number
  position: Position
  rotation: number
  floor_level: number
  eaten: boolean
}

export type AuthSuccessPayload = {
  accountName: string
  characters: AccountCharacter[]
  /** The account's character in the world, played from another connection. */
  playing: string | null
}

export type MoveGoal = {
  request_id: number
  x: number
  z: number
  /** Clicked height, naming the goal's storey; null keeps the mover's floor. */
  y: number | null
  sprinting: boolean
  stop_at_entrance?: boolean
  chase_monster_id?: string | null
  stop_range?: number | null
}
export type MoveDirection = {
  request_id: number
  rotation: number
  forward: number
  turn: number
  sprinting: boolean
}
export type MoveWaypoint = {
  position: Position
  floor_level: number
  rotation?: number | null
  travel_seconds?: number | null
}
export type MoveStatus =
  | 'searching'
  | 'moving'
  | 'arrived'
  | 'partial'
  | 'blocked'
  | 'stopped'
  | 'rejected'
  | 'busy'
  | 'map_changed'
  | 'node_limit'
export type MovePath = {
  request_id: number
  server_time_ms: number
  position: Position
  rotation: number
  floor_level: number
  waypoints: MoveWaypoint[]
  speed: number
  termination: 'reached' | 'unreachable' | 'node_limit'
}
/** Valhalla Charge: the server already has the charger at `position`. */
export type PlayerCharge = {
  player_id: number
  monster_id: string
  from: Position
  position: Position
  rotation: number
  floor_level: number
  duration_ms: number
}
export type MoveProgress = {
  request_id: number
  server_time_ms: number
  position: Position
  rotation: number
  floor_level: number
  next_waypoint: number
  speed: number
  status: MoveStatus
}
