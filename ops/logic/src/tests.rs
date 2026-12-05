//! Tests against a small in-memory kernel: objects with parts, references and versions, orders
//! applied to them, generators, and a log of who wrote what.

use super::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default)]
struct Kernel {
    objects: RefCell<BTreeMap<String, Value>>,
    /// Objects an identity may not read.
    hidden: HashMap<&'static str, HashSet<String>>,
    /// Identities that may create tasks.
    creators: HashSet<&'static str>,
    /// Identities without write on templates.
    no_write: HashSet<&'static str>,
    /// Drone identities, which own no generators.
    drones: HashSet<&'static str>,
    /// Objects no identity may write.
    unwritable: HashSet<String>,
    /// Objects whose writing the kernel refuses with the given error, unforeseeably for the module.
    refuse: HashMap<String, &'static str>,
    /// (id, name, identity, params) of the module's generators.
    generators: RefCell<Vec<(String, String, &'static str, Value)>>,
    /// (identity, ops) of every order.
    log: RefCell<Vec<(&'static str, Value)>>,
    created: RefCell<u32>,
}

struct As<'a> {
    k: &'a Kernel,
    who: &'static str,
}

fn task_view(id: &str, attrs: Value) -> Value {
    json!({ "id": id, "room": "r1", "parts": [{ "type": TASK, "attributes": attrs }], "references": {}, "_version": 1 })
}

fn other(id: &str) -> Value {
    json!({ "id": id, "parts": [], "references": {}, "_version": 1 })
}

impl Kernel {
    fn with(objects: Vec<Value>) -> Kernel {
        let k = Kernel::default();
        for o in objects {
            k.objects.borrow_mut().insert(o["id"].as_str().unwrap().to_string(), o);
        }
        k
    }

    fn who(&self, who: &'static str) -> As<'_> {
        As { k: self, who }
    }

    fn obj(&self, id: &str) -> Value {
        self.objects.borrow()[id].clone()
    }

    fn attr(&self, id: &str, key: &str) -> Value {
        part(&self.obj(id), TASK).and_then(|t| t.get(key).cloned()).unwrap_or(Value::Null)
    }

    fn refs(&self, id: &str, end: &str) -> Value {
        self.obj(id)["references"].get(end).cloned().unwrap_or(json!([]))
    }

    fn writes(&self) -> usize {
        self.log.borrow().len()
    }

    fn occurrences(&self, template: &str) -> Vec<String> {
        self.objects.borrow().iter().filter(|(_, o)| o["references"]["series"] == json!([template])).map(|(id, _)| id.clone()).collect()
    }

    fn generators_of(&self, template: &str) -> Vec<(String, &'static str)> {
        self.generators.borrow().iter().filter(|g| g.1 == generator_name(template)).map(|g| (g.0.clone(), g.2)).collect()
    }

    fn add_generator(&self, template: &str, who: &'static str) {
        let n = self.generators.borrow().len();
        self.generators.borrow_mut().push((format!("g{n}"), generator_name(template), who, json!({ "series": template })));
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

    /// Runs an operation as the kernel runs it: in one order, which an error undoes completely.
    fn atomic(&self, f: impl FnOnce() -> Result<Value, String>) -> Result<Value, String> {
        let objects = self.objects.borrow().clone();
        let generators = self.generators.borrow().clone();
        let created = *self.created.borrow();
        let out = f();
        if out.is_err() {
            *self.objects.borrow_mut() = objects;
            *self.generators.borrow_mut() = generators;
            *self.created.borrow_mut() = created;
        }
        out
    }

    fn bump(o: &mut Value) {
        o["_version"] = json!(o["_version"].as_u64().unwrap_or(0) + 1);
    }
}

fn not_found() -> String {
    r#"{"error_id":"object.not_found"}"#.into()
}

impl Host for As<'_> {
    fn get(&self, id: &str) -> Result<Value, String> {
        if self.k.hidden.get(self.who).is_some_and(|h| h.contains(id)) {
            return Err(not_found());
        }
        let mut o = self.k.objects.borrow().get(id).cloned().ok_or_else(not_found)?;
        // like the kernel: references to objects the identity cannot read are not shown
        if let (Some(h), Some(refs)) = (self.k.hidden.get(self.who), o["references"].as_object_mut()) {
            for list in refs.values_mut() {
                if let Some(a) = list.as_array_mut() {
                    a.retain(|x| !x.as_str().is_some_and(|x| h.contains(x)));
                }
            }
        }
        Ok(o)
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

    fn order(&self, request: &Value) -> Result<Value, String> {
        let (ops, expect) = match request {
            Value::Array(_) => (request.clone(), Map::new()),
            _ => (request["ops"].clone(), request["expectVersions"].as_object().cloned().unwrap_or_default()),
        };
        let mut objects = self.k.objects.borrow_mut();
        for (id, v) in &expect {
            if objects.get(id).map(|o| &o["_version"]) != Some(v) {
                return Err(r#"{"error_id":"version.changed"}"#.into());
            }
        }
        self.k.log.borrow_mut().push((self.who, ops.clone()));
        for op in ops.as_array().unwrap() {
            for key in ["id", "from"] {
                if let Some(e) = op[key].as_str().and_then(|id| self.k.refuse.get(id)) {
                    return Err(json!({ "error_id": e, "params": { "id": op[key] } }).to_string());
                }
            }
        }
        let mut created = Map::new();
        let resolve = |created: &Map<String, Value>, v: &Value| -> String {
            let s = v.as_str().unwrap();
            created.get(s).and_then(Value::as_str).unwrap_or(s).to_string()
        };
        for op in ops.as_array().unwrap() {
            match op["op"].as_str().unwrap() {
                "update" => {
                    let o = objects.get_mut(op["id"].as_str().unwrap()).ok_or_else(not_found)?;
                    for (t, values) in op["types"].as_object().unwrap() {
                        Kernel::set_part(o, t, values.as_object().unwrap());
                    }
                    Kernel::bump(o);
                }
                "create" => {
                    if !self.k.creators.contains(self.who) {
                        return Err(r#"{"error_id":"rights.denied"}"#.into());
                    }
                    *self.k.created.borrow_mut() += 1;
                    let id = format!("new-{}", self.k.created.borrow());
                    let parts: Vec<Value> = op["types"].as_object().unwrap().iter().map(|(t, a)| json!({ "type": t, "attributes": a })).collect();
                    objects.insert(id.clone(), json!({ "id": id, "room": op["room"], "parts": parts, "references": {}, "_version": 1 }));
                    created.insert(op["ref"].as_str().unwrap().to_string(), json!(id));
                }
                "link" => {
                    let end = op["reference"].as_str().unwrap().rsplit('.').next().unwrap().to_string();
                    let (from, to) = (resolve(&created, &op["from"]), resolve(&created, &op["to"]));
                    if self.k.hidden.get(self.who).is_some_and(|h| h.contains(&to)) {
                        return Err(r#"{"error_id":"rights.denied"}"#.into());
                    }
                    let o = objects.get_mut(&from).ok_or_else(not_found)?;
                    o["references"].as_object_mut().unwrap().entry(end).or_insert(json!([])).as_array_mut().unwrap().push(json!(to));
                    Kernel::bump(o);
                }
                "unlink" => {
                    // only the form used by the module: the end `currentOf` seen from the occurrence
                    assert_eq!(op["end"], "currentOf");
                    let id = op["id"].as_str().unwrap();
                    for o in objects.values_mut() {
                        if let Some(list) = o["references"].get_mut("current").and_then(Value::as_array_mut) {
                            let before = list.len();
                            list.retain(|x| x != id);
                            if list.len() != before {
                                o["references"].as_object_mut().unwrap().remove("current");
                                Kernel::bump(o);
                            }
                        }
                    }
                }
                other => panic!("unexpected op {other}"),
            }
        }
        Ok(Value::Object(created))
    }

    fn generator(&self, request: &Value) -> Result<Value, String> {
        let mut gens = self.k.generators.borrow_mut();
        match request["action"].as_str().unwrap() {
            "list" => Ok(gens.iter().map(|g| json!({ "id": g.0, "name": g.1, "identity": g.2 })).collect()),
            "create" => {
                if self.k.drones.contains(self.who) {
                    return Err(r#"{"error_id":"generator.drone"}"#.into());
                }
                let name = request["name"].as_str().unwrap().to_string();
                if gens.iter().any(|g| g.1 == name) {
                    return Err(r#"{"error_id":"generator.exists"}"#.into());
                }
                assert_eq!(request["rrule"], GENERATOR_RULE);
                assert_eq!(request["target"]["op"], "tasks:advance");
                let id = format!("g{}", gens.len());
                gens.push((id.clone(), name, self.who, request["target"]["params"].clone()));
                Ok(json!({ "id": id }))
            }
            "remove" => {
                gens.retain(|g| g.0 != request["id"].as_str().unwrap());
                Ok(json!({}))
            }
            other => panic!("unexpected generator action {other}"),
        }
    }

    fn may(&self, id: &str, art: &str) -> Result<bool, String> {
        assert_eq!(art, "write");
        Ok(self.get(id).is_ok() && !self.k.no_write.contains(self.who) && !self.k.unwritable.contains(id))
    }

    /// As the kernel answers: a task of its own beside an object, a deadline only at a task that
    /// has none yet.
    fn may_create(&self, target: &str, t: &str) -> bool {
        let objects = self.k.objects.borrow();
        let o = objects.get(target).unwrap_or_else(|| panic!("create@{t} asked at {target}"));
        if t == DEADLINE && (part(o, TASK).is_none() || part(o, DEADLINE).is_some()) {
            return false;
        }
        self.k.creators.contains(self.who)
    }

    fn me(&self) -> String {
        self.who.to_string()
    }

    fn now(&self) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-27T15:00:00Z").unwrap().with_timezone(&Utc)
    }
}

fn err(r: Result<Value, String>) -> Value {
    serde_json::from_str::<Value>(&r.unwrap_err()).unwrap()
}

fn err_id(r: Result<Value, String>) -> Value {
    err(r)["error_id"].clone()
}

/// A monthly series template with all four carried references. `owner` and `worker` may create
/// tasks, `caller` (an assignee) may not.
fn monthly() -> Kernel {
    let mut t = json!({ "id": "t1", "room": "r1", "_version": 1, "parts": [
        { "type": TASK, "attributes": { "subject": "Monthly report", "status": "in_progress", "recurrence": "FREQ=MONTHLY;BYDAY=1MO",
            "due": "2026-11-02T09:00:00Z", "plannedAt": "2026-10-30T09:00:00Z", "followUpAt": "2026-11-01T09:00:00Z" } } ] });
    t["references"] = json!({ "assignees": ["p1"], "concerns": ["g1"], "parent": ["proj"], "escalateTo": ["boss"] });
    let mut k = Kernel::with(vec![t, other("p1"), other("g1"), other("proj"), other("boss"), other("p2")]);
    k.creators = ["owner", "worker"].into();
    k
}

/// `monthly` whose template carries a deadline facet.
fn monthly_deadline() -> Kernel {
    let k = monthly();
    k.objects.borrow_mut().get_mut("t1").unwrap()["parts"].as_array_mut().unwrap().push(
        json!({ "type": DEADLINE, "attributes": { "direction": "against_us", "reminderAt": "2026-10-26T09:00:00Z", "effect": "Penalty", "basis": null } }));
    k
}

/// `k` with its generator, started by `owner`.
fn start(k: Kernel) -> Kernel {
    on_series_start(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    k
}

/// `monthly` with its generator, started by `owner`.
fn started() -> Kernel {
    start(monthly())
}

// ---------- completing ----------

#[test]
fn plain_task_gets_done_and_done_at() {
    let k = Kernel::with(vec![task_view("t1", json!({ "subject": "Call back", "status": "open" }))]);
    let r = complete(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r, json!({ "id": "t1", "changed": true, "next": null }));
    assert_eq!(k.attr("t1", "status"), "done");
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
}

#[test]
fn completing_twice_changes_nothing() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "done", "doneAt": "2026-11-01T00:00:00Z" }))]);
    assert_eq!(complete(&k.who("caller"), &json!({ "id": "t1" })).unwrap(), json!({ "id": "t1", "changed": false }));
    assert_eq!(k.writes(), 0);
}

#[test]
fn complete_takes_only_id() {
    let k = monthly();
    for key in ["assignees", "escalateTo", "concerns", "parent", "series"] {
        let e = err(complete(&k.who("worker"), &json!({ "id": "t1", key: ["p2"] })));
        assert_eq!(e["error_id"], "tasks.bad_params");
        assert_eq!(e["params"]["param"], key);
        assert!(e["hint"].as_str().is_some_and(|h| !h.is_empty()));
    }
    assert_eq!(err_id(complete(&k.who("worker"), &json!({}))), "tasks.bad_params");
    assert_eq!(k.writes(), 0);
}

#[test]
fn other_objects_are_no_tasks() {
    let k = Kernel::with(vec![other("x")]);
    let e = err(complete(&k.who("caller"), &json!({ "id": "x" })));
    assert_eq!(e["error_id"], "tasks.not_a_task");
    assert_eq!(e["status"], 404);
    assert!(complete(&k.who("caller"), &json!({ "id": "missing" })).is_err());
}

// ---------- starting and ending a series ----------

#[test]
fn starting_a_series_makes_one_generator_in_the_starters_identity() {
    let k = started();
    assert_eq!(k.generators_of("t1"), vec![("g0".to_string(), "owner")]);
    // the hook runs again (another update): nothing new
    assert_eq!(on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap(), json!({ "changed": false }));
    assert_eq!(k.generators_of("t1").len(), 1);
}

#[test]
fn occurrences_are_no_templates() {
    let mut o = task_view("o1", json!({ "status": "open", "recurrence": "FREQ=DAILY" }));
    o["references"] = json!({ "series": ["t0"] });
    let k = Kernel::with(vec![o]);
    assert_eq!(on_series_start(&k.who("owner"), &json!({ "id": "o1" })).unwrap(), json!({ "changed": false }));
    assert!(k.generators.borrow().is_empty());
}

#[test]
fn an_unsupported_rule_is_refused_when_set() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "open", "recurrence": "FREQ=MONTHLY;BYSETPOS=-1;BYDAY=MO" }))]);
    let e = err(on_series_start(&k.who("owner"), &json!({ "id": "t1" })));
    assert_eq!(e["error_id"], "tasks.unsupported_rrule");
    assert_eq!(e["status"], 422);
    assert!(k.generators.borrow().is_empty());
    // complete reports it before writing anything
    assert_eq!(err_id(complete(&k.who("owner"), &json!({ "id": "t1" }))), "tasks.unsupported_rrule");
    assert_eq!(k.writes(), 0);
}

#[test]
fn a_drone_cannot_start_a_series() {
    let mut k = monthly();
    k.drones = ["drone"].into();
    k.creators.insert("drone");
    let e = err(on_series_start(&k.who("drone"), &json!({ "id": "t1" })));
    assert_eq!(e["error_id"], "tasks.series_needs_person");
    assert!(e["hint"].as_str().unwrap().contains("adoptSeries"));
}

#[test]
fn ending_a_series_removes_its_generator() {
    let k = started();
    assert_eq!(on_series_end(&k.who("caller"), &json!({ "id": "t1" })).unwrap(), json!({ "changed": true }));
    assert!(k.generators_of("t1").is_empty());
    assert_eq!(on_series_end(&k.who("caller"), &json!({ "id": "t1" })).unwrap(), json!({ "changed": false }));
}

#[test]
fn the_generator_of_another_series_is_never_touched() {
    let k = started();
    k.add_generator("t9", "someone");
    on_series_end(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(k.generators_of("t9").len(), 1);
}

// ---------- the next occurrence ----------

#[test]
fn an_assignee_completes_and_the_generator_follows() {
    let k = start(monthly_deadline());
    let r = complete(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r, json!({ "id": "t1", "changed": true, "next": null, "pending": true }));
    assert!(k.occurrences("t1").is_empty());

    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(r, json!({ "series": "t1", "changed": true, "next": "new-1", "due": "2026-12-07T09:00:00Z" }));
    let next = k.obj("new-1");
    assert_eq!(next["room"], "r1");
    assert_eq!(part(&next, TASK).unwrap(), json!({ "subject": "Monthly report", "status": "open",
        "due": "2026-12-07T09:00:00Z", "plannedAt": "2026-12-04T09:00:00Z" }).as_object().unwrap());
    assert_eq!(part(&next, DEADLINE).unwrap(), json!({ "direction": "against_us", "effect": "Penalty", "reminderAt": "2026-11-30T09:00:00Z" }).as_object().unwrap());
    assert_eq!(next["references"], json!({ "series": ["t1"], "assignees": ["p1"], "concerns": ["g1"], "parent": ["proj"], "escalateTo": ["boss"] }));
    assert_eq!(k.refs("t1", "current"), json!(["new-1"]));
    assert_eq!(k.attr("t1", "advancedAt"), "2026-11-27T15:00:00Z");
    // everything after completing was written by the series' owner, in one order
    assert_eq!(k.log.borrow().iter().skip(1).map(|(who, _)| *who).collect::<Vec<_>>(), vec!["owner"]);

    // the next hour: nothing to do
    let writes = k.writes();
    assert_eq!(advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap(), json!({ "series": "t1", "changed": false }));
    assert_eq!(k.writes(), writes);
}

#[test]
fn the_owner_gets_the_next_occurrence_at_once() {
    let k = started();
    let r = complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r["next"], "new-1");
    assert_eq!(advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap()["changed"], false);
    assert_eq!(k.occurrences("t1"), vec!["new-1"]);
}

#[test]
fn with_a_deadline_the_generator_follows() {
    let k = start(monthly_deadline());
    assert_eq!(complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap()["pending"], true);
    assert!(k.occurrences("t1").is_empty());
}

#[test]
fn setting_status_done_goes_the_same_way() {
    let k = started();
    k.who("owner").order(&json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done" } } }])).unwrap();
    let r = on_done(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r["next"], "new-1");
    // the hook's own update and a later complete change nothing more
    assert_eq!(on_done(&k.who("owner"), &json!({ "id": "t1" })).unwrap()["changed"], false);
    assert_eq!(complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap()["changed"], false);
    assert_eq!(k.occurrences("t1").len(), 1);
}

#[test]
fn current_moves_from_occurrence_to_occurrence() {
    let k = started();
    complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    let r = complete(&k.who("owner"), &json!({ "id": "new-1" })).unwrap();
    assert_eq!(r["next"], "new-2");
    assert_eq!(r["due"], "2027-01-04T09:00:00Z");
    assert_eq!(k.refs("t1", "current"), json!(["new-2"]));
    assert_eq!(k.attr("new-1", "advancedAt"), "2026-11-27T15:00:00Z");
    assert_eq!(k.refs("new-2", "series"), json!(["t1"]));
}

#[test]
fn an_old_occurrence_completed_again_starts_nothing() {
    let k = started();
    complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    // reopened and done again: it is no longer the current one
    k.who("owner").order(&json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "open", "doneAt": null } } }])).unwrap();
    assert_eq!(complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap()["next"], Value::Null);
    assert_eq!(k.occurrences("t1").len(), 1);
}

#[test]
fn a_changed_template_aborts_the_whole_order() {
    let k = started();
    complete(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    let s = load_series(&k.who("owner"), "t1").unwrap().unwrap();
    k.who("worker").order(&json!([{ "op": "update", "id": "t1", "types": { TASK: { "subject": "Renamed" } } }])).unwrap();
    assert_eq!(err_id(create_next(&k.who("owner"), &s)), "version.changed");
    assert!(k.occurrences("t1").is_empty());
    // the next run reads again and succeeds
    assert_eq!(advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap()["next"], "new-1");
}

#[test]
fn another_worker_leaves_it_to_the_owner_who_sees_more() {
    let mut k = started();
    // the worker cannot see the related object of another module; the owner can
    k.hidden.insert("worker", ["g1".to_string()].into());
    let r = complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r["pending"], true);
    advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(k.refs("new-1", "concerns"), json!(["g1"]));
}

#[test]
fn what_the_owner_cannot_see_is_not_carried_over() {
    let mut k = started();
    k.hidden.insert("owner", ["g1".to_string(), "boss".to_string()].into());
    complete(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(k.obj("new-1")["references"], json!({ "series": ["t1"], "assignees": ["p1"], "parent": ["proj"] }));
}

#[test]
fn truncated_ends_are_read_completely() {
    let k = started();
    {
        let mut objects = k.objects.borrow_mut();
        let t = objects.get_mut("t1").unwrap();
        t["referencesTruncated"] = json!(["assignees"]);
        t["allReferences"] = json!({ "assignees": ["p1", "p2"] });
    }
    complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(k.refs("new-1", "assignees"), json!(["p1", "p2"]));
}

#[test]
fn count_ends_the_series_and_removes_the_generator() {
    let mut k = Kernel::with(vec![task_view("t1", json!({ "status": "open", "recurrence": "FREQ=WEEKLY;COUNT=2", "due": "2026-11-02T09:00:00Z" }))]);
    k.creators = ["worker"].into();
    on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap()["next"], "new-1");
    let r = complete(&k.who("worker"), &json!({ "id": "new-1" })).unwrap();
    assert_eq!(r["seriesEnded"], true);
    assert_eq!(k.attr("new-1", "advancedAt"), "2026-11-27T15:00:00Z");
    assert!(k.generators_of("t1").is_empty());
    assert_eq!(k.occurrences("t1").len(), 1);
}

#[test]
fn until_ends_the_series() {
    let mut k = Kernel::with(vec![task_view("t1", json!({ "status": "open", "recurrence": "FREQ=MONTHLY;UNTIL=20261231T000000Z", "due": "2026-12-15T09:00:00Z" }))]);
    k.creators = ["worker"].into();
    on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap()["seriesEnded"], true);
    assert!(k.occurrences("t1").is_empty());
}

#[test]
fn a_series_without_due_counts_from_now() {
    let mut k = Kernel::with(vec![task_view("t1", json!({ "status": "open", "recurrence": "FREQ=DAILY" }))]);
    k.creators = ["worker"].into();
    on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap()["due"], "2026-11-28T15:00:00Z");
}

#[test]
fn advance_without_a_template_ends_the_generator() {
    let k = started();
    k.who("worker").order(&json!([{ "op": "update", "id": "t1", "types": { TASK: { "recurrence": null } } }])).unwrap();
    assert_eq!(advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap()["seriesEnded"], true);
    assert!(k.generators_of("t1").is_empty());
}

#[test]
fn a_series_without_generator_asks_to_be_adopted() {
    let k = monthly();
    let r = complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r, json!({ "id": "t1", "changed": true, "next": null, "seriesNeedsAdoption": true, "series": "t1" }));
    assert!(k.occurrences("t1").is_empty());
}

/// A series from before generators: occurrences with `series` and a copied rule, no `current`.
fn older_series() -> Kernel {
    let k = monthly();
    for (id, due, status) in [("o1", "2026-12-07T09:00:00Z", "done"), ("o2", "2027-01-04T09:00:00Z", "open")] {
        let mut o = task_view(id, json!({ "status": status, "due": due, "doneAt": if status == "done" { json!("2026-12-07T10:00:00Z") } else { Value::Null }, "recurrence": "FREQ=MONTHLY;BYDAY=1MO" }));
        o["references"] = json!({ "series": ["t1"], "assignees": ["p1"] });
        k.objects.borrow_mut().insert(id.into(), o);
    }
    k
}

#[test]
fn an_older_series_asks_to_be_adopted_from_any_occurrence() {
    let k = older_series();
    for who in ["caller", "worker"] {
        k.who("worker").order(&json!([{ "op": "update", "id": "o2", "types": { TASK: { "status": "open", "doneAt": null } } }])).unwrap();
        let r = complete(&k.who(who), &json!({ "id": "o2" })).unwrap();
        assert_eq!(r["seriesNeedsAdoption"], true, "{who}");
        assert_eq!(r["series"], "t1");
    }
    assert!(k.objects.borrow().keys().all(|id| !id.starts_with("new-")));
    // its occurrences still carry the copied rule, but none of them starts a series
    assert_eq!(on_series_start(&k.who("worker"), &json!({ "id": "o1" })).unwrap(), json!({ "changed": false }));
    assert!(k.generators.borrow().is_empty());
}

// ---------- adopting ----------

#[test]
fn adopting_replaces_the_generator() {
    let k = started();
    let r = adopt_series(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r, json!({ "series": "t1", "generator": "g0", "replaced": true, "current": "t1" }));
    // the new owner now gets the next occurrence at once
    assert_eq!(complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap()["next"], "new-1");
    assert_eq!(k.generators_of("t1"), vec![("g0".to_string(), "worker")]);
}

#[test]
fn adopting_an_older_series_finds_its_latest_occurrence() {
    let k = older_series();
    let r = adopt_series(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r["current"], "o2");
    assert_eq!(k.refs("t1", "current"), json!(["o2"]));
    // the new owner completes: next at once; an assignee would get pending
    let r = complete(&k.who("worker"), &json!({ "id": "o2" })).unwrap();
    assert_eq!(r["due"], "2027-02-01T09:00:00Z");
    assert_eq!(k.refs("t1", "current"), json!([r["next"]]));
}

#[test]
fn adopting_catches_up_a_done_occurrence() {
    let k = older_series();
    k.who("worker").order(&json!([{ "op": "update", "id": "o2", "types": { TASK: { "status": "done" } } }])).unwrap();
    let r = adopt_series(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r["next"], "new-1");
    assert_eq!(r["due"], "2027-02-01T09:00:00Z");
}

#[test]
fn starting_or_adopting_needs_the_right_to_create() {
    let k = monthly();
    let e = err(on_series_start(&k.who("caller"), &json!({ "id": "t1" })));
    assert_eq!(e["error_id"], "tasks.series_needs_create");
    assert_eq!(e["status"], 422);
    on_series_start(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    // an assignee may write the template but not take the series over
    assert_eq!(err_id(adopt_series(&k.who("caller"), &json!({ "id": "t1" }))), "tasks.series_needs_create");
    assert_eq!(k.generators_of("t1"), vec![("g0".to_string(), "owner")]);
}

#[test]
fn a_rule_is_checked_whenever_it_is_written() {
    let k = Kernel::with(vec![
        task_view("a", json!({ "status": "open", "recurrence": "FREQ=WEEKLY" })),
        task_view("b", json!({ "status": "open", "recurrence": "   " })),
        task_view("c", json!({ "status": "open", "recurrence": "FREQ=SECONDLY" })),
        task_view("d", json!({ "status": "open" })),
    ]);
    let c = k.who("caller");
    assert!(check_rule(&c, &json!({ "id": "a" })).is_ok());
    assert_eq!(err_id(check_rule(&c, &json!({ "id": "b" }))), "tasks.unsupported_rrule");
    assert_eq!(err_id(check_rule(&c, &json!({ "id": "c" }))), "tasks.unsupported_rrule");
    assert!(check_rule(&c, &json!({ "id": "d" })).is_ok());
}

#[test]
fn adopting_needs_a_template_and_write() {
    let mut k = monthly();
    let mut o = task_view("o1", json!({ "status": "open" }));
    o["references"] = json!({ "series": ["t1"] });
    k.objects.borrow_mut().insert("o1".into(), o);
    let e = err(adopt_series(&k.who("worker"), &json!({ "id": "o1" })));
    assert_eq!(e["error_id"], "tasks.not_a_template");
    assert!(e["hint"].as_str().unwrap().contains("occurrence"));
    k.no_write = ["caller"].into();
    assert_eq!(err_id(adopt_series(&k.who("caller"), &json!({ "id": "t1" }))), "tasks.adopt_needs_write");
    assert!(k.generators.borrow().is_empty());
}

// ---------- the hook onDone ----------

#[test]
fn reopening_clears_done_at() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "open", "doneAt": "2026-11-01T00:00:00Z" }))]);
    let r = on_done(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r, json!({ "id": "t1", "changed": true, "reopened": true }));
    assert_eq!(k.attr("t1", "doneAt"), Value::Null);
}

#[test]
fn the_hook_skips_an_unsupported_rule_but_completes() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "done", "recurrence": "FREQ=SECONDLY" }))]);
    let r = on_done(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r, json!({ "id": "t1", "changed": true, "skipped": "tasks.unsupported_rrule" }));
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
}

#[test]
fn the_hook_ignores_open_tasks_and_other_objects() {
    let k = Kernel::with(vec![task_view("t1", json!({ "status": "open" })), other("x")]);
    assert_eq!(on_done(&k.who("caller"), &json!({ "id": "t1" })).unwrap()["changed"], false);
    assert_eq!(on_done(&k.who("caller"), &json!({ "id": "x" })).unwrap()["changed"], false);
    assert_eq!(on_done(&k.who("caller"), &json!({})).unwrap()["changed"], false);
    assert_eq!(k.writes(), 0);
}

// ---------- escalate ----------

fn deadline_task(id: &str, direction: &str, eligible: bool, refs: Value) -> Value {
    json!({ "id": id, "parts": [
        { "type": TASK, "attributes": { "status": "open", "eligible": eligible } },
        { "type": DEADLINE, "attributes": { "direction": direction } } ], "references": refs, "_version": 1 })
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
    let system = k.who("system");
    let r = escalate(&system).unwrap();
    assert_eq!(r, json!({ "escalated": ["b-deadline", "a-task"], "skipped": [] }));
    assert_eq!(k.attr("a-task", "escalatedAt"), "2026-11-27T15:00:00Z");
    assert_eq!(k.refs("a-task", "assignees"), json!(["p1", "boss"]));
    assert_eq!(k.refs("b-deadline", "assignees"), json!(["boss"]));
    assert_eq!(k.attr("c-for-us", "escalatedAt"), Value::Null);
    assert_eq!(k.attr("d-not-yet", "escalatedAt"), Value::Null);
    // a second run escalates nothing again
    let writes = k.writes();
    assert_eq!(escalate(&system).unwrap(), json!({ "escalated": [], "skipped": [] }));
    assert_eq!(k.writes(), writes);
}

#[test]
fn escalation_pages_and_stops_at_the_budget() {
    let tasks: Vec<Value> = (0..250).map(|i| task_view(&format!("t{i:03}"), json!({ "status": "open", "eligible": true }))).collect();
    let k = Kernel::with(tasks);
    let system = k.who("system");
    assert_eq!(escalate(&system).unwrap()["escalated"].as_array().unwrap().len(), ESCALATE_BUDGET);
    assert_eq!(escalate(&system).unwrap()["escalated"].as_array().unwrap().len(), 50);
    assert_eq!(escalate(&system).unwrap()["escalated"].as_array().unwrap().len(), 0);
}

/// Three overdue tasks `a`, `b`, `c`, each escalating to `boss`.
fn three_overdue() -> Kernel {
    let mut objects: Vec<Value> = ["a", "b", "c"]
        .iter()
        .map(|id| {
            let mut t = task_view(id, json!({ "status": "open", "eligible": true }));
            t["references"] = json!({ "escalateTo": ["boss"] });
            t
        })
        .collect();
    objects.push(other("boss"));
    Kernel::with(objects)
}

#[test]
fn escalation_skips_a_frozen_or_unwritable_task() {
    // A18: the middle one frozen
    let k = three_overdue();
    k.objects.borrow_mut().get_mut("b").unwrap()["frozen"] = json!(true);
    let r = k.atomic(|| escalate(&k.who("system"))).unwrap();
    assert_eq!(r, json!({ "escalated": ["a", "c"], "skipped": [{ "id": "b", "reason": "frozen" }] }));
    assert_eq!(k.attr("b", "escalatedAt"), Value::Null);
    assert_eq!(k.refs("b", "assignees"), json!([]));
    assert_eq!(k.attr("c", "escalatedAt"), "2026-11-27T15:00:00Z");

    // A18: the middle one not writable for the carrier
    let mut k = three_overdue();
    k.unwritable = ["b".to_string()].into();
    let r = k.atomic(|| escalate(&k.who("system"))).unwrap();
    assert_eq!(r, json!({ "escalated": ["a", "c"], "skipped": [{ "id": "b", "reason": "not_writable" }] }));
    assert_eq!(k.attr("b", "escalatedAt"), Value::Null);
}

#[test]
fn escalation_skips_a_task_the_view_shows_locked_by_someone_else() {
    let k = three_overdue();
    k.objects.borrow_mut().get_mut("b").unwrap()["locks"] = json!([{ "mode": "write", "mine": false }]);
    // a lock of the identity's own, or one in mode delete, does not hinder writing
    k.objects.borrow_mut().get_mut("c").unwrap()["locks"] = json!([{ "mode": "write", "mine": true }, { "mode": "delete", "mine": false }]);
    let r = k.atomic(|| escalate(&k.who("system"))).unwrap();
    assert_eq!(r, json!({ "escalated": ["a", "c"], "skipped": [{ "id": "b", "reason": "locked" }] }));
}

#[test]
fn a_frozen_overdue_deadline_is_skipped() {
    // A33: found through ESCALATE_DEADLINES
    let k = Kernel::with(vec![deadline_task("d1", "against_us", true, json!({ "escalateTo": ["boss"] })), other("boss")]);
    k.objects.borrow_mut().get_mut("d1").unwrap()["frozen"] = json!(true);
    let r = k.atomic(|| escalate(&k.who("system"))).unwrap();
    assert_eq!(r, json!({ "escalated": [], "skipped": [{ "id": "d1", "reason": "frozen" }] }));
    assert_eq!(k.writes(), 0);
}

#[test]
fn an_unforeseen_refusal_ends_the_run_with_the_task() {
    // A19: the kernel refuses the middle one; the run is one order, so nothing stays escalated
    for refusal in ["lock.held", "placement.denied"] {
        let mut k = three_overdue();
        k.refuse = [("b".to_string(), refusal)].into();
        for _ in 0..2 {
            let e = err(k.atomic(|| escalate(&k.who("system"))));
            assert_eq!(e["error_id"], refusal);
            assert_eq!(e["params"]["task"], "b");
            assert_eq!(e["params"]["id"], "b");
            for id in ["a", "b", "c"] {
                assert_eq!(k.attr(id, "escalatedAt"), Value::Null, "{refusal} {id}");
                assert_eq!(k.refs(id, "assignees"), json!([]));
            }
        }
        // once the cause is gone, the next run escalates all three
        k.refuse.clear();
        assert_eq!(k.atomic(|| escalate(&k.who("system"))).unwrap()["escalated"], json!(["a", "b", "c"]));
    }
}

#[test]
fn an_error_without_params_gets_them() {
    let e: Value = serde_json::from_str(&with_param(r#"{"error_id":"x"}"#.into(), "task", "t1")).unwrap();
    assert_eq!(e["params"], json!({ "task": "t1" }));
    assert_eq!(with_param("plain".into(), "task", "t1"), "plain");
}
