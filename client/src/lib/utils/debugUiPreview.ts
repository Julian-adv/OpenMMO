import { openBlessing } from '../stores/bookmarkStore'
import { openEstateChest } from '../stores/estateStorageStore'
import { receiveTrophyRecord, shownTrophy } from '../stores/estateTrophyStore'
import { mergerPledgeOpen } from '../stores/familyStore'
import { impoundSession } from '../stores/impoundStore'
import { closeInteractionWindows } from '../stores/interactionWindows'
import { landClaimDialog } from '../stores/landClaimStore'
import {
  maidRoster,
  UNIFORM_WARDROBE,
  uniformWardrobe,
  type UniformWardrobeItem,
} from '../stores/maidStore'
import { mailSession } from '../stores/mailStore'
import { noticeBoard } from '../stores/noticeBoardStore'
import {
  handlePawnshopPage,
  handlePawnshopState,
} from '../stores/pawnshopStore'
import { playerTrade } from '../stores/playerTradeStore'
import { salonSession } from '../stores/salonStore'
import { openStall } from '../stores/stallStore'
import { shopSession } from '../stores/tradeStore'
import { watchOffer, watchRack } from '../stores/watchDutyStore'

const PREVIEW_ID = -1
const SAMPLE_DATE = { year: 224, month: 2, day: 20, hour: 14, minute: 30 }

const uniformItems = (startId: number, defs: string[]): UniformWardrobeItem[] =>
  defs.map((item_def_id, i) => ({
    item_id: startId + i,
    item_def_id,
    enchant: 0,
    cape_color: null,
    cape_texture: null,
  }))

const PREVIEWS: Record<string, () => void> = {
  watch_offer: () =>
    watchOffer.set({
      npcPlayerId: PREVIEW_ID,
      sergeant: 'Osric',
      departsMinute: 18 * 60,
      wage: 20_000,
    }),
  watch_rack: () =>
    watchRack.set({
      objectId: PREVIEW_ID,
      onRack: ['watch_spear', 'watch_tabard', 'watch_shovel'],
      owed: ['watch_tabard'],
      returnable: true,
    }),
  maid_roster: () =>
    maidRoster.set({
      npcPlayerId: PREVIEW_ID,
      ownsEstate: true,
      intro: 'Warm soup served promptly.',
      entries: [
        {
          character_id: 1,
          name: 'Briony',
          level: 1,
          female: true,
          official: true,
          intro: '',
          record: {
            shifts: 3,
            served: 5,
            guests: 5,
            absent: 0,
            ended_by_owner: 0,
          },
          hired: null,
        },
        {
          character_id: 2,
          name: 'Fenna',
          level: 1,
          female: true,
          official: true,
          intro: '',
          record: {
            shifts: 1,
            served: 2,
            guests: 2,
            absent: 0,
            ended_by_owner: 0,
          },
          hired: 'Day',
        },
        {
          character_id: 3,
          name: 'SampleMaid',
          level: 12,
          female: true,
          official: false,
          intro: 'Night shift available.',
          record: {
            shifts: 4,
            served: 8,
            guests: 8,
            absent: 0,
            ended_by_owner: 0,
          },
          hired: null,
        },
      ],
      offers: [
        {
          offer_id: 1,
          estate_name: 'Alder Manor',
          owner_name: 'SampleLord',
          shift: 'Night',
          days: 3,
        },
      ],
      contracts: [
        {
          contract_id: 1,
          estate_name: 'Alder Manor',
          owner_name: 'SampleLord',
          maid_name: 'Briony',
          official: true,
          shift: 'Day',
          days: 3,
          shifts_done: 1,
          escrow: 40_000,
          paid: 20_000,
          as_owner: true,
        },
      ],
    }),
  uniform: () =>
    uniformWardrobe.set({
      wardrobe_id: PREVIEW_ID,
      estate_name: 'Alder Manor',
      available: uniformItems(9001, [
        'shopkeeper_top',
        'shopkeeper_pants',
        'shopkeeper_boots',
      ]),
      borrowed: uniformItems(9004, [
        'wool_cape',
        'shopkeeper_top',
        'shopkeeper_pants',
        'shopkeeper_boots',
        'guard_gloves',
        'blindfold',
      ]),
      returnable: true,
    }),
  storage: () =>
    openEstateChest.set({
      chest_id: PREVIEW_ID,
      item_def_id: 'storage_chest',
      revision: 1,
      max_weight: 200,
      can_deposit: true,
      can_withdraw: true,
      family: false,
      items: [
        {
          instance_id: 9101,
          item_def_id: 'healing_potion',
          quantity: 12,
          enchant: 0,
        },
        {
          instance_id: 9102,
          item_def_id: 'iron_sword',
          quantity: 1,
          enchant: 3,
        },
      ],
    }),
  wardrobe: () =>
    openEstateChest.set({
      chest_id: PREVIEW_ID,
      item_def_id: UNIFORM_WARDROBE,
      revision: 1,
      max_weight: 100,
      can_deposit: true,
      can_withdraw: true,
      family: false,
      items: [
        {
          instance_id: 9201,
          item_def_id: 'shopkeeper_top',
          quantity: 1,
          enchant: 0,
        },
        {
          instance_id: 9202,
          item_def_id: 'shopkeeper_pants',
          quantity: 1,
          enchant: 0,
        },
        {
          instance_id: 9203,
          item_def_id: 'shopkeeper_boots',
          quantity: 1,
          enchant: 0,
        },
      ],
    }),
  shop: () =>
    shopSession.set({
      merchantPlayerId: PREVIEW_ID,
      merchantName: 'Rica',
      catalog: ['healing_potion', 'bread', 'iron_sword', 'scroll_of_return'],
      sellRatePercent: 50,
      priceIndexPercent: 100,
      wishlist: [],
      stock: [],
      buyback: [],
    }),
  player_trade: () =>
    playerTrade.set({
      revision: 1,
      you: {
        player_id: PREVIEW_ID,
        name: 'You',
        items: [
          {
            instance_id: 9301,
            item_def_id: 'iron_sword',
            quantity: 1,
            enchant: 2,
          },
        ],
        copper: 5000,
        locked: false,
        confirmed: false,
      },
      them: {
        player_id: PREVIEW_ID,
        name: 'Trader',
        items: [
          {
            instance_id: 9302,
            item_def_id: 'healing_potion',
            quantity: 10,
            enchant: 0,
          },
        ],
        copper: 12000,
        locked: true,
        confirmed: false,
      },
    }),
  stall: () =>
    openStall.set({
      stall_id: PREVIEW_ID,
      owner_name: 'Merchant',
      sign: 'Fresh Potions & Gear',
      owned: false,
      listings: [
        {
          instance_id: 9401,
          item_def_id: 'healing_potion',
          quantity: 5,
          enchant: 0,
          unit_price: 250,
        },
        {
          instance_id: 9402,
          item_def_id: 'iron_sword',
          quantity: 1,
          enchant: 4,
          unit_price: 15000,
        },
      ],
      buy_orders: [
        {
          order_id: 1,
          item_def_id: 'bread',
          quantity: 10,
          enchant: 0,
          unit_price: 120,
        },
      ],
    }),
  pawnshop: () => {
    const listing = {
      id: 1,
      item_def_id: 'iron_sword',
      quantity: 1,
      enchant: 4,
      price: 15_000,
      tax: 675,
      seller_name: 'Merchant',
      secs_left: 500_000,
      own: true,
    }
    handlePawnshopState({
      npc_player_id: PREVIEW_ID,
      terms: {
        max_listings: 15,
        listing_days: 7,
        tax_percent: 5,
        listing_fee_bps: 50,
        max_price: 10_000_000_000,
      },
      listings: [
        listing,
        {
          ...listing,
          id: 2,
          item_def_id: 'healing_potion',
          quantity: 5,
          enchant: 0,
          price: 2_500,
          tax: 113,
          secs_left: 0,
        },
      ],
      sales: [
        {
          item_def_id: 'bread',
          quantity: 10,
          enchant: 0,
          price: 1_200,
          tax: 54,
        },
      ],
      proceeds: 1_146,
    })
    handlePawnshopPage({
      listings: [
        { ...listing, id: 3, own: false },
        {
          ...listing,
          id: 4,
          item_def_id: 'healing_potion',
          quantity: 20,
          enchant: 0,
          price: 9_000,
          tax: 405,
          seller_name: 'Trader',
          secs_left: 5_000,
          own: false,
        },
        listing,
      ],
      page: 0,
      total: 3,
    })
  },
  impound: () =>
    impoundSession.set({
      npcPlayerId: PREVIEW_ID,
      items: [
        {
          item_def_id: 'storage_chest',
          quantity: 1,
          fee: 10_000,
          enchant: 0,
        },
        { item_def_id: 'healing_potion', quantity: 5, fee: 500, enchant: 0 },
      ],
      error: null,
      pending: false,
      reclaimed: false,
    }),
  bless: () => openBlessing(PREVIEW_ID),
  salon: () =>
    salonSession.set({
      npcPlayerId: PREVIEW_ID,
      pending: false,
      error: null,
      paid: null,
    }),
  mail: () =>
    mailSession.set({
      mailbox: { Village: { object_id: PREVIEW_ID } },
      view: { kind: 'list' },
      letters: [
        {
          id: 1,
          sender: 'Hortensia',
          excerpt: 'Welcome to the hiring office. Your shift starts soon.',
          written_at: SAMPLE_DATE,
          read: false,
        },
        {
          id: 2,
          sender: 'Karl',
          excerpt: 'Your patrol wage has been settled.',
          written_at: SAMPLE_DATE,
          read: true,
        },
      ],
      notice: null,
      pending: false,
    }),
  board: () =>
    noticeBoard.set({
      board: { Village: { object_id: PREVIEW_ID } },
      view: { kind: 'list' },
      posts: [
        {
          id: 1,
          title: 'Recruiting Night Shift Maid',
          excerpt: 'Uniform wardrobe stocked at Alder Manor.',
          author: 'SampleLord',
          written_at: SAMPLE_DATE,
          comment_count: 2,
          x: 250,
          y: 300,
          expired: false,
          mine: false,
        },
        {
          id: 2,
          title: 'Buying Iron Ore',
          excerpt: 'Paying fair prices at the east stall.',
          author: 'Blacksmith',
          written_at: SAMPLE_DATE,
          comment_count: 0,
          x: 680,
          y: 420,
          expired: false,
          mine: true,
        },
      ],
      refusal: null,
      pending: false,
    }),
  trophy: () => {
    receiveTrophyRecord(PREVIEW_ID, {
      summoner: 'SampleLord',
      defended_on: { year: 224, month: 2, day: 20 },
      defenders: ['SampleLord', 'Briony', 'Osric'],
    })
    shownTrophy.set({ itemId: PREVIEW_ID, itemDefId: 'trophy_orc_axes' })
  },
  land_claim: () =>
    landClaimDialog.set({
      instance_id: PREVIEW_ID,
      tile_x: -10,
      tile_z: 40,
      quadrant: 0,
      status: 'confirm',
    }),
  merger: () => mergerPledgeOpen.set(true),
}

const ALIASES: Record<string, string> = {
  maid: 'maid_roster',
  watch: 'watch_offer',
  rack: 'watch_rack',
  trade: 'player_trade',
}

export const DEBUG_UI_NAMES = Object.keys(PREVIEWS).sort()

export function runDebugUiCommand(args: string): string {
  const raw = args.trim().toLowerCase()
  if (!raw || raw === 'list' || raw === 'help') {
    return `/debug <name|close>: ${DEBUG_UI_NAMES.join(', ')}`
  }
  if (raw === 'close') {
    closeInteractionWindows()
    return 'Closed debug UI previews.'
  }
  const key = ALIASES[raw] ?? raw
  const open = PREVIEWS[key]
  if (!open) {
    return `Unknown debug UI "${raw}". Available: ${DEBUG_UI_NAMES.join(', ')}, close`
  }
  closeInteractionWindows()
  open()
  return `Opened debug UI: ${key}`
}
