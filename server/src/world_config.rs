use crate::terrain::io::TerrainIO;
use onlinerpg_shared::NoSpawnZone;
use serde::Deserialize;
use std::sync::LazyLock;
use tracing::info;

#[derive(Debug, Deserialize)]
pub struct WorldConfig {
    #[serde(rename = "spawnPosition")]
    pub spawn_position: SpawnPosition,
    /// Where death returns a player: the inn's sick room. `bed_ids` are the
    /// room's beds in the region-object file covering `(x, z)`; a free one is
    /// taken lying down, otherwise the player stands at `(x, y, z)`.
    pub respawn: RespawnConfig,
    /// Live monsters allowed within one spawn's visibility radius.
    #[serde(rename = "maxNearbyMonsters")]
    pub max_nearby_monsters: u32,
    /// Monster types that spawn dynamically around players (no fixed zones).
    #[serde(rename = "ambientSpawns", default)]
    pub ambient_spawns: Vec<AmbientSpawnRule>,
    #[serde(default)]
    pub pricing: PricingConfig,
    #[serde(deserialize_with = "pawnshop_config")]
    pub pawnshop: PawnshopConfig,
}

/// doc/PAWNSHOP.md.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PawnshopConfig {
    pub max_listings: u32,
    /// Real days.
    pub listing_days: u32,
    pub tax_percent: u32,
    pub listing_fee_bps: u32,
}

impl PawnshopConfig {
    pub fn terms(&self) -> onlinerpg_shared::pawnshop::PawnTerms {
        onlinerpg_shared::pawnshop::PawnTerms {
            max_listings: self.max_listings,
            listing_days: self.listing_days,
            tax_percent: self.tax_percent,
            listing_fee_bps: self.listing_fee_bps,
            max_price: onlinerpg_shared::pawnshop::PAWN_MAX_PRICE,
        }
    }
}

fn pawnshop_config<'de, D: serde::Deserializer<'de>>(de: D) -> Result<PawnshopConfig, D::Error> {
    let config = PawnshopConfig::deserialize(de)?;
    if config.max_listings == 0 || !(1..=365).contains(&config.listing_days) {
        return Err(serde::de::Error::custom(
            "pawnshop needs maxListings >= 1 and listingDays 1-365",
        ));
    }
    if config.tax_percent > 100 {
        return Err(serde::de::Error::custom("pawnshop taxPercent is over 100"));
    }
    if config.listing_fee_bps > config.tax_percent * 100 {
        return Err(serde::de::Error::custom(
            "pawnshop listing fee exceeds total tax",
        ));
    }
    Ok(config)
}

/// doc/PRICING.md.
#[derive(Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PricingConfig {
    /// Window for the snapshot's reference `active_gold`; `M` uses 30 days.
    pub active_days: u32,
    /// Wanted growth of gold per active account, per game day.
    pub target_daily_growth: f64,
    pub gain: f64,
    pub max_step_per_meeting: f64,
    pub index_min: f64,
    pub index_max: f64,
}

impl Default for PricingConfig {
    fn default() -> Self {
        Self {
            active_days: 30,
            target_daily_growth: 0.0001355,
            gain: 0.5,
            max_step_per_meeting: 0.1,
            index_min: 0.9,
            index_max: 2.0,
        }
    }
}

/// A monster type that spawns dynamically near players, instead of within a
/// hand-authored rectangle. The server picks the position, keyed to distance
/// walked (`ambient_spawn.rs`).
#[derive(Debug, Clone, Deserialize)]
pub struct AmbientSpawnRule {
    #[serde(rename = "monsterType")]
    pub monster_type: String,
    /// Met only around this spot, whatever its level, in place of `share`
    /// of the spawns there.
    #[serde(default)]
    pub haunt: Option<Haunt>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Haunt {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub share: f64,
}

#[derive(Debug, Deserialize)]
pub struct SpawnPosition {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub rotation: f32,
}

impl SpawnPosition {
    /// The spawn's world position (drops `rotation`, which callers apply
    /// separately alongside floor level 0).
    pub fn position(&self) -> crate::types::Position {
        crate::types::Position {
            x: self.x,
            y: self.y,
            z: self.z,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RespawnConfig {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub rotation_deg: f32,
    pub floor_level: i8,
    #[serde(default)]
    pub bed_ids: Vec<u32>,
}

impl RespawnConfig {
    pub fn position(&self) -> crate::types::Position {
        crate::types::Position {
            x: self.x,
            y: self.y,
            z: self.z,
        }
    }

    /// Region-object file holding the beds.
    pub fn region(&self) -> (i32, i32) {
        use onlinerpg_terrain::coords::{tile_to_region, world_to_tile};
        (
            tile_to_region(world_to_tile(self.x)),
            tile_to_region(world_to_tile(self.z)),
        )
    }
}

static WORLD_CONFIG: LazyLock<WorldConfig> = LazyLock::new(|| {
    let data = include_str!("../../data-src/world.json");
    serde_json::from_str(data).expect("Failed to parse world.json")
});

pub fn world_config() -> &'static WorldConfig {
    &WORLD_CONFIG
}

pub fn log_world_config() {
    let cfg = world_config();
    info!(
        "Spawn position: ({}, {}, {}) rotation: {}",
        cfg.spawn_position.x,
        cfg.spawn_position.y,
        cfg.spawn_position.z,
        cfg.spawn_position.rotation
    );
}

/// Load no-spawn zones (towns, safe areas) from all per-region zone files.
/// Monster spawn areas are no longer authored per-region — see `ambientSpawns`
/// in world.json.
///
/// Read or parse failures propagate rather than defaulting to no zones —
/// booting without them would let monsters spawn inside towns.
pub async fn load_no_spawn_zones_from_regions(
    terrain_io: &TerrainIO,
) -> std::io::Result<Vec<NoSpawnZone>> {
    let mut no_spawn_zones = Vec::new();

    for (rx, rz) in terrain_io.list_zone_regions().await? {
        let json = terrain_io.read_zone(rx, rz).await?;

        if let Some(zones) = json.get("noSpawnZones") {
            let parsed =
                serde_json::from_value::<Vec<NoSpawnZone>>(zones.clone()).map_err(|e| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("bad noSpawnZones in r{rx:+03}_{rz:+03}: {e}"),
                    )
                })?;
            no_spawn_zones.extend(parsed);
        }
    }

    info!(
        "Loaded {} no-spawn zones from region files",
        no_spawn_zones.len()
    );
    Ok(no_spawn_zones)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::unique_temp_dir;

    fn write_zone_file(base: &std::path::Path, contents: &str) {
        let path = onlinerpg_terrain::coords::zone_path(base, 0, 0);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    #[tokio::test]
    async fn missing_zones_dir_loads_empty() {
        let io = TerrainIO::new(unique_temp_dir("nsz_missing"));
        assert!(load_no_spawn_zones_from_regions(&io)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn loads_zones_from_region_file() {
        let base = unique_temp_dir("nsz_ok");
        write_zone_file(
            &base,
            r#"{"noSpawnZones":[{"minX":0.0,"minZ":0.0,"maxX":5.0,"maxZ":5.0}]}"#,
        );
        let zones = load_no_spawn_zones_from_regions(&TerrainIO::new(base.clone()))
            .await
            .unwrap();
        std::fs::remove_dir_all(base).unwrap();
        assert_eq!(zones.len(), 1);
        assert!(zones[0].contains(1.0, 1.0));
    }

    #[tokio::test]
    async fn unlistable_zones_dir_is_an_error() {
        let base = unique_temp_dir("nsz_unlistable");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("zones"), "not a directory").unwrap();
        let result = load_no_spawn_zones_from_regions(&TerrainIO::new(base.clone())).await;
        std::fs::remove_dir_all(base).unwrap();
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn misnamed_zone_file_is_an_error() {
        let base = unique_temp_dir("nsz_misnamed");
        let zones = base.join("zones");
        std::fs::create_dir_all(&zones).unwrap();
        std::fs::write(zones.join("r+00-+00.json"), "{}").unwrap();
        let result = load_no_spawn_zones_from_regions(&TerrainIO::new(base.clone())).await;
        std::fs::remove_dir_all(base).unwrap();
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn corrupt_zone_file_is_an_error() {
        let base = unique_temp_dir("nsz_corrupt");
        write_zone_file(&base, "{ not json");
        let result = load_no_spawn_zones_from_regions(&TerrainIO::new(base.clone())).await;
        std::fs::remove_dir_all(base).unwrap();
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn bad_no_spawn_zone_shape_is_an_error() {
        let base = unique_temp_dir("nsz_bad_shape");
        write_zone_file(&base, r#"{"noSpawnZones":[{"minX":"oops"}]}"#);
        let result = load_no_spawn_zones_from_regions(&TerrainIO::new(base.clone())).await;
        std::fs::remove_dir_all(base).unwrap();
        assert!(result.is_err());
    }
}
