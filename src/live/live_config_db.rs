use rusqlite::{params, Connection, Result};
use super::bingx_types::BingxAccountConfig;

pub struct LiveConfigDb;

impl LiveConfigDb {
    pub fn init_schema(conn: &Connection) -> Result<()> {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS live_accounts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                timeframe TEXT NOT NULL,
                api_key TEXT NOT NULL,
                api_secret TEXT NOT NULL,
                is_vst INTEGER NOT NULL DEFAULT 1,
                enabled INTEGER NOT NULL DEFAULT 1,
                capital_pct REAL NOT NULL DEFAULT 100.0,
                leverage INTEGER NOT NULL DEFAULT 10
            )",
            [],
        )?;
        Ok(())
    }

    pub fn upsert_account(conn: &Connection, cfg: &BingxAccountConfig) -> Result<i64> {
        Self::init_schema(conn)?;
        let is_vst_int: i64 = if cfg.is_vst { 1 } else { 0 };
        let enabled_int: i64 = if cfg.enabled { 1 } else { 0 };

        if cfg.id > 0 {
            conn.execute(
                "INSERT INTO live_accounts (
                    id, name, timeframe, api_key, api_secret, is_vst, enabled, capital_pct, leverage
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    timeframe = excluded.timeframe,
                    api_key = excluded.api_key,
                    api_secret = excluded.api_secret,
                    is_vst = excluded.is_vst,
                    enabled = excluded.enabled,
                    capital_pct = excluded.capital_pct,
                    leverage = excluded.leverage",
                params![
                    cfg.id,
                    cfg.name,
                    cfg.timeframe,
                    cfg.api_key,
                    cfg.api_secret,
                    is_vst_int,
                    enabled_int,
                    cfg.capital_pct,
                    cfg.leverage as i64,
                ],
            )?;
            Ok(cfg.id)
        } else {
            conn.execute(
                "INSERT INTO live_accounts (
                    name, timeframe, api_key, api_secret, is_vst, enabled, capital_pct, leverage
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    cfg.name,
                    cfg.timeframe,
                    cfg.api_key,
                    cfg.api_secret,
                    is_vst_int,
                    enabled_int,
                    cfg.capital_pct,
                    cfg.leverage as i64,
                ],
            )?;
            Ok(conn.last_insert_rowid())
        }
    }

    pub fn list_accounts(conn: &Connection) -> Result<Vec<BingxAccountConfig>> {
        Self::init_schema(conn)?;
        let mut stmt = conn.prepare(
            "SELECT id, name, timeframe, api_key, api_secret, is_vst, enabled, capital_pct, leverage
             FROM live_accounts
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], Self::map_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_accounts_for_tf(conn: &Connection, tf: &str) -> Result<Vec<BingxAccountConfig>> {
        Self::init_schema(conn)?;
        let mut stmt = conn.prepare(
            "SELECT id, name, timeframe, api_key, api_secret, is_vst, enabled, capital_pct, leverage
             FROM live_accounts
             WHERE enabled = 1
               AND (UPPER(timeframe) = UPPER(?1) OR UPPER(timeframe) = 'ALL' OR TRIM(timeframe) = '')
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![tf], Self::map_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn delete_account(conn: &Connection, id: i64) -> Result<usize> {
        Self::init_schema(conn)?;
        conn.execute("DELETE FROM live_accounts WHERE id = ?1", params![id])
    }

    fn map_row(row: &rusqlite::Row<'_>) -> Result<BingxAccountConfig> {
        let is_vst_int: i64 = row.get(5)?;
        let enabled_int: i64 = row.get(6)?;
        let lev_i64: i64 = row.get(8)?;
        Ok(BingxAccountConfig {
            id: row.get(0)?,
            name: row.get(1)?,
            timeframe: row.get(2)?,
            api_key: row.get(3)?,
            api_secret: row.get(4)?,
            is_vst: is_vst_int != 0,
            enabled: enabled_int != 0,
            capital_pct: row.get(7)?,
            leverage: lev_i64.max(1) as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_config_db_crud() {
        let conn = Connection::open_in_memory().expect("in-memory sqlite");
        LiveConfigDb::init_schema(&conn).expect("schema");

        let acc1 = BingxAccountConfig {
            id: 0,
            name: "VST_4H".to_string(),
            timeframe: "4H".to_string(),
            api_key: "key1".to_string(),
            api_secret: "sec1".to_string(),
            is_vst: true,
            enabled: true,
            capital_pct: 50.0,
            leverage: 5,
        };
        let id1 = LiveConfigDb::upsert_account(&conn, &acc1).expect("insert 1");
        assert!(id1 > 0);

        let acc2 = BingxAccountConfig {
            id: 0,
            name: "PROD_ALL".to_string(),
            timeframe: "ALL".to_string(),
            api_key: "key2".to_string(),
            api_secret: "sec2".to_string(),
            is_vst: false,
            enabled: true,
            capital_pct: 100.0,
            leverage: 10,
        };
        let id2 = LiveConfigDb::upsert_account(&conn, &acc2).expect("insert 2");

        let all = LiveConfigDb::list_accounts(&conn).expect("list all");
        assert_eq!(all.len(), 2);

        let for_4h = LiveConfigDb::list_accounts_for_tf(&conn, "4h").expect("list 4h");
        assert_eq!(for_4h.len(), 2);

        let for_1h = LiveConfigDb::list_accounts_for_tf(&conn, "1H").expect("list 1h");
        assert_eq!(for_1h.len(), 1);
        assert_eq!(for_1h[0].id, id2);

        let mut updated = all[0].clone();
        updated.enabled = false;
        LiveConfigDb::upsert_account(&conn, &updated).expect("update");
        let for_4h_after = LiveConfigDb::list_accounts_for_tf(&conn, "4H").expect("list 4h after");
        assert_eq!(for_4h_after.len(), 1);

        let deleted = LiveConfigDb::delete_account(&conn, id1).expect("delete");
        assert_eq!(deleted, 1);
        assert_eq!(LiveConfigDb::list_accounts(&conn).expect("list").len(), 1);
    }
}
