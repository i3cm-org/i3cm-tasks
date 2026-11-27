//! The tasks module's code as a WebAssembly component (world `i3cm:module`): dispatches operations
//! by name to `tasks-logic`, with the kernel's connection as host.

wit_bindgen::generate!({ path: "../wit", world: "module" });

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

struct Tasks;

struct Kernel<'a>(&'a Connection);

impl tasks_logic::Host for Kernel<'_> {
    fn get(&self, id: &str) -> Result<Value, String> {
        let text = self.0.get(id)?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    fn order(&self, ops: &Value) -> Result<Value, String> {
        let text = self.0.order(&ops.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    fn now(&self) -> DateTime<Utc> {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        DateTime::from_timestamp(since.as_secs() as i64, 0).unwrap_or_default()
    }
}

impl Guest for Tasks {
    fn run(conn: &Connection, op: String, params: String) -> Result<String, String> {
        let params: Value = serde_json::from_str(&params).unwrap_or(Value::Null);
        let host = Kernel(conn);
        match op.as_str() {
            "complete" => tasks_logic::complete(&host, &params).map(|v| v.to_string()),
            other => Err(tasks_logic::error("tasks.unknown_operation", "no such operation", json!({ "op": other }))),
        }
    }
}

export!(Tasks);
