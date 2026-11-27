//! Operations of the tasks module, written against a small `Host` trait so that they can be tested
//! without the kernel. The component (`tasks-ops`) implements `Host` on the kernel's connection.
//!
//! Reads that decide what is linked run in the caller's identity, so nobody can link what they
//! cannot read. The next occurrence of a series is written by the module's carrier `tasks:system`,
//! so that an assignee who may change but not create tasks can still complete a series task. The
//! carrier reads tasks and carriers; related objects it cannot read are not carried over.

pub mod rrule;

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde_json::{Map, Value, json};

pub use rrule::{Rule, RuleError};

pub const TASK: &str = "tasks:Task";
pub const DEADLINE: &str = "tasks:Deadline";
pub const CARRIER: &str = "tasks:system";

/// Reference ends carried over to the next occurrence (besides `series`), with their reference.
const CARRIED: [(&str, &str); 4] = [
    ("assignees", "tasks:Task.assignees"),
    ("concerns", "tasks:Task.concerns"),
    ("parent", "tasks:Task.parent"),
    ("escalateTo", "tasks:Task.escalateTo"),
];

/// Ends that decide who may access a task (a profile's rights path runs over them). Giving them
/// is granting access, so `complete` takes them over from the task and never from parameters.
const RIGHTS_RELEVANT: [&str; 2] = ["assignees", "escalateTo"];

/// Most tasks one run of `escalate` handles; the rest follows in the next run.
pub const ESCALATE_BUDGET: usize = 200;

/// What the operations need from the kernel. Every call is checked against the rights of the
/// handle's identity.
pub trait Host {
    /// One object as the kernel's object view: `parts` with attributes per type, `references`
    /// (`{end: [id, …]}`, at most 100 per end) and `referencesTruncated` (ends with more).
    fn get(&self, id: &str) -> Result<Value, String>;
    /// `{"where", "after"?, "limit"?}` on a type; answers `{"items": [...], "next": id | null}`.
    fn query(&self, t: &str, filter: &Value) -> Result<Value, String>;
    /// IDs at a reference end, from `offset`, at most `limit`.
    fn ends(&self, id: &str, end: &str, offset: u32, limit: u32) -> Result<Vec<String>, String>;
    /// Apply operations in the open order; returns `{local name or index: id}`.
    fn order(&self, ops: &Value) -> Result<Value, String>;
    /// A handle acting as the module's carrier `tasks:system`.
    fn system(&self) -> Result<Box<dyn Host + '_>, String>;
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

fn text<'a>(attrs: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    attrs.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}

/// All IDs at a reference end, page by page.
fn all_ends(host: &dyn Host, id: &str, end: &str) -> Result<Vec<String>, String> {
    let mut out = vec![];
    loop {
        let page = host.ends(id, end, out.len() as u32, 500)?;
        let n = page.len();
        out.extend(page);
        if n < 500 {
            return Ok(out);
        }
    }
}

/// The IDs at one reference end of a viewed object, complete even when the view truncated them.
fn end_of(host: &dyn Host, view: &Value, id: &str, end: &str) -> Result<Vec<String>, String> {
    let truncated = view["referencesTruncated"].as_array().is_some_and(|a| a.iter().any(|e| e == end));
    if truncated {
        return all_ends(host, id, end);
    }
    Ok(view["references"][end].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default())
}

/// IDs given for one reference in the parameters: `None` when absent, else a string or an array.
fn param_ids(params: &Value, key: &str) -> Result<Option<Vec<String>>, String> {
    let bad = || error("tasks.bad_params", "references are given as IDs", json!({ "param": key }));
    match &params[key] {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(vec![s.clone()])),
        Value::Array(a) => a.iter().map(|x| x.as_str().map(String::from).ok_or_else(bad)).collect::<Result<_, _>>().map(Some),
        _ => Err(bad()),
    }
}

/// The references of a task that the next occurrence takes over, keyed by end (`series` too).
type Refs = Vec<(String, Vec<String>)>;

fn refs_get<'a>(refs: &'a Refs, end: &str) -> &'a [String] {
    refs.iter().find(|(e, _)| e == end).map(|(_, v)| v.as_slice()).unwrap_or(&[])
}

/// The task's own references, read in the caller's identity; a parameter replaces an end and
/// each of its IDs must be readable by the caller. Rights-relevant ends cannot be given.
fn read_refs(host: &dyn Host, view: &Value, id: &str, params: &Value) -> Result<Refs, String> {
    if let Some(end) = RIGHTS_RELEVANT.iter().find(|e| !params[**e].is_null()) {
        return Err(error("tasks.bad_params", "this end decides who may access the task and is taken over from the task", json!({ "param": end })));
    }
    let mut refs = Refs::new();
    for end in CARRIED.iter().map(|(e, _)| *e).chain(["series"]) {
        let ids = match param_ids(params, end)? {
            Some(given) => {
                for r in &given {
                    host.get(r).map_err(|e| error("tasks.unreadable_ref", "a given reference is not readable for the caller", json!({ "id": r, "detail": e })))?;
                }
                given
            }
            None => end_of(host, view, id, end)?,
        };
        if (end == "parent" || end == "series") && ids.len() > 1 {
            return Err(error("tasks.bad_params", "parent and series take one ID", json!({ "param": end })));
        }
        refs.push((end.to_string(), ids));
    }
    Ok(refs)
}

/// What the series generator needs: the rule (from the task or its template) and the template.
struct Series {
    rule: Rule,
    template: String,
}

fn rule_error(e: RuleError) -> String {
    error("tasks.unsupported_rrule", "the recurrence rule uses parts this module does not support", json!({ "part": e.part, "reason": e.reason }))
}

/// The series a task belongs to, or `None` when neither the task nor its template has a rule.
fn series_of(host: &dyn Host, id: &str, task: &Map<String, Value>, refs: &Refs) -> Result<Option<Series>, String> {
    let template = refs_get(refs, "series").first().cloned().unwrap_or_else(|| id.to_string());
    let rule_text = match text(task, "recurrence") {
        Some(t) => Some(t.to_string()),
        None if template != id => part(&host.get(&template)?, TASK).and_then(|t| text(t, "recurrence")).map(String::from),
        None => None,
    };
    match rule_text {
        Some(t) => Ok(Some(Series { rule: Rule::parse(&t).map_err(rule_error)?, template })),
        None => Ok(None),
    }
}

/// Creates the next occurrence of a series after the completed task, as the module's carrier.
/// Returns the result fields `next`, `due` or `seriesEnded`.
fn generate(host: &dyn Host, view: &Value, task: &Map<String, Value>, series: &Series, refs: &Refs, now: DateTime<Utc>) -> Result<Value, String> {
    if let Some(count) = series.rule.count {
        let existing = 1 + all_ends(host, &series.template, "occurrences")?.len();
        if existing >= count as usize {
            return Ok(json!({ "next": null, "seriesEnded": true }));
        }
    }
    let due = time(task.get("due"));
    let Some(next_due) = series.rule.next_after(due.unwrap_or(now)) else {
        return Ok(json!({ "next": null, "seriesEnded": true }));
    };
    let system = host.system()?;
    let types = next_occurrence(task, part(view, DEADLINE), due, next_due);
    let created = system.order(&json!([{ "op": "create", "ref": "next", "types": types }]))?;
    let next = created["next"].as_str().ok_or_else(|| error("tasks.internal", "the kernel returned no ID for the new occurrence", json!({})))?.to_string();
    let mut links = vec![json!({ "op": "link", "reference": "tasks:Task.series", "from": next, "to": series.template })];
    let mut skipped = vec![];
    for (end, reference) in CARRIED {
        for t in refs_get(refs, end) {
            // related objects may be of any type; the carrier links only those it can read
            if end == "concerns" && system.get(t).is_err() {
                skipped.push(t.clone());
                continue;
            }
            links.push(json!({ "op": "link", "reference": reference, "from": next, "to": t }));
        }
    }
    system.order(&Value::Array(links))?;
    let mut out = json!({ "next": next, "due": stamp(next_due) });
    if !skipped.is_empty() {
        out["skippedConcerns"] = json!(skipped);
    }
    Ok(out)
}

fn merge(mut a: Value, b: Value) -> Value {
    if let (Some(a), Value::Object(b)) = (a.as_object_mut(), b) {
        a.extend(b);
    }
    a
}

/// `complete {id, concerns?, parent?, series?}`: marks the task done,
/// sets `doneAt` and, for a task of a series, creates the next occurrence. The references come
/// from the task; a parameter replaces one end.
pub fn complete(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let id = params["id"].as_str().ok_or_else(|| error("tasks.bad_params", "parameter id (the task) is required", json!({})))?;
    let view = host.get(id)?;
    let task = part(&view, TASK).ok_or_else(|| error("tasks.not_a_task", "the object is not a task", json!({ "id": id })))?;
    if text(task, "status") == Some("done") {
        return Ok(json!({ "id": id, "changed": false }));
    }
    let refs = read_refs(host, &view, id, params)?;
    let series = series_of(host, id, task, &refs)?;
    let now = host.now();
    // status and doneAt together: the hook onDone then finds doneAt set and leaves the rest to us
    host.order(&json!([{ "op": "update", "id": id, "types": { TASK: { "status": "done", "doneAt": stamp(now) } } }]))?;
    let out = json!({ "id": id, "changed": true, "next": null });
    match series {
        Some(s) => Ok(merge(out, generate(host, &view, task, &s, &refs, now)?)),
        None => Ok(out),
    }
}

/// Hook `onDone` (after update of a task): a done task without `doneAt` gets it and, in a series,
/// its next occurrence; a task set back from done loses `doneAt`. Its own updates find nothing
/// left to do, which ends the chain of hooks.
pub fn on_done(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let Some(id) = params["id"].as_str() else { return Ok(json!({ "changed": false })) };
    let view = host.get(id)?;
    let Some(task) = part(&view, TASK) else { return Ok(json!({ "changed": false })) };
    let done = text(task, "status") == Some("done");
    let has_done_at = text(task, "doneAt").is_some();
    if !done && has_done_at {
        host.order(&json!([{ "op": "update", "id": id, "types": { TASK: { "doneAt": null } } }]))?;
        return Ok(json!({ "id": id, "changed": true, "reopened": true }));
    }
    if !done || has_done_at {
        return Ok(json!({ "id": id, "changed": false }));
    }
    let now = host.now();
    host.order(&json!([{ "op": "update", "id": id, "types": { TASK: { "doneAt": stamp(now) } } }]))?;
    let out = json!({ "id": id, "changed": true, "next": null });
    let refs = read_refs(host, &view, id, &Value::Null)?;
    // an unusable rule must not block completing the task; complete reports it instead
    match series_of(host, id, task, &refs) {
        Ok(Some(s)) => Ok(merge(out, generate(host, &view, task, &s, &refs, now)?)),
        Ok(None) => Ok(out),
        Err(e) if e.contains("\"tasks.unsupported_rrule\"") => Ok(merge(out, json!({ "skipped": "tasks.unsupported_rrule" }))),
        Err(e) => Err(e),
    }
}

/// Deadlines against us whose reminder date has come (or, without one, whose due date passed).
pub const ESCALATE_DEADLINES: &str = "direction = 'against_us' and status != 'done' and escalatedAt.empty() and (reminderAt <= now() or (reminderAt.empty() and due < now()))";
/// Overdue tasks; those with a deadline facet are left to `ESCALATE_DEADLINES`.
pub const ESCALATE_TASKS: &str = "due < now() and status != 'done' and escalatedAt.empty()";

/// IDs of the tasks to escalate now, at most `ESCALATE_BUDGET`.
fn escalation_candidates(host: &dyn Host) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = vec![];
    for (t, wh, skip_deadlines) in [(DEADLINE, ESCALATE_DEADLINES, false), (TASK, ESCALATE_TASKS, true)] {
        let mut after = Value::Null;
        while out.len() < ESCALATE_BUDGET {
            let page = host.query(t, &json!({ "where": wh, "after": after, "limit": 100 }))?;
            for item in page["items"].as_array().into_iter().flatten() {
                if skip_deadlines && part(item, DEADLINE).is_some() {
                    continue;
                }
                if let Some(id) = item["id"].as_str().filter(|id| !out.iter().any(|o| o == id)) {
                    out.push(id.to_string());
                }
            }
            after = page["next"].clone();
            if after.is_null() {
                break;
            }
        }
    }
    out.truncate(ESCALATE_BUDGET);
    Ok(out)
}

/// Schedule `escalate` (hourly, as `tasks:system`): marks due tasks with `escalatedAt` and adds the
/// targets of `escalateTo` to `assignees`. Each task is escalated once; emptying `escalatedAt` arms
/// it again.
pub fn escalate(host: &dyn Host) -> Result<Value, String> {
    let now = stamp(host.now());
    let mut done = vec![];
    for id in escalation_candidates(host)? {
        let view = host.get(&id)?;
        let Some(task) = part(&view, TASK) else { continue };
        if text(task, "escalatedAt").is_some() {
            continue;
        }
        let assignees = end_of(host, &view, &id, "assignees")?;
        let mut ops = vec![json!({ "op": "update", "id": id, "types": { TASK: { "escalatedAt": now } } })];
        for target in end_of(host, &view, &id, "escalateTo")? {
            if !assignees.contains(&target) {
                ops.push(json!({ "op": "link", "reference": "tasks:Task.assignees", "from": id, "to": target }));
            }
        }
        host.order(&Value::Array(ops))?;
        done.push(id);
    }
    Ok(json!({ "escalated": done }))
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
mod tests;
