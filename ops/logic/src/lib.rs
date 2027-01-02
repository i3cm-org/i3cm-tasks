//! Operations of the tasks module, written against a small `Host` trait so that they can be tested
//! without the kernel. The component (`tasks-ops`) implements `Host` on the kernel's connection.
//!
//! A series is a task with a recurrence rule, its template; its occurrences point to it with
//! `series`, and the template points to the latest one with `current` (itself while it has none).
//! Every series has one generator of the module, named `series:<template>`, that runs `advance`
//! hourly in the identity of whoever started or adopted the series. `advance` creates the next
//! occurrence once the current one is closed, with that person's rights. Closing the current
//! occurrence in any way (`complete`, or writing `status`) creates it at once in the object hook
//! `onTaskStep` when the person closing it owns the generator, may create a task beside it and the
//! task carries no deadline; otherwise the generator follows. A series without a generator waits
//! until someone adopts it (`adopt_series`).
//!
//! `onTaskStep` runs after every step of a task (create, update, attach, detach, a link at
//! `parent` or `subtasks`) and checks what depends on the step; `checkTasks` runs once at the end
//! of an order, only reads and checks the rules on the end state.

pub mod rrule;

use chrono::{DateTime, Duration, NaiveDate, SecondsFormat, Utc};
use serde_json::{Map, Value, json};

pub use rrule::{Rule, RuleError};

pub const TASK: &str = "tasks:Task";
pub const DEADLINE: &str = "tasks:Deadline";

/// Reference ends carried over to the next occurrence, with their reference.
const CARRIED: [(&str, &str); 4] = [
    ("assignees", "tasks:Task.assignees"),
    ("concerns", "tasks:Task.concerns"),
    ("parent", "tasks:Task.parent"),
    ("escalateTo", "tasks:Task.escalateTo"),
];

/// Rule of the generator behind every series: it only looks whether the current occurrence is done.
pub const GENERATOR_RULE: &str = "FREQ=HOURLY";

/// Cost budget of one order the tray migration and `repairTrays` write: about the number of
/// objects one order may write and place within the kernel's deadline of 10 s.
pub const CHUNK_COST: usize = 400;
/// Above this cost a holder gets no tray from `repairTrays` or the tray migration (`oversized`);
/// between `CHUNK_COST` and this, one is written alone. Derived from the
/// budget until the server has measured how much one order can write; raise it only after that
/// measurement.
pub const OVERSIZED: usize = CHUNK_COST * 7 / 5;
/// Cost of a holder that has no tray yet: the tray with its rooms and assignments.
pub const TRAY_COST: usize = 20;
/// Levels of subtasks that a placement of their whole reaches.
pub const SUBTASK_DEPTH: usize = 4;

/// The module's room for tasks; the next occurrence of a series goes there when no other room fits.
pub const TASKS_ROOM: &str = "tasks";
/// The module's room the rooms of the trays lie in.
pub const TRAYS_ROOM: &str = "tasks-trays";
/// The kernel's type of rooms.
pub const ROOM: &str = "base:Room";
/// The kernel's supertype of accounts and groups, the holders of rights.
pub const CARRIER: &str = "base:Carrier";
/// The trays of a holder, attached to it.
pub const TRAY: &str = "tasks:Tray";
/// The required attribute of a tray: when it was attached.
pub const TRAY_SINCE: &str = "traySince";

/// What the operations need from the kernel. Every call is checked against the rights of the
/// handle's identity.
pub trait Host {
    /// One object as the kernel's object view: `room`, `parts` with attributes per type,
    /// `references` (`{end: [id, …]}`, at most 100 per end), `referencesTruncated` and `_version`.
    fn get(&self, id: &str) -> Result<Value, String>;
    /// `{"where", "after"?, "limit"?}` on a type; answers `{"items": [...], "next": id | null}`.
    fn query(&self, t: &str, filter: &Value) -> Result<Value, String>;
    /// IDs at a reference end, from `offset`, at most `limit`.
    fn ends(&self, id: &str, end: &str, offset: u32, limit: u32) -> Result<Vec<String>, String>;
    /// Apply operations in the open order (`[ops]` or `{"ops", "expectVersions"}`); returns
    /// `{local name: id}`.
    fn order(&self, ops: &Value) -> Result<Value, String>;
    /// The module's generators: `create`, `update`, `remove`, `list`.
    fn generator(&self, request: &Value) -> Result<Value, String>;
    /// May the identity do `art` on the object now?
    fn may(&self, id: &str, art: &str) -> Result<bool, String>;
    /// May the identity create an object of type `t` now: in the room `target`, or, for an
    /// object `target` the type cannot be attached to, in one of that object's rooms? `false`
    /// when the kernel cannot tell.
    fn may_create(&self, target: &str, t: &str) -> bool;
    /// The account the handle acts as.
    fn me(&self) -> String;
    fn now(&self) -> DateTime<Utc>;
    /// A handle acting as the module's carrier `name` (`impersonate`). The kernel allows it only in
    /// operations that name the carrier.
    fn as_carrier(&self, name: &str) -> Result<Box<dyn Host + '_>, String>;
    /// The rooms of this module as `{name: id}`.
    fn module_rooms(&self) -> Result<Value, String>;
    /// What lies directly in a room: `{"objects": [{"id", "types"}], "rooms": [{"id"}], "roomsMore",
    /// "next"}`, at most `limit` objects from `cursor` ("" for the first page); child rooms only with
    /// the first page.
    fn room_children(&self, room: &str, limit: u32, cursor: &str) -> Result<Value, String>;
    /// Opens an explicit transaction for this module and the handle's account
    /// (`{"ttl", "expect"}`); answers it (`id`, `state`, `deadline`, …). Its orders run beside the
    /// open order with `order({"ops", "transaction": id})` and stay pending until it ends; its
    /// errors come back without aborting the open order.
    fn begin_transaction(&self, request: &Value) -> Result<Value, String>;
    /// Ends transaction `id` (`{"expect", "dry_run"}`): makes what it wrote valid at once, with its
    /// transaction hooks; a failure has aborted it.
    fn end_transaction(&self, id: &str, request: &Value) -> Result<Value, String>;
    /// Throws transaction `id` away.
    fn rollback_transaction(&self, id: &str) -> Result<Value, String>;
    /// This module's transactions of the handle's account (`{"state"}`): `{"items": [...]}`.
    fn transactions(&self, request: &Value) -> Result<Value, String>;
    /// Milliseconds since the kernel started this call; module code has 10 s per call.
    fn elapsed_ms(&self) -> u64;
    /// What would stand in the way of deleting `ids` if the open order deleted them now:
    /// `{"blockers": [{"object", "type", "field", "target"}], "total", "more_hidden"}`, at most
    /// 100 references from live objects the handle's identity may read (`total` the number it may
    /// see). An id the order deleted already needs no read right. Read-only: the order goes on
    /// unchanged.
    fn blockers(&self, ids: &[String]) -> Result<Value, String>;
    /// The ids of the direct holders (accounts and groups) of seat `seat` of `room` (the kernel's
    /// `seat-holders(room, seat)`): named whether or not the handle's identity reads them; a room
    /// it cannot read is `object.not_found`, a seat the room's kind lacks `seat.unknown`.
    fn seat_holders(&self, room: &str, seat: &str) -> Result<Vec<String>, String>;
    /// The protection of `room` against writing (the kernel's `room-protection`), as `GET
    /// /v1/rooms/{id}` answers it: `{"id", "protected", "protectedAt", "protectedBy", "_may"}`,
    /// `protectedBy` the nearest protected room on its path or `null`; a room the identity neither
    /// reads nor may protect is `room.unknown`.
    fn room_protection(&self, room: &str) -> Result<Value, String>;
}

/// A module error as the kernel expects it: `error_id`, `description`, `hint`, `params` and an
/// HTTP `status` (400 unless given).
pub fn error(id: &str, description: &str, hint: &str, params: Value) -> String {
    error_with(id, 400, description, hint, params)
}

pub fn error_with(id: &str, status: u16, description: &str, hint: &str, params: Value) -> String {
    json!({ "error_id": id, "status": status, "description": description, "hint": hint, "params": params }).to_string()
}

fn stamp(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn time(v: Option<&Value>) -> Option<DateTime<Utc>> {
    v.and_then(Value::as_str)
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.with_timezone(&Utc))
}

/// Attributes of one type part of an object view.
fn part<'a>(view: &'a Value, t: &str) -> Option<&'a Map<String, Value>> {
    view["parts"].as_array()?.iter().find(|p| p["type"] == t)?["attributes"].as_object()
}

/// A task is closed when it is done or cancelled: it leaves the views of open tasks, is not
/// escalated, and its series goes on.
fn is_closed(task: &Map<String, Value>) -> bool {
    matches!(text(task, "status"), Some("done" | "cancelled"))
}

/// Noon UTC of a day: where the module places a task due on a day when it needs a point in time
/// (the rule of a series, ordering occurrences). Never written to the task.
fn noon_of(day: NaiveDate) -> DateTime<Utc> {
    day.and_hms_opt(12, 0, 0).expect("noon exists").and_utc()
}

/// When a task is due: `due`, or noon UTC of `dueDate` for a task due on a day.
fn due_point(task: &Map<String, Value>) -> Option<DateTime<Utc>> {
    time(task.get("due")).or_else(|| day(task.get("dueDate")).map(noon_of))
}

fn day(v: Option<&Value>) -> Option<NaiveDate> {
    v.and_then(Value::as_str)
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
}

fn text<'a>(attrs: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    attrs
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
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
    let truncated = view["referencesTruncated"]
        .as_array()
        .is_some_and(|a| a.iter().any(|e| e == end));
    if truncated {
        return all_ends(host, id, end);
    }
    Ok(view["references"][end]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default())
}

/// Whether the view shows the object frozen.
fn is_frozen(view: &Value) -> bool {
    view["frozen"] == json!(true)
}

/// The one object at a reference end that holds at most one (`parent`, `series`, `current`, …),
/// as the view of `id` lists it: `None` when the end is empty. An end that lists more than one is
/// refused with `tasks.end_ambiguous`, never read as its first entry: the kernel checks the
/// cardinality of an end only at the end of an order, so within an order (in a hook) such an end
/// may hold a second object for a while, and a decision taken on one of them could be applied to
/// the other.
fn single_end(view: &Value, id: &str, end: &str) -> Result<Option<String>, String> {
    let targets: Vec<&str> = view["references"][end]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let truncated = view["referencesTruncated"]
        .as_array()
        .is_some_and(|a| a.iter().any(|e| e == end));
    match targets.as_slice() {
        _ if truncated => Err(end_ambiguous(id, end)),
        [] => Ok(None),
        [one] => Ok(Some(one.to_string())),
        _ => Err(end_ambiguous(id, end)),
    }
}

/// `single_end` for an end read through `ends` (no view at hand): `None` when empty,
/// `tasks.end_ambiguous` when the kernel lists more than one object.
fn single_end_of(host: &dyn Host, id: &str, end: &str) -> Result<Option<String>, String> {
    let mut targets = host.ends(id, end, 0, 2)?;
    if targets.len() > 1 {
        return Err(end_ambiguous(id, end));
    }
    Ok(targets.pop())
}

/// A reference end that holds at most one object holds several (see `single_end`).
fn end_ambiguous(id: &str, end: &str) -> String {
    error_with(
        "tasks.end_ambiguous",
        409,
        "a reference end that holds at most one object holds several",
        "Unlink the extra objects at this end before anything else in the order; it takes at most one.",
        json!({ "id": id, "end": end }),
    )
}

fn task_of<'a>(view: &'a Value, id: &str) -> Result<&'a Map<String, Value>, String> {
    part(view, TASK).ok_or_else(|| {
        error_with(
            "tasks.not_a_task",
            404,
            "the object is not a task",
            "Pass the ID of a tasks:Task.",
            json!({ "id": id }),
        )
    })
}

fn rule_error(e: RuleError) -> String {
    error_with(
        "tasks.unsupported_rrule",
        422,
        "the recurrence rule uses parts this module does not support",
        "Use FREQ=DAILY, WEEKLY, MONTHLY or YEARLY with INTERVAL, BYDAY, BYMONTHDAY, UNTIL or COUNT.",
        json!({ "part": e.part, "reason": e.reason }),
    )
}

/// The template's rule, if it is a template: a task with a rule and no `series` of its own.
fn template_rule(view: &Value) -> Option<&str> {
    // presence only: which template it is, `template_of` reads (and refuses when ambiguous)
    if view["references"]["series"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
    {
        return None;
    }
    part(view, TASK).and_then(|t| text(t, "recurrence"))
}

pub fn generator_name(template: &str) -> String {
    format!("series:{template}")
}

/// The series generator of a template, found by its name: its ID and the account it runs as.
fn find_generator(host: &dyn Host, template: &str) -> Result<Option<(String, String)>, String> {
    let name = generator_name(template);
    let list = host.generator(&json!({ "action": "list" }))?;
    Ok(list
        .as_array()
        .into_iter()
        .flatten()
        .find(|g| g["name"] == name.as_str())
        .and_then(|g| {
            Some((
                g["id"].as_str()?.to_string(),
                g["identity"].as_str().unwrap_or_default().to_string(),
            ))
        }))
}

fn remove_generator(host: &dyn Host, template: &str) -> Result<bool, String> {
    match find_generator(host, template)? {
        Some((id, _)) => {
            host.generator(&json!({ "action": "remove", "id": id }))?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Creates the series generator in the handle's identity. A drone account cannot own one
/// (`tasks.series_needs_person`).
fn create_generator(host: &dyn Host, template: &str) -> Result<String, String> {
    let request = json!({ "action": "create", "rrule": GENERATOR_RULE, "name": generator_name(template),
        "target": { "op": "tasks:advance", "params": { "series": template } } });
    let out = host.generator(&request).map_err(|e| {
        if e.contains("generator.drone") {
            error_with(
                "tasks.series_needs_person",
                422,
                "a drone account cannot run a series",
                "Let a person set the recurrence rule, or adopt the series with tasks:adoptSeries.",
                json!({ "series": template }),
            )
        } else {
            e
        }
    })?;
    out["id"].as_str().map(String::from).ok_or_else(|| {
        error_with(
            "tasks.internal",
            400,
            "the kernel returned no generator ID",
            "Report this to the operator.",
            json!({}),
        )
    })
}

/// The view of the template and of its current occurrence (the template itself while it has none).
struct Series {
    template: String,
    tview: Value,
    rule: Rule,
    current: String,
    cview: Value,
}

fn load_series(host: &dyn Host, template: &str) -> Result<Option<Series>, String> {
    let tview = host.get(template)?;
    let Some(rule) = template_rule(&tview) else {
        return Ok(None);
    };
    let rule = Rule::parse(rule).map_err(rule_error)?;
    let current = single_end(&tview, template, "current")?.unwrap_or_else(|| template.to_string());
    let cview = if current == template {
        tview.clone()
    } else {
        host.get(&current)?
    };
    Ok(Some(Series {
        template: template.to_string(),
        tview,
        rule,
        current,
        cview,
    }))
}

/// The template of the series a task belongs to: its `series`, or itself if it is a template.
/// `tasks.end_ambiguous` when the task shows more than one `series`.
fn template_of(view: &Value, id: &str) -> Result<Option<String>, String> {
    Ok(single_end(view, id, "series")?.or_else(|| template_rule(view).map(|_| id.to_string())))
}

fn needs_next(view: &Value) -> bool {
    part(view, TASK).is_some_and(|t| is_closed(t) && text(t, "advancedAt").is_none())
}

/// A series whose template, or the parent task of whose current occurrence, is frozen ends: the
/// template's `current` cannot move any more, and a frozen whole takes no new parts. The generator
/// is removed, and a current occurrence that is done, not yet advanced and not frozen itself gets
/// `advancedAt` (the series ended with it). Answers `{next: null, seriesEnded: true, frozen: true}`,
/// or nothing when neither is frozen. A parent the identity cannot read is not seen.
fn frozen_end(host: &dyn Host, s: &Series) -> Result<Option<Value>, String> {
    let mut frozen = is_frozen(&s.tview);
    if !frozen {
        for p in end_of(host, &s.cview, &s.current, "parent")? {
            if is_frozen(&host.get(&p)?) {
                frozen = true;
                break;
            }
        }
    }
    if !frozen {
        return Ok(None);
    }
    if needs_next(&s.cview) && !is_frozen(&s.cview) {
        host.order(&json!({
            "ops": [{ "op": "update", "id": s.current, "types": { TASK: { "advancedAt": stamp(host.now()) } } }],
            "expectVersions": { s.current.clone(): s.cview["_version"].clone() },
        }))?;
    }
    remove_generator(host, &s.template)?;
    Ok(Some(
        json!({ "next": null, "seriesEnded": true, "frozen": true }),
    ))
}

/// Creates the next occurrence after the current one, in the handle's identity and in the room
/// `next_room` picks, in one order that also moves `current` and marks the current one
/// `advancedAt`. Fails with `version.changed` if
/// the template or the current occurrence changed since they were read. When the rule is used up
/// (`COUNT`, `UNTIL`) only the mark is written and the generator removed (`seriesEnded`).
fn create_next(host: &dyn Host, s: &Series) -> Result<Value, String> {
    if let Some(ended) = frozen_end(host, s)? {
        return Ok(ended);
    }
    let now = host.now();
    let task = task_of(&s.cview, &s.current)?;
    // a frozen occurrence takes no mark; that it was advanced shows in `current` of the template
    let mark = (!is_frozen(&s.cview)).then(
        || json!({ "op": "update", "id": s.current, "types": { TASK: { "advancedAt": stamp(now) } } }),
    );
    let mut expect = Map::new();
    expect.insert(s.template.clone(), s.tview["_version"].clone());
    expect.insert(s.current.clone(), s.cview["_version"].clone());
    // At the end of a series only the current occurrence is written, so from the second
    // occurrence on the template's version is not checked there; a rule changed meanwhile is read
    // again by the next run of a new generator once someone sets it.
    let ended = |mark: Option<Value>| -> Result<Value, String> {
        if let Some(mark) = mark {
            host.order(&json!({ "ops": [mark], "expectVersions": expect.clone() }))?;
        }
        remove_generator(host, &s.template)?;
        Ok(json!({ "next": null, "seriesEnded": true }))
    };
    if let Some(count) = s.rule.count {
        let existing = 1 + all_ends(host, &s.template, "occurrences")?.len();
        if existing >= count as usize {
            return ended(mark);
        }
    }
    let due = due_point(task);
    let Some(next_due) = s.rule.next_after(due.unwrap_or(now)) else {
        return ended(mark);
    };
    let mut create = json!({ "op": "create", "ref": "next", "types": next_occurrence(task, part(&s.cview, DEADLINE), due, next_due) });
    // a doubt about the room is marked, so that completing a task can leave the successor pending
    let room = next_room(host, &s.cview, &s.current).map_err(|e| {
        if e.contains("\"tasks.internal\"") {
            with_param(e, "stage", "room")
        } else {
            e
        }
    })?;
    create["room"] = json!(room);
    let mut ops = vec![
        create,
        json!({ "op": "link", "reference": "tasks:Task.series", "from": "next", "to": s.template }),
    ];
    // the kernel shows the identity only what it may read, so that is what is carried over; a
    // parent it reads but may not hang a part under leaves the successor pending, never without it
    let mut carried: Vec<(&str, Vec<String>)> = CARRIED
        .iter()
        .map(|(end, reference)| Ok((*reference, end_of(host, &s.cview, &s.current, end)?)))
        .collect::<Result<_, String>>()?;
    // a parent whose task belongs to another module's object takes no subtasks: the successor is
    // created without it (an occurrence an earlier version hung there), so the series goes on
    let mut left = vec![];
    for (reference, targets) in &mut carried {
        if *reference == "tasks:Task.parent" {
            let mut kept = vec![];
            for p in targets.drain(..) {
                let foreign = host.get(&p).is_ok_and(|v| {
                    part(&v, TASK).is_some() && foreign_mark(host, &p, &v).is_some()
                });
                if foreign {
                    left.push(p);
                    continue;
                }
                if !host.may(&p, "write@tasks:Task")? {
                    return Err(parent_not_writable(&p));
                }
                kept.push(p);
            }
            *targets = kept;
        }
    }
    for (reference, targets) in carried {
        for t in targets {
            ops.push(json!({ "op": "link", "reference": reference, "from": "next", "to": t }));
        }
    }
    if s.current != s.template {
        ops.push(json!({ "op": "unlink", "id": s.current, "end": "currentOf" }));
    }
    ops.push(json!({ "op": "link", "reference": "tasks:Task.current", "from": s.template, "to": "next" }));
    ops.extend(mark);
    let created = host.order(&json!({ "ops": ops, "expectVersions": expect }))?;
    let next = created["next"].as_str().ok_or_else(|| {
        error_with(
            "tasks.internal",
            400,
            "the kernel returned no ID for the new occurrence",
            "Report this to the operator.",
            json!({}),
        )
    })?;
    let mut out = if day(task.get("dueDate")).is_some() {
        json!({ "next": next, "dueDate": next_due.date_naive().to_string() })
    } else {
        json!({ "next": next, "due": stamp(next_due) })
    };
    if !left.is_empty() {
        out["parentLeft"] = json!(left);
    }
    Ok(out)
}

/// The rooms a view lists that the identity can read (`rooms`, as IDs or `{id}` objects), if it
/// lists them at all; older kernels name a single `room` instead.
fn view_rooms(view: &Value) -> Option<Vec<String>> {
    let rooms = view["rooms"].as_array()?;
    Some(
        rooms
            .iter()
            .filter_map(|r| r.as_str().or_else(|| r["id"].as_str()))
            .map(String::from)
            .collect(),
    )
}

fn internal(description: &str) -> String {
    error_with(
        "tasks.internal",
        400,
        description,
        "Report this to the operator.",
        json!({}),
    )
}

fn no_room() -> String {
    error_with(
        "tasks.no_room",
        422,
        "there is no room the next occurrence may be created in",
        "Let someone who may create tasks in an ordinary room of the series, or in the module's room tasks, run it.",
        json!({}),
    )
}

fn parent_not_writable(parent: &str) -> String {
    error_with(
        "tasks.parent_not_writable",
        422,
        "the next occurrence cannot be hung under the parent task of the series",
        "Let someone who may write the parent task run the series (adoptSeries) or complete the occurrence.",
        json!({ "parent": parent }),
    )
}

/// The room of the next occurrence of the occurrence `id`, chosen only from what the identity
/// itself sees; nothing is read as the module's account. In this order:
///
/// 1. the rooms the view lists in `rooms` (those the identity may read as rooms), without the
///    module room `tasks-trays` (only that room itself, not rooms below it): the first by ID where
///    the identity may create a task. This may be a room the occurrence has only through its
///    parent task;
/// 2. else the view's `room`, if it was not refused under 1, is not `tasks-trays`, and the
///    identity may create a task there or, asked beside the occurrence, in a room of the
///    occurrence. From kernel 0.12 `room` is the first readable room or empty, so this applies
///    only to a view that names `room` without `rooms`;
/// 3. else the module room `tasks`, named in the order, without asking about that room (the kernel
///    answers only for rooms the identity may read), when asked beside the occurrence the identity
///    may create a task. Whoever may create tasks only in single rooms, not in `tasks`, then gets
///    `rights.denied` from the order;
/// 4. else `tasks.no_room`.
///
/// An occurrence in several rooms gets a successor in one of them.
fn next_room(host: &dyn Host, view: &Value, id: &str) -> Result<String, String> {
    let modules = host
        .module_rooms()
        .map_err(|_| internal("the module's rooms could not be read"))?;
    let trays = modules[TRAYS_ROOM].as_str();
    let mut readable = view_rooms(view).unwrap_or_default();
    readable.retain(|r| Some(r.as_str()) != trays);
    readable.sort();
    readable.dedup();
    if let Some(room) = readable.iter().find(|r| host.may_create(r, TASK)) {
        return Ok(room.clone());
    }
    let beside = host.may_create(id, TASK);
    if let Some(room) = view["room"].as_str()
        && Some(room) != trays
        && !readable.iter().any(|r| r == room)
        && (beside || host.may_create(room, TASK))
    {
        return Ok(room.to_string());
    }
    if beside {
        return Ok(TASKS_ROOM.to_string());
    }
    Err(no_room())
}

/// What `ensure_tray` found or did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayOutcome {
    /// The holder already has its tray; nothing was written.
    Exists,
    /// The holder gets no tray: `eligible` refuses it (a delegated or deactivated account), it is
    /// write-protected, `tasks-trays` is protected, or the module's account cannot read it.
    None,
    /// The tray was created with its two rooms, and the holder seated.
    Created,
}

impl TrayOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            TrayOutcome::Exists => "exists",
            TrayOutcome::None => "none",
            TrayOutcome::Created => "created",
        }
    }
}

/// Whether an account is a delegated one: an agent a person invited (`base:Delegation`, seen from
/// the agent's side at the end `delegation`). Such an account sits on no seat (the kernel refuses it
/// with `seat.holder_invalid`); that the module's account sees the end is assumed.
pub fn is_delegated(view: &Value) -> bool {
    view["references"]["delegation"]
        .as_array()
        .is_some_and(|a| !a.is_empty())
}

/// Whether an account is switched off: `deactivated` is `true` on its account type
/// (`base:Account` or a type derived from it; missing or `false` is active). From kernel
/// 0.13.0-beta.6 on, such an account takes no seat it does not hold yet (`seat.holder_invalid`,
/// `reason: deactivated`); a seat it holds stays.
pub fn is_deactivated(view: &Value) -> bool {
    ACCOUNT_TYPES
        .iter()
        .any(|t| part(view, t).is_some_and(|a| a.get("deactivated") == Some(&Value::Bool(true))))
}

/// Whether a holder of rights (its view as the carrier reads it) gets a tray, and so access to the
/// tasks assigned to it or escalated to it: every account and group except a delegated account
/// and a deactivated one. A deactivated account gets its tray once it is active again: from
/// `repairTrays` while it holds open tasks, else at its next assignment.
pub fn eligible(holder: &Value) -> bool {
    !is_delegated(holder) && !is_deactivated(holder)
}

/// The room kind of the task tray: a room and a folder at once, seats `holder` and `deputy`.
pub const TRAY_KIND: &str = "tasks:tray";
/// The room kind of the watch room: seat `holder`.
pub const WATCH_KIND: &str = "tasks:watch";
/// The kernel's type of folders; a room of a kind with a folder carries it from its creation.
pub const FOLDER: &str = "base:Folder";
/// The seat of the holder of a tray, in both rooms.
pub const SEAT_HOLDER: &str = "holder";
/// The seat of the deputies of a task tray.
pub const SEAT_DEPUTY: &str = "deputy";

/// The order that gives `holder` its trays: a room of the kind `tasks:tray` (with `base:Folder`)
/// and one of the kind `tasks:watch` in the module's room `tasks-trays`, `tasks:Tray` attached to
/// the holder (with `traySince` set to `now`), both room ends linked in the same order (a tray
/// without its rooms would fail the kernel's placement rules with `placement.no_target`), and the
/// holder seated on `holder` of both rooms. The placements follow from the kernel's rules; the
/// module places nothing itself. The only place that knows the form of these operations.
///
/// The local names of the two rooms carry the holder's id: the kernel keeps local names for all
/// orders of one frame, so trays for several holders written one order after another in the same
/// frame (the migration, `repairTrays`) need names of their own (else `order.duplicate_ref`).
pub fn tray_ops(holder: &str, now: DateTime<Utc>) -> Value {
    let task_room = format!("taskRoom-{holder}");
    let watch_room = format!("watchRoom-{holder}");
    json!([
        { "op": "create", "ref": task_room, "room": TRAYS_ROOM,
          "types": { ROOM: { "name": "tasks", "kind": TRAY_KIND }, FOLDER: {} } },
        { "op": "create", "ref": watch_room, "room": TRAYS_ROOM,
          "types": { ROOM: { "name": "watch", "kind": WATCH_KIND } } },
        { "op": "attach", "id": holder, "type": TRAY, "values": { TRAY_SINCE: stamp(now) } },
        { "op": "link", "reference": "tasks:Tray.taskRoom", "from": holder, "to": task_room },
        { "op": "link", "reference": "tasks:Tray.watchRoom", "from": holder, "to": watch_room },
        { "op": "seat", "room": task_room, "seat": SEAT_HOLDER, "holder": holder },
        { "op": "seat", "room": watch_room, "seat": SEAT_HOLDER, "holder": holder },
    ])
}

/// A kernel error met while giving `holder` its tray, as the assigning user gets it: only the
/// kernel's error ID (`params.error`) and the holder, nothing the carrier read.
fn tray_failed(e: &str, holder: &str) -> String {
    let kernel: Value = serde_json::from_str(e).unwrap_or(Value::Null);
    error_with(
        "tasks.tray_failed",
        409,
        "the holder's tray could not be set up",
        "Report this to the operator; the order was not carried out.",
        json!({ "holder": holder, "error": kernel["error_id"] }),
    )
}

/// Why `try_tray` failed: before any order (nothing written), or the order itself (which aborts the
/// whole open order in the kernel).
enum TrayFailure {
    Before(String),
    Order(String),
}

impl TrayFailure {
    fn error(self) -> String {
        match self {
            TrayFailure::Before(e) | TrayFailure::Order(e) => e,
        }
    }
}

/// Gives `holder` its tray unless it has one, through `carrier`, a handle that already acts as the
/// module's carrier. Reads the holder once and, for a holder without a tray, asks the kernel whether
/// a tray fits it (an object that takes none is `tasks.not_a_holder`) and writes one order. Tells
/// also whether the tray came from another order meanwhile (`type.already_attached`, and the tray
/// now visible); that failed order still aborts the open order in the kernel. Kernel errors are
/// returned unchanged.
fn try_tray_seen(carrier: &dyn Host, holder: &str) -> Result<(TrayOutcome, bool), TrayFailure> {
    // the kernel keeps an invited agent's account where the module's account does not read it;
    // the agent links itself, and gets no tray, as `eligible` refuses one it can read
    let view = match carrier.get(holder) {
        Ok(v) => v,
        Err(e) if error_id(&e).as_deref() == Some("object.not_found") => {
            return Ok((TrayOutcome::None, false));
        }
        Err(e) => return Err(TrayFailure::Before(e)),
    };
    if part(&view, TRAY).is_some() {
        return Ok((TrayOutcome::Exists, false));
    }
    if !eligible(&view) {
        return Ok((TrayOutcome::None, false));
    }
    // a write-protected holder takes no attached type (`room.protected`): it gets its tray from the
    // daily `repairTrays` once the protection is lifted, and the assignment goes through meanwhile
    if protected_by(&view).is_some() {
        return Ok((TrayOutcome::None, false));
    }
    // nor while `tasks-trays` is protected: its rooms could not be created
    if trays_protected(carrier).is_some() {
        return Ok((TrayOutcome::None, false));
    }
    if !carrier
        .may(holder, &format!("create@{TRAY}"))
        .map_err(TrayFailure::Before)?
    {
        return Err(TrayFailure::Before(error_with(
            "tasks.not_a_holder",
            422,
            "tasks can only be assigned or escalated to accounts and groups",
            "Assign the task to an account or a group.",
            json!({ "holder": holder }),
        )));
    }
    match carrier.order(&tray_ops(holder, carrier.now())) {
        Ok(_) => Ok((TrayOutcome::Created, false)),
        Err(e)
            if e.contains("\"type.already_attached\"")
                && carrier.get(holder).is_ok_and(|v| part(&v, TRAY).is_some()) =>
        {
            Ok((TrayOutcome::Exists, true))
        }
        Err(e) => Err(TrayFailure::Order(e)),
    }
}

/// `try_tray_seen` as the hook uses it: a tray attached meanwhile by another order is
/// `tasks.tray_conflict` (409), since the assignment has to be repeated.
pub fn ensure_tray(carrier: &dyn Host, holder: &str) -> Result<TrayOutcome, String> {
    match try_tray_seen(carrier, holder) {
        Ok((_, true)) => Err(error_with(
            "tasks.tray_conflict",
            409,
            "the holder got its tray from another order at the same time",
            "Repeat the assignment.",
            json!({ "holder": holder }),
        )),
        Ok((o, false)) => Ok(o),
        Err(f) => Err(f.error()),
    }
}

/// Hook `ensureTray` (after a link of `assignees` or `escalateTo` of a task, also when made from
/// the holder's side): gives the holder its tray, acting as the carrier. Answers `{tray: "exists" |
/// "none" | "created"}`; an error aborts the whole order, the assignment included.
pub fn ensure_tray_hook(host: &dyn Host, params: &Value) -> Result<Value, String> {
    // From the task's side the holder is `other`. From the holder's side (the ends `assignedTasks`
    // and `escalationTasks`) the kernel runs the hook too; that the holder is then `id` is assumed
    // and checked in the server test.
    let holder = match params["end"].as_str() {
        Some("assignees" | "escalateTo") => params["other"].as_str(),
        Some(END_ASSIGNED | END_ESCALATIONS) => params["id"].as_str(),
        _ => None,
    };
    let holder = holder.ok_or_else(|| {
        error(
            "tasks.bad_params",
            "the hook got no holder",
            "ensureTray runs as a hook on links of assignees and escalateTo.",
            json!({ "end": params["end"] }),
        )
    })?;
    let carrier = host.as_carrier("system")?;
    // acting as the carrier for a user: kernel errors reach the user without what the carrier read
    let outcome = ensure_tray(&*carrier, holder).map_err(|e| {
        if e.contains("\"tasks.tray_conflict\"") || e.contains("\"tasks.not_a_holder\"") {
            e
        } else {
            tray_failed(&e, holder)
        }
    })?;
    Ok(json!({ "tray": outcome.as_str() }))
}

/// Hook `trayForAccount` (after `create` of `base:PersonAccount`, also when the account is attached
/// to an existing person): gives the person's account its trays, acting as the module's carrier, so
/// that every person has a tray for its absences before its first task. Answers `{tray: "exists" |
/// "none" | "created"}`; an error refuses creating the account.
pub fn tray_for_account(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let account = params["id"].as_str().ok_or_else(|| {
        error(
            "tasks.bad_params",
            "the hook got no account",
            "trayForAccount runs as a hook on creating a person account.",
            json!({}),
        )
    })?;
    let carrier = host.as_carrier("system")?;
    let outcome = ensure_tray(&*carrier, account).map_err(|e| {
        if e.contains("\"tasks.tray_conflict\"") || e.contains("\"tasks.not_a_holder\"") {
            e
        } else {
            tray_failed(&e, account)
        }
    })?;
    Ok(json!({ "tray": outcome.as_str() }))
}

/// May the identity create the next occurrence of the series at once? A deadline facet is created
/// together with the task, and the kernel has no question for that (a type with a host is only
/// asked for at an existing host), so an occurrence with a deadline is left to the generator: a
/// failed order would abort completing the task as well.
/// The protected room that keeps the next occurrence of a series from being created, if any:
/// creating it writes the template (its `current`, also the datum end of the current occurrence's
/// `currentOf`) and the current occurrence (`advancedAt`). Told before writing, since an order the
/// kernel refuses fails the whole order it runs in.
fn series_protected(s: &Series) -> Option<String> {
    protected_by(&s.tview).or_else(|| protected_by(&s.cview))
}

/// The answer of a successor that waits for a protection to be lifted.
fn pending_protected(room: &str) -> Value {
    json!({ "next": null, "pending": true, "reason": "protected", "room": room })
}

fn may_create_next(host: &dyn Host, s: &Series) -> bool {
    part(&s.cview, DEADLINE).is_none() && host.may_create(&s.current, TASK)
}

/// After a task was marked done: a series without generator asks to be adopted. The owner of the
/// generator gets the next occurrence at once if they may create it, since they see what the
/// generator would see; for everyone else the generator follows (`pending`).
fn after_done(host: &dyn Host, view: &Value, id: &str) -> Result<Value, String> {
    let Some(template) = template_of(view, id)? else {
        return Ok(json!({ "next": null }));
    };
    let Some(s) = load_series(host, &template)? else {
        return Ok(json!({ "next": null }));
    };
    let Some((_, owner)) = find_generator(host, &template)? else {
        return Ok(json!({ "next": null, "seriesNeedsAdoption": true, "series": template }));
    };
    if s.current != id || !needs_next(&s.cview) {
        return Ok(json!({ "next": null }));
    }
    if host.me() == owner && may_create_next(host, &s) {
        if let Some(room) = series_protected(&s) {
            return Ok(pending_protected(&room));
        }
        return or_pending(create_next(host, &s));
    }
    Ok(json!({ "next": null, "pending": true }))
}

/// The reason a successor waits, for the cases the module tells before writing: no room it may
/// use (`no_room`) and a parent task it may read but not write (`parent_not_writable`).
fn foreseen_reason(e: &str) -> Option<&'static str> {
    if e.contains("\"tasks.no_room\"") {
        Some("no_room")
    } else if e.contains("\"tasks.parent_not_writable\"") {
        Some("parent_not_writable")
    } else {
        None
    }
}

/// Creating the next occurrence at once found no room, could not tell the rooms apart, or may not
/// hang it under the parent task: completing or adopting goes on (`pending`); the generator's
/// next run tries again.
fn or_pending(next: Result<Value, String>) -> Result<Value, String> {
    match next {
        Err(e) if e.contains("\"tasks.parent_not_writable\"") => {
            Ok(json!({ "next": null, "pending": true, "reason": "parent_not_writable" }))
        }
        Err(e)
            if e.contains("\"tasks.no_room\"")
                || (e.contains("\"tasks.internal\"") && e.contains("\"stage\":\"room\"")) =>
        {
            Ok(json!({ "next": null, "pending": true }))
        }
        other => other,
    }
}

fn needs_create(template: &str) -> String {
    error_with(
        "tasks.series_needs_create",
        422,
        "running a series needs the right to create tasks",
        "Let someone who may create tasks here set the rule or adopt the series.",
        json!({ "series": template }),
    )
}

/// The marker facet a task carries while it is open or has a responsible role: `@noFreeze`, so
/// the kernel does not freeze its object (or the whole it is part of) while work is left.
pub const OPEN: &str = "tasks:Open";
/// The escalation of a task as a facet of its own (`escalationAt`, `escalationTargets`,
/// `escalationReason`), attached by `escalate`; it is detached together with `tasks:Task`.
pub const ESCALATION: &str = "tasks:Escalation";

/// The values of `tasks:Task` the operation behind a hook call wrote: `op.types` of a create, an
/// update or an attach (which the kernel passes in the shape of a create).
fn written(params: &Value) -> Option<&Map<String, Value>> {
    params["op"]["types"][TASK].as_object()
}

/// Whether the operation behind a hook call wrote `key` of the task (also `null`).
fn writes(params: &Value, key: &str) -> bool {
    written(params).is_some_and(|w| w.contains_key(key))
}

fn unchanged(id: &str) -> Value {
    json!({ "id": id, "changed": false })
}

/// Object hook `onTaskStep` (phase `after`; `create`, which attaching `tasks:Task` runs too,
/// `update`, `attach` and `detach` of any type of a task's object, and `link` at `parent` and
/// `subtasks`; phase `before` on `update`, `detach` and those links, only reading). It makes the checks that depend on the step, what was written and by whom, and
/// writes the step's consequences:
///
/// - checks: who attaches or detaches `tasks:Task` at another module's object
///   (`tasks.part_reserved`), who writes `role` and of which module (`tasks.role_reserved`,
///   `tasks.role_invalid`), that a task with a role is not closed (`tasks.status_reserved`), that
///   another module's object is not hung under a task (`tasks.part_not_allowed`) and that a task
///   at another module's object takes no subtasks (`tasks.subtask_not_allowed`);
/// - consequences: in the identity of the step `doneAt` set on closing and cleared on reopening
///   and `waitingFor` cleared once the task waits no more (`consequences`); as the carrier of
///   `tasks` a fresh run after an attach (`reset_on_attach`), the marker `tasks:Open` attached
///   while the task is open or has a role and detached otherwise, and the module's facets that
///   need the task detached with it (`marked`);
/// - the next occurrence of a series when this step closes its current occurrence, in the
///   identity of the step (see `after_done`);
/// - a clone (`clonedFrom`, see `is_clone`): the copy is opened (`consequences`), gets the marker,
///   and is not held to who writes its role, which it takes over from its source.
///
/// Every write runs the hooks again; the hook reads the state first and writes only what is
/// missing, so the second call ends the chain.
pub fn on_task_step(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let Some(id) = params["id"].as_str() else {
        return Ok(json!({ "changed": false }));
    };
    if params["phase"] == "before" {
        match params["on"].as_str() {
            Some("update") => {
                check_role_before(host, params, id)?;
                check_escalated_at_before(host, params, id)?;
                check_waiting_for_before(host, params, id)?;
            }
            Some("detach") if params["typeName"] == TASK => check_detach_before(host, id)?,
            Some("link") => check_link_before(host, params, id)?,
            _ => {}
        }
        return Ok(unchanged(id));
    }
    match params["on"].as_str() {
        // the create hooks of the attach handle the task's own attach
        Some("attach") if params["typeName"] == TASK => return Ok(unchanged(id)),
        Some("attach") => {
            check_foreign_attach(host, id, params["typeName"].as_str().unwrap_or_default())?;
            return marked(host, id);
        }
        Some("detach") if params["typeName"] == TASK => return task_detached(host, id),
        Some("detach") => return marked(host, id),
        Some("link") => {
            check_link(host, params, id)?;
            return Ok(unchanged(id));
        }
        Some("delete") => return Ok(unchanged(id)),
        _ => {}
    }
    let kind = params["op"]["op"].as_str().unwrap_or("");
    let cloned = is_clone(params);
    check_escalation_writer(host, params, id, kind)?;
    // whether the task was open before the step, as the marker shows it: read before anything is
    // written; `None` when the module's account cannot read the object
    let was_open = match host.as_carrier("system").and_then(|c| c.get(id)) {
        Ok(v) => Some(part(&v, OPEN).is_some()),
        Err(_) => None,
    };
    let view = host.get(id)?;
    let Some(task) = part(&view, TASK) else {
        // the identity of the step does not read the task part: only the marker is kept right
        return marked(host, id);
    };
    if kind == "attach" {
        check_part_writer(host, &view, id)?;
    }
    let role = text(task, "role");
    // an update is checked before it, against the role it had (`check_role_before`); a clone
    // that takes the role over from its source, which that module's carrier set, chooses none: it
    // is held only to the role's module being on the clone. A clone with a role of its own is
    // checked as any other write of the role.
    if writes(params, "role") && kind != "update" {
        if let Some(role) = role {
            check_role_module(&carried_view(host, id, &view), id, role, true)?;
        }
        if !(cloned && source_role(host, params).is_some_and(|r| r.as_deref() == role)) {
            check_role_writer(host, &view, id, None, role)?;
        }
    }
    // an attached task ends by detaching it, when its cause is gone, not by closing it
    if role.is_some() && writes(params, "status") && is_closed(task) {
        return Err(error_with(
            "tasks.status_reserved",
            422,
            "a task with a responsible role is not closed; the module detaches it when the cause is gone",
            "Work on it (in_progress, waiting, notes) and remove the cause, or use the module's own operation to accept the state.",
            json!({ "id": id, "status": task.get("status") }),
        ));
    }
    if role.is_none() && matches!(kind, "create" | "attach") {
        check_not_under_parent(host, &view, id)?;
    }
    // a task created as a part of a whole at once (`sameWholeAs`, a clone of a subtask) is linked
    // to its parent inside the create, which runs no link hook: the parent is checked here as
    // `check_link` checks it; a parent the identity cannot read is left to the kernel
    if kind == "create"
        && let Some(parent) = single_end(&view, id, "parent")?
        && let Ok(pview) = host.get(&parent)
    {
        check_takes_subtasks(host, &pview, &parent, id)?;
    }
    if kind == "attach" {
        reset_on_attach(host, id, &params["op"])?;
    }
    // this step closes the task: it writes a closed status on a task that was open before (a task
    // created closed, and a change from done to cancelled or back, are no closing). The marker
    // tells the state before; where the module's account cannot read it, an empty `doneAt` does.
    let closing = kind == "update"
        && writes(params, "status")
        && is_closed(task)
        && was_open.unwrap_or_else(|| text(task, "doneAt").is_none());
    // the consequences on the task's own attributes, in the identity of the step, which wrote the
    // task part and so may write it; a step that wrote other types only leaves them
    let wrote = written(params).is_some() && consequences(host, id, kind, closing, cloned)?;
    let mut out = marked(host, id)?;
    if wrote {
        out["changed"] = json!(true);
    }
    if closing {
        let view = host.get(id)?;
        // an unusable rule does not block closing the task; complete reports it instead
        match after_done(host, &view, id) {
            Ok(more) => out = merge(out, more),
            Err(e) if e.contains("\"tasks.unsupported_rrule\"") => {
                out["skipped"] = json!("tasks.unsupported_rrule");
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Whether a create hook runs for an object of a clone: the kernel runs the create hooks of the
/// clone and of each cloned part with `op.op` `"create"` and the parameter `clonedFrom`, the id of
/// the object's own source.
fn is_clone(params: &Value) -> bool {
    params["op"]["op"] == "create" && params["clonedFrom"].as_str().is_some_and(|s| !s.is_empty())
}

/// The role of a clone's source (`clonedFrom`), as the identity reads it or, where it cannot, as
/// the module's account does: `Some(None)` for a source without a role, `None` where neither reads
/// the source's task.
fn source_role(host: &dyn Host, params: &Value) -> Option<Option<String>> {
    let source = params["clonedFrom"].as_str()?;
    let view = host
        .get(source)
        .ok()
        .filter(|v| part(v, TASK).is_some())
        .or_else(|| host.as_carrier("system").and_then(|c| c.get(source)).ok())?;
    let task = part(&view, TASK)?;
    Some(text(task, "role").map(String::from))
}

/// Whether the handle's identity is the module's own account `tasks:system`.
fn is_module_account(host: &dyn Host) -> bool {
    host.as_carrier("system")
        .is_ok_and(|carrier| carrier.me() == host.me())
}

/// The record of an escalation is the module's: only its account writes `tasks:Escalation`
/// (`tasks.escalation_reserved`; detaching it, which arms the escalation again, stays open to
/// whoever may), and nobody sets `escalatedAt` of an earlier version any more
/// (`tasks.escalated_at_reserved`; clearing it, which arms the escalation again, stays open). An
/// update is checked for `escalatedAt` before it (`check_escalated_at_before`), which lets the
/// value it has pass; a create or an attach here.
fn check_escalation_writer(
    host: &dyn Host,
    params: &Value,
    id: &str,
    kind: &str,
) -> Result<(), String> {
    let sets_escalated_at = kind != "update"
        && written(params)
            .and_then(|w| w.get("escalatedAt"))
            .is_some_and(|v| !v.is_null());
    let writes_record = kind == "update" && params["op"]["types"].get(ESCALATION).is_some();
    if !(sets_escalated_at || writes_record) || is_module_account(host) {
        return Ok(());
    }
    if writes_record {
        return Err(error_with(
            "tasks.escalation_reserved",
            422,
            "the record of an escalation is written only by the module",
            "Leave tasks:Escalation as it is, or detach it to escalate the task again.",
            json!({ "id": id }),
        ));
    }
    Err(escalated_at_reserved(id))
}

fn escalated_at_reserved(id: &str) -> String {
    error_with(
        "tasks.escalated_at_reserved",
        422,
        "escalatedAt is no longer set; the module records an escalation in tasks:Escalation",
        "Leave escalatedAt out, or clear it (null) to escalate the task again.",
        json!({ "id": id }),
    )
}

/// Phase `before` of an update: `escalatedAt` set to a value other than the one it has is refused
/// to anyone but the module's account; a client that sends the whole part back passes.
fn check_escalated_at_before(host: &dyn Host, params: &Value, id: &str) -> Result<(), String> {
    let Some(new) = written(params)
        .and_then(|w| w.get("escalatedAt"))
        .filter(|v| !v.is_null())
    else {
        return Ok(());
    };
    let old = host
        .get(id)
        .ok()
        .and_then(|v| part(&v, TASK).and_then(|t| t.get("escalatedAt").cloned()));
    if old.as_ref().is_some_and(|old| same_instant(old, new)) || is_module_account(host) {
        return Ok(());
    }
    Err(escalated_at_reserved(id))
}

/// Phase `before` of an update that writes `waitingFor`: whom a task waits for is kept only while
/// it waits, so a value written while the resulting status is not `waiting` would be cleared at
/// once. Instead of dropping it unseen, such a write is refused (`tasks.waiting_for_needs_waiting`);
/// writing `status: "waiting"` in the same step passes. Writing the value the task has already
/// (a whole task sent back while its status changes) passes too, and is cleared as before. An
/// empty or blank text counts as no value, as `null` does.
fn check_waiting_for_before(host: &dyn Host, params: &Value, id: &str) -> Result<(), String> {
    let Some(new) = written(params)
        .and_then(|w| w.get("waitingFor"))
        .filter(|v| !v.is_null() && !v.as_str().is_some_and(|s| s.trim().is_empty()))
    else {
        return Ok(());
    };
    let old = host.get(id).ok();
    let task = old.as_ref().and_then(|v| part(v, TASK));
    if task.and_then(|t| t.get("waitingFor")) == Some(new) {
        return Ok(());
    }
    let status = written(params)
        .and_then(|w| w.get("status"))
        .and_then(Value::as_str)
        .or_else(|| task.and_then(|t| text(t, "status")));
    if status == Some("waiting") {
        return Ok(());
    }
    Err(error_with(
        "tasks.waiting_for_needs_waiting",
        422,
        "whom a task waits for is kept only while its status is waiting",
        "Write status \"waiting\" in the same step, or leave waitingFor out.",
        json!({ "id": id, "status": status }),
    ))
}

/// Whether two values of a `DateTime` attribute name the same instant: equal JSON, or two RFC 3339
/// texts of one instant (`Z` and `+00:00`, another offset, other fractions of a second).
fn same_instant(a: &Value, b: &Value) -> bool {
    if a == b {
        return true;
    }
    match (a.as_str(), b.as_str()) {
        (Some(x), Some(y)) => matches!(
            (DateTime::parse_from_rfc3339(x), DateTime::parse_from_rfc3339(y)),
            (Ok(p), Ok(q)) if p == q
        ),
        _ => false,
    }
}

/// `tasks:Task` was detached: the module's facets that need it go with it (the marker
/// `tasks:Open`, an escalation), then the detach is checked like an attach (`check_part_writer`).
/// The facets go first, so that whether the identity may write the whole object is asked of the
/// object as it stays.
fn task_detached(host: &dyn Host, id: &str) -> Result<Value, String> {
    let out = marked(host, id)?;
    let view = match host.get(id) {
        Ok(v) => v,
        // the identity reads nothing of what stays: types it cannot see, another module's object
        Err(e) if is_not_found(&e) => {
            if host.may(id, "write").unwrap_or(false) {
                return Ok(out);
            }
            return Err(part_reserved(id, json!([])));
        }
        Err(e) => return Err(e),
    };
    if part(&view, TASK).is_none() {
        check_part_writer(host, &view, id)?;
    }
    Ok(out)
}

/// What a step asks of the task's own attributes, written in the identity of the step (as the
/// step itself was) and only what is missing: `doneAt` set when `closing`, cleared on an open
/// task, and `waitingFor` cleared unless the task waits. A clone (`cloned`) is new work: a status
/// other than `open` is set back to `open` (and so `waitingFor` cleared); the kernel takes over
/// neither `doneAt` nor `advancedAt` nor `escalatedAt` (`@noClone`). Answers whether it wrote. A frozen object,
/// or one whose task part the identity does not read, is left as it is.
///
/// After a create or an attach the identity may have the right to create the task but not to
/// write it: then the carrier of `tasks` writes, if it reads the object, and else nothing is
/// written.
fn consequences(
    host: &dyn Host,
    id: &str,
    kind: &str,
    closing: bool,
    cloned: bool,
) -> Result<bool, String> {
    let carrier;
    let host: &dyn Host = if matches!(kind, "create" | "attach")
        && !host.may(id, "write@tasks:Task").unwrap_or(false)
    {
        carrier = host.as_carrier("system")?;
        match carrier.get(id) {
            Ok(_) => &*carrier,
            Err(e) if is_not_found(&e) => return Ok(false),
            Err(e) => return Err(e),
        }
    } else {
        host
    };
    let view = host.get(id)?;
    if is_frozen(&view) {
        return Ok(false);
    }
    let Some(task) = part(&view, TASK) else {
        return Ok(false);
    };
    let mut values = Map::new();
    let reopen = cloned && text(task, "status") != Some("open");
    if reopen {
        values.insert("status".into(), json!("open"));
    }
    let closed = is_closed(task) && !reopen;
    if closing && closed && text(task, "doneAt").is_none() {
        values.insert("doneAt".into(), json!(stamp(host.now())));
    }
    if !closed && task.get("doneAt").is_some_and(|v| !v.is_null()) {
        values.insert("doneAt".into(), Value::Null);
    }
    // whom a task waited for is no longer true once it waits no more
    if (reopen || text(task, "status") != Some("waiting"))
        && task.get("waitingFor").is_some_and(|v| !v.is_null())
    {
        values.insert("waitingFor".into(), Value::Null);
    }
    if values.is_empty() {
        return Ok(false);
    }
    host.order(&json!([{ "op": "update", "id": id, "types": { TASK: values } }]))?;
    Ok(true)
}

/// The module's facets on the object, written as the carrier of `tasks` and only what is missing:
/// the marker `tasks:Open` attached while the task is open or has a role and detached otherwise,
/// and on an object that no longer carries `tasks:Task` the marker and an escalation (once that
/// type exists) detached. One operation per order, reading again before the next: each write runs
/// the hooks again, and they may have done the rest already. A frozen object is left as it is.
///
/// Where the module's account cannot read the object (a room of another module it holds no profile
/// in, a hidden object), the marker stays as it is and the answer says `"marker": "not_readable"`;
/// only facets left behind by a detached task are then detached in the identity of the step, if it
/// sees them.
fn marked(host: &dyn Host, id: &str) -> Result<Value, String> {
    let carrier = host.as_carrier("system")?;
    let mut changed = false;
    // at most two types to attach or detach
    for _ in 0..3 {
        let view = match carrier.get(id) {
            Ok(v) => v,
            Err(e) if is_not_found(&e) => return left_behind(host, id, changed),
            Err(e) => return Err(e),
        };
        let Some(op) = next_marking(&view, id) else {
            break;
        };
        carrier.order(&json!([op]))?;
        changed = true;
    }
    Ok(json!({ "id": id, "changed": changed }))
}

/// `marked` where the module's account cannot read the object: the facets a detached task left
/// behind go in the identity of the step (it needs `delete` on them); the marker of a task that is
/// still there stays as it is.
fn left_behind(host: &dyn Host, id: &str, mut changed: bool) -> Result<Value, String> {
    let view = match host.get(id) {
        Ok(v) => v,
        Err(e) if is_not_found(&e) => return Ok(json!({ "id": id, "changed": changed })),
        Err(e) => return Err(e),
    };
    if part(&view, TASK).is_none() {
        for t in [OPEN, ESCALATION] {
            if part(&view, t).is_some() && !is_frozen(&view) {
                host.order(&json!([{ "op": "detach", "id": id, "type": t }]))?;
                changed = true;
            }
        }
        return Ok(json!({ "id": id, "changed": changed }));
    }
    Ok(json!({ "id": id, "changed": changed, "marker": "not_readable" }))
}

/// The next write `marked` makes on the object as the view shows it, if any.
fn next_marking(view: &Value, id: &str) -> Option<Value> {
    if is_frozen(view) {
        return None;
    }
    let has = |t: &str| part(view, t).is_some();
    let Some(task) = part(view, TASK) else {
        return [OPEN, ESCALATION]
            .into_iter()
            .find(|t| has(t))
            .map(|t| json!({ "op": "detach", "id": id, "type": t }));
    };
    let open = !is_closed(task) || text(task, "role").is_some();
    if open && !has(OPEN) {
        return Some(json!({ "op": "attach", "id": id, "type": OPEN, "values": {} }));
    }
    if !open && has(OPEN) {
        return Some(json!({ "op": "detach", "id": id, "type": OPEN }));
    }
    None
}

/// Another module's type was attached to the object of a task: the task becomes that module's, so
/// it may hang under no task (unless it has a role, which the end of the order refuses anyway) and
/// take no subtasks, as if it had been attached there.
fn check_foreign_attach(host: &dyn Host, id: &str, t: &str) -> Result<(), String> {
    let ns = t.split(':').next().unwrap_or_default();
    if ns.is_empty() || ns == "tasks" || ns == "base" {
        return Ok(());
    }
    let view = host.get(id)?;
    let Some(task) = part(&view, TASK) else {
        return Ok(());
    };
    if text(task, "role").is_none() {
        check_not_under_parent(host, &view, id)?;
    }
    if let Some(sub) = end_of(host, &view, id, "subtasks")?.into_iter().next() {
        check_takes_subtasks(host, &view, id, &sub)?;
    }
    Ok(())
}

/// The checks of a link at `parent` (the hook runs for the subtask) or `subtasks` (for the parent):
/// another module's object is not hung under a task (`tasks.part_not_allowed`), and a task at
/// another module's object takes no subtasks (`tasks.subtask_not_allowed`).
fn check_link(host: &dyn Host, params: &Value, id: &str) -> Result<(), String> {
    let other = params["other"].as_str();
    match params["end"].as_str() {
        Some("parent") => {
            let view = host.get(id)?;
            if part(&view, TASK).is_some_and(|t| text(t, "role").is_none()) {
                check_not_under_parent(host, &view, id)?;
            }
            // the parent is checked by its own hook too; a parent the identity cannot read is left
            // to that one
            if let Some(parent) = other
                && let Ok(pview) = host.get(parent)
            {
                check_takes_subtasks(host, &pview, parent, id)?;
            }
        }
        Some("subtasks") => {
            let view = host.get(id)?;
            check_takes_subtasks(host, &view, id, other.unwrap_or_default())?;
        }
        _ => {}
    }
    Ok(())
}

/// `tasks.part_not_deletable` (422): an existing task would be hung under a whole the identity may
/// delete while it may not delete the task itself.
fn part_not_deletable(part: &str, parent: &str) -> String {
    error_with(
        "tasks.part_not_deletable",
        422,
        "the task would be deleted with a parent you may delete, but you may not delete the task itself",
        "Hang it under a parent you may not delete either, or ask someone who may delete the task to move it.",
        json!({ "id": part, "parent": parent }),
    )
}

/// Phase `before` of a link at `parent` (the hook runs for the subtask, `other` is the parent) or
/// `subtasks` (for the parent, `other` is the subtask), on the state before the link. A part is
/// deleted with its whole, and the kernel runs no `delete` hook of its own for it; it lies in the
/// whole's rooms, where the whole's rights reach it. So hanging an existing task under a parent
/// must not give the identity a delete it lacks: when the identity may delete the parent but not
/// the task, the link is refused (`tasks.part_not_deletable`). Moving a subtask between parents the
/// identity may not delete either stays open to whoever may write it.
///
/// A new part is not checked: the links the kernel makes for a `create` with `sameWholeAs` and for
/// a clone come with that `create` (`op.op` is `"create"`), and an explicit link that names the
/// part by the local name of an object created earlier in the same order names it by something
/// other than its id. A part created in the order and linked by its id is checked like an existing
/// one. Where the kernel names the new side of the link (`new`), that decides.
///
/// `may` asks for the identity of the frame whose write fired the hook: the person whose order
/// links, or a carrier its module impersonates (`may-caller` answers `false` in a hook). The
/// state is the open order's before the link, earlier operations of the order included: a task
/// placed earlier in the order where the identity may delete passes, which needed `place` there.
fn check_link_before(host: &dyn Host, params: &Value, id: &str) -> Result<(), String> {
    let op = &params["op"];
    if op["op"] != "link" {
        return Ok(());
    }
    let Some(other) = params["other"].as_str() else {
        return Ok(());
    };
    let (part_id, whole, part_side) = match params["end"].as_str() {
        Some("parent") => (id, other, "id"),
        Some("subtasks") => (other, id, "other"),
        _ => return Ok(()),
    };
    // the kernel names the side of a link that comes with a new object (`new`: "id" or "other")
    if params["new"].as_str() == Some(part_side) {
        return Ok(());
    }
    // the kernel takes an id in any spelling a UUID parser reads (capitals, without hyphens,
    // braced, `urn:uuid:`); a local name names an object created earlier in this order
    let part_uuid = canonical_uuid(part_id);
    let names_part = [&op["from"], &op["to"]]
        .iter()
        .filter_map(|v| v.as_str())
        .any(|v| v == part_id || (part_uuid.is_some() && canonical_uuid(v) == part_uuid));
    if !names_part {
        return Ok(());
    }
    if host.may(whole, "delete")? && !host.may(part_id, "delete")? {
        return Err(part_not_deletable(part_id, whole));
    }
    Ok(())
}

/// A UUID in its canonical form (lower case, hyphenated) from any spelling the kernel's parser
/// takes: hyphenated or not, braced, with `urn:uuid:`, in any case. `None` for anything else, such
/// as a local name.
fn canonical_uuid(text: &str) -> Option<String> {
    let t = text.trim();
    // by bytes only where they are ASCII: a local name may hold any character
    let t = match t.get(..9) {
        Some(p) if t.len() > 9 && p.eq_ignore_ascii_case("urn:uuid:") => &t[9..],
        _ => t,
    };
    let t = t
        .strip_prefix('{')
        .and_then(|x| x.strip_suffix('}'))
        .unwrap_or(t);
    let hex: String = match t.len() {
        32 => t.to_string(),
        36 if [8, 13, 18, 23].iter().all(|&i| t.as_bytes()[i] == b'-') => t.replace('-', ""),
        _ => return None,
    };
    if hex.len() != 32 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let h = hex.to_ascii_lowercase();
    Some(format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    ))
}

/// The task part of another module's object hung under a task would make that object a part of
/// the task's whole (rights over the whole): refused when the task is created, attached or linked
/// there, so that objects of earlier versions are not stuck on updates.
fn check_not_under_parent(host: &dyn Host, view: &Value, id: &str) -> Result<(), String> {
    let Some(parent) = single_end(view, id, "parent")? else {
        return Ok(());
    };
    if let Some(foreign) = foreign_mark(host, id, view) {
        return Err(error_with(
            "tasks.part_not_allowed",
            422,
            "the task of another module's object cannot be hung under a task",
            "Create a task of its own under the parent and refer to the object with concerns.",
            json!({ "id": id, "type": foreign, "parent": parent }),
        ));
    }
    Ok(())
}

/// Whether the object is another module's, and what the error may tell of it. Decided on what the
/// identity or the module's account reads (a type of another module, a role of another module, a
/// type the identity cannot see); told only from the identity's own view: a type of another module
/// it reads, else the role of the task when it is another module's, else `null`. A type only the
/// module's account reads is not named to the caller.
fn foreign_mark(host: &dyn Host, id: &str, view: &Value) -> Option<Value> {
    if let Some(t) = foreign_type(view) {
        return Some(json!(t));
    }
    if let Some(role) = part(view, TASK)
        .and_then(|t| text(t, "role"))
        .filter(|r| role_namespace(r).is_some_and(|ns| ns != "tasks"))
    {
        return Some(json!(role));
    }
    (foreign_type(&carried_view(host, id, view)).is_some() || has_hidden_type(host, id, view))
        .then_some(Value::Null)
}

/// A task at an object that carries another module's type takes no subtasks, with or without a
/// role: that module could no longer detach its task, since a subtask without a room of its own
/// cannot be unlinked from it.
fn check_takes_subtasks(
    host: &dyn Host,
    view: &Value,
    id: &str,
    subtask: &str,
) -> Result<(), String> {
    if part(view, TASK).is_none() {
        return Ok(());
    }
    if let Some(foreign) = foreign_mark(host, id, view) {
        return Err(error_with(
            "tasks.subtask_not_allowed",
            422,
            "the task of another module's object takes no subtasks",
            "Create a task of your own and refer to the object with concerns.",
            json!({ "id": id, "type": foreign, "subtask": subtask }),
        ));
    }
    Ok(())
}

/// Attributes of a task's run that an attach does not carry on: kernels up to 0.12.8 brought back
/// the values a detached `tasks:Task` had when it was attached again, and attaching again must start
/// a fresh run whatever the kernel keeps. Not here: `subject` (the attach
/// writes it), `status` and `role` (below).
const RUN_STATE: [&str; 12] = [
    "description",
    "due",
    "dueDate",
    "deferredTo",
    "followUpAt",
    "plannedAt",
    "doneAt",
    "waitingFor",
    "origin",
    "recurrence",
    "advancedAt",
    "escalatedAt",
];

/// After `tasks:Task` is attached: clears what the attach did not write of the task's run, and opens
/// a task brought back closed when the attach names no status. Written in the identity of the step,
/// with its own rights, like the attach itself: where the kernel brings nothing back, nothing is
/// written. A role brought back is cleared only when the module's own carrier attaches,
/// because only it writes the role (`tasks.role_reserved`).
fn reset_on_attach(host: &dyn Host, id: &str, op: &Value) -> Result<(), String> {
    let view = host.get(id)?;
    let Some(task) = part(&view, TASK) else {
        return Ok(());
    };
    let written = &op["types"][TASK];
    let mut reset = Map::new();
    for name in RUN_STATE {
        if written.get(name).is_none() && task.get(name).is_some_and(|v| !v.is_null()) {
            reset.insert(name.to_string(), Value::Null);
        }
    }
    if written.get("status").is_none() && is_closed(task) {
        reset.insert("status".into(), json!("open"));
    }
    if written.get("role").is_none()
        && let Some(role) = text(task, "role")
        && carrier_module(host).is_some_and(|m| role_namespace(role) == Some(m.as_str()))
    {
        reset.insert("role".into(), Value::Null);
    }
    if !reset.is_empty() {
        host.order(&json!([{ "op": "update", "id": id, "types": { TASK: reset } }]))?;
    }
    Ok(())
}

/// Transaction hook `checkTasks` (phase `transaction` on `tasks:Task` and on `tasks:Absence`):
/// once at the end of an order, on the end state of every task and absence it changed (an absence
/// by `check_absence`), read as the carrier of `tasks`. It only
/// reads and refuses the whole order when a rule does not hold at its end; what an order passes
/// through on the way there is not held against it. Pages of the kernel (`page`, `pages`) are
/// checked one by one, each on its own. A task the carrier cannot read, and one the order deleted,
/// are left out.
pub fn check_tasks(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let mut checked = 0;
    for entry in params["changed"].as_array().into_iter().flatten() {
        let Some(id) = entry["id"].as_str() else {
            continue;
        };
        if entry["deleted"] == json!(true) {
            continue;
        }
        let view = match host.get(id) {
            Ok(v) => v,
            Err(e) if is_not_found(&e) => continue,
            Err(e) => return Err(e),
        };
        check_end_state(host, entry, &view, id)?;
        check_absence(host, entry, &view, id)?;
        checked += 1;
    }
    Ok(json!({ "ok": true, "checked": checked, "page": params["page"] }))
}

/// Whether the transaction entry of an object names `kind` among what happened to it.
fn has_kind(entry: &Value, kind: &str) -> bool {
    entry["kinds"]
        .as_array()
        .is_some_and(|k| k.iter().any(|x| x == kind))
}

/// Whether the transaction entry names `t` among the types attached to the object.
fn was_attached(entry: &Value, t: &str) -> bool {
    entry["attached"]
        .as_array()
        .is_some_and(|a| a.iter().any(|x| x == t))
}

/// `due` at noon UTC of `dueDate`: how 0.7.0-alpha.3 wrote a task due on a day. Such a task is not
/// held to carrying only one of them.
fn is_noon_mirror(task: &Map<String, Value>) -> bool {
    match (time(task.get("due")), day(task.get("dueDate"))) {
        (Some(due), Some(d)) => due == noon_of(d),
        _ => false,
    }
}

/// The rules on the end state of one task: one of `due` and `dueDate`, a rule the module can run,
/// a well-formed role and its limits (`check_role`), no parent with a role, someone responsible
/// for a task attached to an existing object, and the marker `tasks:Open` exactly on open tasks
/// and tasks with a role.
fn check_end_state(host: &dyn Host, entry: &Value, view: &Value, id: &str) -> Result<(), String> {
    let Some(task) = part(view, TASK) else {
        return Ok(());
    };
    // an order that only attached or detached other types (the marker the upgrade attaches to
    // tasks of earlier versions, another module's type) is held to the marker only
    let touched = ["create", "update", "link", "unlink", "part"]
        .iter()
        .any(|k| has_kind(entry, k))
        || was_attached(entry, TASK)
        || entry["detached"]
            .as_array()
            .is_some_and(|a| a.iter().any(|x| x == TASK));
    if touched {
        check_task_rules(host, entry, view, id, task)?;
    }
    check_marker(entry, view, id, task)
}

/// The rules on the end state of a task the order touched (see `check_end_state`).
fn check_task_rules(
    host: &dyn Host,
    entry: &Value,
    view: &Value,
    id: &str,
    task: &Map<String, Value>,
) -> Result<(), String> {
    if time(task.get("due")).is_some()
        && day(task.get("dueDate")).is_some()
        && !is_noon_mirror(task)
    {
        return Err(error_with(
            "tasks.due_and_due_date",
            422,
            "a task is due either at a time (due) or on a day (dueDate), not both",
            "Clear one of them in the same order: due: null for a task due on a day, dueDate: null for one due at a time.",
            json!({ "id": id }),
        ));
    }
    if let Some(rule) = task.get("recurrence").and_then(Value::as_str) {
        Rule::parse(rule.trim()).map_err(rule_error)?;
    }
    let role = text(task, "role");
    if let Some(role) = role {
        check_role_module(view, id, role, false)?;
        check_role(host, view, id, task)?;
    } else if let Some(parent) = single_end(view, id, "parent")? {
        // a parent the carrier cannot read is left to the kernel's own checks
        let parent_role = host
            .get(&parent)
            .ok()
            .and_then(|p| part(&p, TASK).and_then(|t| text(t, "role").map(String::from)));
        if parent_role.is_some() {
            return Err(error_with(
                "tasks.role_not_allowed",
                422,
                "a task with a responsible role cannot be the parent of subtasks",
                "Create the task on its own and refer to the module's object with concerns.",
                json!({ "id": id, "with": "parent", "parent": parent }),
            ));
        }
    }
    if was_attached(entry, TASK)
        && !has_kind(entry, "create")
        && role.is_none()
        && end_of(host, view, id, "assignees")?.is_empty()
    {
        return Err(error_with(
            "tasks.no_responsible",
            422,
            "a task attached to an existing object needs a responsible role or an assignee",
            "Set role to the profile of the process's responsible role, or link an assignee in the same order.",
            json!({ "id": id }),
        ));
    }
    Ok(())
}

/// The marker `tasks:Open` on the end state: exactly on open tasks and tasks with a role.
fn check_marker(
    entry: &Value,
    view: &Value,
    id: &str,
    task: &Map<String, Value>,
) -> Result<(), String> {
    let role = text(task, "role");
    // the marker follows every step that runs `onTaskStep`; a task only linked keeps what an
    // earlier version left, and a frozen one cannot change
    let stepped = ["create", "update", "attach", "detach"]
        .iter()
        .any(|k| has_kind(entry, k));
    if stepped && !is_frozen(view) {
        let wanted = !is_closed(task) || role.is_some();
        let carried = part(view, OPEN).is_some();
        if wanted != carried {
            return Err(error_with(
                "tasks.open_marker",
                422,
                "tasks:Open hangs exactly at open tasks and at tasks with a responsible role",
                "Leave tasks:Open to the module: it attaches and detaches the marker with the status.",
                json!({ "id": id, "open": wanted, "marker": carried }),
            ));
        }
    }
    Ok(())
}

/// A type of another module the object carries (not `tasks` nor `base`), as far as the view shows
/// it (`types`, else the readable `parts`).
fn foreign_type(view: &Value) -> Option<String> {
    let listed = view["types"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| &t["type"]);
    let parts = view["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| &p["type"]);
    listed
        .chain(parts)
        .filter_map(Value::as_str)
        .find(|t| !t.starts_with("tasks:") && !t.starts_with("base:"))
        .map(String::from)
}

/// The namespace of a profile name `<ns>:<name>`, when the name has that form: the namespace in
/// lower case letters, digits and `-`, starting with a letter; the name of letters, digits, `_`
/// and `-`, starting with a letter.
fn role_namespace(role: &str) -> Option<&str> {
    let (ns, name) = role.split_once(':')?;
    let starts = |s: &str| s.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
    let ns_ok = starts(ns)
        && ns
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let name_ok = starts(name)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    (ns_ok && name_ok).then_some(ns)
}

/// A role must be a profile name `<ns>:<name>`; when the operation writes it, of a module whose type
/// the object carries. The module's type must be on the object by then: attach it before or
/// together with the role.
fn check_role_module(view: &Value, id: &str, role: &str, written: bool) -> Result<(), String> {
    let carried = view["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["type"].as_str())
        .filter_map(|t| t.split_once(':').map(|(ns, _)| ns))
        .any(|ns| ns != "tasks" && Some(ns) == role_namespace(role));
    if role_namespace(role).is_none() || (written && !carried) {
        return Err(error_with(
            "tasks.role_invalid",
            422,
            "the role must be a profile name <ns>:<name> of a module whose type the object carries",
            "Name a profile of the module that attaches the task, e.g. mail:processOwner.",
            json!({ "id": id, "role": role }),
        ));
    }
    Ok(())
}

/// The role of another module's object is that module's to set: only its carrier writes `role`
/// (also `null`), and a set role must be of the carrier's own module. Whoever holds the role may
/// work on the task (status, notes) but not hand it on by changing the role. `old` is the role
/// before the step, when known: a role of another module makes the object that module's, and only
/// its carrier changes it. A writer whose account cannot be read as the module's account counts as
/// no carrier.
fn check_role_writer(
    host: &dyn Host,
    view: &Value,
    id: &str,
    old: Option<&str>,
    role: Option<&str>,
) -> Result<(), String> {
    let carried = carried_view(host, id, view);
    let mut owners: Vec<&str> = foreign_namespaces(&carried);
    let writer = carrier_module(host).filter(|w| w != "tasks");
    let old_ns = old.and_then(role_namespace).filter(|ns| *ns != "tasks");
    if let Some(ns) = old_ns {
        // the role's module, and no other, hands its task on
        owners = vec![ns];
    }
    let allowed = if !owners.is_empty() {
        match (writer.as_deref(), role) {
            (Some(w), Some(r)) => role_namespace(r) == Some(w) && owners.contains(&w),
            (Some(w), None) => owners.contains(&w),
            (None, _) => false,
        }
    } else if has_hidden_type(host, id, view) {
        // a type neither the identity nor the module's account reads: some module's object, whose
        // role only a module's carrier writes, and only one of its own
        match (writer.as_deref(), role) {
            (Some(w), Some(r)) => role_namespace(r) == Some(w),
            (Some(_), None) => true,
            (None, _) => false,
        }
    } else {
        true
    };
    if allowed {
        return Ok(());
    }
    Err(error_with(
        "tasks.role_reserved",
        422,
        "the role of another module's object is set only by that module",
        "Work on the task (status, notes) and leave the role to the module; it hands the task on.",
        json!({ "id": id }),
    ))
}

/// The task part of another module's object is that module's: it is attached or detached there by
/// whoever may write the whole object (every type it carries, as the kernel's `may` answers, e.g.
/// a module's operation in its user's identity), or by the carrier of one of its modules (from
/// kernel 0.13.0-beta.2 also a drone account the kernel made for one of its drone forms). Otherwise a holder of `tasks:worker` could put a task on the object
/// before the module does, or take the module's task away. An object whose types the identity may
/// each write but not all together carries a type it cannot see, and counts as another module's.
/// Deleting the whole object is left to the kernel's rights.
fn check_part_writer(host: &dyn Host, view: &Value, id: &str) -> Result<(), String> {
    if host.may(id, "write").unwrap_or(false) {
        return Ok(());
    }
    let carried = carried_view(host, id, view);
    let owners = foreign_namespaces(&carried);
    if owners.is_empty() {
        if !has_hidden_type(host, id, view) {
            return Ok(());
        }
    } else if carrier_module(host).is_some_and(|w| owners.contains(&w.as_str())) {
        return Ok(());
    }
    // decided on what the module's account reads too; told only what the identity reads itself
    Err(part_reserved(id, json!(foreign_namespaces(view))))
}

/// `tasks.part_reserved` (422) with the modules the caller may be told of.
fn part_reserved(id: &str, modules: Value) -> String {
    error_with(
        "tasks.part_reserved",
        422,
        "the task of another module's object is attached and detached only by that module",
        "Create a task of your own and refer to the object with concerns.",
        json!({ "id": id, "modules": modules }),
    )
}

/// Whether the object carries a type the identity cannot see: it may write every type it sees, but
/// not the whole object (`may(id, "write")` asks every type the object carries). Only for an
/// object that is not frozen: on a frozen one `write` is `false` whatever the rights.
fn has_hidden_type(host: &dyn Host, id: &str, view: &Value) -> bool {
    hides_type_by(host, id, view, "write")
}

/// Whether the object carries a type the identity cannot see, judged by the art `art` (`write`,
/// `delete`): the identity holds it on every type it sees (`may(id, "<art>@<type>")`), but not on
/// the whole object (`may(id, art)`, which asks every explicit type the object carries). A block
/// on the object or a part held back by a frozen whole makes the whole `false` as well, so `true`
/// can also mean one of those; it never means a type is missing where the identity holds the art
/// on every type of the object.
fn hides_type_by(host: &dyn Host, id: &str, view: &Value, art: &str) -> bool {
    let seen = visible_types(view);
    !seen.is_empty()
        && !host.may(id, art).unwrap_or(false)
        && seen
            .iter()
            .all(|t| host.may(id, &format!("{art}@{t}")).unwrap_or(false))
}

/// The object `view` (as the identity reads it) with the types the module's account reads on it
/// besides: whose object it is must not depend on what the identity of the step may read. Where
/// the module's account cannot read the object, the identity's view alone.
fn carried_view(host: &dyn Host, id: &str, view: &Value) -> Value {
    let mut out = view.clone();
    let Ok(other) = host.as_carrier("system").and_then(|c| c.get(id)) else {
        return out;
    };
    for key in ["types", "parts"] {
        let mut list = out[key].as_array().cloned().unwrap_or_default();
        for item in other[key].as_array().into_iter().flatten() {
            if !list.iter().any(|x| x["type"] == item["type"]) {
                list.push(item.clone());
            }
        }
        out[key] = json!(list);
    }
    out
}

/// Phase `before` of an update that writes `role`, on the state before the step: the role
/// written is checked against the role the task has (`check_role_writer` with `old`), so a role
/// of another module is changed or cleared only by that module's carrier (`tasks.role_reserved`),
/// also where neither the identity nor the module's account sees that module's type on the object.
/// Writing the value the role has changes nothing and passes.
fn check_role_before(host: &dyn Host, params: &Value, id: &str) -> Result<(), String> {
    if !writes(params, "role") {
        return Ok(());
    }
    let Ok(view) = host.get(id) else {
        return Ok(());
    };
    let Some(task) = part(&view, TASK) else {
        return Ok(());
    };
    let old = text(task, "role");
    let new = written(params)
        .and_then(|w| w.get("role"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|r| !r.is_empty());
    if new == old {
        return Ok(());
    }
    check_role_writer(host, &view, id, old, new)?;
    if let Some(new) = new {
        check_role_module(&carried_view(host, id, &view), id, new, true)?;
    }
    Ok(())
}

/// Phase `before` of detaching `tasks:Task`: a task with a role of another module is detached only
/// by that module's carrier (`tasks.part_reserved`), whatever types of the object the identity
/// may read.
fn check_detach_before(host: &dyn Host, id: &str) -> Result<(), String> {
    let Ok(view) = host.get(id) else {
        return Ok(());
    };
    let Some(ns) = part(&view, TASK)
        .and_then(|t| text(t, "role"))
        .and_then(role_namespace)
        .filter(|ns| *ns != "tasks")
    else {
        return Ok(());
    };
    if carrier_module(host).as_deref() == Some(ns) {
        return Ok(());
    }
    Err(part_reserved(id, json!([ns])))
}

/// The types of the object as the identity sees them, `tasks:Task` included.
fn visible_types(view: &Value) -> Vec<&str> {
    let listed = view["types"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["implied"] != true)
        .map(|t| &t["type"]);
    let parts = view["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| &p["type"]);
    let mut out: Vec<&str> = listed.chain(parts).filter_map(Value::as_str).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The namespaces of the types of other modules the object carries (not `tasks` nor `base`).
fn foreign_namespaces(view: &Value) -> Vec<&str> {
    let listed = view["types"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| &t["type"]);
    let parts = view["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| &p["type"]);
    let mut out: Vec<&str> = listed
        .chain(parts)
        .filter_map(Value::as_str)
        .filter_map(|t| t.split_once(':').map(|(ns, _)| ns))
        .filter(|ns| *ns != "tasks" && *ns != "base")
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The module whose carrier the order runs as: the account carries `base:Registered` with the key
/// `<module>:<name>`. `None` for anyone else, or when the account cannot be read. Read as this
/// module's carrier, which reads `base:Registered`: a carrier does not see that part on its own
/// account (kernels up to 0.12.8).
fn carrier_module(host: &dyn Host) -> Option<String> {
    let me = host.me();
    let account = match host.as_carrier("system") {
        Ok(carrier) => carrier.get(&me).ok(),
        Err(_) => None,
    }
    .or_else(|| host.get(&me).ok())?;
    let key = part(&account, "base:Registered").and_then(|r| text(r, "key").map(String::from))?;
    key.split_once(':').map(|(ns, _)| ns.to_string())
}

/// A task with a responsible role belongs to a process of another module. It is neither a series
/// nor a subtask, nor the whole of subtasks: a series would not carry the module's type on, and
/// `parent` is `@partOf`: the module's object would become part of another task, or other tasks
/// part of it.
fn check_role(
    host: &dyn Host,
    view: &Value,
    id: &str,
    task: &Map<String, Value>,
) -> Result<(), String> {
    let refuse = |with: &str| {
        Err(error_with(
            "tasks.role_not_allowed",
            422,
            "a task with a responsible role cannot be a series, an occurrence, a subtask or the parent of subtasks",
            "Leave out the rule, the series and the parent task, or set no role.",
            json!({ "id": id, "with": with }),
        ))
    };
    if text(task, "recurrence").is_some() {
        return refuse("recurrence");
    }
    if !end_of(host, view, id, "parent")?.is_empty() {
        return refuse("parent");
    }
    if !end_of(host, view, id, "subtasks")?.is_empty() {
        return refuse("subtasks");
    }
    // a series is the rule together with its occurrences: linked by hand, it is refused too
    for end in ["series", "occurrences", "current", "currentOf"] {
        if !end_of(host, view, id, end)?.is_empty() {
            return refuse(end);
        }
    }
    Ok(())
}

fn merge(mut a: Value, b: Value) -> Value {
    if let (Some(a), Value::Object(b)) = (a.as_object_mut(), b) {
        a.extend(b);
    }
    a
}

/// `complete {id}`: marks the task done. The hook `onTaskStep` sets `doneAt` and, for the current
/// occurrence of a series, creates the next one (see `after_done`) in the same order, as for any
/// other way of closing a task; `complete` itself creates nothing. Answers `{id, changed}` and,
/// when it changed the task, what became of its series (`series_outcome`: `next`, with `due` or
/// `dueDate`, `pending`, `seriesEnded` or `seriesNeedsAdoption` and `series`).
pub fn complete(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let id = params["id"].as_str().ok_or_else(|| {
        error(
            "tasks.bad_params",
            "parameter id (the task) is required",
            "Call complete with {\"id\": \"<task>\"}.",
            json!({}),
        )
    })?;
    if let Some(key) = params
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
        .find(|k| *k != "id")
    {
        return Err(error(
            "tasks.bad_params",
            "complete takes only id",
            "The next occurrence takes its references from the task; change them on the task.",
            json!({ "param": key }),
        ));
    }
    let view = host.get(id)?;
    let task = task_of(&view, id)?;
    if text(task, "status") == Some("done") {
        return Ok(json!({ "id": id, "changed": false }));
    }
    let advanced = text(task, "advancedAt").is_some();
    if let Some(template) = template_of(&view, id)? {
        // a broken rule is reported before anything is written
        load_series(host, &template)?;
    }
    host.order(&json!([{ "op": "update", "id": id, "types": { TASK: { "status": "done" } } }]))?;
    let view = host.get(id)?;
    Ok(merge(
        json!({ "id": id, "changed": true }),
        series_outcome(host, &view, id, advanced)?,
    ))
}

/// What became of the series of a task just closed, read after the hook ran: the next occurrence
/// it created, the end of the series, or why the generator follows. `advanced`: the task carried
/// `advancedAt` before.
fn series_outcome(
    host: &dyn Host,
    view: &Value,
    id: &str,
    advanced: bool,
) -> Result<Value, String> {
    let Some(template) = template_of(view, id)? else {
        return Ok(json!({ "next": null }));
    };
    let Some(s) = load_series(host, &template)? else {
        return Ok(json!({ "next": null }));
    };
    let now_advanced = part(view, TASK).is_some_and(|t| text(t, "advancedAt").is_some());
    if !advanced && now_advanced {
        if s.current == id {
            let frozen = is_frozen(&s.tview)
                || end_of(host, &s.cview, &s.current, "parent")?
                    .iter()
                    .any(|p| host.get(p).is_ok_and(|v| is_frozen(&v)));
            return Ok(if frozen {
                json!({ "next": null, "seriesEnded": true, "frozen": true })
            } else {
                json!({ "next": null, "seriesEnded": true })
            });
        }
        let next = part(&s.cview, TASK);
        let mut out = if let Some(d) = next.and_then(|t| t.get("dueDate")).filter(|v| !v.is_null())
        {
            json!({ "next": s.current, "dueDate": d })
        } else {
            let due = next
                .and_then(|t| t.get("due"))
                .cloned()
                .unwrap_or(Value::Null);
            json!({ "next": s.current, "due": due })
        };
        // parents the successor was created without (see `create_next`)
        let kept = end_of(host, &s.cview, &s.current, "parent")?;
        let left: Vec<String> = end_of(host, view, id, "parent")?
            .into_iter()
            .filter(|p| !kept.contains(p))
            .collect();
        if !left.is_empty() {
            out["parentLeft"] = json!(left);
        }
        return Ok(out);
    }
    let Some((_, owner)) = find_generator(host, &template)? else {
        return Ok(json!({ "next": null, "seriesNeedsAdoption": true, "series": template }));
    };
    if s.current != id || !needs_next(&s.cview) {
        return Ok(json!({ "next": null }));
    }
    // the owner was held back by a protected template or occurrence, or by a parent task it may
    // read but not write
    if host.me() == owner && may_create_next(host, &s) {
        if let Some(room) = series_protected(&s) {
            return Ok(pending_protected(&room));
        }
        for p in end_of(host, &s.cview, &s.current, "parent")? {
            if !host.may(&p, "write@tasks:Task")? {
                return Ok(
                    json!({ "next": null, "pending": true, "reason": "parent_not_writable" }),
                );
            }
        }
    }
    Ok(json!({ "next": null, "pending": true }))
}

/// Filter hook `onSeriesStart` (a task entered `@seriesRoot`): a template gets its generator in the
/// identity of the order, which needs the right to create tasks there
/// (`tasks.series_needs_create`). Occurrences (with `series`) are no templates and are left alone.
pub fn on_series_start(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let Some(id) = params["id"].as_str() else {
        return Ok(json!({ "changed": false }));
    };
    let view = host.get(id)?;
    let Some(rule) = template_rule(&view) else {
        return Ok(json!({ "changed": false }));
    };
    Rule::parse(rule).map_err(rule_error)?;
    if find_generator(host, id)?.is_some() {
        return Ok(json!({ "changed": false }));
    }
    if !host.may_create(id, TASK) {
        return Err(needs_create(id));
    }
    let generator = create_generator(host, id)?;
    Ok(json!({ "changed": true, "series": id, "generator": generator }))
}

/// Filter hook `onSeriesEnd` (a task left `@seriesRoot`: rule emptied or task deleted): its
/// generator, if it has one, is removed. Found by name, so it works without reading the task.
pub fn on_series_end(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let Some(id) = params["id"].as_str() else {
        return Ok(json!({ "changed": false }));
    };
    Ok(json!({ "changed": remove_generator(host, id)? }))
}

/// `advance {series}`, run hourly by the series generator in its owner's identity: creates the next
/// occurrence once the current one is done. Running it again changes nothing. What the module tells
/// before writing (no room, a parent it may not write, a write-protected template or current
/// occurrence: `reason: "protected"` with the protecting `room`) is a success with `pending` and
/// `reason`, so
/// the kernel does not count it as a failed run and the generator does not come to rest; what the
/// kernel refuses unforeseen stays an error.
pub fn advance(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let template = params["series"].as_str().ok_or_else(|| {
        error(
            "tasks.bad_params",
            "parameter series (the template) is required",
            "Call advance with {\"series\": \"<template task>\"}.",
            json!({}),
        )
    })?;
    let Some(s) = load_series(host, template)? else {
        // no template any more: the series is over
        remove_generator(host, template)?;
        return Ok(json!({ "series": template, "changed": false, "seriesEnded": true }));
    };
    // a write-protected template or current occurrence takes neither the successor's links nor
    // the mark: the run waits without failing, and the first run after the protection is lifted
    // creates the successor
    if needs_next(&s.cview)
        && let Some(room) = series_protected(&s)
    {
        return Ok(merge(
            json!({ "series": template, "changed": false }),
            pending_protected(&room),
        ));
    }
    if let Some(ended) = frozen_end(host, &s)? {
        return Ok(merge(json!({ "series": template, "changed": true }), ended));
    }
    if !needs_next(&s.cview) {
        return Ok(json!({ "series": template, "changed": false }));
    }
    match create_next(host, &s) {
        Ok(next) => Ok(merge(json!({ "series": template, "changed": true }), next)),
        // a right that is missing is no defect of the generator: the run succeeds, the generator
        // stays active, and the first run after the right is there creates the successor
        Err(e) => match foreseen_reason(&e) {
            Some(reason) => Ok(
                json!({ "series": template, "changed": false, "next": null, "pending": true, "reason": reason }),
            ),
            None => Err(e),
        },
    }
}

/// `adoptSeries {id}`: the caller takes over the series of the template `id`. Its generator is
/// replaced by one in the caller's identity, who needs write on the template and the right to
/// create tasks. A series from before `current` existed gets it set to its latest occurrence. An
/// occurrence already done gets its successor at once, unless it carries a deadline (then the
/// generator follows). Answers `{series, generator, replaced, current}` and, with a successor,
/// what `create_next` answers. A series whose template or current parent is frozen is ended
/// instead (`{series, next: null, seriesEnded: true, frozen: true}`, see `frozen_end`).
pub fn adopt_series(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let id = params["id"].as_str().ok_or_else(|| {
        error(
            "tasks.bad_params",
            "parameter id (the template) is required",
            "Call adoptSeries with {\"id\": \"<template task>\"}.",
            json!({}),
        )
    })?;
    let view = host.get(id)?;
    task_of(&view, id)?;
    let Some(rule) = template_rule(&view) else {
        let series = single_end(&view, id, "series")?;
        let hint = match series {
            Some(_) => "This task is an occurrence; adopt the task its series points to.",
            None => "Set a recurrence rule on the task first.",
        };
        return Err(error_with(
            "tasks.not_a_template",
            422,
            "the task is not the template of a series",
            hint,
            json!({ "id": id, "series": series }),
        ));
    };
    Rule::parse(rule).map_err(rule_error)?;
    // on a frozen template `write` is false whatever the rights: the right on the type decides
    // whether this identity may end its series
    let art = if is_frozen(&view) {
        format!("write@{TASK}")
    } else {
        "write".to_string()
    };
    if !host.may(id, &art)? {
        return Err(error_with(
            "tasks.adopt_needs_write",
            404,
            "adopting a series needs write on its template",
            "Ask someone who may change the template to adopt the series.",
            json!({ "id": id }),
        ));
    }
    if !host.may_create(id, TASK) {
        return Err(needs_create(id));
    }
    // a series that cannot go on is ended instead of adopted
    if let Some(s) = load_series(host, id)?
        && let Some(ended) = frozen_end(host, &s)?
    {
        return Ok(merge(json!({ "series": id }), ended));
    }
    let mut current = single_end(&view, id, "current")?;
    if current.is_none() {
        current = latest_occurrence(host, id)?;
        if let Some(c) = &current {
            host.order(&json!({ "ops": [{ "op": "link", "reference": "tasks:Task.current", "from": id, "to": c }], "expectVersions": { id: view["_version"] } }))?;
        }
    }
    let replaced = remove_generator(host, id)?;
    let generator = create_generator(host, id)?;
    let mut out = json!({ "series": id, "generator": generator, "replaced": replaced, "current": current.unwrap_or_else(|| id.to_string()) });
    // an occurrence already done while the series had no owner goes on at once
    if let Some(s) = load_series(host, id)?
        && needs_next(&s.cview)
        && may_create_next(host, &s)
    {
        let next = match series_protected(&s) {
            Some(room) => pending_protected(&room),
            None => or_pending(create_next(host, &s))?,
        };
        out = merge(out, next);
    }
    Ok(out)
}

/// The occurrence with the latest `due` (a series kept no `current` before): one pass over them.
fn latest_occurrence(host: &dyn Host, template: &str) -> Result<Option<String>, String> {
    let mut best: Option<(Option<DateTime<Utc>>, String)> = None;
    for o in all_ends(host, template, "occurrences")? {
        let Ok(v) = host.get(&o) else { continue };
        let due = part(&v, TASK).and_then(due_point);
        if best.as_ref().is_none_or(|(d, _)| due >= *d) {
            best = Some((due, o));
        }
    }
    Ok(best.map(|(_, o)| o))
}

/// Deadlines against us whose reminder date has come (or, without one, whose due date passed),
/// not escalated by an earlier version (`escalatedAt`). The attributes of `tasks:Escalation` are
/// not known on `tasks:Deadline` (it is attachable to the task, not to the deadline): `escalate`
/// passes over the deadlines that carry it.
pub const ESCALATE_DEADLINES: &str = "direction = 'against_us' and status != 'done' and status != 'cancelled' and escalatedAt.empty() and (reminderAt <= now() or (reminderAt.empty() and (dueDate < today() or due < now()))) and _frozen = false";
/// Overdue tasks, escalated neither by this version (`escalationAt` of `tasks:Escalation`) nor by
/// an earlier one (`escalatedAt`); those with a deadline facet are left to `ESCALATE_DEADLINES`.
/// A task due on a day is overdue from the next day on, in the tenant's time zone.
pub const ESCALATE_TASKS: &str = "(dueDate < today() or due < now()) and status != 'done' and status != 'cancelled' and escalatedAt.empty() and escalationAt.empty() and _frozen = false";
/// Tasks an earlier version escalated (`escalatedAt`) that can still change: the stock the
/// migration turns into `tasks:Escalation`. Frozen ones keep `escalatedAt` for good.
pub const LEGACY_ESCALATED: &str = "escalatedAt.exists() and _frozen = false";

/// Milliseconds into a call (module code has 10 s) after which `escalate` begins no further task:
/// what is left follows in the next run. One task takes a transaction of its own (begin, one
/// order, end), measured at well under a second. Escalation comes first; the migration has the
/// rest of the call.
pub const ESCALATE_UNTIL_MS: u64 = 4_000;
/// Milliseconds from the start of a pass of `escalate` after which it lists no more candidates and
/// works on those it listed, within `ESCALATE_UNTIL_MS` of the call.
pub const ESCALATE_LIST_MS: u64 = 1_500;
/// Most candidates `escalate` lists per pass; the rest follows once those are escalated.
pub const ESCALATE_SCAN_MAX: usize = 5_000;
/// Candidate lists longer than this begin at a point that moves on each hour
/// (`FREEZE_ROTATION`); a shorter one is gone through in one run anyway.
pub const ESCALATE_ROTATE_MIN: usize = 50;
/// Milliseconds into a call by which the migration should be done, its ends included. It writes
/// orders into its sections for half of the time left when it begins (`migrate_until`): the end
/// of a section checks every task in it (`checkTasks`), work of about the size of writing them,
/// so the other half is left for it.
pub const MIGRATE_DONE_MS: u64 = 9_000;
/// Milliseconds the migration gives the tasks of a refused section, one per transaction, before it
/// leaves the rest to the next run; never past `CALL_UNTIL_MS`.
pub const MIGRATE_ALONE_MS: u64 = 1_000;
/// Milliseconds into a call after which `escalate` begins no transaction at all.
pub const CALL_UNTIL_MS: u64 = 7_000;
/// Seconds an open transaction of the module's must be old before a run takes it for a leftover
/// and rolls it back: a younger one may belong to a call that still runs (a direct call beside the
/// schedule).
pub const LEFTOVER_AGE_S: i64 = 15;
/// Most entries of `skipped` and `failed` in an answer; beyond it the answer counts them
/// (`skippedCount`, `failedCount`).
pub const REPORT_MAX: usize = 50;
/// Most tasks one section of the migration (one transaction) takes.
pub const MIGRATE_SECTION: usize = 300;
/// Tasks per order within a section.
pub const MIGRATE_BATCH: usize = 25;
/// Lifetime of the module's transactions in seconds: far above a call, so that only a call that
/// ended in the middle leaves one behind, and the kernel rolls it back soon.
pub const TX_TTL: u64 = 60;
/// Why a task cannot be escalated now, as far as can be told before writing: gone since the query,
/// frozen, or its task part not writable for the handle's identity. Only `tasks:Task` is asked: a
/// facet of another module on the same object needs no right of ours.
fn escalation_blocker(
    host: &dyn Host,
    view: &Value,
    id: &str,
) -> Result<Option<&'static str>, String> {
    if is_frozen(view) {
        return Ok(Some("frozen"));
    }
    match host.may(id, &format!("write@{TASK}")) {
        Ok(true) => Ok(None),
        Ok(false) => Ok(Some("not_writable")),
        Err(e) if is_not_found(&e) => Ok(Some("gone")),
        Err(e) => Err(e),
    }
}

/// The protected room that keeps an object from being written (`protectedBy` of its view as `get`
/// reads it, kernel feature `object-protected-by`), if it is write-protected. Such an object takes
/// no write, no attached type, no freeze and no move (`room.protected`) until someone lifts the
/// protection; work on it is skipped, named with the room, and done by a later run.
fn protected_by(view: &Value) -> Option<String> {
    match &view["protectedBy"] {
        Value::String(s) => Some(s.clone()),
        v => v["id"].as_str().map(String::from),
    }
}

/// The protected room that keeps `room` from being written (the room itself or the nearest one
/// above it), as the kernel's `room-protection` answers it; `None` when it is not protected or the
/// kernel cannot tell (the write then decides). No seat changes there, no room is created or
/// deleted below it.
fn room_protected(host: &dyn Host, room: &str) -> Option<String> {
    let v = host.room_protection(room).ok()?;
    match v["protectedBy"].as_str() {
        Some(by) => Some(by.to_string()),
        None => (v["protected"] == json!(true)).then(|| room.to_string()),
    }
}

/// `{room, protectedBy}` for a list of protected rooms.
fn protected_room(room: &str, by: &str) -> Value {
    json!({ "room": room, "protectedBy": by })
}

/// The module's room `tasks-trays` and the room that protects it, if it is protected: no tray can
/// be set up or taken down then.
fn trays_protected(host: &dyn Host) -> Option<(String, String)> {
    let rooms = host.module_rooms().ok()?;
    let trays = rooms[TRAYS_ROOM].as_str()?.to_string();
    room_protected(host, &trays).map(|by| (trays, by))
}

fn is_not_found(e: &str) -> bool {
    e.contains("\"object.not_found\"")
}

/// A kernel error with `params.<key>` added; `params` that are no object are kept under
/// `params.detail`; text that is no error object is left as it is.
fn with_param(e: String, key: &str, value: &str) -> String {
    match serde_json::from_str::<Value>(&e) {
        Ok(Value::Object(mut m)) => {
            let params = m.entry("params").or_insert(Value::Null);
            if !params.is_object() {
                *params = match params.take() {
                    Value::Null => json!({}),
                    old => json!({ "detail": old }),
                };
            }
            params[key] = json!(value);
            Value::Object(m).to_string()
        }
        _ => e,
    }
}

/// The search end from a task to its subtasks.
pub const END_SUBTASKS: &str = "subtasks";
/// The search end from a holder to the tasks assigned to it.
pub const END_ASSIGNED: &str = "assignedTasks";
/// The search end from a holder to the tasks escalating to it.
pub const END_ESCALATIONS: &str = "escalationTasks";
/// The search end from a room to the tray it is the task room of.
pub const END_TASK_ROOM_OF: &str = "taskRoomOf";
/// The search end from a room to the tray it is the watch room of.
pub const END_WATCH_ROOM_OF: &str = "watchRoomOf";

/// Reads an end page by page (500 at a time) and hands each ID to `each`; stops after the page on
/// which `each` answered `false`.
fn each_end(
    host: &dyn Host,
    id: &str,
    end: &str,
    mut each: impl FnMut(String) -> Result<bool, String>,
) -> Result<(), String> {
    let mut offset = 0;
    loop {
        let page = host.ends(id, end, offset, 500)?;
        let n = page.len();
        for x in page {
            if !each(x)? {
                return Ok(());
            }
        }
        if n < 500 {
            return Ok(());
        }
        offset += 500;
    }
}

/// Subtasks of a task down to `SUBTASK_DEPTH` levels, counted only up to just above `limit`; reads
/// no page after the one that passes the limit.
fn subtask_count(host: &dyn Host, id: &str, limit: usize) -> Result<usize, String> {
    let mut n = 0;
    let mut level = vec![id.to_string()];
    for _ in 0..SUBTASK_DEPTH {
        let mut next = vec![];
        for t in &level {
            each_end(host, t, END_SUBTASKS, |sub| {
                n += 1;
                next.push(sub);
                Ok(n <= limit)
            })?;
            if n > limit {
                return Ok(n);
            }
        }
        if next.is_empty() {
            break;
        }
        level = next;
    }
    Ok(n)
}

/// Placements a new tray of `holder` causes when attached: one per task at `assignedTasks` and
/// `escalationTasks`, and per subtask of those down to `SUBTASK_DEPTH` levels. Counted up to just
/// above `limit`; reads no page after the one that passes it.
fn tray_placements(host: &dyn Host, holder: &str, limit: usize) -> Result<usize, String> {
    let mut n = 0;
    for end in [END_ASSIGNED, END_ESCALATIONS] {
        each_end(host, holder, end, |t| {
            n += 1;
            if n <= limit {
                n += subtask_count(host, &t, limit - n)?;
            }
            Ok(n <= limit)
        })?;
        if n > limit {
            return Ok(n);
        }
    }
    Ok(n)
}

// ---------- transactions of the module's own ----------

/// How writing in a transaction of its own failed.
#[derive(Debug)]
enum TxFailure {
    /// No transaction could be opened (too many open ones, a busy server): nothing was written, and
    /// the next attempt would fail alike.
    Begin(String),
    /// An order or the end was refused: nothing of the transaction stays.
    Write(String),
}

/// The id of a transaction the kernel answered.
fn tx_id(answer: &Value) -> Result<String, String> {
    answer["id"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| internal("the kernel answered a transaction without an id"))
}

/// Opens a transaction of the module's own, as the handle's account.
fn tx_begin(host: &dyn Host) -> Result<String, TxFailure> {
    let answer = match host.begin_transaction(&json!({ "ttl": TX_TTL })) {
        // a tenant whose limit lies below our lifetime: the kernel's default then
        Err(e) if error_id(&e).as_deref() == Some("tx.bad_ttl") => {
            host.begin_transaction(&json!({}))
        }
        other => other,
    };
    answer.and_then(|t| tx_id(&t)).map_err(TxFailure::Begin)
}

/// One order in transaction `tx`. A refused order has aborted the transaction, unless the error is
/// a temporary conflict; either way it is rolled back here, so that nothing of it stays pending.
fn tx_order(host: &dyn Host, tx: &str, ops: Vec<Value>) -> Result<(), TxFailure> {
    match host.order(&json!({ "ops": ops, "transaction": tx })) {
        Ok(_) => Ok(()),
        Err(e) => {
            // an aborted transaction answers `tx.not_open`, which changes nothing
            let _ = host.rollback_transaction(tx);
            Err(TxFailure::Write(e))
        }
    }
}

/// Ends transaction `tx`: what it wrote becomes valid at once, or (on a failure, which aborts it)
/// nothing of it.
fn tx_end(host: &dyn Host, tx: &str) -> Result<(), TxFailure> {
    match host.end_transaction(tx, &json!({})) {
        Ok(_) => Ok(()),
        Err(e) => {
            // a refused end has aborted it (then `tx.not_open`); one that failed otherwise (a
            // temporary conflict, a timeout) would stay open until its deadline
            let _ = host.rollback_transaction(tx);
            Err(TxFailure::Write(e))
        }
    }
}

/// Writes `ops` in a transaction of their own: begin, one order, end.
fn write_alone(host: &dyn Host, ops: Vec<Value>) -> Result<(), TxFailure> {
    let tx = tx_begin(host)?;
    tx_order(host, &tx, ops)?;
    tx_end(host, &tx)
}

/// Rolls back the module's transactions of this account left open: by a call that ran out of time
/// between opening and ending one. The module keeps no transaction open across calls, so every
/// open one older than `LEFTOVER_AGE_S` is such a leftover; a younger one may belong to a call
/// that still runs, and one without a readable `created` is left alone. Answers how many it rolled
/// back.
fn roll_back_leftovers(host: &dyn Host) -> usize {
    let Ok(list) = host.transactions(&json!({ "state": "open" })) else {
        return 0;
    };
    let before = host.now() - Duration::seconds(LEFTOVER_AGE_S);
    list["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["state"] == "open")
        .filter(|t| time(t.get("created")).is_some_and(|c| c <= before))
        .filter_map(|t| t["id"].as_str())
        .filter(|id| host.rollback_transaction(id).is_ok())
        .count()
}

// ---------- escalation ----------

/// Why a task is escalated: `overdue` once its due date (or day) lies before `at`, else
/// `reminder` (the reminder date of a deadline came first). Only a deadline has a reminder date:
/// a task without the facet is always escalated as overdue.
fn escalation_reason(task: &Map<String, Value>, at: DateTime<Utc>, deadline: bool) -> &'static str {
    let overdue = time(task.get("due")).is_some_and(|d| d < at)
        || day(task.get("dueDate")).is_some_and(|d| d < at.date_naive());
    if overdue || !deadline {
        "overdue"
    } else {
        "reminder"
    }
}

/// The facet `tasks:Escalation` as attached: `escalationTargets` are the IDs of `escalateTo` as text, so
/// that the record holds no target back from being deleted.
fn escalation_op(id: &str, at: &str, targets: &[String], reason: &str) -> Value {
    json!({ "op": "attach", "id": id, "type": ESCALATION,
        "values": { "escalationAt": at, "escalationTargets": targets, "escalationReason": reason } })
}

/// What `escalate` did with one candidate.
enum Outcome {
    /// Escalated already, or no task any more: nothing to do.
    Nothing,
    Skipped(&'static str),
    /// Write-protected by this room: not attempted.
    Protected(String),
    Escalated,
}

/// Escalates one task in a transaction of its own: attaches `tasks:Escalation` and adds the targets
/// of `escalateTo` that are not assignees yet. Read again first, as the module's account; what can
/// be told before writing is skipped (`escalation_blocker`).
fn escalate_one(
    host: &dyn Host,
    id: &str,
    now: DateTime<Utc>,
    deadline: bool,
) -> Result<Outcome, TxFailure> {
    let view = match host.get(id) {
        Ok(v) => v,
        Err(e) if is_not_found(&e) => return Ok(Outcome::Skipped("gone")),
        Err(e) => return Err(TxFailure::Write(e)),
    };
    let Some(task) = part(&view, TASK) else {
        return Ok(Outcome::Nothing);
    };
    if part(&view, ESCALATION).is_some() || text(task, "escalatedAt").is_some() {
        return Ok(Outcome::Nothing);
    }
    if !is_frozen(&view)
        && let Some(room) = protected_by(&view)
    {
        return Ok(Outcome::Protected(room));
    }
    match escalation_blocker(host, &view, id) {
        Ok(Some(reason)) => return Ok(Outcome::Skipped(reason)),
        Ok(None) => {}
        Err(e) => return Err(TxFailure::Write(e)),
    }
    let read = |end| end_of(host, &view, id, end).map_err(TxFailure::Write);
    let assignees = read("assignees")?;
    let targets = read("escalateTo")?;
    // an overdue task is escalated as such; a deadline may come by its reminder date
    let reason = escalation_reason(task, now, deadline && part(&view, DEADLINE).is_some());
    let mut ops = vec![escalation_op(id, &stamp(now), &targets, reason)];
    for target in targets.iter().filter(|t| !assignees.contains(t)) {
        ops.push(
            json!({ "op": "link", "reference": "tasks:Task.assignees", "from": id, "to": target }),
        );
    }
    write_alone(host, ops)?;
    Ok(Outcome::Escalated)
}

/// A list of an answer that keeps at most `REPORT_MAX` entries and counts all of them.
#[derive(Default)]
struct Capped {
    items: Vec<Value>,
    count: usize,
}

impl Capped {
    fn push(&mut self, v: Value) {
        self.count += 1;
        if self.items.len() < REPORT_MAX {
            self.items.push(v);
        }
    }

    fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Puts the list into `out` under `key`, and `<key>Count` when entries were left out.
    fn put(&self, out: &mut Value, key: &str) {
        out[key] = json!(self.items);
        if self.count > self.items.len() {
            out[format!("{key}Count")] = json!(self.count);
        }
    }
}

/// Schedule `escalate` (hourly, as the module's account `tasks:system`; any other identity is
/// refused with `tasks.module_account_only`, 422, before anything is read): escalates overdue tasks and
/// deadlines against us whose reminder date has come (`ESCALATE_TASKS`, `ESCALATE_DEADLINES`):
/// attaches `tasks:Escalation` (when, to whom, why) and adds the targets of `escalateTo` to
/// `assignees`. Each task is escalated once; detaching `tasks:Escalation` arms it again. A
/// deadline for us, a closed and a frozen task are never escalated.
///
/// Every task is escalated in a transaction of its own, so a task the kernel refuses (a lock, a
/// right, a rule) stays as it is and the others go on; it is named in `failed` and found again by
/// the next run. What can be told before writing is skipped: a task gone since the query, a frozen
/// one, a write-protected one (`protected`, with the protecting `room`; tried again each run until
/// the protection is lifted, without a transaction) and one the module's account may not write.
/// Each pass lists its candidates first (the first `ESCALATE_SCAN_MAX` by id, for at most
/// `ESCALATE_LIST_MS` from the start of the pass; those beyond follow once earlier ones are
/// escalated) and then works on them; a list longer than
/// `ESCALATE_ROTATE_MIN` begins at a point that moves on each hour (`FREEZE_ROTATION`), so that
/// tasks held back for good at its start do not take up every run. The run begins no task after
/// `ESCALATE_UNTIL_MS` (`stopped: "deadline"`); the rest follows in a later run, which finds it by
/// the same condition. A run whose transactions cannot be opened stops with that error id in
/// `stopped`. A query the kernel refuses ends only its own pass (`queryFailed`, `stopped:
/// "query"`); the other pass and the migration still run.
///
/// First the run rolls back transactions an earlier run left open (`leftovers`); after escalating
/// it turns tasks an earlier version escalated into the new form with the rest of the call
/// (`migrate_escalations`, `migration`).
///
/// Answers `{escalated: [id, …], skipped: [{id, reason}, …], failed: [{id, error}, …], stopped}`
/// with `reason` one of `gone`, `frozen`, `protected` (with `room`), `not_writable`; `skippedCount` and `failedCount` when
/// more than `REPORT_MAX` entries were left out; `queryFailed`, `migration` and `leftovers` only
/// when there was something to report.
pub fn escalate(host: &dyn Host) -> Result<Value, String> {
    if !is_module_account(host) {
        return Err(error_with(
            "tasks.module_account_only",
            422,
            "only the module's own account runs the escalation",
            "The schedule runs it every hour; it cannot be called with the rights of another account.",
            json!({}),
        ));
    }
    let leftovers = roll_back_leftovers(host);
    let now = host.now();
    let mut done: Vec<String> = vec![];
    let mut skipped = Capped::default();
    let mut failed = Capped::default();
    let mut query_failed = vec![];
    let mut stopped: Option<String> = None;
    // no transaction can be opened: the migration would fail alike
    let mut no_transactions = false;
    'scan: for (t, wh, deadline) in [
        (DEADLINE, ESCALATE_DEADLINES, true),
        (TASK, ESCALATE_TASKS, false),
    ] {
        // the candidates first, ids only; a refused query ends the list where it was refused
        let mut candidates: Vec<String> = vec![];
        let mut after = Value::Null;
        // listing has a slice of its own, so that a slow listing leaves time for the work on what
        // it listed; the rest is listed by a later run
        let list_until = (host.elapsed_ms() + ESCALATE_LIST_MS).min(ESCALATE_UNTIL_MS);
        while candidates.len() < ESCALATE_SCAN_MAX && host.elapsed_ms() < list_until {
            let page = match host.query(t, &json!({ "where": wh, "after": after, "limit": 100 })) {
                Ok(p) => p,
                Err(e) => {
                    query_failed.push(json!({ "type": t, "error": error_id_of(e) }));
                    break;
                }
            };
            for item in page["items"].as_array().into_iter().flatten() {
                if !deadline && part(item, DEADLINE).is_some() {
                    continue;
                }
                if part(item, ESCALATION).is_some() {
                    continue;
                }
                if let Some(id) = item["id"].as_str() {
                    candidates.push(id.to_string());
                }
            }
            after = page["next"].clone();
            if after.is_null() {
                break;
            }
        }
        // a long list begins at a point that moves on each hour, as in `freezeClosed`, so that
        // candidates held back for good (protected, locked) at its start do not take up every run
        if candidates.len() > ESCALATE_ROTATE_MIN {
            let hour = now.timestamp().div_euclid(3_600);
            let from = (hour.rem_euclid(FREEZE_ROTATION) as usize * candidates.len())
                / FREEZE_ROTATION as usize;
            candidates.rotate_left(from);
        }
        if host.elapsed_ms() >= ESCALATE_UNTIL_MS {
            stopped = Some("deadline".into());
            break 'scan;
        }
        for id in &candidates {
            let id = id.as_str();
            if host.elapsed_ms() >= ESCALATE_UNTIL_MS {
                stopped = Some("deadline".into());
                break 'scan;
            }
            match escalate_one(host, id, now, deadline) {
                Ok(Outcome::Nothing) => {}
                Ok(Outcome::Skipped(reason)) => skipped.push(json!({ "id": id, "reason": reason })),
                Ok(Outcome::Protected(room)) => {
                    skipped.push(json!({ "id": id, "reason": "protected", "room": room }))
                }
                Ok(Outcome::Escalated) => done.push(id.to_string()),
                Err(TxFailure::Write(e)) => {
                    failed.push(json!({ "id": id, "error": error_id_of(e) }))
                }
                Err(TxFailure::Begin(e)) => {
                    stopped = Some(error_id(&e).unwrap_or(e));
                    no_transactions = true;
                    break 'scan;
                }
            }
        }
    }
    if stopped.is_none() && !query_failed.is_empty() {
        stopped = Some("query".into());
    }
    let migration = if no_transactions {
        Migration::default()
    } else {
        migrate_escalations(host)
    };
    if stopped.is_none() {
        stopped = migration.stopped.clone();
    }
    let mut out = json!({ "escalated": done, "stopped": stopped });
    skipped.put(&mut out, "skipped");
    failed.put(&mut out, "failed");
    if !query_failed.is_empty() {
        out["queryFailed"] = json!(query_failed);
    }
    if !migration.is_empty() {
        out["migration"] = migration.answer();
    }
    if leftovers > 0 {
        out["leftovers"] = json!(leftovers);
    }
    Ok(out)
}

// ---------- the migration of escalatedAt ----------

/// What `migrate_escalations` did in one run.
#[derive(Default)]
struct Migration {
    migrated: usize,
    sections: usize,
    /// Sections the kernel refused and that were rolled back.
    discarded: usize,
    skipped: Capped,
    /// Tasks left out because they are write-protected, as `{id, room}`.
    protected: Capped,
    failed: Capped,
    /// Set when no transaction could be opened, or when the kernel refuses the module's
    /// transactions here (`refused`).
    stopped: Option<String>,
    /// The kernel refuses the module's own transactions where the migration runs: a lifecycle hook
    /// on a kernel that holds back the module's hooks in them (`LIFECYCLE_REFUSALS`). Nothing of
    /// the refused section stays; the hourly run goes on.
    refused: bool,
    /// The error id of a query the kernel refused, which ended the run.
    query_refused: Option<Value>,
}

impl Migration {
    fn is_empty(&self) -> bool {
        self.migrated == 0
            && self.discarded == 0
            && self.skipped.is_empty()
            && self.protected.is_empty()
            && self.failed.is_empty()
            && self.stopped.is_none()
            && !self.refused
    }

    fn answer(&self) -> Value {
        let mut out = json!({ "migrated": self.migrated, "sections": self.sections,
            "discarded": self.discarded });
        self.skipped.put(&mut out, "skipped");
        if !self.protected.is_empty() {
            self.protected.put(&mut out, "protected");
        }
        self.failed.put(&mut out, "failed");
        if self.refused {
            out["refused"] = json!(true);
        }
        out
    }

    fn stop(&mut self, e: String) {
        self.stopped = Some(error_id(&e).unwrap_or(e));
    }

    /// Stops the run when `e` is a refusal of the module's transactions as such; `true` then.
    fn refuse(&mut self, e: &str) -> bool {
        if !is_refused_here(e) {
            return false;
        }
        self.refused = true;
        self.stop(e.to_string());
        true
    }
}

/// Errors with which a kernel refuses the module's own transactions as such, not one task: while a
/// module's lifecycle hooks run, a kernel may hold back the module's hooks in requests of its
/// transactions (an order of a task runs `onTaskStep`, the end runs `checkTasks`). Whatever runs
/// into one stops at once and leaves the work to a path without them.
pub const LIFECYCLE_REFUSALS: [&str; 1] = ["module.upgrade_pending"];

fn is_refused_here(e: &str) -> bool {
    error_id(e).is_some_and(|id| LIFECYCLE_REFUSALS.contains(&id.as_str()))
}

/// One task of the migration, ready to be written, or why it is left as it is.
enum Step {
    Write(String, Vec<Value>),
    Skip(String, &'static str),
    /// Write-protected by this room.
    Protected(String, String),
}

/// What turns one task of an earlier version into the new form: `tasks:Escalation` with
/// `escalationAt = escalatedAt`, `escalationTargets` its `escalateTo` and `escalationReason` by its
/// due date, then `escalatedAt` cleared. A task that carries the facet already only gets
/// `escalatedAt` cleared. `None` when the task is not to be migrated (frozen, or without
/// `escalatedAt`); a value of `escalatedAt` that is no time is skipped (`unreadable`).
fn migration_step(host: &dyn Host, item: &Value, id: &str) -> Result<Option<Step>, String> {
    let Some(task) = part(item, TASK) else {
        return Ok(None);
    };
    if task.get("escalatedAt").is_none_or(Value::is_null) || is_frozen(item) {
        return Ok(None);
    }
    let Some(at) = time(task.get("escalatedAt")) else {
        return Ok(Some(Step::Skip(id.to_string(), "unreadable")));
    };
    let clear = json!({ "op": "update", "id": id, "types": { TASK: { "escalatedAt": null } } });
    if part(item, ESCALATION).is_some() {
        return Ok(Some(Step::Write(id.to_string(), vec![clear])));
    }
    let targets = end_of(host, item, id, "escalateTo")?;
    let reason = escalation_reason(task, at, part(item, DEADLINE).is_some());
    let attach = escalation_op(id, &stamp(at), &targets, reason);
    Ok(Some(Step::Write(id.to_string(), vec![attach, clear])))
}

/// The next tasks to migrate after `after`, at most `limit`, with their operations. Tasks the
/// module's account may not write are skipped (and named), not written: they would fail the order.
fn next_steps(host: &dyn Host, after: &Value, limit: usize) -> Result<(Vec<Step>, Value), String> {
    let page = host.query(
        TASK,
        &json!({ "where": LEGACY_ESCALATED, "after": after, "limit": limit, "references": true }),
    )?;
    let mut steps = vec![];
    for item in page["items"].as_array().into_iter().flatten() {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        let step = match migration_step(host, item, id)? {
            Some(Step::Write(id, ops)) => match host.may(&id, &format!("write@{TASK}")) {
                Ok(true) => Step::Write(id, ops),
                // a query names no protection: read the task to tell it from a missing right
                Ok(false) => match host.get(&id).ok().as_ref().and_then(protected_by) {
                    Some(room) => Step::Protected(id, room),
                    None => Step::Skip(id, "not_writable"),
                },
                Err(e) if is_not_found(&e) => Step::Skip(id, "gone"),
                Err(e) => return Err(e),
            },
            Some(skip) => skip,
            None => continue,
        };
        steps.push(step);
    }
    let next = page["next"].clone();
    Ok((steps, next))
}

/// Until when the migration writes orders, when it begins `start` ms into the call: half of what is
/// left until `MIGRATE_DONE_MS`, so that the ends of its sections have the other half.
pub fn migrate_until(start: u64) -> u64 {
    start + MIGRATE_DONE_MS.saturating_sub(start) / 2
}

/// Errors of an order of a transaction that refuse only the order: the transaction stays open
/// (the kernel's temporary conflicts).
const TEMPORARY_CONFLICTS: [&str; 4] =
    ["lock.held", "value.reserved", "order.retry", "tenant.busy"];

fn is_temporary(e: &str) -> bool {
    error_id(e).is_some_and(|id| TEMPORARY_CONFLICTS.contains(&id.as_str()))
}

/// `params.id` of a kernel error: the object it names, if any.
fn error_object(e: &str) -> Option<String> {
    serde_json::from_str::<Value>(e).ok()?["params"]["id"]
        .as_str()
        .map(String::from)
}

/// Tasks of the migration with their operations.
type Items = Vec<(String, Vec<Value>)>;

/// Writes one batch of the migration into the open transaction `tx`. A temporary conflict (a task
/// locked by someone else) refuses only the order and leaves the transaction open: the task the
/// kernel names is left out (named in `failed`, not tried again in this run) and the rest written
/// again at once; when the kernel names none, the batch goes task by task, still in `tx`. Answers
/// the tasks written; an error that aborted the transaction comes back with the tasks of the batch
/// that were not left out (all of them are lost with the transaction). No order is sent once the
/// call has run `until`: what is written by then is answered (every order either wrote its tasks
/// whole or nothing), the rest stays for the next run, and the section ends with what it holds.
fn write_batch(
    host: &dyn Host,
    tx: &str,
    mut items: Items,
    until: u64,
    m: &mut Migration,
    excluded: &mut std::collections::HashSet<String>,
) -> Result<Items, (String, Items)> {
    let order = |ops: Vec<Value>| host.order(&json!({ "ops": ops, "transaction": tx }));
    let mut fail = |m: &mut Migration, id: &str, e: String| {
        excluded.insert(id.to_string());
        m.failed.push(json!({ "id": id, "error": error_id_of(e) }));
    };
    loop {
        if items.is_empty() || host.elapsed_ms() >= until {
            return Ok(vec![]);
        }
        let ops: Vec<Value> = items.iter().flat_map(|(_, o)| o.iter().cloned()).collect();
        let e = match order(ops) {
            Ok(_) => return Ok(items),
            Err(e) if is_temporary(&e) => e,
            Err(e) => return Err((e, items)),
        };
        if let Some(pos) = error_object(&e).and_then(|id| items.iter().position(|(i, _)| *i == id))
        {
            let (id, _) = items.remove(pos);
            fail(m, &id, e);
            continue;
        }
        // the kernel names no task: one order per task, in the same transaction
        let mut written = vec![];
        for (i, (id, ops)) in items.iter().enumerate() {
            if host.elapsed_ms() >= until {
                break;
            }
            match order(ops.clone()) {
                Ok(_) => written.push((id.clone(), ops.clone())),
                Err(e) if is_temporary(&e) => fail(m, id, e),
                Err(e) => {
                    written.extend(items[i..].iter().cloned());
                    return Err((e, written));
                }
            }
        }
        return Ok(written);
    }
}

/// Writes the tasks one per transaction, for at most `MIGRATE_ALONE_MS` (and not past
/// `CALL_UNTIL_MS`); a task the kernel refuses is named in `failed` and not tried again in this
/// run. `false` when the run has to stop: the window is used up, or no transaction opens.
fn migrate_alone(
    host: &dyn Host,
    items: Items,
    m: &mut Migration,
    excluded: &mut std::collections::HashSet<String>,
) -> bool {
    let until = (host.elapsed_ms() + MIGRATE_ALONE_MS).min(CALL_UNTIL_MS);
    for (id, ops) in items {
        if host.elapsed_ms() >= until {
            return false;
        }
        match write_alone(host, ops) {
            Ok(()) => m.migrated += 1,
            Err(TxFailure::Write(e)) => {
                if m.refuse(&e) {
                    return false;
                }
                excluded.insert(id.clone());
                m.failed.push(json!({ "id": id, "error": error_id_of(e) }));
            }
            Err(TxFailure::Begin(e)) => {
                m.stop(e);
                return false;
            }
        }
    }
    true
}

/// Turns tasks an earlier version escalated (`escalatedAt`, not frozen) into the new form
/// (`migration_step`), in sections: each section is one transaction of up to `MIGRATE_SECTION`
/// tasks, written in orders of `MIGRATE_BATCH`, and complete or not at all. A section takes no
/// further order once the call has run `migrate_until` of its start; then it ends, and the rest follows in
/// the next run, found by the same condition (a converted task no longer has `escalatedAt`).
///
/// One task the kernel refuses holds back no other, and is found at once:
/// - A task locked by someone else (a temporary conflict) refuses only its order; the transaction
///   stays open. The task the kernel names is left out and the batch written again; when the
///   kernel names none, the batch goes task by task in the same transaction (`write_batch`).
/// - An order that aborts the section discards it (`discarded`): the tasks of that order go one per
///   transaction (`migrate_alone`), and the section is written again from its start without them.
/// - An end the kernel refuses discards the section too: the task the error names is left out and
///   the section written again; when it names none, the section's tasks go one per transaction.
///
/// A task refused this way is named in `failed`, left out for the rest of the run and tried again
/// by the next run; until then it counts as escalated by its `escalatedAt`, as a frozen task does
/// for good. A task the module's account may not write, or whose `escalatedAt` is no time, is named
/// in `skipped`. A query the kernel refuses ends the run; what the open section wrote still ends.
///
/// It runs in the hourly schedule and, after an upgrade, in the lifecycle hook `migrateEscalations`
/// (`migrate_escalations_hook`). A kernel that refuses the module's transactions where it runs
/// (`LIFECYCLE_REFUSALS`: the refused order or end has written nothing) stops it at once with
/// `refused` set and the error in `stopped`; the hourly run then does the work.
fn migrate_escalations(host: &dyn Host) -> Migration {
    let mut m = Migration::default();
    let mut after = Value::Null;
    // tasks refused or skipped in this run: not tried again, not named twice
    let mut excluded = std::collections::HashSet::new();
    let until = migrate_until(host.elapsed_ms());
    while host.elapsed_ms() < until {
        let start = after.clone();
        // opened with the first order: a run with nothing to migrate opens none
        let mut tx: Option<String> = None;
        let mut section: Items = vec![];
        let mut aborted: Option<(String, Items)> = None;
        let mut query_refused = None;
        let mut exhausted = false;
        while section.len() < MIGRATE_SECTION && host.elapsed_ms() < until {
            let limit = MIGRATE_BATCH.min(MIGRATE_SECTION - section.len());
            let (steps, next) = match next_steps(host, &after, limit) {
                Ok(x) => x,
                Err(e) => {
                    query_refused = Some(e);
                    break;
                }
            };
            let mut batch = vec![];
            for step in steps {
                match step {
                    Step::Write(id, ops) => {
                        if !excluded.contains(&id) {
                            batch.push((id, ops));
                        }
                    }
                    Step::Skip(id, reason) => {
                        if excluded.insert(id.clone()) {
                            m.skipped.push(json!({ "id": id, "reason": reason }));
                        }
                    }
                    Step::Protected(id, room) => {
                        if excluded.insert(id.clone()) {
                            m.protected.push(json!({ "id": id, "room": room }));
                        }
                    }
                }
            }
            // the tasks of the section stay in the query until its end: go on after the page
            if next.is_null() {
                exhausted = true;
            } else {
                after = next;
            }
            if !batch.is_empty() {
                let id = match &tx {
                    Some(id) => id.clone(),
                    None => match tx_begin(host) {
                        Ok(id) => tx.insert(id).clone(),
                        Err(TxFailure::Begin(e) | TxFailure::Write(e)) => {
                            m.stop(e);
                            return m;
                        }
                    },
                };
                match write_batch(host, &id, batch, until, &mut m, &mut excluded) {
                    Ok(written) => section.extend(written),
                    Err(failure) => {
                        aborted = Some(failure);
                        break;
                    }
                }
            }
            if exhausted {
                break;
            }
        }
        let Some(tx) = tx else {
            if let Some(e) = query_refused {
                // the query was refused before anything was written
                m.query_refused = Some(error_id_of(e.clone()));
                m.failed.push(json!({ "error": error_id_of(e) }));
            }
            return m;
        };
        m.sections += 1;
        if let Some((e, items)) = aborted {
            // an aborted transaction answers `tx.not_open`, which changes nothing
            let _ = host.rollback_transaction(&tx);
            if m.refuse(&e) {
                return m;
            }
            m.discarded += 1;
            // the tasks of the refused order one by one; the section again without them
            if !migrate_alone(host, items, &mut m, &mut excluded) {
                return m;
            }
            after = start;
            continue;
        }
        match tx_end(host, &tx) {
            Ok(()) => m.migrated += section.len(),
            Err(TxFailure::Write(e) | TxFailure::Begin(e)) => {
                if m.refuse(&e) {
                    return m;
                }
                m.discarded += 1;
                let named = error_object(&e).filter(|id| section.iter().any(|(i, _)| i == id));
                match named {
                    Some(id) => {
                        excluded.insert(id.clone());
                        m.failed.push(json!({ "id": id, "error": error_id_of(e) }));
                        if query_refused.is_none() {
                            after = start;
                            continue;
                        }
                    }
                    None => {
                        if !migrate_alone(host, section, &mut m, &mut excluded) {
                            return m;
                        }
                    }
                }
            }
        }
        if let Some(e) = query_refused {
            m.query_refused = Some(error_id_of(e.clone()));
            m.failed.push(json!({ "error": error_id_of(e) }));
            return m;
        }
        if exhausted {
            return m;
        }
    }
    m
}

// ---------- the migration in the upgrade ----------

/// Most sections the lifecycle hook `migrateEscalations` works in; what is left then follows in
/// the hourly run. While the hook runs, the module answers nothing else in the tenant.
pub const UPGRADE_MIGRATE_SECTIONS: u64 = 12;
/// Seconds after its own first call after which `migrateEscalations` begins no further section
/// (the hooks before it in the run are not counted), so that it keeps well inside the kernel's
/// limits for a run of lifecycle hooks.
pub const UPGRADE_MIGRATE_SECONDS: i64 = 120;

/// Whether a task an earlier version escalated is left (`LEGACY_ESCALATED`), as the handle sees it.
fn legacy_left(host: &dyn Host) -> Result<bool, String> {
    let page = host.query(TASK, &json!({ "where": LEGACY_ESCALATED, "limit": 1 }))?;
    Ok(page["items"].as_array().is_some_and(|a| !a.is_empty()))
}

/// Running totals of a lifecycle hook that works in sections: what `state.report` of the section
/// before carried, plus `counts` and the entries of `protected` of this section. The last section
/// answers them as `report` (kernel feature `hook-report`, which ignores the reports of earlier
/// sections, so the totals travel in `state`; `with_totals`). `protected` keeps at most
/// `REPORT_MAX` entries, none twice; `protectedCount` counts them all when some were left out. Only
/// the kept entries are compared: past them a task met again in a later section (the migration
/// reads it again) counts again, so `protectedCount` may count a task more than once. The counts
/// of a section run twice (after a restart) count twice.
fn hook_totals(params: &Value, counts: &[(&str, usize)], protected: &Capped) -> Value {
    let prev = &params["state"]["report"];
    let mut out = json!({});
    for (key, n) in counts {
        out[*key] = json!(prev[*key].as_u64().unwrap_or(0) as usize + n);
    }
    let mut items = prev["protected"].as_array().cloned().unwrap_or_default();
    let mut count = prev["protectedCount"]
        .as_u64()
        .map_or(items.len(), |n| n as usize);
    // a task an earlier section named already (the migration reads it again) counts once
    for v in &protected.items {
        if items.contains(v) {
            continue;
        }
        count += 1;
        if items.len() < REPORT_MAX {
            items.push(v.clone());
        }
    }
    count += protected.count - protected.items.len();
    out["protected"] = json!(items);
    if count > items.len() {
        out["protectedCount"] = json!(count);
    }
    out
}

/// A lifecycle hook's answer with its running totals: in `state.report` while it answers `more`,
/// as `report` in its last answer.
fn with_totals(mut out: Value, totals: Value) -> Value {
    if out["more"] == json!(true) {
        out["state"]["report"] = totals;
    } else {
        out["report"] = totals;
    }
    out
}

/// The answer of `migrateEscalations` that leaves the rest to the hourly run, and why.
fn deferred(mut out: Value, why: Value) -> Value {
    out["deferred"] = why;
    out
}

/// Lifecycle hooks `activate` and `upgrade` (`migrateEscalations`, as the carrier): turns tasks an
/// earlier version escalated (`escalatedAt`) into the new form during the upgrade, so that the
/// view `escalated` shows one form as soon as the module answers again. It writes what the hourly
/// run writes (`migrate_escalations`), in transactions of up to `MIGRATE_SECTION` tasks, each
/// converted completely or not at all, and within the kernel's sections of a lifecycle hook:
///
/// - The first call writes nothing. When no task of the old form is left it ends at once;
///   otherwise it answers `more`, so that the kernel commits what the hooks before it wrote and
///   calls it again in an order of its own, which holds no task the transactions would wait for.
/// - Each further call writes transactions for the time of one call, as one hourly run does, and
///   answers `more` while tasks of the old form are left and the call converted some.
/// - It ends without converting everything, leaving the rest to the hourly run (`deferred`): after
///   `UPGRADE_MIGRATE_SECTIONS` calls or `UPGRADE_MIGRATE_SECONDS` from the first one (`budget`),
///   when a call converted nothing (`no_progress`: tasks the account may not write, or that the
///   kernel refused), when no transaction opens (its error id), when a query is refused (its error
///   id), and when the kernel refuses the module's transactions in a lifecycle hook (the error id,
///   such as `module.upgrade_pending`; the refused section wrote nothing). The hook never fails
///   the upgrade.
///
/// Works on the assumption that the kernel runs the module's own hooks in requests of transactions
/// the module opens in its lifecycle hooks; a kernel that refuses them is detected by its refusal,
/// so the package also works there and the hourly run converts the tasks as before.
///
/// A write-protected task (`protectedBy`) is left out and named in `protected` (`{id, room}`); the
/// hourly run converts it once the protection is lifted.
///
/// Answers `{migration: {migrated, sections, discarded, skipped, protected?, failed, refused?}}`
/// for the section, with `more: true` and `state: {since, report}` while it goes on, `deferred`
/// when it leaves the rest, `{migration: "none"}` when nothing is to do, and `leftovers` when it
/// rolled back open transactions. Its last answer carries `report`, the totals over all sections:
/// `{migrated, skipped, failed, protected: [{id, room}], protectedCount?}`.
pub fn migrate_escalations_hook(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let Some(section) = params["section"].as_u64() else {
        return Ok(match legacy_left(host) {
            Ok(false) => json!({ "migration": "none" }),
            Ok(true) => json!({ "more": true, "state": { "since": stamp(host.now()) } }),
            Err(e) => deferred(json!({}), error_id_of(e)),
        });
    };
    let state = &params["state"];
    let since = time(state.get("since")).unwrap_or_else(|| host.now());
    let totals = |m: &Migration| {
        hook_totals(
            params,
            &[
                ("migrated", m.migrated),
                ("skipped", m.skipped.count),
                ("failed", m.failed.count),
            ],
            &m.protected,
        )
    };
    if section > UPGRADE_MIGRATE_SECTIONS
        || host.now() - since > Duration::seconds(UPGRADE_MIGRATE_SECONDS)
    {
        let out = deferred(json!({}), json!("budget"));
        return Ok(with_totals(out, totals(&Migration::default())));
    }
    let leftovers = roll_back_leftovers(host);
    let m = migrate_escalations(host);
    let mut out = json!({ "migration": m.answer() });
    if leftovers > 0 {
        out["leftovers"] = json!(leftovers);
    }
    let out = if let Some(stopped) = &m.stopped {
        deferred(out, json!(stopped))
    } else if let Some(why) = &m.query_refused {
        deferred(out, why.clone())
    } else {
        match legacy_left(host) {
            Ok(false) => out,
            Ok(true) if m.migrated > 0 => {
                out["more"] = json!(true);
                out["state"] = json!({ "since": stamp(since) });
                out
            }
            Ok(true) => deferred(out, json!("no_progress")),
            Err(e) => deferred(out, error_id_of(e)),
        }
    };
    Ok(with_totals(out, totals(&m)))
}

// ---------- freezing closed trees ----------

/// Days a tree must have been closed before `freezeClosed` freezes it.
pub const FREEZE_AFTER_DAYS: i64 = 30;
/// Candidates of `freezeClosed`: top tasks (no parent) without a role, closed, not frozen, closed
/// at least `FREEZE_AFTER_DAYS` ago. A task closed without `doneAt` (one created closed) counts as
/// closed since it was created. Whether the whole tree is closed is checked in code (`check_tree`).
/// This is the wording of the named filter `freezeCandidates` in `i3cm/module.ts`; the run queries
/// that filter (`FREEZE_FILTER`), never this text: the kernel refuses a reference end such as
/// `parent` in a free query (`query.path_not_allowed`), but takes it in a named filter alone.
pub const FREEZE_WHERE: &str = "parent.empty() and role.empty() and (status = 'done' or status = 'cancelled') and (doneAt <= now() - 30 days or (doneAt.empty() and _createdAt <= now() - 30 days)) and _frozen = false";
/// Milliseconds into a call after which `freezeClosed` begins no further tree.
pub const FREEZE_UNTIL_MS: u64 = 4_000;
/// The named filter `freezeClosed` queries for its candidates (`FREEZE_WHERE`).
pub const FREEZE_FILTER: &str = "@tasks:freezeCandidates";
/// Most tasks of one tree `freezeClosed` reads; a larger tree is skipped (`too_large`).
pub const FREEZE_TREE_MAX: usize = 200;
/// Most candidates one run of `freezeClosed` lists before it begins freezing.
pub const FREEZE_SCAN_MAX: usize = 5_000;
/// Parts of the candidate list by which the start of a run moves on from hour to hour: with the
/// hourly schedule the start goes once round the list each day.
pub const FREEZE_ROTATION: i64 = 24;

/// When a closed task was closed: `doneAt`, or for a task without it (created closed) when it was
/// created (`created_at` of the view).
fn closed_since(view: &Value, task: &Map<String, Value>) -> Option<DateTime<Utc>> {
    time(task.get("doneAt")).or_else(|| time(view.get("created_at")))
}

/// Whether the task `id` keeps a running series going: it is the template of a series that has not
/// ended, or that series' current occurrence. A series has ended when its template is frozen, its
/// rule was cleared, or its current occurrence is closed and marked `advancedAt` (`COUNT` or
/// `UNTIL` reached, or ended on a frozen parent). An earlier occurrence holds nothing. A template
/// or current occurrence the module's account cannot read counts as running.
fn holds_series(host: &dyn Host, view: &Value, id: &str) -> Result<bool, String> {
    let Some(template) = template_of(view, id)? else {
        return Ok(false);
    };
    let tview = if template == id {
        view.clone()
    } else {
        match host.get(&template) {
            Ok(v) => v,
            // deleting the template ends the link to it: one the occurrence still shows is a
            // template the module's account cannot read, and counts as running
            Err(e) if is_not_found(&e) => return Ok(true),
            Err(e) => return Err(e),
        }
    };
    if is_frozen(&tview) || template_rule(&tview).is_none() {
        return Ok(false);
    }
    let current = single_end(&tview, &template, "current")?.unwrap_or_else(|| template.clone());
    if id != template && id != current {
        return Ok(false);
    }
    let cview = if current == id {
        view.clone()
    } else if current == template {
        tview
    } else {
        match host.get(&current) {
            Ok(v) => v,
            Err(e) if is_not_found(&e) => return Ok(true),
            Err(e) => return Err(e),
        }
    };
    let ended = part(&cview, TASK).is_some_and(|t| is_closed(t) && text(t, "advancedAt").is_some());
    Ok(!ended)
}

/// What `freezeClosed` does with one tree.
enum TreeCheck {
    Freeze,
    /// Frozen already: nothing to do.
    Nothing,
    /// Why not, and the task of the tree that holds it back.
    Skip(&'static str, String),
    /// A task of the tree is write-protected: the task and the protecting room.
    Protected(String, String),
    /// The run's time is up before the tree was read through.
    Deadline,
}

/// Checks the tree of the top task `top` before freezing it: every task in it is a task of the
/// module's own (no type of another module on its object), carries no role, is closed and was
/// closed at least `FREEZE_AFTER_DAYS` before `cutoff`, and keeps no running series going
/// (`holds_series`). A type of another module counts as well where the module's account cannot see
/// it (`has_hidden_type`). A subtask frozen earlier on its own stays as it is and is not looked
/// into. Reasons: `gone`, `open`, `recent`, `role`, `foreign`, `running_series`, `too_large`, and
/// `protected` for a task that is write-protected (`protectedBy`); a
/// tree not read through by `FREEZE_UNTIL_MS` is left for the next run (`Deadline`).
fn check_tree(host: &dyn Host, top: &str, cutoff: DateTime<Utc>) -> Result<TreeCheck, String> {
    let mut todo = vec![top.to_string()];
    let mut read = 0;
    while let Some(id) = todo.pop() {
        if host.elapsed_ms() >= FREEZE_UNTIL_MS {
            return Ok(TreeCheck::Deadline);
        }
        read += 1;
        if read > FREEZE_TREE_MAX {
            return Ok(TreeCheck::Skip("too_large", top.to_string()));
        }
        let view = match host.get(&id) {
            Ok(v) => v,
            Err(e) if is_not_found(&e) => return Ok(TreeCheck::Skip("gone", id)),
            Err(e) => return Err(e),
        };
        if is_frozen(&view) {
            if id == top {
                return Ok(TreeCheck::Nothing);
            }
            continue;
        }
        let Some(task) = part(&view, TASK) else {
            return Ok(TreeCheck::Skip("gone", id));
        };
        // the kernel refuses to freeze a whole while a part lies under a protection
        if let Some(room) = protected_by(&view) {
            return Ok(TreeCheck::Protected(id, room));
        }
        let skip = if foreign_type(&view).is_some() || has_hidden_type(host, &id, &view) {
            Some("foreign")
        } else if text(task, "role").is_some() {
            Some("role")
        } else if !is_closed(task) {
            Some("open")
        } else if closed_since(&view, task).is_none_or(|t| t > cutoff) {
            Some("recent")
        } else if holds_series(host, &view, &id)? {
            Some("running_series")
        } else {
            None
        };
        if let Some(reason) = skip {
            return Ok(TreeCheck::Skip(reason, id));
        }
        todo.extend(all_ends(host, &id, END_SUBTASKS)?);
    }
    Ok(TreeCheck::Freeze)
}

/// What `freezeClosed` did with one candidate.
enum FreezeOutcome {
    Nothing,
    Skipped(Value),
    Frozen,
    Deadline,
}

/// Freezes the tree of `top` in a transaction of its own, after the kernel's own answer whether
/// the module's account may freeze it (`may(top, "freeze")`: the right on each type of the object,
/// no block, no part held open by a type marked `@noFreeze`) and `check_tree`. Where the kernel says
/// no, the tree is read all the same to name the reason (an open subtask holds it open); only
/// where the tree shows none is it `not_freezable`. The kernel freezes the top task with all its
/// parts.
fn freeze_tree(
    host: &dyn Host,
    top: &str,
    cutoff: DateTime<Utc>,
) -> Result<FreezeOutcome, TxFailure> {
    let named = |reason: &str, task: String, room: Option<String>| {
        let mut v = json!({ "id": top, "reason": reason });
        if task != top {
            v["task"] = json!(task);
        }
        if let Some(room) = room {
            v["room"] = json!(room);
        }
        FreezeOutcome::Skipped(v)
    };
    let skipped = |reason: &str, task: String| named(reason, task, None);
    let protected = |task: String, room: String| named("protected", task, Some(room));
    match host.may(top, "freeze") {
        Ok(true) => {}
        // frozen meanwhile, gone, held open by a part, or not the module's account's to freeze:
        // the tree tells which, where it can
        Ok(false) => {
            return Ok(match check_tree(host, top, cutoff) {
                Ok(TreeCheck::Nothing) => FreezeOutcome::Nothing,
                Ok(TreeCheck::Skip(reason, task)) => skipped(reason, task),
                Ok(TreeCheck::Protected(task, room)) => protected(task, room),
                Ok(TreeCheck::Deadline) => FreezeOutcome::Deadline,
                Ok(TreeCheck::Freeze) | Err(_) => skipped("not_freezable", top.to_string()),
            });
        }
        Err(e) if is_not_found(&e) => return Ok(skipped("gone", top.to_string())),
        Err(e) => return Err(TxFailure::Write(e)),
    }
    match check_tree(host, top, cutoff).map_err(TxFailure::Write)? {
        TreeCheck::Nothing => return Ok(FreezeOutcome::Nothing),
        TreeCheck::Skip(reason, task) => return Ok(skipped(reason, task)),
        TreeCheck::Protected(task, room) => return Ok(protected(task, room)),
        TreeCheck::Deadline => return Ok(FreezeOutcome::Deadline),
        TreeCheck::Freeze => {}
    }
    write_alone(host, vec![json!({ "op": "freeze", "id": top })])?;
    Ok(FreezeOutcome::Frozen)
}

/// Schedule `freezeClosed` (hourly, as the module's account `tasks:system`; any other identity is
/// refused with `tasks.module_account_only`, 422, before anything is read): freezes every whole
/// tree of tasks that has been closed for `FREEZE_AFTER_DAYS`: a top task (`FREEZE_WHERE`, queried
/// as the named filter `FREEZE_FILTER`) whose
/// subtasks, at every level, are closed as long (`check_tree`). A subtask is never frozen on its
/// own; a tree with one open or recently closed task waits as a whole. Left alone: a tree that
/// keeps a running series going (its template or current occurrence), tasks with a role (a
/// module's task is detached, not closed), tasks on objects of another module, and frozen trees.
///
/// Every tree is frozen in a transaction of its own (begin, one order `freeze`, end), so a tree
/// the kernel refuses stays as it is and the others go on; it is named in `failed` and found again
/// by the next run. What can be told before writing is skipped and named with its reason (and the
/// task of the tree that holds it back, `task`). The run lists up to `FREEZE_SCAN_MAX` candidates
/// first and begins at a point that moves on by a `FREEZE_ROTATION`th of the list each hour, so
/// trees held back for good do not take up every run. It begins no tree after `FREEZE_UNTIL_MS`
/// and stops reading a tree then (`stopped: "deadline"`); the next run goes on, finding the rest by
/// the same condition, so a large stock is frozen over several runs. A run whose transactions
/// cannot be opened stops with that error id in `stopped`; a query the kernel refuses with
/// `stopped: "query"` and `queryFailed` (the candidates listed before it are still handled). First the run rolls back transactions an earlier run left open (`leftovers`).
///
/// A tree whose top task or any task read in it is write-protected is skipped with the reason
/// `protected` and the protecting `room` (the kernel would refuse the freeze); it is frozen by the
/// first run after the protection is lifted.
///
/// Answers `{frozen: [id, …], skipped: [{id, reason, task?, room?}, …], failed: [{id, error}, …],
/// stopped}`; `frozenCount`, `skippedCount` and `failedCount` when more than `REPORT_MAX` entries
/// were left out; `queryFailed` and `leftovers` only when there is something to report.
pub fn freeze_closed(host: &dyn Host) -> Result<Value, String> {
    if !is_module_account(host) {
        return Err(error_with(
            "tasks.module_account_only",
            422,
            "only the module's own account freezes closed tasks",
            "The schedule runs it every hour; it cannot be called with the rights of another account.",
            json!({}),
        ));
    }
    let leftovers = roll_back_leftovers(host);
    let cutoff = host.now() - Duration::days(FREEZE_AFTER_DAYS);
    let mut frozen = Capped::default();
    let mut skipped = Capped::default();
    let mut failed = Capped::default();
    let mut stopped: Option<String> = None;
    let mut query_failed = None;
    // the candidates first, ids only; a refused query ends the list where it was refused
    let mut candidates: Vec<String> = vec![];
    let mut after = Value::Null;
    loop {
        let page = match host.query(
            TASK,
            &json!({ "where": FREEZE_FILTER, "after": after, "limit": 500 }),
        ) {
            Ok(p) => p,
            Err(e) => {
                query_failed = Some(error_id_of(e));
                stopped = Some("query".into());
                break;
            }
        };
        let ids = page["items"].as_array().into_iter().flatten();
        candidates.extend(ids.filter_map(|i| i["id"].as_str().map(String::from)));
        after = page["next"].clone();
        if after.is_null() || candidates.len() >= FREEZE_SCAN_MAX {
            break;
        }
    }
    // the start moves on by a part of the list each hour, so that trees held back for good (a
    // running series, another module's types, outside the module's rooms) never take up every run
    let hour = host.now().timestamp().div_euclid(3_600);
    let start =
        (hour.rem_euclid(FREEZE_ROTATION) as usize * candidates.len()) / FREEZE_ROTATION as usize;
    candidates.rotate_left(start);
    for id in &candidates {
        if host.elapsed_ms() >= FREEZE_UNTIL_MS {
            stopped = Some("deadline".into());
            break;
        }
        match freeze_tree(host, id, cutoff) {
            Ok(FreezeOutcome::Nothing) => {}
            Ok(FreezeOutcome::Skipped(v)) => skipped.push(v),
            Ok(FreezeOutcome::Frozen) => frozen.push(json!(id)),
            Ok(FreezeOutcome::Deadline) => {
                stopped = Some("deadline".into());
                break;
            }
            Err(TxFailure::Write(e)) => failed.push(json!({ "id": id, "error": error_id_of(e) })),
            Err(TxFailure::Begin(e)) => {
                stopped = Some(error_id(&e).unwrap_or(e));
                break;
            }
        }
    }
    let mut out = json!({ "stopped": stopped });
    frozen.put(&mut out, "frozen");
    skipped.put(&mut out, "skipped");
    failed.put(&mut out, "failed");
    if let Some(q) = query_failed {
        out["queryFailed"] = q;
    }
    if leftovers > 0 {
        out["leftovers"] = json!(leftovers);
    }
    Ok(out)
}

// ---------- deleting ----------

/// `tasks.open_task_hidden` (422): the object carries an open task the deleter cannot see. Names
/// nothing of the task.
fn open_task_hidden(id: &str) -> String {
    error_with(
        "tasks.open_task_hidden",
        422,
        "the object carries open work you cannot see; it is not deleted with it unseen",
        "Ask whoever works on the object to close or detach the task first, or someone who may see it to delete the object.",
        json!({ "id": id }),
    )
}

/// An open task does not go unseen: deleting the whole object it is attached to is refused when
/// the identity cannot see `tasks:Task` on it (a module's account deleting its own object, a person
/// without a right on tasks) while the task is open as the module's account sees it. Who sees the
/// task deletes it knowingly; a closed task goes with the object as before.
fn check_open_task_seen(host: &dyn Host, id: &str, view: &Value) -> Result<(), String> {
    if visible_types(view).contains(&TASK) {
        return Ok(());
    }
    let Ok(carrier) = host.as_carrier("system") else {
        return Ok(());
    };
    let Ok(own) = carrier.get(id) else {
        return Ok(());
    };
    if part(&own, TASK).is_some_and(|t| !is_closed(t)) {
        return Err(open_task_hidden(id));
    }
    check_open_parts_seen(host, &*carrier, id)
}

/// Most subtasks `check_open_parts_seen` looks at below one deleted object; a larger tree is not
/// deleted by an identity that cannot see the object's task.
pub const DELETE_TREE_MAX: usize = 1_000;

/// The subtasks below a deleted object go with it, and the kernel runs no `delete` hook for them:
/// an open one (as the module's account sees it) that the identity cannot see holds the object back
/// as well (`tasks.open_task_hidden`, naming only the object). Asked only when the identity cannot
/// see the object's own task: one who sees it reads its parts through it. A tree larger than
/// `DELETE_TREE_MAX`, or one not walked within `UNLINK_UNTIL_MS`, is refused the same way.
fn check_open_parts_seen(host: &dyn Host, carrier: &dyn Host, id: &str) -> Result<(), String> {
    let mut seen: Vec<String> = vec![id.to_string()];
    let mut next = 0;
    while next < seen.len() {
        let subs = all_ends(carrier, &seen[next], "subtasks").unwrap_or_default();
        next += 1;
        for sub in subs {
            if seen.contains(&sub) {
                continue;
            }
            if seen.len() > DELETE_TREE_MAX || host.elapsed_ms() >= UNLINK_UNTIL_MS {
                return Err(open_task_hidden(id));
            }
            let open = carrier
                .get(&sub)
                .is_ok_and(|v| part(&v, TASK).is_some_and(|t| !is_closed(t)));
            if open
                && !host
                    .get(&sub)
                    .is_ok_and(|v| visible_types(&v).contains(&TASK))
            {
                return Err(open_task_hidden(id));
            }
            seen.push(sub);
        }
    }
    Ok(())
}

/// Phase `before` of deleting an object that carries `tasks:Task`, on the state before the delete.
/// Deleting is a right on the room alone: who may delete at a room the object lies in deletes it
/// as a whole, whatever types of other modules it carries; the kernel decides that. The module
/// keeps one rule of its own: an open task the identity cannot see, on the object or on a subtask
/// below it, is not deleted with the object (`check_open_task_seen`, `tasks.open_task_hidden`). A part of a frozen whole deleted on its own
/// is left to the kernel (`object.frozen`). Detaching `tasks:Task` (which runs the type's `delete`
/// hooks too) is checked by `onTaskStep`, not here.
fn check_delete_before(host: &dyn Host, params: &Value) -> Result<(), String> {
    let (Some(id), Some("delete")) = (params["id"].as_str(), params["op"]["op"].as_str()) else {
        return Ok(());
    };
    // an object the identity cannot read: the kernel answers for it
    let Ok(view) = host.get(id) else {
        return Ok(());
    };
    check_open_task_seen(host, id, &view)
}

// ---------- deleting a template ----------

/// Occurrences unlinked per order of `onTaskDelete`.
const UNLINK_BATCH: usize = 100;
/// Most occurrences `onTaskDelete` looks at per delete; the rest are counted in `more`.
pub const UNLINK_MAX: usize = 500;
/// Milliseconds into a call after which `onTaskDelete` looks at no further occurrence, well inside
/// the time a hook call has.
pub const UNLINK_UNTIL_MS: u64 = 7_000;

/// What the hook after deleting a template did with its occurrences.
#[derive(Default)]
struct Dissolved {
    unlinked: Vec<String>,
    left: Vec<String>,
    more: usize,
    /// An unlinking was refused: the order fails, nothing more is sent.
    failed: bool,
}

impl Dissolved {
    fn full(&self, host: &dyn Host) -> bool {
        self.unlinked.len() + self.left.len() >= UNLINK_MAX || host.elapsed_ms() >= UNLINK_UNTIL_MS
    }

    fn looked_at(&self, occ: &str) -> bool {
        self.unlinked.iter().chain(&self.left).any(|o| o == occ)
    }

    /// Unlinks `series` at `todo` in the deleter's identity, at most `UNLINK_BATCH` per order.
    fn unlink(&mut self, host: &dyn Host, todo: Vec<String>) {
        for chunk in todo.chunks(UNLINK_BATCH) {
            if self.failed {
                self.left.extend(chunk.iter().cloned());
                continue;
            }
            let ops: Vec<Value> = chunk
                .iter()
                .map(|o| json!({ "op": "unlink", "id": o, "end": "series" }))
                .collect();
            if host.order(&json!(ops)).is_err() {
                // the kernel fails the order with its own error; nothing more is sent
                self.left.extend(chunk.iter().cloned());
                self.failed = true;
                continue;
            }
            self.unlinked.extend(chunk.iter().cloned());
        }
    }
}

/// The occurrences the deleted template's end `occurrences` still shows: in the order that deleted
/// it, the kernel's `ends` lists its links as they are now (strong `series` links stay), with the
/// rights the deleter had before the order, so this finds every occurrence the deleter may read.
/// Those still linked to it, not frozen, that the deleter may write are unlinked; the others are
/// left. An occurrence that shows more than one `series` refuses the delete
/// (`tasks.end_ambiguous`): which of them is this template is not read from the first.
fn dissolve_by_ends(host: &dyn Host, id: &str, out: &mut Dissolved) -> Result<(), String> {
    // an end the hook cannot read is passed over; `dissolve_by_blockers` looks at the rest
    let occurrences = all_ends(host, id, "occurrences").unwrap_or_default();
    let mut todo = vec![];
    for occ in occurrences {
        if out.unlinked.len() + out.left.len() + todo.len() >= UNLINK_MAX
            || host.elapsed_ms() >= UNLINK_UNTIL_MS
        {
            out.more += 1;
            continue;
        }
        // deleted in the same order, or not readable: nothing the deleter can do
        let Ok(view) = host.get(&occ) else {
            continue;
        };
        // the kernel ended the link with the template already
        if single_end(&view, &occ, "series")?.as_deref() != Some(id) {
            continue;
        }
        // a reference from a frozen object holds nothing back, and cannot be ended
        if is_frozen(&view) {
            out.left.push(occ);
            continue;
        }
        match host.may(&occ, &format!("write@{TASK}")) {
            Ok(true) => todo.push(occ),
            _ => out.left.push(occ),
        }
    }
    out.unlink(host, todo);
    Ok(())
}

/// The occurrences that still stand in the way of the delete, as the kernel's `blockers` names
/// them, for those the deleter cannot read: asked as the module's account, which
/// reads every occurrence, at most 100 per answer, again after each round of unlinking until no
/// occurrence is left that was not looked at. Only the references `series` of `tasks:Task` count;
/// those the deleter may write are unlinked in the deleter's identity, the others are left: they
/// keep standing in the way, and the kernel refuses the delete with `object.referenced`. An answer
/// the hook cannot read ends the search.
fn dissolve_by_blockers(host: &dyn Host, id: &str, out: &mut Dissolved) {
    let carrier = host.as_carrier("system").ok();
    let finder: &dyn Host = carrier.as_deref().unwrap_or(host);
    let ids = [id.to_string()];
    while !out.failed && !out.full(host) {
        let Ok(answer) = finder.blockers(&ids) else {
            return;
        };
        let fresh: Vec<String> = answer["blockers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == TASK && b["field"] == "series" && b["target"] == id)
            .filter_map(|b| b["object"].as_str())
            .filter(|o| !out.looked_at(o))
            .map(String::from)
            .collect();
        if fresh.is_empty() {
            return;
        }
        let left_before = out.left.len();
        let mut todo = vec![];
        let mut seen = 0;
        for occ in fresh {
            if out.unlinked.len() + out.left.len() + todo.len() >= UNLINK_MAX
                || host.elapsed_ms() >= UNLINK_UNTIL_MS
            {
                break;
            }
            seen += 1;
            match host.may(&occ, &format!("write@{TASK}")) {
                Ok(true) => todo.push(occ),
                _ => out.left.push(occ),
            }
        }
        let total = answer["total"].as_u64().unwrap_or(0) as usize;
        out.unlink(host, todo);
        if out.full(host) {
            // what the kernel counted beyond the occurrences left before and those looked at now
            out.more = total.saturating_sub(left_before + seen);
            return;
        }
    }
}

/// Object hook `onTaskDelete`, in the identity of the order. Phase `before`: guards deleting an
/// object that carries types of other modules (`check_delete_before`). Phase `after` (a task was
/// deleted): when the template of a series is deleted, the module unlinks `series` at its
/// occurrences where the deleter may write them, so that no occurrence holds the deleted template;
/// the occurrences stay as tasks of their own.
///
/// The hook finds the occurrences the deleter may read at the template's end `occurrences`, which
/// the kernel still lists in the deleting order (`dissolve_by_ends`), then the rest through the
/// kernel's `blockers` (`dissolve_by_blockers`; references protect their target, so the kernel
/// refuses the order at its end while a live reference points at it). An occurrence the deleter
/// may not write is not unlinked, not even by the module's account: it keeps standing in the way,
/// and the kernel refuses the delete (`object.referenced`) until someone who may write it unlinks
/// `series` there. A frozen occurrence keeps its reference, which holds nothing back.
///
/// The hook never stands in the way of the delete itself, except for an occurrence that shows more
/// than one `series` (`tasks.end_ambiguous`, see `single_end`): an end, an answer, an occurrence or a
/// right it cannot read is passed over, an occurrence frozen or one the deleter may not write is
/// left (named in `left`, as far as the deleter can read it), and at most `UNLINK_MAX` occurrences are looked at, none after
/// `UNLINK_UNTIL_MS` (the rest counted in `more`). It sends only unlinkings the kernel's own checks
/// clear (the link is there, the occurrence is not frozen, the deleter may write it); one refused
/// all the same (a lock of another account) fails the order, as any refused order of a hook does,
/// and nothing further is sent then. The template's generator goes with the template: it leaves
/// `@seriesRoot` (`onSeriesEnd`), and a run of `advance` that finds no template removes it as well.
/// Detaching `tasks:Task` (which runs the type's `delete` hooks too) changes nothing here. Answers
/// `{changed, unlinked, left, more?}`.
pub fn on_task_delete(host: &dyn Host, params: &Value) -> Result<Value, String> {
    if params["phase"] == "before" {
        check_delete_before(host, params)?;
        return Ok(json!({ "changed": false }));
    }
    let (Some(id), "delete") = (
        params["id"].as_str(),
        params["op"]["op"].as_str().unwrap_or(""),
    ) else {
        return Ok(json!({ "changed": false }));
    };
    let mut done = Dissolved::default();
    dissolve_by_ends(host, id, &mut done)?;
    if done.more == 0 {
        dissolve_by_blockers(host, id, &mut done);
    }
    // the module's account finds occurrences the deleter cannot read: they are not named to it
    let left: Vec<String> = done
        .left
        .into_iter()
        .filter(|o| host.get(o).is_ok())
        .collect();
    let mut out =
        json!({ "changed": !done.unlinked.is_empty(), "unlinked": done.unlinked, "left": left });
    if done.more > 0 {
        out["more"] = json!(done.more);
    }
    Ok(out)
}

/// The type parts of the next occurrence: `subject` and `description` (not the rule, which stays on
/// the template), status `open`, the new `due` (or `dueDate`, for a task due on a day), `plannedAt`, `deferredTo` and a deadline's
/// `reminderAt` shifted by the same distance (from noon UTC of `dueDate` for a task due on a day; dropped when the completed task had neither), and
/// the deadline facet if the completed task carried one.
pub fn next_occurrence(
    task: &Map<String, Value>,
    deadline: Option<&Map<String, Value>>,
    due: Option<DateTime<Utc>>,
    next_due: DateTime<Utc>,
) -> Value {
    let shift: Option<Duration> = due.map(|d| next_due - d);
    let mut t = Map::new();
    for k in ["subject", "description"] {
        if let Some(v) = task.get(k).filter(|v| !v.is_null()) {
            t.insert(k.into(), v.clone());
        }
    }
    t.insert("status".into(), json!("open"));
    // a task due on a day keeps being due on a day: the day (UTC) of the next date, without `due`
    if day(task.get("dueDate")).is_some() {
        t.insert("dueDate".into(), json!(next_due.date_naive().to_string()));
    } else {
        t.insert("due".into(), json!(stamp(next_due)));
    }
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

// ---------- migration and repair: trays for holders that have none ----------

/// Most tasks one section of the migration (and one run of `repairTrays`) reads.
pub const SCAN_CAP: usize = 300;
/// Most reads (`get`, `query`, `ends`, …) one section, run or guard makes; it ends after that.
pub const READ_BUDGET: usize = 5000;
/// The module's named filter for tasks that name a holder, addressed with the module's prefix.
pub const HELD_FILTER: &str = "@tasks:held";
/// The kernel's type of a person's account; every one gets its trays.
pub const ACCOUNT: &str = "base:PersonAccount";
/// The condition that lists every person account (`login` is required).
pub const ACCOUNTS_WHERE: &str = "login.exists()";
/// Most person accounts the daily `repairTrays` goes through for trays they lack.
pub const ACCOUNT_HITS_MAX: usize = 5_000;
/// Milliseconds into the call of `repairTrays` after which its pass over person accounts reads no
/// more (`accounts.truncated`): the tray writes, the clean-up and the expired absences follow.
pub const REPAIR_ACCOUNTS_UNTIL_MS: u64 = 4_500;
/// The first version that keeps trays: an upgrade from it on finds them set up.
pub const TRAYS_SINCE: &str = "0.9.0-alpha.1";
/// Errors with which a kernel refuses the named filter in a query; then the scan goes over all
/// tasks. The exact IDs are to be confirmed by the kernel.
pub const FILTER_REFUSALS: [&str; 3] = [
    "query.path_not_allowed",
    "query.filter_unknown",
    "filter.unknown",
];
/// Cost of deleting the two rooms of a holder that no longer exists.
pub const ROOM_PAIR_COST: usize = 10;
/// Most orphaned rooms one run of `repairTrays` deletes.
pub const ORPHAN_ROOMS_MAX: usize = 20;
/// Most objects an orphaned room may hold for `repairTrays` to delete them with it (only absences).
pub const ABSENCES_IN_ROOM: usize = 50;
/// Most rooms below `tasks-trays` one run of `repairTrays` looks at.
pub const ROOMS_CHECKED: usize = 100;
/// Day from which the start point of `repairTrays` moves on.
const REPAIR_EPOCH: (i32, u32, u32) = (2026, 1, 1);
/// Most query hits the task pass of `repairTrays` reads in one run (`repair_tasks`).
pub const REPAIR_SCAN_MAX: usize = 5_000;
/// Most tasks it reads one by one (`get`) in one run: those that need work.
pub const REPAIR_TASK_READS: usize = 200;
/// Most tasks it writes in one run, each in a transaction of its own.
pub const REPAIR_TASK_WRITES: usize = 20;
/// Milliseconds the pass may take from its own start; it runs first in `repairTrays`.
pub const REPAIR_TASKS_MS: u64 = 2_500;
/// Start points within a window: each time a window comes again its start moves on by one.
pub const REPAIR_STARTS: usize = 16;
/// Most windows the id space is cut into for the pass.
pub const REPAIR_WINDOWS_MAX: usize = 4_096;

/// `state.after` of a lifecycle hook continuing in sections.
fn state_after(params: &Value) -> Option<String> {
    params["state"]["after"].as_str().map(String::from)
}

/// The child rooms an answer of `room_children` names.
fn child_rooms(children: &Value) -> Vec<String> {
    children["rooms"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["id"].as_str().map(String::from))
        .collect()
}

/// A handle that counts the reads made through it.
struct Counted<'a> {
    inner: &'a dyn Host,
    reads: &'a std::cell::Cell<usize>,
}

impl Counted<'_> {
    fn read(&self) {
        self.reads.set(self.reads.get() + 1);
    }
}

impl Host for Counted<'_> {
    fn get(&self, id: &str) -> Result<Value, String> {
        self.read();
        self.inner.get(id)
    }
    fn query(&self, t: &str, filter: &Value) -> Result<Value, String> {
        self.read();
        self.inner.query(t, filter)
    }
    fn ends(&self, id: &str, end: &str, offset: u32, limit: u32) -> Result<Vec<String>, String> {
        self.read();
        self.inner.ends(id, end, offset, limit)
    }
    fn order(&self, ops: &Value) -> Result<Value, String> {
        self.inner.order(ops)
    }
    fn generator(&self, request: &Value) -> Result<Value, String> {
        self.inner.generator(request)
    }
    fn may(&self, id: &str, art: &str) -> Result<bool, String> {
        self.read();
        self.inner.may(id, art)
    }
    fn may_create(&self, target: &str, t: &str) -> bool {
        self.read();
        self.inner.may_create(target, t)
    }
    fn me(&self) -> String {
        self.inner.me()
    }
    fn now(&self) -> DateTime<Utc> {
        self.inner.now()
    }
    fn as_carrier(&self, name: &str) -> Result<Box<dyn Host + '_>, String> {
        self.inner.as_carrier(name)
    }
    fn module_rooms(&self) -> Result<Value, String> {
        self.inner.module_rooms()
    }
    fn room_children(&self, room: &str, limit: u32, cursor: &str) -> Result<Value, String> {
        self.read();
        self.inner.room_children(room, limit, cursor)
    }
    fn begin_transaction(&self, request: &Value) -> Result<Value, String> {
        self.inner.begin_transaction(request)
    }
    fn end_transaction(&self, id: &str, request: &Value) -> Result<Value, String> {
        self.inner.end_transaction(id, request)
    }
    fn rollback_transaction(&self, id: &str) -> Result<Value, String> {
        self.inner.rollback_transaction(id)
    }
    fn transactions(&self, request: &Value) -> Result<Value, String> {
        self.inner.transactions(request)
    }
    fn elapsed_ms(&self) -> u64 {
        self.inner.elapsed_ms()
    }
    fn blockers(&self, ids: &[String]) -> Result<Value, String> {
        self.read();
        self.inner.blockers(ids)
    }
    fn seat_holders(&self, room: &str, seat: &str) -> Result<Vec<String>, String> {
        self.read();
        self.inner.seat_holders(room, seat)
    }
    fn room_protection(&self, room: &str) -> Result<Value, String> {
        self.read();
        self.inner.room_protection(room)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stop {
    /// The filter has no more tasks.
    Exhausted,
    /// The next holder does not fit the budget (or one alone used it up).
    Budget,
    /// The limit of tasks read is reached.
    Cap,
    /// The limit of reads is reached.
    Reads,
}

/// One pass over the tasks of the filter `held`, planning trays for holders without one: holders
/// already seen are not read again, and the cost of each new tray is estimated before it is
/// planned (`TRAY_COST` plus its placements). Only reads. A holder that cannot be read is
/// collected in `failed`, one too big for one order in `oversized`, and the pass goes on.
struct Sweep<'a> {
    eligible: &'a dyn Fn(&Value) -> bool,
    cap: usize,
    budget: usize,
    all_tasks: bool,
    reads: std::cell::Cell<usize>,
    seen: Vec<String>,
    planned: Vec<(String, usize)>,
    oversized: Vec<(String, usize)>,
    failed: Vec<Value>,
    /// Holders left out because they are write-protected, as `{holder, room}`.
    protected: Capped,
    cost: usize,
    read: usize,
    /// The last task whose holders are all handled.
    done_after: Option<String>,
    stop: Stop,
}

impl<'a> Sweep<'a> {
    fn new(eligible: &'a dyn Fn(&Value) -> bool, cap: usize, budget: usize) -> Self {
        Sweep {
            eligible,
            cap,
            budget,
            all_tasks: false,
            reads: std::cell::Cell::new(0),
            seen: vec![],
            planned: vec![],
            oversized: vec![],
            failed: vec![],
            protected: Capped::default(),
            cost: 0,
            read: 0,
            done_after: None,
            stop: Stop::Exhausted,
        }
    }

    fn page(&mut self, host: &dyn Host, after: &Value, limit: usize) -> Result<Value, String> {
        let request = |all: bool| {
            let mut q = json!({ "after": after, "limit": limit, "references": true });
            if !all {
                q["where"] = json!(HELD_FILTER);
            }
            host.query(TASK, &q)
        };
        match request(self.all_tasks) {
            // a kernel that does not take the named filter in a query: go over all tasks
            Err(e)
                if !self.all_tasks
                    && FILTER_REFUSALS
                        .iter()
                        .any(|id| error_id(&e).as_deref() == Some(id)) =>
            {
                self.all_tasks = true;
                request(true)
            }
            other => other,
        }
    }

    /// Reads tasks after `after` (and, with `until`, only those before it) until the filter, a read
    /// limit or the budget ends the pass.
    fn run(
        &mut self,
        host: &dyn Host,
        after: Option<String>,
        until: Option<&str>,
    ) -> Result<(), String> {
        let reads = std::cell::Cell::new(self.reads.get());
        let counted = Counted {
            inner: host,
            reads: &reads,
        };
        let out = self.run_counted(&counted, after, until);
        self.reads.set(reads.get());
        out
    }

    fn run_counted(
        &mut self,
        host: &Counted,
        after: Option<String>,
        until: Option<&str>,
    ) -> Result<(), String> {
        let mut after = after.map(Value::String).unwrap_or(Value::Null);
        loop {
            if self.read >= self.cap {
                self.stop = Stop::Cap;
                return Ok(());
            }
            let page = self.page(host, &after, (self.cap - self.read).min(100))?;
            for item in page["items"].as_array().into_iter().flatten() {
                let Some(id) = item["id"].as_str() else {
                    continue;
                };
                if until.is_some_and(|u| id >= u) {
                    self.stop = Stop::Exhausted;
                    return Ok(());
                }
                // with the named filter every hit names a holder, so it must show its references; going
                // over all tasks, a hit without them is taken as a task without references (an
                // assumption for the server test)
                if !self.all_tasks
                    && item.get("references").is_none()
                    && item.get("referencesTruncated").is_none()
                {
                    return Err(internal("the query gave tasks without their references"));
                }
                if host.reads.get() >= READ_BUDGET {
                    self.stop = Stop::Reads;
                    return Ok(());
                }
                self.read += 1;
                if !self.task(host, item, id)? {
                    return Ok(());
                }
                self.done_after = Some(id.to_string());
                if self.read >= self.cap {
                    self.stop = Stop::Cap;
                    return Ok(());
                }
            }
            after = page["next"].clone();
            if after.is_null() {
                self.stop = Stop::Exhausted;
                return Ok(());
            }
        }
    }

    /// The holders of one task; `false` when the budget or the read limit ends the pass here.
    fn task(&mut self, host: &Counted, item: &Value, id: &str) -> Result<bool, String> {
        let mut holders = end_of(host, item, id, "assignees")?;
        holders.extend(end_of(host, item, id, "escalateTo")?);
        for holder in holders {
            if !self.holder(host, holder)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Plans the trays of one holder unless it has them or was seen; `false` when the budget or
    /// the read limit ends the pass here.
    fn holder(&mut self, host: &Counted, holder: String) -> Result<bool, String> {
        if self.seen.contains(&holder) {
            return Ok(true);
        }
        if host.reads.get() >= READ_BUDGET {
            self.stop = Stop::Reads;
            return Ok(false);
        }
        let view = match host.get(&holder) {
            Ok(v) => v,
            Err(e) => {
                self.failed
                    .push(json!({ "holder": holder, "error": error_id(&e) }));
                self.seen.push(holder);
                return Ok(true);
            }
        };
        if part(&view, TRAY).is_some() || !(self.eligible)(&view) {
            self.seen.push(holder);
            return Ok(true);
        }
        // a write-protected holder takes no attached type: its tray would fail the order
        if let Some(room) = protected_by(&view) {
            self.protected
                .push(json!({ "holder": holder, "room": room }));
            self.seen.push(holder);
            return Ok(true);
        }
        let first = self.planned.is_empty();
        let limit = if first {
            OVERSIZED
        } else {
            self.budget.saturating_sub(self.cost + TRAY_COST)
        };
        let placements =
            tray_placements(host, &holder, limit).map_err(|e| with_param(e, "holder", &holder))?;
        if first && TRAY_COST + placements > OVERSIZED {
            self.oversized.push((holder.clone(), placements));
            self.seen.push(holder);
            return Ok(true);
        }
        let cost = TRAY_COST + placements;
        if !first && self.cost + cost > self.budget {
            self.stop = Stop::Budget;
            return Ok(false);
        }
        self.planned.push((holder.clone(), placements));
        self.seen.push(holder);
        self.cost += cost;
        if cost > self.budget {
            // a holder that alone exceeds the budget is the only write
            self.stop = Stop::Budget;
            return Ok(false);
        }
        Ok(true)
    }

    /// Reads person accounts after `after` and plans their trays, until the accounts, a read limit
    /// or the budget end the pass.
    fn run_accounts(&mut self, host: &dyn Host, after: Option<String>) -> Result<(), String> {
        let reads = std::cell::Cell::new(self.reads.get());
        let counted = Counted {
            inner: host,
            reads: &reads,
        };
        let out = self.run_accounts_counted(&counted, after);
        self.reads.set(reads.get());
        out
    }

    /// Reads person accounts from `after` on (with `until`, only those before it) and plans trays
    /// for those that lack one: a hit that shows `tasks:Tray` costs no read and counts against
    /// `ACCOUNT_HITS_MAX` only, so the accounts that have their trays are gone through cheaply.
    /// Only reads; ends at the reads, the budget or the hits.
    fn run_missing_accounts(
        &mut self,
        host: &dyn Host,
        after: Option<String>,
        until: Option<&str>,
    ) -> Result<(), String> {
        let reads = std::cell::Cell::new(self.reads.get());
        let counted = Counted {
            inner: host,
            reads: &reads,
        };
        let out = self.missing_accounts_counted(&counted, after, until);
        self.reads.set(reads.get());
        out
    }

    fn missing_accounts_counted(
        &mut self,
        host: &Counted,
        after: Option<String>,
        until: Option<&str>,
    ) -> Result<(), String> {
        let mut after = after.map(Value::String).unwrap_or(Value::Null);
        let mut hits = 0;
        loop {
            // the tray writes, the clean-up and the expired absences still need the rest of the
            // call
            if host.elapsed_ms() >= REPAIR_ACCOUNTS_UNTIL_MS {
                self.stop = Stop::Cap;
                return Ok(());
            }
            let page = host.query(
                ACCOUNT,
                &json!({ "where": ACCOUNTS_WHERE, "after": after, "limit": 100 }),
            )?;
            for item in page["items"].as_array().into_iter().flatten() {
                let Some(id) = item["id"].as_str() else {
                    continue;
                };
                if until.is_some_and(|u| id >= u) {
                    self.stop = Stop::Exhausted;
                    return Ok(());
                }
                hits += 1;
                if hits > ACCOUNT_HITS_MAX || host.elapsed_ms() >= REPAIR_ACCOUNTS_UNTIL_MS {
                    self.stop = Stop::Cap;
                    return Ok(());
                }
                if part(item, TRAY).is_some() {
                    continue;
                }
                if host.reads.get() >= READ_BUDGET {
                    self.stop = Stop::Reads;
                    return Ok(());
                }
                if !self.holder(host, id.to_string())? {
                    return Ok(());
                }
            }
            after = page["next"].clone();
            if after.is_null() {
                self.stop = Stop::Exhausted;
                return Ok(());
            }
        }
    }

    fn run_accounts_counted(
        &mut self,
        host: &Counted,
        after: Option<String>,
    ) -> Result<(), String> {
        let mut after = after.map(Value::String).unwrap_or(Value::Null);
        loop {
            if self.read >= self.cap {
                self.stop = Stop::Cap;
                return Ok(());
            }
            let limit = (self.cap - self.read).min(100);
            let page = host.query(
                ACCOUNT,
                &json!({ "where": ACCOUNTS_WHERE, "after": after, "limit": limit }),
            )?;
            for item in page["items"].as_array().into_iter().flatten() {
                let Some(id) = item["id"].as_str() else {
                    continue;
                };
                if host.reads.get() >= READ_BUDGET {
                    self.stop = Stop::Reads;
                    return Ok(());
                }
                self.read += 1;
                if !self.holder(host, id.to_string())? {
                    return Ok(());
                }
                self.done_after = Some(id.to_string());
                if self.read >= self.cap {
                    self.stop = Stop::Cap;
                    return Ok(());
                }
            }
            after = page["next"].clone();
            if after.is_null() {
                self.stop = Stop::Exhausted;
                return Ok(());
            }
        }
    }

    /// Writes the planned trays, each in its own order; a tray attached meanwhile by another order
    /// ends the run with `tasks.tray_conflict`. A failure before writing is collected in
    /// `failed` (`refused` for an object that takes no tray) when `keep_going`; any other error, and
    /// every failed order (it aborts the whole open order anyway), ends with `params.holder`.
    fn write(&mut self, host: &dyn Host, keep_going: bool) -> Result<usize, String> {
        let mut created = 0;
        for (holder, _) in self.planned.clone() {
            match try_tray_seen(host, &holder) {
                Ok((TrayOutcome::Created, _)) => created += 1,
                // the failed order aborts the whole open order in the kernel: end the run now
                Ok((_, true)) => {
                    return Err(error_with(
                        "tasks.tray_conflict",
                        409,
                        "another order gave a holder its tray at the same time; this run ends",
                        "Nothing to do; the next run continues.",
                        json!({ "holder": holder }),
                    ));
                }
                Ok(_) => {}
                Err(TrayFailure::Before(e)) if keep_going => {
                    let id = error_id(&e);
                    let error = if id.as_deref() == Some("tasks.not_a_holder") {
                        json!("refused")
                    } else {
                        json!(id)
                    };
                    self.failed
                        .push(json!({ "holder": holder, "error": error }));
                }
                Err(f) => return Err(with_param(f.error(), "holder", &holder)),
            }
        }
        Ok(created)
    }
}

/// The `error_id` of a kernel or module error, whatever its layout.
fn error_id(e: &str) -> Option<String> {
    serde_json::from_str::<Value>(e).ok()?["error_id"]
        .as_str()
        .map(String::from)
}

/// Whether `from` is a readable version that already kept trays (`TRAYS_SINCE` or later).
fn keeps_trays(from: &Value) -> bool {
    match (
        from.as_str().and_then(version_key),
        version_key(TRAYS_SINCE),
    ) {
        (Some(f), Some(since)) => f >= since,
        _ => false,
    }
}

/// Hooks `activate` and `upgrade` (`setUpTrays`, as the carrier): every person account, and every
/// holder named by an open task (groups and agents included), gets its trays; the kernel then
/// places the tasks by its rules, in the background.
///
/// - An upgrade from a version that kept trays (`TRAYS_SINCE` or later) ends at once.
/// - Otherwise it works in sections, first over the person accounts, then over the open tasks of
///   the filter `held` and their holders: each section reads at most `SCAN_CAP` accounts and tasks
///   together (and `READ_BUDGET` reads) and writes trays up to `CHUNK_COST`, answering `{more: true,
///   state: {phase, after}}` until it answers `{trays, tasks}` (those two count only the last
///   section; `tasks` only the tasks read). A
///   holder whose tray alone exceeds the budget gets a section of its own; one above `OVERSIZED`
///   is left out and named in `oversized` (`[{holder, placements}]`), and one the carrier cannot
///   read in `failed` (`[{holder, error}]`), both only when not empty: a failed lifecycle hook
///   would lock the module in the tenant. Such a holder has no tray until its next assignment
///   (`ensureTray`) sets one up, which may fail for the same size; `repairTrays` names it daily.
/// - A write-protected holder (`protectedBy`) is left out and named in `protected`
///   (`[{holder, room}]`, only when not empty): attaching its tray would fail the section. The
///   daily `repairTrays` gives it its tray once the protection is lifted (while it holds open
///   tasks), or its next assignment does.
/// - While `tasks-trays` is protected it sets up nothing and ends at once, naming the room in
///   `protectedRooms` (`[{room, protectedBy}]`); `repairTrays` catches up once it is lifted.
/// - Its last answer carries `report`, the totals over all sections (carried in `state.report`):
///   `{trays, failed, oversized, protected: [{holder, room}], protectedCount?, protectedRooms?}`.
///
/// Writes no task. Kernel errors of the orders come back unchanged, with `params.holder`.
pub fn set_up_trays(host: &dyn Host, params: &Value) -> Result<Value, String> {
    match params["on"].as_str() {
        Some("upgrade") if keeps_trays(&params["from"]) => Ok(json!({ "skipped": "current" })),
        Some("upgrade" | "activate") => {
            let mut after = state_after(params);
            // a holder too big for one order, or one that cannot be read, is named and left out:
            // a failed lifecycle hook would lock the module in the tenant
            let mut sweep = Sweep::new(&eligible, SCAN_CAP, CHUNK_COST);
            let mut accounts = 0;
            let totals = |sweep: &Sweep, trays: usize| {
                hook_totals(
                    params,
                    &[
                        ("trays", trays),
                        ("failed", sweep.failed.len()),
                        ("oversized", sweep.oversized.len()),
                    ],
                    &sweep.protected,
                )
            };
            // no tray can be set up below a protected `tasks-trays`: the hook ends without
            // failing the upgrade, and the daily `repairTrays` sets them up once it is lifted
            if let Some((room, by)) = trays_protected(host) {
                let mut report = totals(&sweep, 0);
                report["protectedRooms"] = json!([protected_room(&room, &by)]);
                return Ok(json!({ "trays": 0, "tasks": 0,
                    "protectedRooms": [protected_room(&room, &by)], "report": report }));
            }
            if params["state"]["phase"] != json!("tasks") {
                sweep.run_accounts(host, after.clone())?;
                if sweep.stop != Stop::Exhausted {
                    let trays = sweep.write(host, false)?;
                    let after = sweep.done_after.clone().or(after);
                    let out = left_out(
                        json!({ "more": true, "state": { "phase": "accounts", "after": after } }),
                        &sweep,
                    );
                    return Ok(with_totals(out, totals(&sweep, trays)));
                }
                // every account is planned: the open tasks follow in the same section
                accounts = sweep.read;
                sweep.done_after = None;
                after = None;
            }
            sweep.run(host, after.clone(), None)?;
            let trays = sweep.write(host, false)?;
            if sweep.stop == Stop::Exhausted {
                let out = left_out(
                    json!({ "trays": trays, "tasks": sweep.read - accounts }),
                    &sweep,
                );
                return Ok(with_totals(out, totals(&sweep, trays)));
            }
            let after = sweep.done_after.clone().or(after);
            let out = left_out(
                json!({ "more": true, "state": { "phase": "tasks", "after": after } }),
                &sweep,
            );
            Ok(with_totals(out, totals(&sweep, trays)))
        }
        _ => Err(error(
            "tasks.bad_params",
            "setUpTrays runs as the hook upgrade or activate",
            "Let the kernel run it.",
            json!({ "on": params["on"] }),
        )),
    }
}

/// A section's answer with the holders it left out: `oversized` (`[{holder, placements}]`, too big
/// for one order), `failed` (`[{holder, error}]`, not readable) and `protected` (`[{holder,
/// room}]`, write-protected), each only when not empty.
fn left_out(mut answer: Value, sweep: &Sweep) -> Value {
    if !sweep.oversized.is_empty() {
        answer["oversized"] = sweep
            .oversized
            .iter()
            .map(|(h, p)| json!({ "holder": h, "placements": p }))
            .collect();
    }
    if !sweep.failed.is_empty() {
        answer["failed"] = json!(sweep.failed);
    }
    if !sweep.protected.is_empty() {
        sweep.protected.put(&mut answer, "protected");
    }
    answer
}

/// How `repairTrays` runs: which holders may keep or get a tray, and whether trays of holders no
/// longer eligible are taken down. While `eligible` admits everyone the teardown has nothing to
/// do and does not run.
pub struct Repair<'a> {
    pub eligible: &'a dyn Fn(&Value) -> bool,
    pub teardown: bool,
}

/// The first ID of the window `repairTrays` starts at on the handle's day: one of 256 points, two
/// hex digits from the days since a fixed date.
fn repair_start(now: DateTime<Utc>) -> String {
    format!(
        "{:02x}000000-0000-0000-0000-000000000000",
        repair_day(now) % 256
    )
}

/// Days since the fixed date `repairTrays` counts from.
fn repair_day(now: DateTime<Utc>) -> usize {
    let (y, m, d) = REPAIR_EPOCH;
    let epoch = chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap_or_default();
    (now.date_naive() - epoch).num_days().max(0) as usize
}

/// Schedule `repairTrays` (daily, as the carrier); see `repair_trays_with`.
pub fn repair_trays(host: &dyn Host) -> Result<Value, String> {
    repair_trays_with(
        host,
        &Repair {
            eligible: &eligible,
            teardown: false,
        },
    )
}

/// `repairTrays` with its policy: only as the module's account, the carrier the schedule runs as
/// (else `tasks.module_account_only`, as the other schedules).
///
/// - Gives trays to holders that miss one, reading at most `SCAN_CAP` tasks of the filter `held`
///   from a start point that moves with the day and wraps around, within `CHUNK_COST`. A holder
///   above `OVERSIZED` is named in `oversized`, not tried; a holder that cannot be read or takes
///   no tray is named in `failed` and the run goes on. A failed order ends the run: the kernel
///   aborts the whole open order anyway.
/// - When those are through, gives trays to person accounts that lack one also without open
///   tasks (`run_missing_accounts`, from the same start point, at most `ACCOUNT_HITS_MAX` hits and
///   none after `REPAIR_ACCOUNTS_UNTIL_MS` of the call, within what is left of the reads and the
///   budget): a tray `setUpTrays` could not give, for
///   example while `tasks-trays` was protected. `accounts: {truncated, queryFailed?}` only when
///   that pass did not get through.
/// - With `teardown`, a holder `eligible` refuses loses its tray (both ends unlinked, then detached,
///   in one order; the rules take its placements back; the three ops fit in `TRAY_COST`); its rooms, with the assignments that lie in them, go with the clean-up of a
///   later run. This path is tested only against the test kernel so far.
/// - Only a run that created and took down nothing cleans up: it looks at up to `ROOMS_CHECKED`
///   rooms below `tasks-trays`, a window that moves on by its own size each day, and deletes those no
///   tray names and that show nothing inside but absences (at most `ABSENCES_IN_ROOM`, deleted
///   with the room: the absences of a holder that no longer exists) and what the kernel ends with
///   the room (its seat groups, their memberships and assignments, `ends_with_room`), each room
///   with its absences in an order of its own after the kernel's trial delete (`blockers`) found
///   nothing in the way (at most `ORPHAN_ROOMS_MAX`, `ROOM_PAIR_COST` per pair); a room cannot be
///   deleted in an explicit transaction. A room shown with anything else, or whose trial delete
///   the kernel refuses (content the carrier cannot read, a group or assignment it may not end) or
///   finds blocked, is named in `notEmpty`. That `ends` shows the tray of a holder the carrier
///   cannot read is assumed; it is for the server test.
/// - Deletes the absences that ended more than 30 days ago (`delete_expired`), reconciling the
///   deputies of their tray first.
/// - First, with a budget of its own, does what the lifecycle hooks left out on tasks
///   (`repair_tasks`, answered as `tasks`): the marker `tasks:Open` on open tasks and tasks with a
///   role, no series links on tasks with a role. A write-protected task waits there until its
///   protection is lifted.
/// - A write-protected holder gets no tray and is named in `protected` (`[{holder, room}]`, only
///   when not empty). While `tasks-trays` is protected no tray is set up, taken down or cleaned
///   up; a protected room below it is not deleted. Both are named in `protectedRooms` (`[{room,
///   protectedBy}]`, only when not empty).
///
/// Answers `{created, removed, rooms, expired, expiredFailed, scanned, truncated, roomsMore,
/// oversized, notEmpty, failed, tasks, accounts?, protected?, protectedRooms?}`.
pub fn repair_trays_with(host: &dyn Host, policy: &Repair) -> Result<Value, String> {
    // `may(…, "create@base:Room")` is false for the carrier although it creates rooms there: the
    // identity decides, as for the other schedules
    let trays_room = host.module_rooms()?[TRAYS_ROOM].as_str().map(String::from);
    let Some(trays_room) = trays_room.filter(|_| is_module_account(host)) else {
        return Err(error_with(
            "tasks.module_account_only",
            422,
            "repairTrays runs only as the module's account",
            "It runs daily on its own; nothing to call.",
            json!({}),
        ));
    };
    // first, with a budget of its own: the tray work below neither starves nor fails it
    let tasks = repair_tasks(host);
    // below a protected `tasks-trays` no tray is set up, taken down or cleaned up
    let trays_locked = room_protected(host, &trays_room);
    let mut protected_rooms = Capped::default();
    if let Some(by) = &trays_locked {
        protected_rooms.push(protected_room(&trays_room, by));
    }
    let start = repair_start(host.now());
    let mut sweep = Sweep::new(policy.eligible, SCAN_CAP, CHUNK_COST);
    let mut created = 0;
    let mut truncated = false;
    let mut accounts = json!({ "truncated": false });
    if trays_locked.is_none() {
        sweep.run(host, Some(start.clone()), None)?;
        if sweep.stop == Stop::Exhausted {
            sweep.run(host, None, Some(&start))?;
        }
        truncated = sweep.stop != Stop::Exhausted;
        // then, with what is left of the budget, person accounts that hold no open task and lack
        // their trays (a tray `setUpTrays` could not give, a deleted one): only reads, so a
        // refusal there leaves the trays planned so far
        if !truncated {
            let mut pass = sweep.run_missing_accounts(host, Some(start.clone()), None);
            if pass.is_ok() && sweep.stop == Stop::Exhausted {
                pass = sweep.run_missing_accounts(host, None, Some(&start));
            }
            accounts["truncated"] = json!(sweep.stop != Stop::Exhausted);
            if let Err(e) = pass {
                accounts["truncated"] = json!(true);
                accounts["queryFailed"] = error_id_of(e);
            }
        }
        created = sweep.write(host, true)?;
    }
    let mut spent = sweep.cost;

    let mut removed = 0;
    let mut torn_oversized: Vec<String> = vec![];
    if policy.teardown && trays_locked.is_none() {
        let mut after = Value::Null;
        loop {
            // a query of the attached type lists the holders carrying it
            let page = host.query(TRAY, &json!({ "after": after, "limit": 100 }))?;
            for item in page["items"].as_array().into_iter().flatten() {
                let Some(holder) = item["id"].as_str() else {
                    continue;
                };
                if (policy.eligible)(item) {
                    continue;
                }
                let placements = tray_placements(host, holder, OVERSIZED)
                    .map_err(|e| with_param(e, "holder", holder))?;
                let cost = TRAY_COST + placements;
                if cost > OVERSIZED {
                    torn_oversized.push(holder.to_string());
                    continue;
                }
                if spent + cost > CHUNK_COST && spent > 0 {
                    truncated = true;
                    continue;
                }
                // the kernel refuses to detach a type whose ends are still linked at the end of
                // the order, so both ends are unlinked first; the rooms stay for the clean-up
                host.order(&json!([
                    { "op": "unlink", "id": holder, "end": "taskRoom" },
                    { "op": "unlink", "id": holder, "end": "watchRoom" },
                    { "op": "detach", "id": holder, "type": TRAY },
                ]))
                .map_err(|e| with_param(e, "holder", holder))?;
                removed += 1;
                spent += cost;
            }
            after = page["next"].clone();
            if after.is_null() {
                break;
            }
        }
    }

    let mut rooms = 0;
    let mut rooms_more = false;
    let mut not_empty: Vec<Value> = vec![];
    if created == 0 && removed == 0 && trays_locked.is_none() {
        let children = host.room_children(&trays_room, 1, "")?;
        rooms_more = children["roomsMore"] == json!(true);
        let mut all = child_rooms(&children);
        all.sort();
        // the window of rooms moves on by its own size each day over the rooms listed
        let from = if all.is_empty() {
            0
        } else {
            (repair_day(host.now()) * ROOMS_CHECKED) % all.len()
        };
        let window: Vec<String> = all
            .iter()
            .cycle()
            .skip(from)
            .take(all.len().min(ROOMS_CHECKED))
            .cloned()
            .collect();
        truncated |= all.len() > ROOMS_CHECKED;
        for r in &window {
            if rooms >= ORPHAN_ROOMS_MAX || spent + ROOM_PAIR_COST / 2 > CHUNK_COST {
                truncated = true;
                break;
            }
            let owned = !host.ends(r, END_TASK_ROOM_OF, 0, 1)?.is_empty()
                || !host.ends(r, END_WATCH_ROOM_OF, 0, 1)?.is_empty();
            if owned {
                continue;
            }
            // the absences of a holder that no longer exists go with its tray; the room's seat
            // groups, their memberships and assignments end with the room as the kernel's
            let inside = host.room_children(r, ABSENCES_IN_ROOM as u32, "")?;
            let objects: Vec<&Value> = inside["objects"].as_array().into_iter().flatten().collect();
            let absences: Vec<String> = objects
                .iter()
                .filter(|o| only_absence(o))
                .filter_map(|o| o["id"].as_str().map(String::from))
                .collect();
            let clean = child_rooms(&inside).is_empty()
                && inside["next"].is_null()
                && objects.iter().all(|o| only_absence(o) || ends_with_room(o));
            if !clean {
                not_empty.push(json!(r));
                continue;
            }
            // a protected room is not deleted; a refused delete would fail the whole run
            if let Some(by) = room_protected(host, r) {
                protected_rooms.push(protected_room(r, &by));
                continue;
            }
            // deleting a room ends assignments, which no explicit transaction can hold
            // (`tx.unsupported`), so the kernel's trial delete (`blockers`) asks first; a refusal
            // (content the carrier cannot read, a group or assignment it may not end) or anything
            // in the way leaves the room for later, and only then the open order deletes it
            let mut ids = absences.clone();
            ids.push(r.clone());
            let free = host.blockers(&ids).is_ok_and(|b| {
                b["blockers"].as_array().is_none_or(|a| a.is_empty())
                    && b["more_hidden"] != json!(true)
            });
            if !free {
                not_empty.push(json!(r));
                continue;
            }
            let ops: Vec<Value> = ids
                .iter()
                .map(|a| json!({ "op": "delete", "id": a }))
                .collect();
            host.order(&Value::Array(ops))?;
            rooms += 1;
            spent += ROOM_PAIR_COST / 2;
        }
    }
    let (expired, expired_failed) = delete_expired(host)?;
    let mut out = json!({
        "created": created, "removed": removed, "rooms": rooms, "expired": expired, "expiredFailed": expired_failed,
        "scanned": sweep.read, "truncated": truncated,
        "roomsMore": rooms_more, "oversized": sweep.oversized.iter().map(|(h, _)| h.clone()).chain(torn_oversized).collect::<Vec<_>>(),
        "notEmpty": not_empty, "failed": sweep.failed, "tasks": tasks,
    });
    if !sweep.protected.is_empty() {
        sweep.protected.put(&mut out, "protected");
    }
    // the pass over person accounts is named only when it did not get through
    if accounts != json!({ "truncated": false }) {
        out["accounts"] = accounts;
    }
    if !protected_rooms.is_empty() {
        protected_rooms.put(&mut out, "protectedRooms");
    }
    Ok(out)
}

/// The position of an id in the id space, from its first 32 bits (`0.0` to below `1.0`): the
/// kernel's ids are random UUIDs, spread evenly. `None` for an id that does not start with eight
/// hex digits.
fn id_fraction(id: &str) -> Option<f64> {
    let head = id.get(..8)?;
    if !head.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(head, 16)
        .ok()
        .map(|n| f64::from(n) / 4_294_967_296.0)
}

/// The first id of the position `f` of the id space.
fn id_at(f: f64) -> String {
    let n = (f.clamp(0.0, 1.0) * 4_294_967_295.0) as u32;
    format!("{n:08x}-0000-0000-0000-000000000000")
}

/// What one task needs that the lifecycle hooks `markOpenTasks` and `unlinkRoleSeries` give it,
/// as far as its query hit tells: the marker `tasks:Open` when it is open or has a role and does
/// not carry it, and whether it has a role and series links. Nothing for a frozen task.
fn task_repairs(host: &dyn Host, item: &Value, id: &str) -> Result<(bool, bool), String> {
    let Some(task) = part(item, TASK) else {
        return Ok((false, false));
    };
    if is_frozen(item) {
        return Ok((false, false));
    }
    let role = text(task, "role").is_some();
    let mark = (!is_closed(task) || role) && part(item, OPEN).is_none();
    let series = role && !series_ends(host, item, id)?.is_empty();
    Ok((mark, series))
}

/// The pass of `repairTrays` over the tasks, run first with a budget of its own, so that the tray
/// work cannot starve it and it cannot fail the run: it does what the lifecycle hooks left out (a
/// write-protected task, one they could not read or write), the marker `tasks:Open` on open tasks
/// and tasks with a role and no series links on tasks with a role.
///
/// The query hits (`MARK_FILTER` with references; all tasks on a kernel that refuses it) are
/// cheap; a run reads at most `REPAIR_SCAN_MAX` of them. The id space is cut into windows of about
/// `REPAIR_SCAN_MAX / 2` hits each, estimated from the first page (the ids are random), and each
/// day's run reads the next window, so a window normally comes every `⌈hits / (REPAIR_SCAN_MAX /
/// 2)⌉` days (the estimate may change from day to day). The costly steps are capped apart from
/// that: a task that needs work is read (`get`, at most `REPAIR_TASK_READS`) and written in a
/// transaction of its own (at most `REPAIR_TASK_WRITES`), and nothing begins after
/// `REPAIR_TASKS_MS` from the start of the pass. A window is read from a start that moves on by a
/// `REPAIR_STARTS`th of it each time it comes again, wrapping to its beginning: tasks that use up
/// a run's reads or writes without progress (protected ones, refused ones) hold back those behind
/// them for some visits at most, not for good.
///
/// A write-protected task, or a series link written at one (`series_unlink`), is left and named in
/// `protected`; one the kernel refuses in `failed` (`{id, error}`); both capped (`REPORT_MAX`, with
/// `protectedCount`, `failedCount`). A refused query ends the pass with `stopped: "query"` and
/// `queryFailed`; a transaction that does not open with its error id in `stopped`. Running it again
/// changes nothing. Answers `{scanned, marked, unlinked, window, windows, truncated, protected,
/// failed, stopped?, queryFailed?}`.
fn repair_tasks(host: &dyn Host) -> Value {
    let until = host.elapsed_ms() + REPAIR_TASKS_MS;
    let mut scanned = 0;
    let (mut marked, mut unlinked, mut reads, mut writes) = (0, 0, 0, 0);
    let mut protected = Capped::default();
    let mut failed = Capped::default();
    let mut truncated = false;
    let mut stopped: Option<String> = None;
    let mut query_failed = Value::Null;
    let mut filter = MARK_FILTER;
    let mut page_of = |after: &Value| -> Result<Value, String> {
        let request = |wh: &str| {
            host.query(
                TASK,
                &json!({ "where": wh, "after": after, "limit": 100, "references": true }),
            )
        };
        match request(filter) {
            Err(e) if !filter.is_empty() && is_filter_refusal(&e) => {
                filter = "";
                request(filter)
            }
            other => other,
        }
    };
    // the windows, from the first page: a first page that ends the hits is one window
    let (window, windows, cycle) = match page_of(&Value::Null) {
        Err(e) => {
            stopped = Some("query".into());
            query_failed = error_id_of(e);
            (0, 0, 0)
        }
        Ok(page) => {
            let items = page["items"].as_array().cloned().unwrap_or_default();
            let hundredth = items
                .last()
                .and_then(|i| i["id"].as_str())
                .and_then(id_fraction);
            let windows = match hundredth {
                Some(f) if !page["next"].is_null() && f > 0.0 => {
                    let hits = items.len() as f64 / f;
                    ((hits / (REPAIR_SCAN_MAX / 2) as f64).ceil() as usize)
                        .clamp(1, REPAIR_WINDOWS_MAX)
                }
                _ => 1,
            };
            let day = repair_day(host.now());
            let window = day % windows;
            (window, windows, day / windows)
        }
    };
    // the window [lo, hi) of the id space, read from a start that moves on by a
    // `REPAIR_STARTS`th of the window each time the window comes again, wrapping to its
    // beginning: tasks a run cannot get past (protected, refused) do not hold back those behind
    // them for good
    let (lo, hi) = (
        window as f64 / windows.max(1) as f64,
        (window + 1) as f64 / windows.max(1) as f64,
    );
    let sub = cycle % REPAIR_STARTS;
    let from = lo + (hi - lo) * sub as f64 / REPAIR_STARTS as f64;
    let bound = |f: f64| (f < 1.0).then(|| id_at(f));
    let after_of = |f: f64| {
        if f > 0.0 {
            Value::from(id_at(f))
        } else {
            Value::Null
        }
    };
    let mut ranges = vec![(after_of(from), bound(hi))];
    if sub > 0 {
        ranges.push((after_of(lo), bound(from)));
    }
    'scan: for (start, last) in ranges {
        let mut after = start;
        'range: while stopped.is_none() {
            let page = match page_of(&after) {
                Ok(p) => p,
                Err(e) => {
                    stopped = Some("query".into());
                    query_failed = error_id_of(e);
                    break 'scan;
                }
            };
            for item in page["items"].as_array().into_iter().flatten() {
                let Some(id) = item["id"].as_str() else {
                    continue;
                };
                if last
                    .as_deref()
                    .is_some_and(|l| id.to_ascii_lowercase().as_str() >= l)
                {
                    break 'range;
                }
                if scanned >= REPAIR_SCAN_MAX
                    || reads >= REPAIR_TASK_READS
                    || writes >= REPAIR_TASK_WRITES
                    || host.elapsed_ms() >= until
                {
                    truncated = true;
                    break 'scan;
                }
                scanned += 1;
                let (mut mark, series) = match task_repairs(host, item, id) {
                    Ok(x) => x,
                    Err(e) => {
                        failed.push(json!({ "id": id, "error": error_id_of(e) }));
                        continue;
                    }
                };
                if !mark && !series {
                    continue;
                }
                // a query names no protection: the task is read first
                reads += 1;
                let view = match host.get(id) {
                    Ok(v) => v,
                    Err(e) => {
                        failed.push(json!({ "id": id, "error": error_id_of(e) }));
                        continue;
                    }
                };
                let own = protected_by(&view);
                let plan = if series {
                    match series_unlink(host, &view, id) {
                        Ok(p) => p,
                        Err(e) => {
                            failed.push(json!({ "id": id, "error": error_id_of(e) }));
                            continue;
                        }
                    }
                } else {
                    SeriesUnlink::default()
                };
                // a protected task is named once: by the end it keeps, else for its marker
                if mark && let Some(room) = own {
                    mark = false;
                    if !plan
                        .protected
                        .iter()
                        .any(|p| p["id"] == json!(id) && p.get("task").is_none())
                    {
                        protected.push(json!({ "id": id, "room": room }));
                    }
                }
                for p in plan.protected {
                    protected.push(p);
                }
                for f in plan.frozen {
                    failed.push(merge(f, json!({ "error": "object.frozen" })));
                }
                let unlinks = !plan.ops.is_empty();
                let mut ops = plan.ops;
                if mark {
                    ops.push(json!({ "op": "attach", "id": id, "type": OPEN, "values": {} }));
                }
                if ops.is_empty() {
                    continue;
                }
                writes += 1;
                match write_alone(host, ops) {
                    Ok(()) => {
                        marked += usize::from(mark);
                        unlinked += usize::from(unlinks);
                    }
                    Err(TxFailure::Write(e)) => {
                        failed.push(json!({ "id": id, "error": error_id_of(e) }))
                    }
                    Err(TxFailure::Begin(e)) => {
                        stopped = Some(error_id(&e).unwrap_or(e));
                        break 'scan;
                    }
                }
            }
            after = page["next"].clone();
            if after.is_null() {
                break;
            }
        }
    }
    let mut out = json!({ "scanned": scanned, "marked": marked, "unlinked": unlinked,
        "window": window, "windows": windows, "truncated": truncated });
    protected.put(&mut out, "protected");
    failed.put(&mut out, "failed");
    if let Some(s) = stopped {
        out["stopped"] = json!(s);
    }
    if !query_failed.is_null() {
        out["queryFailed"] = query_failed;
    }
    out
}

// ---------- absences and deputies ----------

/// An absence of the holder of a tray.
pub const ABSENCE: &str = "tasks:Absence";
/// Absences that run today, in the tenant's time zone: `from` and `until` are whole days, both
/// included.
pub const RUNNING_WHERE: &str = "from <= today() and until >= today()";
/// Absences that have begun, ended ones included until they are deleted: their trays are
/// reconciled hourly, so that a missed run leaves no deputy seated.
pub const BEGUN_WHERE: &str = "from <= today()";
/// Absences that ended more than 30 days ago: the daily repair deletes them.
pub const EXPIRED_WHERE: &str = "until < today() - 30 days";
/// Most absences one run reads per query; the rest follows in the next run.
pub const ABSENCES_MAX: usize = 2000;
/// Most expired absences one run of `repairTrays` deletes.
pub const EXPIRED_MAX: usize = 50;
/// The kernel's types of accounts.
const ACCOUNT_TYPES: [&str; 4] = [
    "base:Account",
    "base:PersonAccount",
    "base:AgentAccount",
    "base:DroneAccount",
];
/// The account types a deputy may be: a person's account, or an agent's account that is neither a
/// drone's (`base:DroneAccount`, derived from `base:AgentAccount`) nor a host's controller account
/// (`purpose: "host"`), which the kernel refuses to seat (`grant.reserved`): such a seat would
/// abort every hourly run. Any other `purpose` is a free label and does not count.
const PERSON_ACCOUNT: &str = "base:PersonAccount";
const AGENT_ACCOUNT: &str = "base:AgentAccount";
const DRONE_ACCOUNT: &str = "base:DroneAccount";
/// The `purpose` of a host's controller account.
const HOST_PURPOSE: &str = "host";

/// Whether an account (its view) may stand in as a deputy by its kind; see the types above.
fn deputy_kind(view: &Value) -> bool {
    if part(view, PERSON_ACCOUNT).is_some() {
        return true;
    }
    part(view, AGENT_ACCOUNT)
        .is_some_and(|a| a.get("purpose").and_then(Value::as_str) != Some(HOST_PURPOSE))
        && part(view, DRONE_ACCOUNT).is_none()
}
/// The kernel's type of groups.
const GROUP_TYPE: &str = "base:Group";
/// The kernel's assignments and memberships: those of a seat group end with its room.
const ASSIGNMENT_TYPE: &str = "base:Assignment";
const MEMBERSHIP_TYPE: &str = "base:GroupMembership";
/// The supertype of groups, which `room_children` names with them.
const CARRIER_TYPE: &str = "base:Carrier";

/// The IDs of every object of type `t` matching `wh`, page by page, at most `max`.
fn query_ids(host: &dyn Host, t: &str, wh: &str, max: usize) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let mut after = Value::Null;
    while out.len() < max {
        let limit = (max - out.len()).min(100);
        let page = host.query(t, &json!({ "where": wh, "after": after, "limit": limit }))?;
        out.extend(
            page["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|i| i["id"].as_str().map(String::from)),
        );
        after = page["next"].clone();
        if after.is_null() {
            break;
        }
    }
    Ok(out)
}

/// The task tray an absence lies in, as `(room, holder)`: only for an object that carries nothing
/// but `tasks:Absence` and lies in exactly one room, the `taskRoom` of a holder's tray. An absence
/// attached to a task that lies in several trays (one assigned to two holders) would otherwise
/// seat its deputy in a tray its writer has no right in. A room the kernel shows as the `taskRoom`
/// of more than one holder is refused (`tasks.end_ambiguous`), never read as the first holder's.
fn tray_of(host: &dyn Host, view: &Value) -> Result<Option<(String, String)>, String> {
    let alone = view["parts"]
        .as_array()
        .is_some_and(|p| !p.is_empty() && p.iter().all(|x| x["type"] == ABSENCE));
    let rooms = absence_rooms(view);
    let [room] = rooms.as_slice() else {
        return Ok(None);
    };
    if !alone {
        return Ok(None);
    }
    Ok(single_end_of(host, room, END_TASK_ROOM_OF)?.map(|holder| (room.clone(), holder)))
}

/// The rooms an absence lies in, as its view names them.
fn absence_rooms(view: &Value) -> Vec<String> {
    let mut rooms = view_rooms(view).unwrap_or_default();
    if let Some(r) = view["room"].as_str()
        && !rooms.iter().any(|x| x == r)
    {
        rooms.push(r.to_string());
    }
    rooms
}

/// Why the account `deputy` cannot stand in for the holder of a tray, if it cannot: the holder
/// itself (`holder`), no account the module's account can read (`unknown`, also a deleted one), a
/// group (`group`), an object that is no person's or agent's account (`not_account`), an agent a
/// person invited (`delegated`), or a deactivated account (`deactivated`); the last three sit on no
/// seat.
fn deputy_fault(host: &dyn Host, deputy: &str, holder: &str) -> Option<&'static str> {
    if deputy == holder {
        return Some("holder");
    }
    let Ok(view) = host.get(deputy) else {
        return Some("unknown");
    };
    if part(&view, GROUP_TYPE).is_some() {
        return Some("group");
    }
    if !deputy_kind(&view) {
        return Some("not_account");
    }
    if is_delegated(&view) {
        return Some("delegated");
    }
    if is_deactivated(&view) {
        return Some("deactivated");
    }
    None
}

fn deputy_invalid(id: &str, deputy: &str, reason: &str) -> String {
    error_with(
        "tasks.deputy_invalid",
        422,
        "the deputy of an absence must be another person's or an agent's account, not a group, an invited agent or a deactivated account",
        "Name the account of someone else as the deputy.",
        json!({ "id": id, "deputy": deputy, "reason": reason }),
    )
}

fn deputy_by_agent(id: &str) -> String {
    error_with(
        "tasks.deputy_by_agent",
        422,
        "an agent invited by a person does not write or delete absences: they decide who stands in",
        "Let the person write or delete the absence.",
        json!({ "id": id }),
    )
}

fn absence_misplaced(id: &str) -> String {
    error_with(
        "tasks.absence_misplaced",
        422,
        "an absence lies in the task tray of a person's account",
        "Create the absence in the task tray of the person who is absent.",
        json!({ "id": id }),
    )
}

fn absence_dates(id: &str) -> String {
    error_with(
        "tasks.absence_dates",
        422,
        "an absence ends on or after the day it begins",
        "Set `until` to the day of `from` or later.",
        json!({ "id": id }),
    )
}

/// Whether the account `writer` may not decide seats through an absence, as `carrier` (the
/// module's account) reads it: a delegated account, and also one the carrier cannot read at all.
/// The kernel keeps an invited agent's account where the module's account does not read it, so
/// an unreadable writer counts as one; the carrier itself is never one.
fn writer_is_agent(carrier: &dyn Host, writer: &str) -> bool {
    writer != carrier.me() && carrier.get(writer).map_or(true, |v| is_delegated(&v))
}

/// Whether any of the accounts that wrote a change (`by` of a transaction entry: one or a list)
/// is an invited agent (`writer_is_agent`), as the module's account reads them.
fn written_by_agent(host: &dyn Host, by: &Value) -> bool {
    writer_ids(by)
        .into_iter()
        .any(|id| writer_is_agent(host, id))
}

/// The accounts that wrote a change, as `by` of a transaction entry names them (one or a list).
fn writer_ids(by: &Value) -> Vec<&str> {
    match by {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    }
}

/// Whether only the module's account (`me()` of a transaction hook) wrote a change.
fn written_by_module(host: &dyn Host, by: &Value) -> bool {
    let ids = writer_ids(by);
    !ids.is_empty() && ids.iter().all(|id| *id == host.me())
}

/// The data rules of an absence on the end state of an order (from `checkTasks`, as the module's
/// account): it lies in the task tray of a person's account (`tasks.absence_misplaced`), it ends
/// on or after it begins (`tasks.absence_dates`), its deputy may stand in (`deputy_fault`,
/// `tasks.deputy_invalid`), and no invited agent wrote it (`tasks.deputy_by_agent`): every
/// attribute of an absence is one that decides a seat.
fn check_absence(host: &dyn Host, entry: &Value, view: &Value, id: &str) -> Result<(), String> {
    let Some(absence) = part(view, ABSENCE) else {
        return Ok(());
    };
    let written = ["create", "update", "attach"]
        .iter()
        .any(|k| has_kind(entry, k));
    if !written {
        return Ok(());
    }
    if written_by_agent(host, &entry["by"]) {
        return Err(deputy_by_agent(id));
    }
    let Some((_, holder)) = tray_of(host, view)? else {
        return Err(absence_misplaced(id));
    };
    if !host.get(&holder).is_ok_and(|h| part(&h, ACCOUNT).is_some()) {
        return Err(absence_misplaced(id));
    }
    if let (Some(from), Some(until)) = (day(absence.get("from")), day(absence.get("until")))
        && until < from
    {
        return Err(absence_dates(id));
    }
    if let Some(deputy) = text(absence, "deputy")
        && let Some(reason) = deputy_fault(host, deputy, &holder)
    {
        // decided on what the module's account reads, which need not be what the writer reads:
        // the writer learns only that it named itself, or `unknown` (`onAbsence` has already
        // answered by the writer's own view; this check catches what changed since, such as a
        // deputy switched off inside an explicit transaction). Only the module's own writes are
        // told the reason, and an object that is no account is never told apart from nothing.
        let told = match reason {
            "holder" => "holder",
            "not_account" => "unknown",
            r if written_by_module(host, &entry["by"]) => r,
            _ => "unknown",
        };
        return Err(deputy_invalid(id, deputy, told));
    }
    Ok(())
}

/// A running absence that names a deputy and lies in a tray: `(tray room, deputy, absence)`.
type Running = (String, String, String);

/// The running absences that name a deputy and lie in a tray.
fn running_deputies(host: &dyn Host) -> Result<Vec<Running>, String> {
    let mut out = vec![];
    for id in query_ids(host, ABSENCE, RUNNING_WHERE, ABSENCES_MAX)? {
        let Ok(view) = host.get(&id) else {
            continue;
        };
        let Some(deputy) = part(&view, ABSENCE).and_then(|a| text(a, "deputy")) else {
            continue;
        };
        // a room shown as the task room of more than one holder is left out here (the hourly
        // run names it in `failed`), so that it holds back no other tray; any other error stops
        // the run, which the next one repeats, rather than unseat a deputy it could not read
        match tray_of(host, &view) {
            Ok(Some((room, _))) => out.push((room, deputy.to_string(), id.clone())),
            Ok(None) => {}
            Err(e) if error_id(&e).as_deref() == Some("tasks.end_ambiguous") => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// The seat and unseat operations that bring the seat `deputy` of the task tray `room` of
/// `holder` to exactly the deputies of its running absences (`running`) that may stand in (empty
/// when all holds), and the absences whose deputy may not (a deleted account, a group, …) and is
/// passed over, as `{room, absence, deputy, reason}` with the reason of `deputy_fault`.
fn deputy_ops(
    host: &dyn Host,
    room: &str,
    holder: &str,
    running: &[Running],
) -> Result<(Vec<Value>, Vec<Value>), String> {
    let mut wanted: Vec<String> = vec![];
    let mut passed = vec![];
    let mut faults: Vec<(String, Option<&'static str>)> = vec![];
    for (_, deputy, absence) in running.iter().filter(|(r, _, _)| r == room) {
        let fault = match faults.iter().find(|(d, _)| d == deputy) {
            Some((_, f)) => *f,
            None => {
                let f = deputy_fault(host, deputy, holder);
                faults.push((deputy.clone(), f));
                f
            }
        };
        match fault {
            Some(reason) => passed.push(
                json!({ "room": room, "absence": absence, "deputy": deputy, "reason": reason }),
            ),
            None if !wanted.contains(deputy) => wanted.push(deputy.clone()),
            None => {}
        }
    }
    wanted.sort();
    let seated = host.seat_holders(room, SEAT_DEPUTY)?;
    let mut ops = vec![];
    for d in seated.iter().filter(|d| !wanted.contains(d)) {
        ops.push(json!({ "op": "unseat", "room": room, "seat": SEAT_DEPUTY, "holder": d }));
    }
    for d in wanted.iter().filter(|d| !seated.contains(d)) {
        ops.push(json!({ "op": "seat", "room": room, "seat": SEAT_DEPUTY, "holder": d }));
    }
    Ok((ops, passed))
}

/// Hook `onAbsence` (after `create`, `update` and `delete` of `tasks:Absence`): reconciles the
/// seat `deputy` of the absence's tray with the running absences at once, in the open order, as
/// the module's account, so that an absence that begins today takes effect now and a shortened
/// one ends now. A failure refuses writing the absence. An invited agent's order is refused
/// before anything is seated or unseated (`tasks.deputy_by_agent`), a delete as well, and so is a deputy that may not stand in
/// (`tasks.deputy_invalid`; the module's account decides, the reason tells the writer only of what
/// it reads). The kernel lets the hook read an absence deleted in the order, so its deputy goes at
/// once; one that cannot be read or lies in no tray is left to the hourly run and to `checkTasks`. Answers `{seated, unseated}` or
/// `{skipped}`.
pub fn on_absence(host: &dyn Host, params: &Value) -> Result<Value, String> {
    let id = params["id"].as_str().ok_or_else(|| {
        error(
            "tasks.bad_params",
            "the hook got no absence",
            "onAbsence runs as a hook on writing an absence.",
            json!({}),
        )
    })?;
    let carrier = host.as_carrier("system")?;
    let deleting = params["on"] == "delete";
    // also a delete: the holder's profile gives an invited agent `delete` on absences, and ending a
    // running absence would unseat its deputy, which the kernel refuses to such an agent
    if writer_is_agent(&*carrier, &host.me()) {
        return Err(deputy_by_agent(id));
    }
    let Ok(view) = carrier.get(id) else {
        return Ok(json!({ "skipped": "gone" }));
    };
    let Some((room, holder)) = tray_of(&*carrier, &view)? else {
        return Ok(json!({ "skipped": "no_tray" }));
    };
    if !deleting && let Some(deputy) = part(&view, ABSENCE).and_then(|a| text(a, "deputy")) {
        // the module's account decides; the reason tells the writer only of what it reads
        // itself (a person need not read the deputy's account to name it)
        if let Some(reason) = deputy_fault(&*carrier, deputy, &holder) {
            let told =
                if reason == "not_account" || (reason != "holder" && host.get(deputy).is_err()) {
                    "unknown"
                } else {
                    reason
                };
            return Err(deputy_invalid(id, deputy, told));
        }
    }
    let running = running_deputies(&*carrier)?;
    let (ops, _) = deputy_ops(&*carrier, &room, &holder, &running)?;
    let count = |op: &str| ops.iter().filter(|o| o["op"] == op).count();
    let out = json!({ "seated": count("seat"), "unseated": count("unseat") });
    if !ops.is_empty() {
        // a deputy switched off between the check above and the seat is refused by the kernel in
        // the same order; in a hook the kernel answers with the error of that order
        // (`seat.holder_invalid`), not with the hook's own
        carrier.order(&Value::Array(ops))?;
    }
    Ok(out)
}

/// Schedule `syncDeputies` (hourly, as the module's account; any other identity gets
/// `tasks.module_account_only`): for every tray with an absence that has begun and is not deleted
/// yet, seats exactly the deputies of its running absences that may stand in and unseats the
/// rest, one order per tray in the open order: seats are memberships, which the kernel does not
/// let an explicit transaction write (`tx.unsupported`), so a refusal aborts the whole run and the
/// next run repeats it. It looks at the state, not at what happened since the last run. A tray
/// whose deputies cannot be read is named in `failed`. A running absence whose deputy may not
/// stand in (`deputy_fault`: the holder itself, an account that is gone or the module's account
/// cannot read, a group, no person's or agent's account, an invited agent, a deactivated account)
/// is passed over and named in `passedOver` as `{room, absence, deputy, reason}`, every hour while
/// it runs. A tray in a protected room (`room-protection`) whose seats would change is left as it
/// is and named in `protectedRooms` (`{room, protectedBy}`), so that it does not abort the run for
/// the tenant. Answers `{trays, seated, unseated, failed, passedOver, protectedRooms?}`;
/// `passedOverCount` when more than `REPORT_MAX` entries were left out.
pub fn sync_deputies(host: &dyn Host) -> Result<Value, String> {
    if !is_module_account(host) {
        return Err(error_with(
            "tasks.module_account_only",
            422,
            "syncDeputies runs only as the module's account",
            "It runs hourly on its own; nothing to call.",
            json!({}),
        ));
    }
    let mut trays: Vec<(String, String)> = vec![];
    let mut failed = vec![];
    for id in query_ids(host, ABSENCE, BEGUN_WHERE, ABSENCES_MAX)? {
        let Ok(view) = host.get(&id) else {
            continue;
        };
        // every tray the absence lies in, also when it lies in more than one room: an absence
        // placed into a second room afterwards no longer seats its deputy (`tray_of`), and the
        // deputy it seated goes here
        for room in absence_rooms(&view) {
            match single_end_of(host, &room, END_TASK_ROOM_OF) {
                Ok(Some(holder)) => {
                    let tray = (room, holder);
                    if !trays.contains(&tray) {
                        trays.push(tray);
                    }
                }
                Ok(None) => {}
                Err(e) => failed.push(json!({ "room": room, "error": error_id(&e) })),
            }
        }
    }
    let running = running_deputies(host)?;
    let (mut seated, mut unseated) = (0, 0);
    let mut passed_over = Capped::default();
    let mut protected_rooms = Capped::default();
    for (room, holder) in &trays {
        let ops = match deputy_ops(host, room, holder, &running) {
            Ok((ops, passed)) => {
                for p in passed {
                    passed_over.push(p);
                }
                ops
            }
            Err(e) => {
                failed.push(json!({ "room": room, "error": error_id(&e) }));
                continue;
            }
        };
        if ops.is_empty() {
            continue;
        }
        // a protected tray takes no seat change, and a refused one would abort the whole run
        if let Some(by) = room_protected(host, room) {
            protected_rooms.push(protected_room(room, &by));
            continue;
        }
        let (s, u) = (
            ops.iter().filter(|o| o["op"] == "seat").count(),
            ops.iter().filter(|o| o["op"] == "unseat").count(),
        );
        // seating and unseating write memberships, which no explicit transaction can hold
        // (`tx.unsupported`): the open order writes them; a refusal aborts the run, which the next
        // one repeats
        host.order(&Value::Array(ops))?;
        seated += s;
        unseated += u;
    }
    let mut out =
        json!({ "trays": trays.len(), "seated": seated, "unseated": unseated, "failed": failed });
    passed_over.put(&mut out, "passedOver");
    if !protected_rooms.is_empty() {
        protected_rooms.put(&mut out, "protectedRooms");
    }
    Ok(out)
}

/// The types of an object as `room_children` lists it.
fn listed_types(item: &Value) -> Vec<&str> {
    item["types"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_str().or_else(|| t["type"].as_str()))
        .collect()
}

/// Whether an object in a tray room ends with the room as the kernel's: what `room_children`
/// lists of it is a group (with its supertype `base:Carrier`), an assignment or a membership, the
/// kinds the kernel itself does not count when it asks whether a room is empty. Seat groups, their
/// assignments and memberships end with the room; any other group or assignment still needs its
/// own right, so the transaction that deletes the room fails on it and leaves the room.
fn ends_with_room(item: &Value) -> bool {
    let types = listed_types(item);
    types
        .iter()
        .any(|t| [GROUP_TYPE, ASSIGNMENT_TYPE, MEMBERSHIP_TYPE].contains(t))
        && types
            .iter()
            .all(|t| [GROUP_TYPE, CARRIER_TYPE, ASSIGNMENT_TYPE, MEMBERSHIP_TYPE].contains(t))
}

/// Whether an object as `room_children` lists it carries nothing but an absence.
fn only_absence(item: &Value) -> bool {
    listed_types(item) == [ABSENCE]
}

/// Deletes the absences that ended more than 30 days ago (at most `EXPIRED_MAX` per run), each
/// in a transaction of its own; only objects that carry nothing but the absence. It writes no seat:
/// a refused seat in the open order would abort the whole run. Answers `(deleted, failed)`.
fn delete_expired(host: &dyn Host) -> Result<(usize, Vec<Value>), String> {
    let mut deleted = 0;
    let mut failed = vec![];
    let ids = query_ids(host, ABSENCE, EXPIRED_WHERE, EXPIRED_MAX)?;
    if ids.is_empty() {
        return Ok((0, failed));
    }
    for id in ids {
        let Ok(view) = host.get(&id) else {
            continue;
        };
        let alone = view["parts"]
            .as_array()
            .is_some_and(|p| p.iter().all(|x| x["type"] == ABSENCE));
        if !alone {
            continue;
        }
        // its deputy was unseated by the hourly run when it ended; one still seated makes the
        // delete hook unseat inside the transaction, which the kernel refuses, so the absence is
        // named in `failed` and goes once the hourly run has caught up
        match write_alone(host, vec![json!({ "op": "delete", "id": id })]) {
            Ok(()) => deleted += 1,
            Err(TxFailure::Begin(e) | TxFailure::Write(e)) => {
                failed.push(json!({ "id": id, "error": error_id(&e) }));
            }
        }
    }
    Ok((deleted, failed))
}

#[cfg(test)]
mod tests;

/// The ends that tie a task into a series; a task with a role has none of them.
const SERIES_ENDS: [&str; 4] = ["series", "occurrences", "current", "currentOf"];

/// What unlinking the series links of a task with a role takes (`series_unlink`).
#[derive(Default)]
struct SeriesUnlink {
    /// The unlink operations, all on the task itself.
    ops: Vec<Value>,
    /// The ends of the task at least one link of which goes.
    ends: Vec<&'static str>,
    /// Links left because the object they are written at is write-protected, as `{id, end,
    /// task?, room}` (`task` the other task, when the link is written there).
    protected: Vec<Value>,
    /// Links left because the other task is frozen, as `{id, end, task}`.
    frozen: Vec<Value>,
}

/// How the series links of the task `id` (its view) are unlinked without a write the kernel would
/// refuse. A link is written at its datum end: `series` and `current` at the task itself, a link
/// at `occurrences` or `currentOf` at the other task (its `series`, the template's `current`); an
/// unlink needs write there and nothing at the lookup end. So the ends `series` and `current` of a
/// write-protected task stay, while its links at `occurrences` and `currentOf` go one by one
/// (`target`) wherever the other task is neither write-protected nor frozen.
fn series_unlink(host: &dyn Host, view: &Value, id: &str) -> Result<SeriesUnlink, String> {
    let own = protected_by(view);
    let mut out = SeriesUnlink::default();
    for end in SERIES_ENDS {
        let linked = end_of(host, view, id, end)?;
        if linked.is_empty() {
            continue;
        }
        let mut goes = false;
        if end == "series" || end == "current" {
            match &own {
                Some(room) => out
                    .protected
                    .push(json!({ "id": id, "end": end, "room": room })),
                None => {
                    out.ops
                        .push(json!({ "op": "unlink", "id": id, "end": end }));
                    goes = true;
                }
            }
        } else {
            for other in linked {
                // a task that cannot be read is left to the kernel's own answer
                let seen = host.get(&other).ok();
                if let Some(room) = seen.as_ref().and_then(protected_by) {
                    out.protected
                        .push(json!({ "id": id, "end": end, "task": other, "room": room }));
                } else if seen.as_ref().is_some_and(is_frozen) {
                    out.frozen
                        .push(json!({ "id": id, "end": end, "task": other }));
                } else {
                    out.ops
                        .push(json!({ "op": "unlink", "id": id, "end": end, "target": other }));
                    goes = true;
                }
            }
        }
        if goes {
            out.ends.push(end);
        }
    }
    Ok(out)
}

/// The series ends (`SERIES_ENDS`) a task's view shows filled.
fn series_ends(host: &dyn Host, view: &Value, id: &str) -> Result<Vec<&'static str>, String> {
    let mut ends = vec![];
    for end in SERIES_ENDS {
        if !end_of(host, view, id, end)?.is_empty() {
            ends.push(end);
        }
    }
    Ok(ends)
}
/// Pages of 100 tasks one section of `unlinkRoleSeries` reads at most.
const ROLE_SERIES_PAGES: usize = 5;
/// Tasks with a role one section reads one by one, and orders it writes, at most: a section must
/// end well within the kernel's time limit (a small order takes up to about 0.7 s).
const ROLE_SERIES_READS: usize = 200;
const ROLE_SERIES_ORDERS: usize = 10;

/// `M.m.p` with an optional `-alpha.N`, ordered so that a release follows its pre-releases.
fn version_key(text: &str) -> Option<(u64, u64, u64, u64)> {
    let (core, pre) = match text.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (text, None),
    };
    let n: Vec<u64> = core
        .split('.')
        .map(|p| p.parse::<u64>())
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if n.len() != 3 {
        return None;
    }
    let pre = match pre {
        None => u64::MAX,
        Some(p) => p.strip_prefix("alpha.")?.parse::<u64>().ok()?,
    };
    Some((n[0], n[1], n[2], pre))
}

/// Lifecycle hooks `activate` and `upgrade` (`unlinkRoleSeries`, as the carrier): removes the
/// series links (`SERIES_ENDS`) of tasks with a role, which versions before 0.7.0-alpha.10 let
/// someone write by hand and which later versions refuse on every change of such a task.
///
/// - `upgrade` from a readable version of 0.7.0-alpha.11 or later ends at once: the hook ran then
///   already, and such links cannot have come up since (0.7.0-alpha.10 refuses them but declared no
///   hook, so a tenant on it still needs the scan).
/// - Otherwise it reads the tasks in sections, answering `{more: true, state: {after}}` until the
///   last one. A section ends after `ROLE_SERIES_PAGES` pages, `ROLE_SERIES_READS` tasks with a
///   role or `ROLE_SERIES_ORDERS` orders, whichever comes first, with `after` the last task it
///   finished; a section run twice finds nothing left to do.
/// - Each task is unlinked in a transaction of its own (`write_alone`), so a task the kernel
///   refuses (such as `lock.held`) is named in `failed` and holds back neither the others nor the
///   upgrade. A frozen task is left out and counted in `frozen`: it cannot change any more.
/// - A kernel that refuses the module's transactions in a lifecycle hook (`LIFECYCLE_REFUSALS`),
///   or on which no transaction opens, gets the unlinking in the open order of the section
///   instead, for this task and the rest of the run (`state.direct`, answered as `mode: "order"`).
///   There an unlinking the kernel refuses fails the whole section even though the hook catches
///   it: the kernel fails the outer order with any refused inner one. The sync then stays undone
///   until the cause is gone and starts again at that task. A task the open order already wrote
///   (`tx.written_in_order`) is unlinked in the open order as well.
/// - A task the hook cannot read is named in `failed` (with the error) and left as it is. Links to
///   a task the carrier cannot see are not found and stay; `checkTasks` does not see them either.
/// - A write-protected task (`protectedBy`) is left out and named in `protected` (`{id, room}`), so
///   that a protection never holds the upgrade back; the daily `repairTrays` unlinks it once the
///   protection is lifted.
///
/// Answers `{unlinked: [{id, ends}], failed: [{id, error}], frozen, protected?, mode}` for the
/// section, with `more` and `state` while tasks are left. Its last answer carries `report`, the
/// totals over all sections: `{unlinked, failed, frozen, protected: [{id, room}],
/// protectedCount?}`.
pub fn unlink_role_series(host: &dyn Host, params: &Value) -> Result<Value, String> {
    if params["on"] == "upgrade"
        && params["from"]
            .as_str()
            .and_then(version_key)
            .is_some_and(|v| v >= (0, 7, 0, 11))
    {
        return Ok(json!({ "skipped": "current" }));
    }
    let mut after = state_after(params).map(Value::from).unwrap_or(Value::Null);
    let mut direct = params["state"]["direct"] == json!(true);
    let mut unlinked = vec![];
    let mut failed = vec![];
    let mut frozen = 0;
    let mut protected = Capped::default();
    let (mut reads, mut orders) = (0, 0);
    let answer = |more: bool,
                  after: &Value,
                  direct: bool,
                  unlinked: Vec<Value>,
                  failed: Vec<Value>,
                  frozen: usize,
                  protected: &Capped| {
        let mode = if direct { "order" } else { "transaction" };
        let totals = hook_totals(
            params,
            &[
                ("unlinked", unlinked.len()),
                ("failed", failed.len()),
                ("frozen", frozen),
            ],
            protected,
        );
        let mut out = json!({ "unlinked": unlinked, "failed": failed, "frozen": frozen,
            "mode": mode });
        if !protected.is_empty() {
            protected.put(&mut out, "protected");
        }
        if more {
            out["more"] = json!(true);
            out["state"] = json!({ "after": after });
            if direct {
                out["state"]["direct"] = json!(true);
            }
        }
        with_totals(out, totals)
    };
    for _ in 0..ROLE_SERIES_PAGES {
        let page = host.query(TASK, &json!({ "where": "", "after": after, "limit": 100 }))?;
        for item in page["items"].as_array().into_iter().flatten() {
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            if part(item, TASK).and_then(|t| text(t, "role")).is_none() {
                after = json!(id);
                continue;
            }
            if reads >= ROLE_SERIES_READS || orders >= ROLE_SERIES_ORDERS {
                return Ok(answer(
                    true, &after, direct, unlinked, failed, frozen, &protected,
                ));
            }
            reads += 1;
            // an unlinking refused in the open order would fail the whole section: links written
            // at a write-protected or frozen task are left out before anything is written
            let found = host.get(id).and_then(|view| {
                if series_ends(host, &view, id)?.is_empty() {
                    return Ok(None);
                }
                if is_frozen(&view) {
                    return Ok(Some((SeriesUnlink::default(), true)));
                }
                Ok(Some((series_unlink(host, &view, id)?, false)))
            });
            let plan = match found {
                Ok(None) => {
                    after = json!(id);
                    continue;
                }
                Ok(Some((_, true))) => {
                    frozen += 1;
                    after = json!(id);
                    continue;
                }
                Ok(Some((plan, false))) => plan,
                Err(e) => {
                    failed.push(json!({ "id": id, "error": error_id_of(e) }));
                    after = json!(id);
                    continue;
                }
            };
            for p in plan.protected {
                protected.push(p);
            }
            for f in plan.frozen {
                failed.push(merge(f, json!({ "error": "object.frozen" })));
            }
            let ends = plan.ends;
            if plan.ops.is_empty() {
                after = json!(id);
                continue;
            }
            orders += 1;
            let ops = plan.ops;
            let mut in_order = direct;
            if !direct {
                match write_alone(host, ops.clone()) {
                    Ok(()) => unlinked.push(json!({ "id": id, "ends": ends })),
                    Err(TxFailure::Begin(_)) => {
                        direct = true;
                        in_order = true;
                    }
                    Err(TxFailure::Write(e)) if is_refused_here(&e) => {
                        direct = true;
                        in_order = true;
                    }
                    Err(TxFailure::Write(e))
                        if error_id(&e).as_deref() == Some("tx.written_in_order") =>
                    {
                        in_order = true;
                    }
                    Err(TxFailure::Write(e)) => {
                        failed.push(json!({ "id": id, "error": error_id_of(e) }))
                    }
                }
            }
            if in_order {
                match host.order(&Value::Array(ops)) {
                    Ok(_) => unlinked.push(json!({ "id": id, "ends": ends })),
                    Err(e) => failed.push(json!({ "id": id, "error": error_id_of(e) })),
                }
            }
            after = json!(id);
        }
        if page["next"].is_null() {
            return Ok(answer(
                false, &after, direct, unlinked, failed, frozen, &protected,
            ));
        }
        after = page["next"].clone();
    }
    Ok(answer(
        true, &after, direct, unlinked, failed, frozen, &protected,
    ))
}

/// Pages of 100 tasks one section of `markOpenTasks` reads at most, and orders it writes at most.
/// A section must end well within the kernel's time limit for one order (10 s): each marker is an
/// order of its own, runs `onTaskStep` (which reads the task again) and adds the task to the
/// check of `checkTasks` at the end, so a section writes no more than `unlinkRoleSeries` does. A
/// section that runs too long would fail on every retry and hold the module's upgrade back.
const MARK_PAGES: usize = 5;
const MARK_ORDERS: usize = 10;
/// Tasks without the marker one section reads one by one (for `protectedBy`), at most.
const MARK_READS: usize = 200;
/// The tasks `markOpenTasks` looks at: open ones and those with a role. A kernel that refuses the
/// filter gets the query over all tasks instead; the cursor is the task's id either way.
pub const MARK_FILTER: &str = "(status != 'done' and status != 'cancelled') or role.exists()";

/// Lifecycle hooks `activate` and `upgrade` (`markOpenTasks`, as the carrier): attaches the marker
/// `tasks:Open` to every task that is open or has a role and does not carry it yet, the tasks of
/// versions before 0.8.0-alpha.1. Until the hooks ran for this version the kernel runs no order of
/// others on tasks (`module.upgrade_pending`), so no open task is left without the marker after it.
///
/// - `upgrade` from a readable version of 0.8.0-alpha.1 or later ends at once.
/// - Otherwise it reads the tasks in sections, answering `{more: true, state: {after}}` until the
///   last one; a section ends after `MARK_PAGES` pages or `MARK_ORDERS` orders, with `after` the
///   last task it finished, and a section run twice finds nothing left to do.
/// - A frozen task is left out (it cannot change, and the kernel would leave the write out as
///   well) and counted in `frozen`. A task whose marker the kernel refuses is named in `failed`.
/// - Each task without the marker is read first (at most `MARK_READS` per section): a
///   write-protected one (`protectedBy`) is left out and named in `protected` (`{id, room}`), one
///   that cannot be read is named in `failed`. An attach refused in the open order would fail the
///   section and hold the upgrade back. The daily `repairTrays` marks such a task once the
///   protection is lifted.
///
/// Answers `{marked: [ids], frozen, failed: [{id, error}], protected?}` for the section, with
/// `more` and `state` while tasks are left. Its last answer carries `report`, the totals over all
/// sections: `{marked, failed, frozen, protected: [{id, room}], protectedCount?}`.
pub fn mark_open_tasks(host: &dyn Host, params: &Value) -> Result<Value, String> {
    if params["on"] == "upgrade"
        && params["from"]
            .as_str()
            .and_then(version_key)
            .is_some_and(|v| v >= (0, 8, 0, 1))
    {
        return Ok(json!({ "skipped": "current" }));
    }
    let mut after = state_after(params).map(Value::from).unwrap_or(Value::Null);
    let mut marked = vec![];
    let mut failed = vec![];
    let mut frozen = 0;
    let mut protected = Capped::default();
    let (mut orders, mut reads) = (0, 0);
    let mut filter = MARK_FILTER;
    let answer = |more: bool,
                  after: &Value,
                  marked: Vec<Value>,
                  failed: Vec<Value>,
                  frozen: usize,
                  protected: &Capped| {
        let totals = hook_totals(
            params,
            &[
                ("marked", marked.len()),
                ("failed", failed.len()),
                ("frozen", frozen),
            ],
            protected,
        );
        let mut out = json!({ "marked": marked, "frozen": frozen, "failed": failed });
        if !protected.is_empty() {
            protected.put(&mut out, "protected");
        }
        if more {
            out["more"] = json!(true);
            out["state"] = json!({ "after": after });
        }
        with_totals(out, totals)
    };
    for _ in 0..MARK_PAGES {
        let page = match host.query(
            TASK,
            &json!({ "where": filter, "after": after, "limit": 100 }),
        ) {
            Ok(p) => p,
            Err(e) if !filter.is_empty() && is_filter_refusal(&e) => {
                filter = "";
                host.query(TASK, &json!({ "where": "", "after": after, "limit": 100 }))?
            }
            Err(e) => return Err(e),
        };
        for item in page["items"].as_array().into_iter().flatten() {
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            let Some(task) = part(item, TASK) else {
                after = json!(id);
                continue;
            };
            let wanted = !is_closed(task) || text(task, "role").is_some();
            if !wanted || part(item, OPEN).is_some() {
                after = json!(id);
                continue;
            }
            if is_frozen(item) {
                frozen += 1;
                after = json!(id);
                continue;
            }
            if orders >= MARK_ORDERS || reads >= MARK_READS {
                return Ok(answer(true, &after, marked, failed, frozen, &protected));
            }
            // a query names no protection, and an attach refused in the open order would fail
            // the whole section: the task is read first, and a protected one left out
            reads += 1;
            match host.get(id) {
                Ok(view) => {
                    if let Some(room) = protected_by(&view) {
                        protected.push(json!({ "id": id, "room": room }));
                        after = json!(id);
                        continue;
                    }
                }
                Err(e) => {
                    failed.push(json!({ "id": id, "error": error_id_of(e) }));
                    after = json!(id);
                    continue;
                }
            }
            orders += 1;
            match host.order(&json!([{ "op": "attach", "id": id, "type": OPEN, "values": {} }])) {
                Ok(_) => marked.push(json!(id)),
                Err(e) => failed.push(json!({ "id": id, "error": error_id_of(e) })),
            }
            after = json!(id);
        }
        if page["next"].is_null() {
            return Ok(answer(false, &after, marked, failed, frozen, &protected));
        }
        after = page["next"].clone();
    }
    Ok(answer(true, &after, marked, failed, frozen, &protected))
}

/// Whether the kernel refused a query for its filter (a syntax or a path it does not take).
fn is_filter_refusal(e: &str) -> bool {
    error_id(e).is_some_and(|id| {
        id.starts_with("query.") || id == "path.bad_filter" || id == "filter.invalid"
    })
}

/// The `error_id` of a kernel error, or its text when it is none.
fn error_id_of(e: String) -> Value {
    serde_json::from_str::<Value>(&e)
        .ok()
        .and_then(|v| v.get("error_id").cloned())
        .unwrap_or(Value::String(e))
}
