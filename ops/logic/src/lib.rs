//! Operations of the tasks module, written against a small `Host` trait so that they can be tested
//! without the kernel. The component (`tasks-ops`) implements `Host` on the kernel's connection.

pub mod rrule;

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde_json::{Map, Value, json};

pub use rrule::{Rule, RuleError};

pub const TASK: &str = "tasks:Task";
pub const DEADLINE: &str = "tasks:Deadline";

/// What the operations need from the kernel. All calls act in the caller's identity, so the
/// kernel checks every read and write against the caller's rights.
pub trait Host {
    /// One object as the kernel's object view (`parts` with attributes per type).
    fn get(&self, id: &str) -> Result<Value, String>;
    /// Apply operations in the open order; returns `{local name or index: id}`.
    fn order(&self, ops: &Value) -> Result<Value, String>;
    fn now(&self) -> DateTime<Utc>;
}

/// A module error as the kernel expects it: JSON with `error_id`, `description`, `params`.
pub fn error(id: &str, description: &str, params: Value) -> String {
    json!({ "error_id": id, "description": description, "params": params }).to_string()
}

fn stamp(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn time(v: Option<&Value>) -> Option<DateTime<Utc>> {
    v.and_then(Value::as_str).and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map(|t| t.with_timezone(&Utc))
}

/// Attributes of one type part of an object view.
fn part<'a>(view: &'a Value, t: &str) -> Option<&'a Map<String, Value>> {
    view["parts"].as_array()?.iter().find(|p| p["type"] == t)?["attributes"].as_object()
}

/// IDs given for one reference in the parameters: a string or an array of strings.
fn ids(params: &Value, key: &str) -> Result<Vec<String>, String> {
    match &params[key] {
        Value::Null => Ok(vec![]),
        Value::String(s) => Ok(vec![s.clone()]),
        Value::Array(a) => a
            .iter()
            .map(|x| x.as_str().map(String::from).ok_or_else(|| error("tasks.bad_params", "references are given as IDs", json!({ "param": key }))))
            .collect(),
        _ => Err(error("tasks.bad_params", "references are given as IDs", json!({ "param": key }))),
    }
}

/// `complete {id, assignees?, concerns?, parent?, series?}`: marks the task done, sets `doneAt`
/// and, for a task with a recurrence rule, creates the next occurrence.
///
/// Until the kernel lets module code read reference ends, the references to carry over to the
/// next occurrence come as parameters. Each given ID must be readable by the caller; it is read
/// before anything is written, and links are made through orders in the caller's identity.
pub fn complete(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let id = params["id"].as_str().ok_or_else(|| error("tasks.bad_params", "parameter id (the task) is required", json!({})))?;
    let view = host.get(id)?;
    let task = part(&view, TASK).ok_or_else(|| error("tasks.not_a_task", "the object is not a task", json!({ "id": id })))?;
    if task.get("status").and_then(Value::as_str) == Some("done") {
        return Ok(json!({ "id": id, "changed": false }));
    }

    let assignees = ids(params, "assignees")?;
    let concerns = ids(params, "concerns")?;
    let parent = ids(params, "parent")?;
    let series = ids(params, "series")?;
    if parent.len() > 1 || series.len() > 1 {
        return Err(error("tasks.bad_params", "parent and series take one ID", json!({})));
    }
    for r in assignees.iter().chain(&concerns).chain(&parent).chain(&series) {
        host.get(r).map_err(|e| error("tasks.unreadable_ref", "a given reference is not readable for the caller", json!({ "id": r, "detail": e })))?;
    }

    let rule = match task.get("recurrence").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        Some(text) => Some(Rule::parse(text).map_err(|e| error("tasks.unsupported_rrule", "the recurrence rule uses parts this module does not support", json!({ "part": e.part, "reason": e.reason })))?),
        None => None,
    };

    let now = host.now();
    host.order(&json!([{ "op": "update", "id": id, "types": { TASK: { "status": "done", "doneAt": stamp(now) } } }]))?;

    let Some(rule) = rule else {
        return Ok(json!({ "id": id, "changed": true, "next": null }));
    };
    let due = time(task.get("due"));
    let Some(next_due) = rule.next_after(due.unwrap_or(now)) else {
        return Ok(json!({ "id": id, "changed": true, "next": null, "seriesEnded": true }));
    };

    let types = next_occurrence(task, part(&view, DEADLINE), due, next_due);
    let created = host.order(&json!([{ "op": "create", "ref": "next", "types": types }]))?;
    let next = created["next"].as_str().ok_or_else(|| error("tasks.internal", "the kernel returned no ID for the new occurrence", json!({})))?.to_string();

    let template = series.first().map(String::as_str).unwrap_or(id);
    let mut links = vec![json!({ "op": "link", "reference": "tasks:Task.series", "from": next, "to": template })];
    links.extend(assignees.iter().map(|a| json!({ "op": "link", "reference": "tasks:Task.assignees", "from": next, "to": a })));
    links.extend(concerns.iter().map(|c| json!({ "op": "link", "reference": "tasks:Task.concerns", "from": next, "to": c })));
    links.extend(parent.iter().map(|p| json!({ "op": "link", "reference": "tasks:Task.parent", "from": next, "to": p })));
    host.order(&Value::Array(links))?;

    Ok(json!({ "id": id, "changed": true, "next": next, "due": stamp(next_due) }))
}

/// The type parts of the next occurrence: copied fields, the new `due`, date fields shifted by the
/// same distance, and the deadline facet if the completed task carried one.
pub fn next_occurrence(task: &Map<String, Value>, deadline: Option<&Map<String, Value>>, due: Option<DateTime<Utc>>, next_due: DateTime<Utc>) -> Value {
    let shift: Option<Duration> = due.map(|d| next_due - d);
    let mut t = Map::new();
    for k in ["subject", "description", "recurrence"] {
        if let Some(v) = task.get(k).filter(|v| !v.is_null()) {
            t.insert(k.into(), v.clone());
        }
    }
    t.insert("status".into(), json!("open"));
    t.insert("due".into(), json!(stamp(next_due)));
    if let Some(s) = shift {
        for k in ["plannedAt", "deferredTo"] {
            if let Some(v) = time(task.get(k)) {
                t.insert(k.into(), json!(stamp(v + s)));
            }
        }
    }
    let mut types = Map::new();
    types.insert(TASK.into(), Value::Object(t));
    if let Some(d) = deadline {
        let mut f = Map::new();
        for k in ["direction", "effect", "basis"] {
            if let Some(v) = d.get(k).filter(|v| !v.is_null()) {
                f.insert(k.into(), v.clone());
            }
        }
        if let (Some(r), Some(due)) = (time(d.get("reminderAt")), due) {
            f.insert("reminderAt".into(), json!(stamp(next_due - (due - r))));
        }
        types.insert(DEADLINE.into(), Value::Object(f));
    }
    Value::Object(types)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// Objects readable by the caller; anything else is refused like the kernel would.
    struct Mock {
        objects: HashMap<String, Value>,
        orders: RefCell<Vec<Value>>,
    }

    impl Mock {
        fn new(objects: &[(&str, Value)]) -> Mock {
            Mock { objects: objects.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), orders: RefCell::new(vec![]) }
        }
    }

    impl Host for Mock {
        fn get(&self, id: &str) -> Result<Value, String> {
            self.objects.get(id).cloned().ok_or_else(|| r#"{"error_id":"object.not_found"}"#.to_string())
        }
        fn order(&self, ops: &Value) -> Result<Value, String> {
            self.orders.borrow_mut().push(ops.clone());
            let created: Map<String, Value> = ops.as_array().unwrap().iter().filter(|o| o["op"] == "create").map(|o| (o["ref"].as_str().unwrap().to_string(), json!("new-1"))).collect();
            Ok(Value::Object(created))
        }
        fn now(&self) -> DateTime<Utc> {
            DateTime::parse_from_rfc3339("2026-11-27T15:00:00Z").unwrap().with_timezone(&Utc)
        }
    }

    fn task(attrs: Value) -> Value {
        json!({ "id": "t1", "parts": [{ "type": TASK, "attributes": attrs }] })
    }

    fn other() -> Value {
        json!({ "id": "x", "parts": [] })
    }

    #[test]
    fn plain_task_gets_done_and_done_at() {
        let h = Mock::new(&[("t1", task(json!({ "subject": "Call back", "status": "open" })))]);
        let r = complete(&h, &json!({ "id": "t1" })).unwrap();
        assert_eq!(r, json!({ "id": "t1", "changed": true, "next": null }));
        let orders = h.orders.borrow();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0], json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done", "doneAt": "2026-11-27T15:00:00Z" } } }]));
    }

    #[test]
    fn completing_twice_changes_nothing() {
        let h = Mock::new(&[("t1", task(json!({ "status": "done", "recurrence": "FREQ=DAILY" })))]);
        assert_eq!(complete(&h, &json!({ "id": "t1" })).unwrap()["changed"], false);
        assert!(h.orders.borrow().is_empty());
    }

    #[test]
    fn series_creates_next_occurrence_with_deadline_and_links() {
        let view = json!({ "id": "t1", "parts": [
            { "type": TASK, "attributes": { "subject": "Monthly report", "status": "in_progress", "recurrence": "FREQ=MONTHLY;BYDAY=1MO",
                "due": "2026-11-02T09:00:00Z", "plannedAt": "2026-10-30T09:00:00Z", "followUpAt": "2026-11-01T09:00:00Z" } },
            { "type": DEADLINE, "attributes": { "direction": "against_us", "reminderAt": "2026-10-26T09:00:00Z", "effect": "Penalty", "basis": null } } ] });
        let h = Mock::new(&[("t1", view), ("p1", other()), ("g1", other()), ("tpl", other())]);
        let r = complete(&h, &json!({ "id": "t1", "assignees": ["p1"], "concerns": "g1", "series": "tpl" })).unwrap();
        assert_eq!(r, json!({ "id": "t1", "changed": true, "next": "new-1", "due": "2026-12-07T09:00:00Z" }));
        let orders = h.orders.borrow();
        assert_eq!(orders.len(), 3);
        assert_eq!(orders[1][0]["types"], json!({
            TASK: { "subject": "Monthly report", "recurrence": "FREQ=MONTHLY;BYDAY=1MO", "status": "open",
                    "due": "2026-12-07T09:00:00Z", "plannedAt": "2026-12-04T09:00:00Z" },
            DEADLINE: { "direction": "against_us", "effect": "Penalty", "reminderAt": "2026-11-30T09:00:00Z" } }));
        assert_eq!(orders[2], json!([
            { "op": "link", "reference": "tasks:Task.series", "from": "new-1", "to": "tpl" },
            { "op": "link", "reference": "tasks:Task.assignees", "from": "new-1", "to": "p1" },
            { "op": "link", "reference": "tasks:Task.concerns", "from": "new-1", "to": "g1" } ]));
    }

    #[test]
    fn without_series_parameter_the_task_is_the_template() {
        let h = Mock::new(&[("t1", task(json!({ "status": "open", "recurrence": "FREQ=WEEKLY", "due": "2026-11-27T08:00:00Z" })))]);
        complete(&h, &json!({ "id": "t1" })).unwrap();
        assert_eq!(h.orders.borrow()[2], json!([{ "op": "link", "reference": "tasks:Task.series", "from": "new-1", "to": "t1" }]));
    }

    #[test]
    fn series_without_due_counts_from_now() {
        let h = Mock::new(&[("t1", task(json!({ "status": "open", "recurrence": "FREQ=DAILY" })))]);
        assert_eq!(complete(&h, &json!({ "id": "t1" })).unwrap()["due"], "2026-11-28T15:00:00Z");
    }

    #[test]
    fn unreadable_reference_is_rejected_before_any_write() {
        let h = Mock::new(&[("t1", task(json!({ "status": "open", "recurrence": "FREQ=DAILY" }))), ("p1", other())]);
        let e = complete(&h, &json!({ "id": "t1", "assignees": ["p1", "secret"] })).unwrap_err();
        let e: Value = serde_json::from_str(&e).unwrap();
        assert_eq!(e["error_id"], "tasks.unreadable_ref");
        assert_eq!(e["params"]["id"], "secret");
        assert!(h.orders.borrow().is_empty());
    }

    #[test]
    fn unsupported_rule_is_rejected_before_any_write() {
        let h = Mock::new(&[("t1", task(json!({ "status": "open", "recurrence": "FREQ=MONTHLY;BYSETPOS=-1" })))]);
        let e: Value = serde_json::from_str(&complete(&h, &json!({ "id": "t1" })).unwrap_err()).unwrap();
        assert_eq!(e["error_id"], "tasks.unsupported_rrule");
        assert_eq!(e["params"]["part"], "BYSETPOS=-1");
        assert!(h.orders.borrow().is_empty());
    }

    #[test]
    fn ended_series_only_completes() {
        let h = Mock::new(&[("t1", task(json!({ "status": "open", "recurrence": "FREQ=MONTHLY;UNTIL=20261231", "due": "2026-12-15T00:00:00Z" })))]);
        assert_eq!(complete(&h, &json!({ "id": "t1" })).unwrap()["seriesEnded"], true);
        assert_eq!(h.orders.borrow().len(), 1);
    }

    #[test]
    fn bad_parameters() {
        let h = Mock::new(&[("t1", task(json!({ "status": "open" }))), ("x", other())]);
        let id = |r: Result<Value, String>| serde_json::from_str::<Value>(&r.unwrap_err()).unwrap()["error_id"].clone();
        assert_eq!(id(complete(&h, &json!({}))), "tasks.bad_params");
        assert_eq!(id(complete(&h, &json!({ "id": "x" }))), "tasks.not_a_task");
        assert_eq!(id(complete(&h, &json!({ "id": "t1", "assignees": [1] }))), "tasks.bad_params");
        assert_eq!(id(complete(&h, &json!({ "id": "t1", "parent": ["x", "x"] }))), "tasks.bad_params");
        assert!(complete(&h, &json!({ "id": "missing" })).is_err());
    }
}
