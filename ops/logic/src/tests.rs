//! Tests against a small in-memory kernel: objects with parts and references, orders applied to
//! them, a log of who wrote what.

use super::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
struct Kernel {
    objects: RefCell<BTreeMap<String, Value>>,
    /// Objects nobody in the test may read.
    hidden: HashSet<String>,
    /// Objects the carrier may not read (related objects of other modules).
    hidden_for_system: HashSet<String>,
    /// (identity, ops) of every order.
    log: RefCell<Vec<(&'static str, Value)>>,
    created: RefCell<u32>,
}

struct As<'a> {
    k: &'a Kernel,
    who: &'static str,
}

fn task_view(id: &str, attrs: Value) -> Value {
    json!({ "id": id, "parts": [{ "type": TASK, "attributes": attrs }], "references": {} })
}

impl Kernel {
    fn with(objects: Vec<Value>) -> Kernel {
        let k = Kernel::default();
        for o in objects {
            k.objects.borrow_mut().insert(o["id"].as_str().unwrap().to_string(), o);
        }
        k
    }

    fn caller(&self) -> As<'_> {
        As { k: self, who: "caller" }
    }

    fn obj(&self, id: &str) -> Value {
        self.objects.borrow()[id].clone()
    }

    fn attr(&self, id: &str, key: &str) -> Value {
        part(&self.obj(id), TASK).and_then(|t| t.get(key).cloned()).unwrap_or(Value::Null)
    }

    fn writes(&self) -> usize {
        self.log.borrow().len()
    }

    fn occurrences(&self, template: &str) -> Vec<String> {
        self.objects.borrow().iter().filter(|(_, o)| o["references"]["series"] == json!([template])).map(|(id, _)| id.clone()).collect()
    }

    fn set_part(o: &mut Value, t: &str, values: &Map<String, Value>) {
        let parts = o["parts"].as_array_mut().unwrap();
        if !parts.iter().any(|p| p["type"] == t) {
            parts.push(json!({ "type": t, "attributes": {} }));
        }
        let p = parts.iter_mut().find(|p| p["type"] == t).unwrap();
        for (k, v) in values {
            if v.is_null() {
                p["attributes"].as_object_mut().unwrap().remove(k);
            } else {
                p["attributes"][k] = v.clone();
            }
        }
    }
}

impl Host for As<'_> {
    fn get(&self, id: &str) -> Result<Value, String> {
        if self.k.hidden.contains(id) || (self.who == "system" && self.k.hidden_for_system.contains(id)) {
            return Err(r#"{"error_id":"object.not_found"}"#.into());
        }
        self.k.objects.borrow().get(id).cloned().ok_or_else(|| r#"{"error_id":"object.not_found"}"#.into())
    }

    /// Stands in for the kernel's `where`: open, not escalated, marked `eligible` (the time
    /// condition), and for deadlines only those against us.
    fn query(&self, t: &str, filter: &Value) -> Result<Value, String> {
        let limit = filter["limit"].as_u64().unwrap_or(100) as usize;
        let after = filter["after"].as_str().unwrap_or("").to_string();
        let objects = self.k.objects.borrow();
        let hits: Vec<Value> = objects
            .iter()
            .filter(|(id, _)| id.as_str() > after.as_str())
            .map(|(_, o)| o.clone())
            .filter(|o| {
                let task = part(o, TASK).cloned().unwrap_or_default();
                part(o, t).is_some()
                    && task.get("status") != Some(&json!("done"))
                    && task.get("escalatedAt").is_none()
                    && task.get("eligible") == Some(&json!(true))
                    && (t != DEADLINE || part(o, DEADLINE).unwrap().get("direction") == Some(&json!("against_us")))
            })
            .collect();
        let next = if hits.len() > limit { json!(hits[limit - 1]["id"]) } else { Value::Null };
        Ok(json!({ "items": hits.into_iter().take(limit).collect::<Vec<_>>(), "next": next }))
    }

    fn ends(&self, id: &str, end: &str, offset: u32, limit: u32) -> Result<Vec<String>, String> {
        let all: Vec<String> = if end == "occurrences" {
            self.k.occurrences(id)
        } else {
            let o = self.get(id)?;
            let full = &o["allReferences"][end];
            let list = if full.is_array() { full } else { &o["references"][end] };
            list.as_array().map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect()).unwrap_or_default()
        };
        Ok(all.into_iter().skip(offset as usize).take(limit as usize).collect())
    }

    fn order(&self, ops: &Value) -> Result<Value, String> {
        self.k.log.borrow_mut().push((self.who, ops.clone()));
        let mut created = Map::new();
        let mut objects = self.k.objects.borrow_mut();
        for op in ops.as_array().unwrap() {
            match op["op"].as_str().unwrap() {
                "update" => {
                    let o = objects.get_mut(op["id"].as_str().unwrap()).ok_or("object.not_found")?;
                    for (t, values) in op["types"].as_object().unwrap() {
                        Kernel::set_part(o, t, values.as_object().unwrap());
                    }
                }
                "create" => {
                    *self.k.created.borrow_mut() += 1;
                    let id = format!("new-{}", self.k.created.borrow());
                    let parts: Vec<Value> = op["types"].as_object().unwrap().iter().map(|(t, a)| json!({ "type": t, "attributes": a })).collect();
                    objects.insert(id.clone(), json!({ "id": id, "parts": parts, "references": {} }));
                    created.insert(op["ref"].as_str().unwrap().to_string(), json!(id));
                }
                "link" => {
                    let end = op["reference"].as_str().unwrap().rsplit('.').next().unwrap().to_string();
                    let from = objects.get_mut(op["from"].as_str().unwrap()).ok_or("object.not_found")?;
                    let list = from["references"].as_object_mut().unwrap().entry(end).or_insert(json!([]));
                    list.as_array_mut().unwrap().push(op["to"].clone());
                }
                other => panic!("unexpected op {other}"),
            }
        }
        Ok(Value::Object(created))
    }

    fn system(&self) -> Result<Box<dyn Host + '_>, String> {
        Ok(Box::new(As { k: self.k, who: "system" }))
    }

    fn now(&self) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-27T15:00:00Z").unwrap().with_timezone(&Utc)
    }
}

fn other(id: &str) -> Value {
    json!({ "id": id, "parts": [], "references": {} })
}

fn err_id(r: Result<Value, String>) -> Value {
    serde_json::from_str::<Value>(&r.unwrap_err()).unwrap()["error_id"].clone()
}

/// A monthly series task with a deadline and all four carried references.
fn monthly() -> Kernel {
    let mut t = json!({ "id": "t1", "parts": [
        { "type": TASK, "attributes": { "subject": "Monthly report", "status": "in_progress", "recurrence": "FREQ=MONTHLY;BYDAY=1MO",
            "due": "2026-11-02T09:00:00Z", "plannedAt": "2026-10-30T09:00:00Z", "followUpAt": "2026-11-01T09:00:00Z" } },
        { "type": DEADLINE, "attributes": { "direction": "against_us", "reminderAt": "2026-10-26T09:00:00Z", "effect": "Penalty", "basis": null } } ] });
    t["references"] = json!({ "assignees": ["p1"], "concerns": ["g1"], "parent": ["proj"], "escalateTo": ["boss"] });
    Kernel::with(vec![t, other("p1"), other("g1"), other("proj"), other("boss"), other("tpl"), other("p2")])
}

// ---------- complete ----------

#[test]
fn plain_task_gets_done_and_done_at() {
    let k = Kernel::with(vec![task_view("t1", json!({ "subject": "Call back", "status": "open" }))]);
    assert_eq!(complete(&k.caller(), &json!({ "id": "t1" })).unwrap(), json!({ "id": "t1", "changed": true, "next": null }));
    assert_eq!(*k.log.borrow(), vec![("caller", json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done", "doneAt": "2026-11-27T15:00:00Z" } } }]))]);
}

#[test]
fn completing_twice_changes_nothing() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "done", "recurrence": "FREQ=DAILY" }))]);
    assert_eq!(complete(&k.caller(), &json!({ "id": "t1" })).unwrap()["changed"], false);
    assert_eq!(k.writes(), 0);
}

#[test]
fn series_reads_references_and_writes_the_occurrence_as_carrier() {
    let k = monthly();
    let r = complete(&k.caller(), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r, json!({ "id": "t1", "changed": true, "next": "new-1", "due": "2026-12-07T09:00:00Z" }));
    let log = k.log.borrow();
    assert_eq!(log.iter().map(|(who, _)| *who).collect::<Vec<_>>(), ["caller", "system", "system"]);
    assert_eq!(log[1].1[0]["types"], json!({
        TASK: { "subject": "Monthly report", "recurrence": "FREQ=MONTHLY;BYDAY=1MO", "status": "open",
                "due": "2026-12-07T09:00:00Z", "plannedAt": "2026-12-04T09:00:00Z" },
        DEADLINE: { "direction": "against_us", "effect": "Penalty", "reminderAt": "2026-11-30T09:00:00Z" } }));
    assert_eq!(k.obj("new-1")["references"], json!({ "series": ["t1"], "assignees": ["p1"], "concerns": ["g1"], "parent": ["proj"], "escalateTo": ["boss"] }));
}

#[test]
fn parameter_replaces_one_end() {
    let k = monthly();
    complete(&k.caller(), &json!({ "id": "t1", "concerns": [], "series": "tpl" })).unwrap();
    let refs = &k.obj("new-1")["references"];
    assert_eq!(refs["assignees"], json!(["p1"]));
    assert_eq!(refs["series"], json!(["tpl"]));
    assert!(refs.get("concerns").is_none());
}

#[test]
fn rights_relevant_ends_cannot_be_given() {
    let k = monthly();
    for end in ["assignees", "escalateTo"] {
        let r = complete(&k.caller(), &json!({ "id": "t1", end: ["p2"] }));
        let e: Value = serde_json::from_str(&r.unwrap_err()).unwrap();
        assert_eq!(e["error_id"], "tasks.bad_params");
        assert_eq!(e["params"]["param"], end);
    }
    assert_eq!(k.writes(), 0);
}

#[test]
fn unreadable_reference_is_rejected_before_any_write() {
    let mut k = monthly();
    k.hidden.insert("secret".into());
    let r = complete(&k.caller(), &json!({ "id": "t1", "concerns": ["g1", "secret"] }));
    let e: Value = serde_json::from_str(&r.unwrap_err()).unwrap();
    assert_eq!(e["error_id"], "tasks.unreadable_ref");
    assert_eq!(e["params"]["id"], "secret");
    assert_eq!(k.writes(), 0);
    assert_eq!(k.attr("t1", "status"), "in_progress");
}

#[test]
fn truncated_end_is_read_completely() {
    let k = monthly();
    let many: Vec<String> = (0..150).map(|i| format!("c{i:03}")).collect();
    {
        let mut objs = k.objects.borrow_mut();
        for c in &many {
            objs.insert(c.clone(), other(c));
        }
        let t = objs.get_mut("t1").unwrap();
        t["references"]["concerns"] = json!(many[..100]);
        t["allReferences"] = json!({ "concerns": many });
        t["referencesTruncated"] = json!(["concerns"]);
    }
    complete(&k.caller(), &json!({ "id": "t1" })).unwrap();
    assert_eq!(k.obj("new-1")["references"]["concerns"].as_array().unwrap().len(), 150);
}

#[test]
fn rule_comes_from_the_template() {
    let mut occ = task_view("o1", json!({ "subject": "Water plants", "status": "open", "due": "2026-11-27T08:00:00Z" }));
    occ["references"] = json!({ "series": ["tpl"] });
    let k = Kernel::with(vec![occ, task_view("tpl", json!({ "subject": "Water plants", "status": "done", "recurrence": "FREQ=WEEKLY" }))]);
    let r = complete(&k.caller(), &json!({ "id": "o1" })).unwrap();
    assert_eq!(r["due"], "2026-12-04T08:00:00Z");
    assert_eq!(k.obj(r["next"].as_str().unwrap())["references"]["series"], json!(["tpl"]));
}

#[test]
fn count_ends_the_series() {
    let mk = |rule: &str| {
        let mut occ = task_view("o1", json!({ "status": "open", "due": "2026-11-27T08:00:00Z" }));
        occ["references"] = json!({ "series": ["tpl"] });
        Kernel::with(vec![occ, task_view("tpl", json!({ "status": "done", "recurrence": rule }))])
    };
    // the template and o1 make two occurrences
    let k = mk("FREQ=DAILY;COUNT=2");
    assert_eq!(complete(&k.caller(), &json!({ "id": "o1" })).unwrap()["seriesEnded"], true);
    assert_eq!(k.writes(), 1);
    let k = mk("FREQ=DAILY;COUNT=3");
    assert_eq!(complete(&k.caller(), &json!({ "id": "o1" })).unwrap()["next"], "new-1");
}

#[test]
fn series_without_due_counts_from_now() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "open", "recurrence": "FREQ=DAILY" }))]);
    assert_eq!(complete(&k.caller(), &json!({ "id": "t1" })).unwrap()["due"], "2026-11-28T15:00:00Z");
}

#[test]
fn unsupported_rule_is_rejected_before_any_write() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "open", "recurrence": "FREQ=MONTHLY;BYSETPOS=-1" }))]);
    let e: Value = serde_json::from_str(&complete(&k.caller(), &json!({ "id": "t1" })).unwrap_err()).unwrap();
    assert_eq!(e["error_id"], "tasks.unsupported_rrule");
    assert_eq!(e["params"]["part"], "BYSETPOS=-1");
    assert_eq!(k.writes(), 0);
}

#[test]
fn ended_series_only_completes() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "open", "recurrence": "FREQ=MONTHLY;UNTIL=20261231", "due": "2026-12-15T00:00:00Z" }))]);
    assert_eq!(complete(&k.caller(), &json!({ "id": "t1" })).unwrap()["seriesEnded"], true);
    assert_eq!(k.writes(), 1);
}

#[test]
fn bad_parameters() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "open" })), other("x")]);
    let c = k.caller();
    assert_eq!(err_id(complete(&c, &json!({}))), "tasks.bad_params");
    assert_eq!(err_id(complete(&c, &json!({ "id": "x" }))), "tasks.not_a_task");
    assert_eq!(err_id(complete(&c, &json!({ "id": "t1", "concerns": [1] }))), "tasks.bad_params");
    assert_eq!(err_id(complete(&c, &json!({ "id": "t1", "parent": ["x", "x"] }))), "tasks.bad_params");
    assert!(complete(&c, &json!({ "id": "missing" })).is_err());
}

// ---------- hook onDone ----------

fn hook(id: &str) -> Value {
    json!({ "phase": "after", "on": "update", "type": TASK, "id": id, "op": {} })
}

#[test]
fn hook_completes_a_task_set_to_done_once() {
    let k = monthly();
    // a PATCH status=done, as a form or a view would send it
    Kernel::set_part(k.objects.borrow_mut().get_mut("t1").unwrap(), TASK, json!({ "status": "done" }).as_object().unwrap());
    let r = on_done(&k.caller(), &hook("t1")).unwrap();
    assert_eq!(r["next"], "new-1");
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
    // the kernel runs the hook again for the hook's own update: nothing more happens
    let writes = k.writes();
    assert_eq!(on_done(&k.caller(), &hook("t1")).unwrap()["changed"], false);
    assert_eq!(k.writes(), writes);
    assert_eq!(k.occurrences("t1"), ["new-1"]);
}

#[test]
fn complete_and_hook_make_one_occurrence() {
    let k = monthly();
    complete(&k.caller(), &json!({ "id": "t1" })).unwrap();
    // the hook fires for complete's update and finds doneAt set
    assert_eq!(on_done(&k.caller(), &hook("t1")).unwrap()["changed"], false);
    assert_eq!(k.occurrences("t1"), ["new-1"]);
}

#[test]
fn reopening_clears_done_at() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "done", "doneAt": "2026-11-20T10:00:00Z" }))]);
    Kernel::set_part(k.objects.borrow_mut().get_mut("t1").unwrap(), TASK, json!({ "status": "open" }).as_object().unwrap());
    assert_eq!(on_done(&k.caller(), &hook("t1")).unwrap()["reopened"], true);
    assert_eq!(k.attr("t1", "doneAt"), Value::Null);
    assert_eq!(on_done(&k.caller(), &hook("t1")).unwrap()["changed"], false);
}

#[test]
fn hook_skips_an_unsupported_rule_but_completes() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "done", "recurrence": "FREQ=HOURLY" }))]);
    let r = on_done(&k.caller(), &hook("t1")).unwrap();
    assert_eq!(r["skipped"], "tasks.unsupported_rrule");
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
}

#[test]
fn hook_ignores_open_tasks_and_other_objects() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "open" })), other("x")]);
    assert_eq!(on_done(&k.caller(), &hook("t1")).unwrap()["changed"], false);
    assert_eq!(on_done(&k.caller(), &hook("x")).unwrap()["changed"], false);
    assert_eq!(k.writes(), 0);
}

// ---------- escalate ----------

fn deadline_task(id: &str, direction: &str, eligible: bool, refs: Value) -> Value {
    json!({ "id": id, "parts": [
        { "type": TASK, "attributes": { "status": "open", "eligible": eligible } },
        { "type": DEADLINE, "attributes": { "direction": direction } } ], "references": refs })
}

#[test]
fn escalation_marks_and_assigns_once() {
    let mut overdue = task_view("a-task", json!({ "status": "open", "eligible": true }));
    overdue["references"] = json!({ "assignees": ["p1"], "escalateTo": ["p1", "boss"] });
    let k = Kernel::with(vec![
        overdue,
        deadline_task("b-deadline", "against_us", true, json!({ "escalateTo": ["boss"] })),
        deadline_task("c-for-us", "for_us", true, json!({ "escalateTo": ["boss"] })),
        task_view("d-not-yet", json!({ "status": "open", "eligible": false })),
        other("p1"),
        other("boss"),
    ]);
    let system = As { k: &k, who: "system" };
    let r = escalate(&system).unwrap();
    assert_eq!(r, json!({ "escalated": ["b-deadline", "a-task"] }));
    assert_eq!(k.attr("a-task", "escalatedAt"), "2026-11-27T15:00:00Z");
    assert_eq!(k.obj("a-task")["references"]["assignees"], json!(["p1", "boss"]));
    assert_eq!(k.obj("b-deadline")["references"]["assignees"], json!(["boss"]));
    assert_eq!(k.attr("c-for-us", "escalatedAt"), Value::Null);
    assert_eq!(k.attr("d-not-yet", "escalatedAt"), Value::Null);
    // a second run escalates nothing again
    let writes = k.writes();
    assert_eq!(escalate(&system).unwrap(), json!({ "escalated": [] }));
    assert_eq!(k.writes(), writes);
}

#[test]
fn escalation_pages_and_stops_at_the_budget() {
    let tasks: Vec<Value> = (0..250).map(|i| task_view(&format!("t{i:03}"), json!({ "status": "open", "eligible": true }))).collect();
    let k = Kernel::with(tasks);
    let system = As { k: &k, who: "system" };
    assert_eq!(escalate(&system).unwrap()["escalated"].as_array().unwrap().len(), ESCALATE_BUDGET);
    assert_eq!(escalate(&system).unwrap()["escalated"].as_array().unwrap().len(), 50);
    assert_eq!(escalate(&system).unwrap()["escalated"].as_array().unwrap().len(), 0);
}

#[test]
fn related_objects_the_carrier_cannot_read_are_skipped() {
    let mut k = monthly();
    k.objects.borrow_mut().insert("doc".into(), other("doc"));
    k.objects.borrow_mut().get_mut("t1").unwrap()["references"]["concerns"] = json!(["g1", "doc"]);
    k.hidden_for_system.insert("doc".into());
    let r = complete(&k.caller(), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r["skippedConcerns"], json!(["doc"]));
    assert_eq!(k.obj("new-1")["references"]["concerns"], json!(["g1"]));
    assert_eq!(k.obj("new-1")["references"]["assignees"], json!(["p1"]));
}
