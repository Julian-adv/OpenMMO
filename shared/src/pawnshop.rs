//! Consignment pawnshop: goods sell while their owner is offline (doc/PAWNSHOP.md).

use serde::{Deserialize, Serialize};

/// Registry id of the NPC who runs the pawnshop.
pub const PAWNBROKER: &str = "pawnbroker";
pub const PAWN_PAGE_SIZE: u32 = 20;
/// Item kinds one browse may filter by.
pub const PAWN_FILTER_MAX: usize = 64;
/// Uncollected sales listed in `PawnshopState`; the proceeds cover all of them.
pub const PAWN_SALES_SHOWN: usize = 50;
/// 1,000,000 gold for one lot.
pub const PAWN_MAX_PRICE: i64 = 10_000_000_000;

/// The shop's rules, sent with its state so clients hold no copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PawnTerms {
    /// Lots one account may have at the shop, expired ones included.
    pub max_listings: u32,
    /// Real days a lot stays for sale.
    pub listing_days: u32,
    pub tax_percent: u32,
    pub max_price: i64,
}

/// Tax on a sale, rounded down; the seller keeps the rest.
pub fn pawn_tax(price: i64, tax_percent: u32) -> i64 {
    let percent = i64::from(tax_percent);
    price / 100 * percent + price % 100 * percent / 100
}

/// One lot: `quantity` units sold together at `price`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PawnListing {
    pub id: i64,
    pub item_def_id: String,
    pub quantity: u32,
    pub enchant: i32,
    pub cape_color: Option<String>,
    pub cape_texture: Option<String>,
    pub price: i64,
    /// Taken out of `price` when it sells, fixed when it was listed.
    pub tax: i64,
    pub seller_name: String,
    /// Seconds left for sale; 0 once expired.
    pub secs_left: i64,
    /// Listed by the viewer's own account.
    pub own: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PawnSale {
    pub item_def_id: String,
    pub quantity: u32,
    pub enchant: i32,
    pub price: i64,
    pub tax: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PawnSort {
    #[default]
    Newest,
    PriceAsc,
    PriceDesc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PawnAction {
    Listed,
    Bought,
    Withdrawn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PawnRefusal {
    TooFar,
    Asleep,
    Defeated,
    Trading,
    NotAllowed,
    BadPrice,
    BadQuantity,
    ItemMissing,
    ItemLocked,
    ItemLent,
    ItemUntradeable,
    /// On the player's stall, or the stall or tip hat itself while set out.
    ItemInUse,
    ListingsFull,
    /// Sold, taken back or expired.
    Gone,
    PriceChanged,
    OwnListing,
    NotEnoughGold,
    TooHeavy,
    NothingToCollect,
    /// Asked again too soon.
    Busy,
    ServerError,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tax_rounds_down_and_never_overflows() {
        assert_eq!(pawn_tax(9, 10), 0);
        assert_eq!(pawn_tax(10, 10), 1);
        assert_eq!(pawn_tax(12_345, 10), 1_234);
        assert_eq!(pawn_tax(PAWN_MAX_PRICE, 10), PAWN_MAX_PRICE / 10);
        assert_eq!(pawn_tax(i64::MAX, 100), i64::MAX);
    }
}
