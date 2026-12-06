//! The tasks module's code as a WebAssembly component (world `i3cm:module`): dispatches operations
//! by name to `tasks-logic`, with the kernel's connection as host.

wit_bindgen::generate!({ path: "../wit", world: "module" });

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tasks_logic::Host;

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
        self.conn().may(id, art)
    }

    /// A right under a condition, or an error, counts as no: the series generator follows.
    fn may_create(&self, target: &str, t: &str) -> bool {
        self.conn()
            .may(target, &format!("create@{t}"))
            .unwrap_or(false)
    }

    fn me(&self) -> String {
        self.conn().me()
    }

    fn now(&self) -> DateTime<Utc> {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        DateTime::from_timestamp(since.as_secs() as i64, 0).unwrap_or_default()
    }

    fn as_carrier(&self, name: &str) -> Result<Box<dyn Host + '_>, String> {
        Ok(Box::new(Kernel::Carrier(self.conn().impersonate(name)?)))
    }

    fn call_data(&self, op: &str, params: &Value) -> Result<Value, String> {
        parse(self.conn().call_data(op, &params.to_string()))
    }

    fn module_rooms(&self) -> Result<Value, String> {
        parse(self.conn().rooms())
    }

    fn room_children(&self, room: &str, limit: u32, cursor: &str) -> Result<Value, String> {
        parse(self.conn().room_children(room, limit, cursor))
    }
}

impl Guest for Tasks {
    fn run(conn: &Connection, op: String, params: String) -> Result<String, String> {
        let params: Value = serde_json::from_str(&params).unwrap_or(Value::Null);
        let host = Kernel::Call(conn);
        let out = match op.as_str() {
            "complete" => tasks_logic::complete(&host, &params),
            "onDone" => tasks_logic::on_done(&host, &params),
            "escalate" => tasks_logic::escalate(&host),
            "advance" => tasks_logic::advance(&host, &params),
            "adoptSeries" => tasks_logic::adopt_series(&host, &params),
            "onSeriesStart" => tasks_logic::on_series_start(&host, &params),
            "onSeriesEnd" => tasks_logic::on_series_end(&host, &params),
            "checkRule" => tasks_logic::check_rule(&host, &params),
            "trayRooms" => tasks_logic::tray_rooms(&host, &params),
            "ensureTray" => tasks_logic::ensure_tray_hook(&host, &params),
            "migrate" => tasks_logic::migrate(&host, &params),
            "repairTrays" => tasks_logic::repair_trays(&host),
            "setParent" => tasks_logic::set_parent(&host, &params),
            other => Err(tasks_logic::error_with(
                "tasks.unknown_operation",
                404,
                "no such operation",
                "See the operations in the module's README.",
                json!({ "op": other }),
            )),
        };
        out.map(|v| v.to_string())
    }
}

export!(Tasks);
