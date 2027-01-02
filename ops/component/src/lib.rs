//! The tasks module's code as a WebAssembly component (world `i3cm:module`): dispatches operations
//! by name to `tasks-logic`, with the kernel's connection as host.

wit_bindgen::generate!({ path: "../wit", world: "module" });

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::cell::Cell;
use std::time::Instant;
use tasks_logic::Host;

thread_local! {
    /// When the kernel started the running call: module code has 10 s per call.
    static STARTED: Cell<Option<Instant>> = const { Cell::new(None) };
}

struct Tasks;

/// The kernel's connection of the call, or one acting as the module's carrier.
enum Kernel<'a> {
    Call(&'a Connection),
    Carrier(Connection),
}

impl Kernel<'_> {
    fn conn(&self) -> &Connection {
        match self {
            Kernel::Call(c) => c,
            Kernel::Carrier(c) => c,
        }
    }
}

fn parse(text: Result<String, String>) -> Result<Value, String> {
    serde_json::from_str(&text?).map_err(|e| e.to_string())
}

/// The ids of the direct holders of seat `seat` in an answer of the kernel's `seat-holders`.
fn holder_ids(answer: &Value, seat: &str) -> Vec<String> {
    answer["seats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["name"] == seat)
        .flat_map(|s| s["holders"].as_array().into_iter().flatten())
        .filter_map(|h| h["id"].as_str().map(String::from))
        .collect()
}

impl Host for Kernel<'_> {
    fn get(&self, id: &str) -> Result<Value, String> {
        parse(self.conn().get(id))
    }

    fn query(&self, t: &str, filter: &Value) -> Result<Value, String> {
        parse(self.conn().query(t, &filter.to_string()))
    }

    fn ends(&self, id: &str, end: &str, offset: u32, limit: u32) -> Result<Vec<String>, String> {
        let v = parse(self.conn().ends(id, end, offset, limit))?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default())
    }

    fn order(&self, ops: &Value) -> Result<Value, String> {
        parse(self.conn().order(&ops.to_string()))
    }

    fn generator(&self, request: &Value) -> Result<Value, String> {
        parse(self.conn().generator(&request.to_string()))
    }

    fn may(&self, id: &str, art: &str) -> Result<bool, String> {
        self.conn().may(id, art, None)
    }

    /// An error counts as no: the series generator follows.
    fn may_create(&self, target: &str, t: &str) -> bool {
        self.conn()
            .may(target, &format!("create@{t}"), None)
            .unwrap_or(false)
    }

    fn me(&self) -> String {
        self.conn().me()
    }

    fn now(&self) -> DateTime<Utc> {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        DateTime::from_timestamp(since.as_secs() as i64, since.subsec_nanos()).unwrap_or_default()
    }

    fn as_carrier(&self, name: &str) -> Result<Box<dyn Host + '_>, String> {
        Ok(Box::new(Kernel::Carrier(self.conn().impersonate(name)?)))
    }

    fn module_rooms(&self) -> Result<Value, String> {
        parse(self.conn().rooms())
    }

    fn room_children(&self, room: &str, limit: u32, cursor: &str) -> Result<Value, String> {
        parse(self.conn().room_children(room, limit, cursor))
    }

    fn begin_transaction(&self, request: &Value) -> Result<Value, String> {
        parse(self.conn().begin_transaction(&request.to_string()))
    }

    fn end_transaction(&self, id: &str, request: &Value) -> Result<Value, String> {
        parse(self.conn().end_transaction(id, &request.to_string()))
    }

    fn rollback_transaction(&self, id: &str) -> Result<Value, String> {
        parse(self.conn().rollback_transaction(id))
    }

    fn transactions(&self, request: &Value) -> Result<Value, String> {
        parse(self.conn().transactions(&request.to_string()))
    }

    fn blockers(&self, ids: &[String]) -> Result<Value, String> {
        parse(self.conn().blockers(ids))
    }

    /// The kernel's `seat-holders(room, seat)` answers `{"seats": [{"name", "holders": [{"id",
    /// "type"}]}]}`; asked for one seat, the list holds that seat alone.
    fn seat_holders(&self, room: &str, seat: &str) -> Result<Vec<String>, String> {
        let v = parse(self.conn().seat_holders(room, Some(seat)))?;
        Ok(holder_ids(&v, seat))
    }

    fn room_protection(&self, room: &str) -> Result<Value, String> {
        parse(self.conn().room_protection(room))
    }

    fn elapsed_ms(&self) -> u64 {
        STARTED
            .with(|s| s.get())
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0)
    }
}

impl Guest for Tasks {
    fn run(conn: &Connection, op: String, params: String) -> Result<String, String> {
        // a call inside a call (a hook of an order of this code) has a start of its own
        let outer = STARTED.with(|s| s.replace(Some(Instant::now())));
        let params: Value = serde_json::from_str(&params).unwrap_or(Value::Null);
        let host = Kernel::Call(conn);
        let out = match op.as_str() {
            "complete" => tasks_logic::complete(&host, &params),
            "onTaskStep" => tasks_logic::on_task_step(&host, &params),
            "checkTasks" => tasks_logic::check_tasks(&host, &params),
            "escalate" => tasks_logic::escalate(&host),
            "freezeClosed" => tasks_logic::freeze_closed(&host),
            "onTaskDelete" => tasks_logic::on_task_delete(&host, &params),
            "advance" => tasks_logic::advance(&host, &params),
            "adoptSeries" => tasks_logic::adopt_series(&host, &params),
            "onSeriesStart" => tasks_logic::on_series_start(&host, &params),
            "onSeriesEnd" => tasks_logic::on_series_end(&host, &params),
            "unlinkRoleSeries" => tasks_logic::unlink_role_series(&host, &params),
            "markOpenTasks" => tasks_logic::mark_open_tasks(&host, &params),
            "migrateEscalations" => tasks_logic::migrate_escalations_hook(&host, &params),
            "ensureTray" => tasks_logic::ensure_tray_hook(&host, &params),
            "trayForAccount" => tasks_logic::tray_for_account(&host, &params),
            "setUpTrays" => tasks_logic::set_up_trays(&host, &params),
            "repairTrays" => tasks_logic::repair_trays(&host),
            "onAbsence" => tasks_logic::on_absence(&host, &params),
            "syncDeputies" => tasks_logic::sync_deputies(&host),
            other => Err(tasks_logic::error_with(
                "tasks.unknown_operation",
                404,
                "no such operation",
                "See the operations in the module's README.",
                json!({ "op": other }),
            )),
        };
        STARTED.with(|s| s.set(outer));
        out.map(|v| v.to_string())
    }
}

export!(Tasks);

#[cfg(test)]
mod tests {
    use super::holder_ids;
    use serde_json::json;

    #[test]
    fn holder_ids_reads_the_holders_of_the_asked_seat() {
        let answer = json!({ "seats": [
            { "name": "deputy", "holders": [{ "id": "a1", "type": "account" }, { "id": "g1", "type": "group" }] },
            { "name": "holder", "holders": [{ "id": "a0", "type": "account" }] },
        ] });
        assert_eq!(holder_ids(&answer, "deputy"), vec!["a1", "g1"]);
        assert_eq!(holder_ids(&answer, "holder"), vec!["a0"]);
        assert!(holder_ids(&answer, "other").is_empty());
        assert!(holder_ids(&json!({ "seats": [] }), "deputy").is_empty());
        assert!(holder_ids(&json!({}), "deputy").is_empty());
    }
}
