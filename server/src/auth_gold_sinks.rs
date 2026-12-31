use super::{AuthError, AuthService};
use crate::metrics::{GoldSink, GoldSinkEntry, GoldSinkRecord, GoldSinks, SAMPLE_INTERVAL_SECONDS};
use rusqlite::{params, Connection};

const SAMPLES: &str = "(
    timestamp INTEGER NOT NULL,
    sink TEXT NOT NULL,
    item_def_id TEXT NOT NULL,
    quantity INTEGER NOT NULL CHECK (quantity > 0),
    gold INTEGER NOT NULL CHECK (gold >= 0),
    PRIMARY KEY (timestamp, sink, item_def_id)
)";

impl AuthService {
    pub(super) fn ensure_gold_sinks_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
        let transaction = conn.unchecked_transaction()?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS gold_sink_collection (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                started_at INTEGER NOT NULL
             );
             INSERT OR IGNORE INTO gold_sink_collection (id, started_at) VALUES (1, unixepoch());",
        )?;
        transaction.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS gold_sink_samples {SAMPLES};"
        ))?;
        // Older tables listed the allowed sinks in a CHECK, so each new one needed a rebuild.
        let listed: bool = transaction.query_row(
            "SELECT sql LIKE '%sink IN%' FROM sqlite_master WHERE name = 'gold_sink_samples'",
            [],
            |row| row.get(0),
        )?;
        if listed {
            transaction.execute_batch(&format!(
                "CREATE TABLE gold_sink_samples_new {SAMPLES};
                 INSERT INTO gold_sink_samples_new
                    SELECT timestamp, sink, item_def_id, quantity, gold FROM gold_sink_samples;
                 DROP TABLE gold_sink_samples;
                 ALTER TABLE gold_sink_samples_new RENAME TO gold_sink_samples;"
            ))?;
        }
        transaction.commit()
    }

    pub(super) fn write_gold_sinks(
        conn: &Connection,
        records: &[GoldSinkRecord],
    ) -> Result<(), rusqlite::Error> {
        let mut statement = conn.prepare_cached(
            "INSERT INTO gold_sink_samples (timestamp, sink, item_def_id, quantity, gold)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(timestamp, sink, item_def_id) DO UPDATE SET
                quantity = quantity + excluded.quantity, gold = gold + excluded.gold",
        )?;
        for record in records {
            let (sink, item_def_id) = record.sink.storage_key();
            statement.execute(params![
                record.timestamp - record.timestamp.rem_euclid(SAMPLE_INTERVAL_SECONDS),
                sink,
                item_def_id,
                record.quantity,
                record.gold,
            ])?;
        }
        Ok(())
    }

    pub fn record_gold_sinks(&self, records: &[GoldSinkRecord]) -> Result<(), AuthError> {
        if records.is_empty() {
            return Ok(());
        }
        let conn = self.open_connection()?;
        let transaction = conn.unchecked_transaction()?;
        Self::write_gold_sinks(&transaction, records)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn gold_sinks(&self, until: i64, hours: u32) -> Result<GoldSinks, AuthError> {
        let conn = self.open_connection()?;
        let transaction = conn.unchecked_transaction()?;
        let until = until - until.rem_euclid(SAMPLE_INTERVAL_SECONDS);
        let from = until - i64::from(hours) * 3600;
        let collection_started_at = transaction.query_row(
            "SELECT started_at FROM gold_sink_collection WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
        let defs = crate::item_defs::item_defs();
        let mut statement = transaction.prepare(
            "SELECT sink, item_def_id, SUM(quantity), SUM(gold) AS total_gold
             FROM gold_sink_samples WHERE timestamp >= ?1 AND timestamp < ?2
             GROUP BY sink, item_def_id ORDER BY total_gold DESC, sink ASC, item_def_id ASC",
        )?;
        let rows = statement
            .query_map(params![from, until], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get(2)?,
                    row.get(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut entries = Vec::with_capacity(rows.len());
        let mut other = GoldSinkEntry {
            sink: GoldSink::Other,
            name: "기타".into(),
            quantity: 0,
            gold: 0,
        };
        for (kind, item_def_id, quantity, gold) in rows {
            let sink = match kind.as_str() {
                "item_purchase" => GoldSink::ItemPurchase { item_def_id },
                "item_buyback" => GoldSink::ItemBuyback { item_def_id },
                "impound_fee" => GoldSink::ImpoundFee { item_def_id },
                "stall_tax" => GoldSink::StallTax,
                "pawn_listing_fee" => GoldSink::PawnListingFee,
                "pawn_tax" => GoldSink::PawnTax,
                "land_tax" => GoldSink::LandTax,
                "land_recovery" => GoldSink::LandRecovery,
                "salon" => GoldSink::Salon,
                "blessing" => GoldSink::Blessing,
                "maid_wage" => GoldSink::MaidWage,
                "maid_office_fee" => GoldSink::MaidOfficeFee,
                "mercenary_wage" => GoldSink::MercenaryWage,
                "mercenary_office_fee" => GoldSink::MercenaryOfficeFee,
                _ => {
                    other.quantity += quantity;
                    other.gold += gold;
                    continue;
                }
            };
            let name = match &sink {
                GoldSink::StallTax => "가판 판매 수수료".into(),
                GoldSink::PawnListingFee => "전당포 등록 수수료".into(),
                GoldSink::PawnTax => "전당포 판매세".into(),
                GoldSink::LandTax => "토지세".into(),
                GoldSink::LandRecovery => "토지 체납 복구 비용".into(),
                GoldSink::Salon => "미장원 외형 변경".into(),
                GoldSink::Blessing => "순간이동 주문서 축복".into(),
                GoldSink::MaidWage => "공식 메이드 일당".into(),
                GoldSink::MaidOfficeFee => "인력 사무소 수수료".into(),
                GoldSink::MercenaryWage => "공식 용병 보수".into(),
                GoldSink::MercenaryOfficeFee => "용병 사무소 수수료".into(),
                GoldSink::Other => unreachable!("folded above"),
                GoldSink::ItemPurchase { item_def_id }
                | GoldSink::ItemBuyback { item_def_id }
                | GoldSink::ImpoundFee { item_def_id } => defs
                    .get(item_def_id)
                    .map_or_else(|| item_def_id.clone(), |item| item.name.clone()),
            };
            entries.push(GoldSinkEntry {
                sink,
                name,
                quantity,
                gold,
            });
        }
        if other.quantity > 0 {
            let at = entries.partition_point(|entry| entry.gold >= other.gold);
            entries.insert(at, other);
        }
        let total_gold = entries
            .iter()
            .try_fold(0i64, |total, entry| total.checked_add(entry.gold))
            .ok_or_else(|| AuthError::Database("Gold sink total overflow".into()))?;
        Ok(GoldSinks {
            from,
            until,
            collection_started_at,
            total_gold,
            entries,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_listing_its_sinks_is_rebuilt_and_unknown_kinds_are_kept_and_reported_as_other() {
        let path = crate::test_util::unique_temp_dir("gold_sink_migration").join("game.db");
        let auth = AuthService::new(path.clone()).unwrap();
        let conn = auth.open_connection().unwrap();
        conn.execute_batch(
            "DROP TABLE gold_sink_samples;
             CREATE TABLE gold_sink_samples (
                timestamp, sink, item_def_id, quantity, gold,
                CHECK (sink IN ('land_tax', 'retired')));
             INSERT INTO gold_sink_samples VALUES (3600, 'land_tax', '', 1, 2000);
             INSERT INTO gold_sink_samples VALUES (3600, 'retired', '', 1, 10000);",
        )
        .unwrap();
        drop(conn);
        let auth = AuthService::new(path).unwrap();
        auth.record_gold_sinks(&[GoldSinkRecord {
            timestamp: 3600,
            sink: GoldSink::ImpoundFee {
                item_def_id: "wooden_fence".into(),
            },
            quantity: 3,
            gold: 150,
        }])
        .unwrap();
        let sinks = auth.gold_sinks(7200, 1).unwrap();
        assert_eq!(sinks.total_gold, 12150);
        assert_eq!(sinks.entries.len(), 3);
        assert_eq!(sinks.entries[0].sink, GoldSink::Other);
        let kept: i64 = auth
            .open_connection()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM gold_sink_samples", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(kept, 3);
    }

    #[test]
    fn past_npc_outfit_sales_show_as_one_other_row() {
        let path = crate::test_util::unique_temp_dir("gold_sink_other").join("game.db");
        let auth = AuthService::new(path).unwrap();
        auth.open_connection()
            .unwrap()
            .execute_batch(
                "INSERT INTO gold_sink_samples VALUES (3600, 'npc_outfit', 'rica', 1, 30000);
                 INSERT INTO gold_sink_samples VALUES (3600, 'npc_outfit', 'karl', 1, 25000);",
            )
            .unwrap();
        let sinks = auth.gold_sinks(7200, 1).unwrap();
        assert_eq!(sinks.entries.len(), 1);
        assert_eq!(sinks.entries[0].sink, GoldSink::Other);
        assert_eq!(sinks.entries[0].name, "기타");
        assert_eq!(
            (sinks.entries[0].quantity, sinks.entries[0].gold),
            (2, 55000)
        );
    }

    #[test]
    fn gold_sinks_preserve_period_boundaries_categories_and_collection_start() {
        let path = crate::test_util::unique_temp_dir("gold_sink_boundaries").join("game.db");
        let auth = AuthService::new(path.clone()).unwrap();
        let purchase = GoldSink::ItemPurchase {
            item_def_id: "retired_item".into(),
        };
        let records: Vec<_> = [
            (3599, purchase.clone(), 1, 90000),
            (3600, purchase.clone(), 2, 3000),
            (7199, purchase.clone(), 3, 2000),
            (7200, purchase.clone(), 1, 90000),
            (
                3600,
                GoldSink::ItemBuyback {
                    item_def_id: "retired_item".into(),
                },
                1,
                5000,
            ),
            (3600, GoldSink::StallTax, 2, 15),
            (3600, GoldSink::LandTax, 1, 2000),
            (3600, GoldSink::LandRecovery, 1, 6000),
        ]
        .into_iter()
        .map(|(timestamp, sink, quantity, gold)| GoldSinkRecord {
            timestamp,
            sink,
            quantity,
            gold,
        })
        .collect();
        auth.record_gold_sinks(&records).unwrap();
        let result = auth.gold_sinks(7250, 1).unwrap();
        assert_eq!(
            (result.from, result.until, result.total_gold),
            (3600, 7200, 18015)
        );
        assert_eq!(result.entries.len(), 5);
        assert_eq!(result.entries[0].sink, GoldSink::LandRecovery);
        assert_eq!(
            result.entries[1].sink,
            GoldSink::ItemBuyback {
                item_def_id: "retired_item".into()
            }
        );
        assert_eq!(result.entries[2].sink, purchase);
        assert_eq!(result.entries[2].name, "retired_item");
        assert_eq!(result.entries[2].quantity, 5);
        let reopened = AuthService::new(path).unwrap();
        let persisted = reopened.gold_sinks(7250, 1).unwrap();
        assert_eq!(
            persisted.collection_started_at,
            result.collection_started_at
        );
        assert_eq!(persisted.total_gold, result.total_gold);
        let invalid = [
            records[1].clone(),
            GoldSinkRecord {
                gold: -1,
                ..records[1].clone()
            },
        ];
        assert!(reopened.record_gold_sinks(&invalid).is_err());
        assert_eq!(
            reopened.gold_sinks(7250, 1).unwrap().total_gold,
            result.total_gold
        );
        let empty = reopened.gold_sinks(14400, 1).unwrap();
        assert_eq!(empty.total_gold, 0);
        assert!(empty.entries.is_empty());
    }
}
