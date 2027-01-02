//! Tests against a small in-memory kernel: objects with parts, references and versions, orders
//! applied to them, generators, and a log of who wrote what.
//!
//! By default the kernel knows no rooms: a few sets decide what an identity may read, write and
//! create. `world()` builds one with rooms instead: rooms as objects with a parent room, several
//! placements per object with their origin, profiles assigned to holders (accounts and groups) at
//! rooms and valid below them, parts that lie (origin `whole`) in the rooms of their wholes up to
//! four levels and so get their rights, trays attached to holders (also by an `attach` order), the
//! module's two placement rules evaluated once at the end of each order with the fallback room,
//! `place` only with read, frozen objects and locks, assignments created as `base:Assignment` in an
//! order, and (when switched on) the module's link hooks run after each link. Queries know the
//! module's named filter `held` and refuse filters that follow a reference; `room-children`,
//! `detach` and `delete` work as the module uses them. Views list in
//! `rooms` only the rooms the identity may read as rooms and name the first of them as `room`;
//! `may` with `create@…` at a room it may not read says no. Operations run as declared in the
//! module: only those that name the carrier may impersonate it, and a hook-only operation runs
//! only as a hook.
//!
//! Explicit transactions of module code are modelled as the kernel documents them: an order
//! naming a transaction runs on the state the transaction sees (the valid state at its begin with
//! its own writes), with the hooks it sets off, beside the open order, which it never fails;
//! nobody else sees what it wrote, and every other writer of such an object gets `lock.held`
//! until it ends. Its end runs `checkTasks` on its end state and makes what it wrote valid at once;
//! a refused order (other than a temporary conflict), a refused end or a rollback throws all of it
//! away. Ended transactions stay valid when the order that ended them fails. Limits: objects per
//! transaction, open transactions per account; the time of a call is a clock that orders and ends
//! of transactions advance.

use super::*;
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const ROOT: &str = "root";
const ROOM_TASKS: &str = "room-tasks";
const ROOM_TRAYS: &str = "room-trays";
const SYSTEM: &str = "tasks:system";
const HOLDER: &str = "base:Carrier";
/// The ends of `tasks:Task` marked `@weak`: they protect no target, a delete ends their links.
const WEAK_ENDS: [&str; 4] = ["assignees", "escalateTo", "concerns", "editor"];
const GROUP: &str = "base:Group";
const ASSIGNMENT: &str = "base:Assignment";
/// The kernel's type of a membership in a group; a seat is one (granted with `grant` on it).
const MEMBERSHIP: &str = "base:GroupMembership";
const PROFILE: &str = "base:Profile";
/// Levels of wholes whose rights and rooms a part gets.
const INHERIT_DEPTH: usize = 4;
/// Holder every identity belongs to; it only reads accounts and groups.
const EVERYONE: &str = "everyone";

/// How an operation is declared in the module.
#[derive(Clone, Copy, Default, Debug)]
struct Ctx {
    op: &'static str,
    hook_only: bool,
    impersonates: bool,
    /// A transaction hook: every write is a defect of the module and fails the test.
    read_only: bool,
}

const OPS: [Ctx; 19] = [
    Ctx {
        op: "trayForAccount",
        hook_only: true,
        impersonates: true,
        read_only: false,
    },
    Ctx {
        op: "onAbsence",
        hook_only: true,
        impersonates: true,
        read_only: false,
    },
    Ctx {
        op: "syncDeputies",
        hook_only: false,
        impersonates: true,
        read_only: false,
    },
    Ctx {
        op: "migrateEscalations",
        hook_only: true,
        impersonates: false,
        read_only: false,
    },
    Ctx {
        op: "freezeClosed",
        hook_only: false,
        impersonates: true,
        read_only: false,
    },
    Ctx {
        op: "onTaskDelete",
        hook_only: true,
        impersonates: true,
        read_only: false,
    },
    Ctx {
        op: "unlinkRoleSeries",
        hook_only: true,
        impersonates: false,
        read_only: false,
    },
    Ctx {
        op: "complete",
        hook_only: false,
        impersonates: false,
        read_only: false,
    },
    Ctx {
        op: "advance",
        hook_only: false,
        impersonates: false,
        read_only: false,
    },
    Ctx {
        op: "adoptSeries",
        hook_only: false,
        impersonates: false,
        read_only: false,
    },
    Ctx {
        op: "onTaskStep",
        hook_only: true,
        impersonates: true,
        read_only: false,
    },
    Ctx {
        op: "onSeriesStart",
        hook_only: true,
        impersonates: false,
        read_only: false,
    },
    Ctx {
        op: "onSeriesEnd",
        hook_only: true,
        impersonates: false,
        read_only: false,
    },
    Ctx {
        op: "markOpenTasks",
        hook_only: true,
        impersonates: false,
        read_only: false,
    },
    Ctx {
        op: "checkTasks",
        hook_only: true,
        impersonates: false,
        read_only: true,
    },
    Ctx {
        op: "escalate",
        hook_only: false,
        impersonates: true,
        read_only: false,
    },
    Ctx {
        op: "ensureTray",
        hook_only: true,
        impersonates: true,
        read_only: false,
    },
    Ctx {
        op: "setUpTrays",
        hook_only: true,
        impersonates: false,
        read_only: false,
    },
    Ctx {
        op: "repairTrays",
        hook_only: false,
        impersonates: true,
        read_only: false,
    },
];

fn declared(op: &str) -> Ctx {
    *OPS.iter()
        .find(|c| c.op == op)
        .unwrap_or_else(|| panic!("operation {op} is not declared"))
}

/// What a transaction hook learns of one object an order changed: the kinds of change, the types
/// attached and detached, the accounts that wrote it, and whether it was deleted.
#[derive(Default, Clone)]
struct Changed {
    kinds: Vec<&'static str>,
    attached: Vec<String>,
    detached: Vec<String>,
    by: Vec<&'static str>,
    deleted: bool,
}

impl Changed {
    fn add(&mut self, kind: &'static str, by: &'static str) {
        if !self.kinds.contains(&kind) {
            self.kinds.push(kind);
        }
        if !self.by.contains(&by) {
            self.by.push(by);
        }
    }
}

/// What an ended transaction made valid for an object: its new value (none when it was deleted)
/// and its placements.
type Committed = (String, Option<Value>, Option<Vec<(String, String)>>);

/// Attributes and reference ends of the module's types, as `i3cm/types/tasks.ts` declares them.
const TASK_NAMES: [&str; 25] = [
    "subject",
    "description",
    "status",
    "due",
    "dueDate",
    "deferredTo",
    "followUpAt",
    "plannedAt",
    "doneAt",
    "waitingFor",
    "origin",
    "role",
    "recurrence",
    "assignees",
    "editor",
    "parent",
    "subtasks",
    "series",
    "occurrences",
    "current",
    "currentOf",
    "advancedAt",
    "concerns",
    "escalatedAt",
    "escalateTo",
];
const DEADLINE_NAMES: [&str; 4] = ["direction", "reminderAt", "effect", "basis"];
const ESCALATION_NAMES: [&str; 3] = ["escalationAt", "escalationTargets", "escalationReason"];

/// Reference ends of the types the module queries, as `i3cm/types/tasks.ts` declares them, and
/// the ends other types hold towards them.
const REFERENCE_ENDS: [&str; 18] = [
    "assignees",
    "editor",
    "parent",
    "subtasks",
    "series",
    "occurrences",
    "current",
    "currentOf",
    "concerns",
    "escalateTo",
    "assignedTasks",
    "escalationTasks",
    "taskEdits",
    "relatedTasks",
    "taskRoom",
    "watchRoom",
    "taskRoomOf",
    "watchRoomOf",
];

/// Whether a free `where` (anything but one named filter alone) follows a reference end, which
/// the kernel refuses in a query (`query.path_not_allowed`), also as `exists()` or `empty()`.
/// The one step to `%me` the kernel allows (`<end> = %me`) is let through; `_room` is a step too.
fn follows_reference(wh: &str) -> bool {
    let wh = wh.trim();
    if wh.starts_with('@') && !wh.contains(char::is_whitespace) {
        return false;
    }
    let chars: Vec<char> = wh.chars().collect();
    let mut i = 0;
    let mut quoted = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            quoted = !quoted;
            i += 1;
            continue;
        }
        if quoted || !(c.is_ascii_alphanumeric() || c == '_') {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        // a later step of a path or a method (`empty`, `exists`): its first step decides
        if start > 0 && chars[start - 1] == '.' {
            continue;
        }
        let name: String = chars[start..i].iter().collect();
        if name == "_room" {
            return true;
        }
        if REFERENCE_ENDS.contains(&name.as_str()) {
            let rest: String = chars[i..].iter().collect::<String>();
            let to_me = rest.trim_start().strip_prefix('=').is_some_and(|r| {
                r.trim_start()
                    .strip_prefix("%me")
                    .is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '.'))
            });
            if !to_me {
                return true;
            }
        }
    }
    false
}

/// The first name in filter `wh` the kernel cannot resolve on type `t`, as it resolves names: the
/// type's own, its host's (`@requires`) and those of the types attachable to it. `tasks:Task` has
/// the facets `tasks:Deadline`, `tasks:Open` and `tasks:Escalation`; `tasks:Deadline` has its own
/// names and its host's, but nothing is attachable to it. Other types are not checked.
fn unknown_name(t: &str, wh: &str) -> Option<String> {
    let known: Vec<&str> = match t {
        TASK => [&TASK_NAMES[..], &DEADLINE_NAMES, &ESCALATION_NAMES].concat(),
        DEADLINE => [&TASK_NAMES[..], &DEADLINE_NAMES].concat(),
        _ => return None,
    };
    let chars: Vec<char> = wh.chars().collect();
    let mut i = 0;
    let mut quoted = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            quoted = !quoted;
            i += 1;
            continue;
        }
        if quoted || !(c.is_ascii_alphabetic() || c == '_' || c == '@' || c == '%') {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len()
            && (chars[i].is_ascii_alphanumeric() || matches!(chars[i], '_' | '@' | '%' | ':'))
        {
            i += 1;
        }
        let name: String = chars[start..i].iter().collect();
        let method = start > 0 && chars[start - 1] == '.';
        let call = chars.get(i) == Some(&'(');
        let skip = method
            || call
            || name.starts_with(['@', '%', '_'])
            || ["and", "or", "not", "true", "false", "null", "days"].contains(&name.as_str())
            || name.chars().all(|c| c.is_ascii_digit());
        if !skip && !known.contains(&name.as_str()) {
            return Some(name);
        }
    }
    None
}

/// An explicit transaction of module code, as the kernel keeps it: the state it sees (the valid
/// state at its begin with what it wrote), what it wrote, and what its orders changed for the
/// transaction hook at its end. Everyone else sees the valid state; an object it wrote is locked
/// for every other writer until it ends.
#[derive(Clone)]
struct Tx {
    owner: &'static str,
    state: &'static str,
    /// When it was opened (`created` in the kernel's list).
    created: String,
    objects: BTreeMap<String, Value>,
    placements: BTreeMap<String, Vec<(String, String)>>,
    written: BTreeSet<String>,
    changed: BTreeMap<String, Changed>,
}

/// Errors of an order of a transaction that leave it open.
const TEMPORARY: [&str; 3] = ["lock.held", "value.reserved", "order.retry"];

/// (arts, types) a profile gives at the room it is assigned in and below.
type Rights = Vec<(Vec<&'static str>, Vec<&'static str>)>;

#[derive(Default)]
struct Kernel {
    objects: RefCell<BTreeMap<String, Value>>,
    /// Objects an identity may not read.
    hidden: HashMap<&'static str, HashSet<String>>,
    /// Identities that may create tasks (without rooms).
    creators: HashSet<&'static str>,
    /// Identities without write on templates (without rooms).
    no_write: HashSet<&'static str>,
    /// Drone identities, which own no generators.
    drones: HashSet<&'static str>,
    /// Objects no identity may write (without rooms).
    unwritable: HashSet<String>,
    /// Identities that may write each type of an object they see but not the object as a whole
    /// (without rooms): it carries a type they may not write, or one they cannot see.
    partial_writers: HashSet<&'static str>,
    /// Objects whose writing the kernel refuses with the given error, unforeseeably for the module.
    refuse: HashMap<String, &'static str>,
    /// The refusals of `refuse` and `refuse_end` name no object (`params` without `id`).
    refuse_anonymous: bool,
    /// (id, name, identity, params) of the module's generators.
    generators: RefCell<Vec<(String, String, &'static str, Value)>>,
    /// (identity, ops) of every order.
    log: RefCell<Vec<(&'static str, Value)>>,
    /// (identity, function) of every attempt to write, also refused ones.
    write_attempts: RefCell<Vec<(&'static str, &'static str)>>,
    created: RefCell<u32>,
    /// Rooms and rights decide (built by `world()`).
    world: bool,
    profiles: HashMap<&'static str, Rights>,
    /// (holder, profile, room)
    assignments: RefCell<Vec<(String, &'static str, String)>>,
    /// account -> its groups
    members: RefCell<HashMap<String, HashSet<String>>>,
    /// object -> [(room, origin)]; origin "" for an ordinary placement
    placements: RefCell<BTreeMap<String, Vec<(String, String)>>>,
    /// (object, holder, mode)
    locks: RefCell<Vec<(String, &'static str, &'static str)>>,
    /// The module's link hooks (`ensureTray` on `assignees` and `escalateTo`) run.
    hooks: bool,
    /// The placement rules are evaluated only before the link hooks of an order and after an order
    /// call that attaches a type, not at the end of the order.
    rules_on_attach: bool,
    /// Room views show their parent as `rooms` (kernel 0.12) instead of the end `parent`.
    rooms_shape: bool,
    /// Required attributes per type, checked when the type is attached.
    required: HashMap<&'static str, Vec<&'static str>>,
    /// The first failed order of the running operation: the kernel aborts the whole order at its
    /// end, whatever the operation answers.
    poisoned: RefCell<Option<String>>,
    /// The local names (`ref`) the orders of the running operation used so far: the kernel keeps
    /// them per frame, across its orders, and refuses one used twice (`order.duplicate_ref`).
    /// `None` outside an operation.
    frame_refs: RefCell<Option<HashSet<String>>>,
    /// A holder that gets its tray from another order just before the module attaches one.
    attach_meanwhile: RefCell<Option<String>>,
    /// (identity, id) of every `get`.
    reads: RefCell<Vec<(&'static str, String)>>,
    /// (type, where, after) of every query.
    query_log: RefCell<Vec<(String, String, Value)>>,
    /// (id, end) of every `ends` call.
    ends_log: RefCell<Vec<(String, String)>>,
    /// Queries leave out references even when asked for them.
    drop_references: bool,
    /// The kernel does not take named filters in a query.
    no_named_filters: bool,
    /// The day the handles see, if not the fixed default.
    today: RefCell<Option<DateTime<Utc>>>,
    /// Views a query still returns for objects deleted since.
    ghosts: Vec<Value>,
    /// An object frozen by someone else right after a query found it, before the module reads it.
    freeze_after_query: RefCell<Option<String>>,
    /// An object frozen by someone else right after the module first reads it.
    freeze_after_get: RefCell<Option<String>>,
    /// Failed runs in a row per generator id; a generator with three rests, as the kernel's.
    failures: RefCell<HashMap<String, u32>>,
    /// The module's task hooks do not run: `onTaskStep` after each step, `checkTasks` at the end
    /// of each order made with `atomic`. They run unless a test switches them off.
    no_task_hooks: bool,
    /// The tasks the running order changed, for `checkTasks`.
    changed: RefCell<BTreeMap<String, Changed>>,
    /// How deep the hooks of the running order are nested.
    depth: std::cell::Cell<usize>,
    /// (page, pages, objects) of every call of `checkTasks`.
    check_pages: RefCell<Vec<(usize, usize, usize)>>,
    /// Explicit transactions by id.
    txs: RefCell<BTreeMap<String, Tx>>,
    tx_seq: Cell<u32>,
    /// The transaction whose order or end runs now.
    current_tx: RefCell<Option<String>>,
    /// Objects written per transaction at most (`tx.too_large`); 0: the kernel's default 100 000.
    tx_objects_max: usize,
    /// Open transactions per account at most (`tx.too_many`); 0: the kernel's default 16.
    tx_open_max: usize,
    /// Milliseconds into the running call, as `elapsed_ms` answers; set to 0 by `atomic`.
    clock: Cell<u64>,
    /// Milliseconds an order of a transaction and an end take.
    tx_order_ms: u64,
    tx_end_ms: u64,
    /// The end of a transaction that wrote this object is refused with this error.
    refuse_end: RefCell<Option<(String, &'static str)>>,
    /// (id, object, placements) of every object a transaction made valid, newest last: they stay
    /// when the order that ended the transaction fails afterwards.
    committed: RefCell<Vec<Committed>>,
    /// Deleting an object is refused while another object that is not frozen refers to it (an
    /// assumption of the kernel's rule; the record of an escalation must not count).
    refs_block_delete: bool,
    /// Deleting an object is refused at the end of the order while another object that is neither
    /// frozen nor deleted refers to it: kernels where references protect their target check this
    /// on the end state of the order, after the delete hooks (so an after hook may still unlink).
    /// Without it (and without `refs_block_delete`), deleting ends the object's references at both
    /// ends, as the kernel documents.
    refs_block_at_end: bool,
    /// Milliseconds each read of a task by id takes on the clock of a call.
    get_ms: u64,
    /// Milliseconds each query takes on the clock of a call.
    query_ms: u64,
    /// The objects the running order deleted.
    deleted_in_order: RefCell<Vec<String>>,
    /// Opening a transaction is refused (`server.busy`).
    refuse_begin: bool,
    /// The tenant's limit of a transaction's lifetime in seconds (`tx.bad_ttl` above it); 0: an
    /// hour.
    tx_ttl_max: u64,
    /// Queries on this type are refused (`query.bad_filter`).
    refuse_query: Option<&'static str>,
    /// (clone, source, values taken over) of every object the last `clone` operation made, the
    /// clone first, then its parts.
    clones: RefCell<Vec<(String, String, Value)>>,
    /// Requests and ends of the module's transactions that run its task hooks are refused with
    /// `module.upgrade_pending` and abort the transaction, as a kernel does while the module's
    /// lifecycle hooks run and it holds back the module's hooks outside their order.
    refuse_tx_hooks: bool,
    /// The kernel's transition rule for deleting a whole (kernel 0.13): `delete` on the object
    /// (`may(id, "delete")` and the delete itself) needs the right on `*` or on one type the
    /// object has carried without a break since its creation (`origin`) and that the identity may
    /// read; facets never count. Without it, the right on every type the object carries.
    transition_delete: bool,
    /// The types each object was created with, as far as recorded (`add_task`, `create`; a type
    /// detached leaves it). An object without an entry counts every type it carries as original.
    origin: RefCell<HashMap<String, Vec<String>>>,
    /// With `refs_block_at_end`: the kernel still shows the ends of an object deleted in the
    /// order (as one may again), instead of none.
    deleted_ends_shown: bool,
    /// (room, seat) of every `seat_holders` call.
    seat_reads: RefCell<Vec<(String, String)>>,
    /// Write-protected objects and the protected room that keeps each from being written (kernel
    /// 0.13.0-beta.7): `get` names it as `protectedBy` (a query does not), every write of the
    /// object (update, attach, detach, link or unlink from it, freeze, delete) is refused with 403
    /// `room.protected`, and `may` answers `false` for every art but `read`.
    protected: RefCell<HashMap<String, String>>,
}

/// Lookup ends: their links are written at the other object (`series`, `current`, the trays'
/// room ends, `parent`, `assignees`, `escalateTo`).
const LOOKUP_ENDS: [&str; 7] = [
    "occurrences",
    "currentOf",
    "subtasks",
    "assignedTasks",
    "escalationTasks",
    "taskRoomOf",
    "watchRoomOf",
];

impl Kernel {
    /// The objects an operation writes, for the protection check: the datum end of a link or an
    /// unlink, the room of a seat, an unseat or a create, else `id`.
    fn written_by(&self, op: &Value) -> Vec<String> {
        let s = |k: &str| op[k].as_str().map(String::from);
        match op["op"].as_str() {
            Some("link") => s("from").into_iter().collect(),
            Some("unlink") => match op["end"].as_str() {
                Some(end) if LOOKUP_ENDS.contains(&end) => {
                    if let Some(t) = s("target") {
                        return vec![t];
                    }
                    let id = s("id").unwrap_or_default();
                    self.objects.borrow().get(&id).map_or(vec![], |o| {
                        o["references"][end]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                }
                _ => s("id").into_iter().collect(),
            },
            Some("seat" | "unseat") => s("room").into_iter().collect(),
            Some("create") => s("room").into_iter().collect(),
            _ => s("id").into_iter().collect(),
        }
    }
}

/// The facets of the module: they never count for the transition rule of deleting.
const FACETS: [&str; 4] = [DEADLINE, OPEN, ESCALATION, TRAY];

/// The refusal of a kernel that holds back the module's hooks while its lifecycle hooks run.
fn upgrade_pending() -> String {
    json!({ "error_id": "module.upgrade_pending", "status": 409,
        "params": { "module": "tasks", "hook": "tasks:onTaskStep" } })
    .to_string()
}

/// Facets a clone leaves out: marked `@noClone` (the marker is `@noFreeze` as well). Every facet
/// that requires `tasks:Task` is among them, so a clone that leaves the task out leaves them too.
const NO_CLONE_TYPES: [&str; 4] = [DEADLINE, OPEN, ESCALATION, TRAY];
/// Attributes of `tasks:Task` a clone does not take over (`@noClone`).
const NO_CLONE_ATTRS: [&str; 3] = ["doneAt", "advancedAt", "escalatedAt"];
/// Ends of `tasks:Task` a clone does not take over (`@noClone`); `parent` is the clone's own.
const NO_CLONE_ENDS: [&str; 3] = ["series", "current", "parent"];
/// The kernel's limit of parts per clone.
const MAX_CLONE_PARTS: usize = 10_000;

struct As<'a> {
    k: &'a Kernel,
    who: &'static str,
    ctx: Ctx,
}

/// A task as this version leaves it: open, or with a role, it carries the marker `tasks:Open`.
fn task_view(id: &str, attrs: Value) -> Value {
    let open = is_open_attrs(&attrs);
    let t = json!({ "id": id, "room": "r1", "parts": [{ "type": TASK, "attributes": attrs }], "references": {}, "_version": 1 });
    if open { opened(t) } else { t }
}

/// Whether task attributes ask for the marker: not closed, or with a role.
fn is_open_attrs(attrs: &Value) -> bool {
    !matches!(attrs["status"].as_str(), Some("done" | "cancelled"))
        || attrs["role"].as_str().is_some_and(|r| !r.trim().is_empty())
}

/// `t` as an earlier version left it: without the marker `tasks:Open`.
fn legacy(mut t: Value) -> Value {
    t["parts"]
        .as_array_mut()
        .unwrap()
        .retain(|p| p["type"] != OPEN);
    t
}

/// The account of a module's carrier: it carries `base:Registered` with the key `<module>:system`.
fn carrier(id: &str, module: &str) -> Value {
    json!({ "id": id, "parts": [{ "type": "base:Registered", "attributes": { "key": format!("{module}:system") } }],
        "references": {}, "_version": 1 })
}

fn other(id: &str) -> Value {
    json!({ "id": id, "parts": [], "references": {}, "_version": 1 })
}

fn kernel_error(id: &str) -> String {
    json!({ "error_id": id }).to_string()
}

fn not_found() -> String {
    kernel_error("object.not_found")
}

fn first(o: &Value, end: &str) -> Option<String> {
    o["references"][end]
        .as_array()?
        .first()?
        .as_str()
        .map(String::from)
}

impl Kernel {
    fn with(objects: Vec<Value>) -> Kernel {
        let k = Kernel::default();
        for o in objects {
            k.objects
                .borrow_mut()
                .insert(o["id"].as_str().unwrap().to_string(), o);
        }
        k
    }

    /// A handle outside any operation of the module.
    fn who(&self, who: &'static str) -> As<'_> {
        As {
            k: self,
            who,
            ctx: Ctx::default(),
        }
    }

    /// A handle inside an operation declared as `ctx`.
    fn handle(&self, who: &'static str, ctx: Ctx) -> As<'_> {
        As { k: self, who, ctx }
    }

    /// A request `POST /v1/modules/tasks/ops/<op>` by `who`: refused for a hook-only operation.
    fn request(&self, who: &'static str, op: &str, params: &Value) -> Result<Value, String> {
        let ctx = declared(op);
        if ctx.hook_only {
            return Err(
                json!({ "error_id": "module.hook_only", "status": 400, "params": { "op": op } })
                    .to_string(),
            );
        }
        self.atomic(|| dispatch(&self.handle(who, ctx), op, params))
    }

    /// An order of `who` through the API (`POST /v1/orders`).
    fn order_as(&self, who: &'static str, ops: &Value) -> Result<Value, String> {
        self.atomic(|| self.who(who).order(ops))
    }

    /// A hook running `op` in the identity of the order.
    fn hook(&self, who: &'static str, op: &str, params: &Value) -> Result<Value, String> {
        let ctx = declared(op);
        self.atomic(|| dispatch(&self.handle(who, ctx), op, params))
    }

    fn obj(&self, id: &str) -> Value {
        self.objects.borrow()[id].clone()
    }

    fn attr(&self, id: &str, key: &str) -> Value {
        part(&self.obj(id), TASK)
            .and_then(|t| t.get(key).cloned())
            .unwrap_or(Value::Null)
    }

    fn refs(&self, id: &str, end: &str) -> Value {
        self.obj(id)["references"]
            .get(end)
            .cloned()
            .unwrap_or(json!([]))
    }

    fn writes(&self) -> usize {
        self.log.borrow().len()
    }

    fn occurrences(&self, template: &str) -> Vec<String> {
        self.objects
            .borrow()
            .iter()
            .filter(|(_, o)| {
                o["references"]["series"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|x| x == template))
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// One scheduled run of the series generator of `template`, as the kernel's scheduler makes
    /// it: in the identity of its owner; a success resets the count of failed runs, an error adds
    /// one, and after three in a row the generator rests. `None` when there is no generator or it
    /// rests.
    fn run_generator(&self, template: &str) -> Option<Result<Value, String>> {
        let (id, who) = {
            let gens = self.generators.borrow();
            let g = gens.iter().find(|g| g.1 == generator_name(template))?;
            (g.0.clone(), g.2)
        };
        if self.resting(&id) {
            return None;
        }
        let out = self.request(who, "advance", &json!({ "series": template }));
        let mut failures = self.failures.borrow_mut();
        match &out {
            Ok(_) => {
                failures.remove(&id);
            }
            Err(_) => *failures.entry(id).or_default() += 1,
        }
        Some(out)
    }

    /// Whether the generator `id` rests after three failed runs in a row.
    fn resting(&self, id: &str) -> bool {
        self.failures.borrow().get(id).copied().unwrap_or(0) >= 3
    }

    fn generators_of(&self, template: &str) -> Vec<(String, &'static str)> {
        self.generators
            .borrow()
            .iter()
            .filter(|g| g.1 == generator_name(template))
            .map(|g| (g.0.clone(), g.2))
            .collect()
    }

    fn add_generator(&self, template: &str, who: &'static str) {
        let n = self.generators.borrow().len();
        self.generators.borrow_mut().push((
            format!("g{n}"),
            generator_name(template),
            who,
            json!({ "series": template }),
        ));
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
        let placements = self.placements.borrow().clone();
        let assignments = self.assignments.borrow().clone();
        let origin = self.origin.borrow().clone();
        *self.poisoned.borrow_mut() = None;
        let outer_refs = self.frame_refs.replace(Some(HashSet::new()));
        self.changed.borrow_mut().clear();
        self.deleted_in_order.borrow_mut().clear();
        self.clock.set(0);
        let commits = self.committed.borrow().len();
        let mut out = f();
        *self.frame_refs.borrow_mut() = outer_refs;
        if let (Ok(_), Some(e)) = (&out, self.poisoned.borrow_mut().take()) {
            out = Err(e);
        }
        if out.is_ok()
            && self.refs_block_at_end
            && let Err(e) = self.check_deleted_refs()
        {
            out = Err(e);
        }
        if out.is_ok()
            && !self.no_task_hooks
            && let Err(e) = self.end_of_order()
        {
            out = Err(e);
        }
        if out.is_ok() && self.world && !self.rules_on_attach {
            // the kernel evaluates the placement rules once, at the end of the order
            self.apply_rules();
        }
        if out.is_err() {
            *self.objects.borrow_mut() = objects;
            *self.generators.borrow_mut() = generators;
            *self.created.borrow_mut() = created;
            *self.placements.borrow_mut() = placements;
            *self.assignments.borrow_mut() = assignments;
            *self.origin.borrow_mut() = origin;
            // what transactions ended in the meantime stays valid
            let commits: Vec<_> = self.committed.borrow()[commits..].to_vec();
            for (id, o, pl) in commits {
                Kernel::put(
                    &mut self.objects.borrow_mut(),
                    &mut self.placements.borrow_mut(),
                    &id,
                    o,
                    pl,
                );
            }
        }
        out
    }

    /// The end of an order with `refs_block_at_end`: an object it deleted that a live object, not
    /// frozen, still refers to refuses the order (`object.referenced`, naming that object).
    fn check_deleted_refs(&self) -> Result<(), String> {
        let objects = self.objects.borrow();
        for id in self.deleted_in_order.borrow().iter() {
            let by = objects.iter().find(|(_, o)| Kernel::protects(o, id));
            if let Some((by, _)) = by {
                return Err(json!({ "error_id": "object.referenced", "status": 409, "params": { "id": id, "by": by } }).to_string());
            }
        }
        Ok(())
    }

    /// Puts an object (or its absence) and its placements into a state.
    fn put(
        objects: &mut BTreeMap<String, Value>,
        placements: &mut BTreeMap<String, Vec<(String, String)>>,
        id: &str,
        o: Option<Value>,
        pl: Option<Vec<(String, String)>>,
    ) {
        match o {
            Some(o) => objects.insert(id.to_string(), o),
            None => objects.remove(id),
        };
        match pl {
            Some(pl) => placements.insert(id.to_string(), pl),
            None => placements.remove(id),
        };
    }

    /// The open transaction `id` of `who`, or the kernel's error.
    fn open_tx(&self, who: &str, id: &str) -> Result<Tx, String> {
        let txs = self.txs.borrow();
        let t = txs
            .get(id)
            .filter(|t| t.owner == who)
            .ok_or_else(|| json!({ "error_id": "tx.not_found", "status": 404 }).to_string())?;
        if t.state != "open" {
            return Err(
                json!({ "error_id": "tx.not_open", "status": 409, "params": { "state": t.state } })
                    .to_string(),
            );
        }
        Ok(t.clone())
    }

    /// Runs `f` on the state transaction `t` sees, as its order or its end: the transaction's
    /// objects, placements and changes swapped in, and back afterwards. Answers what `f` answered,
    /// failed when an order inside it failed (a hook's, whatever the hook answered), and the state
    /// it left.
    fn in_tx(
        &self,
        id: &str,
        t: &Tx,
        f: impl FnOnce() -> Result<Value, String>,
    ) -> (Result<Value, String>, Tx) {
        let objects = self.objects.replace(t.objects.clone());
        let placements = self.placements.replace(t.placements.clone());
        let changed = self.changed.replace(t.changed.clone());
        let poisoned = self.poisoned.replace(None);
        let outer = self.current_tx.replace(Some(id.to_string()));
        let mut out = f();
        if let (Ok(_), Some(e)) = (&out, self.poisoned.borrow_mut().take()) {
            out = Err(e);
        }
        let mut after = t.clone();
        after.objects = self.objects.replace(objects);
        after.placements = self.placements.replace(placements);
        after.changed = self.changed.replace(changed);
        *self.current_tx.borrow_mut() = outer;
        *self.poisoned.borrow_mut() = poisoned;
        (out, after)
    }

    /// Whether an open transaction other than the running one wrote `id`.
    fn tx_locked(&self, id: &str) -> bool {
        let cur = self.current_tx.borrow().clone();
        self.txs.borrow().iter().any(|(tid, t)| {
            t.state == "open" && Some(tid) != cur.as_ref() && t.written.contains(id)
        })
    }

    /// The transactions in a state.
    fn txs_in(&self, state: &str) -> usize {
        self.txs
            .borrow()
            .values()
            .filter(|t| t.state == state)
            .count()
    }

    /// The kernel's checks at the end of an order, as far as the module meets them: a facet needs its
    /// host (`tasks:Deadline`, `tasks:Open` and `tasks:Escalation` need `tasks:Task`), then the transaction hook `checkTasks` on the tasks the
    /// order changed, in pages of 100, read only, as the module's carrier.
    fn end_of_order(&self) -> Result<(), String> {
        for (id, o) in self.objects.borrow().iter() {
            for facet in [DEADLINE, OPEN, ESCALATION] {
                if part(o, facet).is_some() && part(o, TASK).is_none() {
                    return Err(json!({ "error_id": "integrity.violated", "status": 409, "params": { "violations": [{ "reason": "type.precondition", "id": id, "type": facet }] } }).to_string());
                }
            }
        }
        // the kinds `checkTasks` is declared for (module.ts); the kernel passes only objects that
        // had one of them
        const ON: [&str; 6] = ["create", "update", "attach", "detach", "link", "part"];
        let changed: Vec<Value> = self
            .changed
            .borrow()
            .iter()
            .filter(|(_, c)| c.kinds.iter().any(|k| ON.contains(k)))
            .map(|(id, c)| {
                let by = if c.by.len() == 1 { json!(c.by[0]) } else { json!(c.by) };
                json!({ "id": id, "kinds": c.kinds, "attached": c.attached, "detached": c.detached, "deleted": c.deleted, "by": by })
            })
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        let pages = changed.len().div_ceil(100);
        let ctx = declared("checkTasks");
        for (page, chunk) in changed.chunks(100).enumerate() {
            self.check_pages
                .borrow_mut()
                .push((page, pages, chunk.len()));
            let params = json!({ "phase": "transaction", "type": TASK, "changed": chunk, "page": page, "pages": pages, "op": "tasks:checkTasks" });
            dispatch(&self.handle(SYSTEM, ctx), "checkTasks", &params)?;
        }
        Ok(())
    }

    /// Freezing as an order asks for it: refused with `object.no_freeze` while the object or one of
    /// its parts carries `tasks:Open`; then as `freeze`. A model of the kernel's refusal for a
    /// `@noFreeze` facet: a runtime test against the kernel confirms it.
    fn freeze_order(&self, id: &str) -> Result<(), String> {
        if let Some(e) = self.open_part(id) {
            return Err(e);
        }
        self.freeze(id);
        Ok(())
    }

    /// The kernel's refusal of freezing `id` while it or one of its parts carries `tasks:Open`.
    fn open_part(&self, id: &str) -> Option<String> {
        let mut todo = vec![(id.to_string(), None::<String>)];
        while let Some((cur, whole)) = todo.pop() {
            let objects = self.objects.borrow();
            let Some(o) = objects.get(&cur) else { continue };
            if part(o, OPEN).is_some() {
                let mut params = json!({ "type": OPEN, "id": cur });
                if let Some(w) = whole {
                    params["whole"] = json!(w);
                }
                return Some(
                    json!({ "error_id": "object.no_freeze", "status": 409, "params": params })
                        .to_string(),
                );
            }
            for (k, p) in objects.iter() {
                if p["references"]["parent"]
                    .as_array()
                    .is_some_and(|a| a.iter().any(|x| x == cur.as_str()))
                {
                    todo.push((k.clone(), Some(id.to_string())));
                }
            }
        }
        None
    }

    /// Freezes an object for good, with all its parts (the tasks below it through `parent`), as
    /// the kernel freezes a whole.
    /// Whether `id` is frozen and a part (subtask) of a frozen whole.
    fn part_of_frozen_whole(&self, id: &str) -> bool {
        let objects = self.objects.borrow();
        let Some(o) = objects.get(id) else {
            return false;
        };
        o["frozen"] == json!(true)
            && o["references"]["parent"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|p| objects.get(p).is_some_and(|w| w["frozen"] == json!(true)))
    }

    fn freeze(&self, id: &str) {
        let mut objects = self.objects.borrow_mut();
        let mut todo = vec![id.to_string()];
        while let Some(cur) = todo.pop() {
            let Some(o) = objects.get_mut(&cur) else {
                continue;
            };
            if o["frozen"] == json!(true) && cur != id {
                continue;
            }
            o["frozen"] = json!(true);
            todo.extend(
                objects
                    .iter()
                    .filter(|(_, o)| {
                        o["references"]["parent"]
                            .as_array()
                            .is_some_and(|a| a.iter().any(|p| p == cur.as_str()))
                    })
                    .map(|(k, _)| k.clone()),
            );
        }
    }

    fn bump(o: &mut Value) {
        o["_version"] = json!(o["_version"].as_u64().unwrap_or(0) + 1);
    }

    /// Whether `o` holds a link to `id` that protects it: any end but the weak ones of a task.
    fn protects(o: &Value, id: &str) -> bool {
        o["frozen"] != json!(true)
            && o["references"].as_object().is_some_and(|ends| {
                ends.iter().any(|(end, l)| {
                    !WEAK_ENDS.contains(&end.as_str())
                        && l.as_array().is_some_and(|a| a.iter().any(|x| x == id))
                })
            })
    }

    /// A delete ends the weak links to `id` held by live objects that are not frozen: each holder
    /// gets a version, no hook runs.
    fn end_weak_links(&self, id: &str) {
        for o in self.objects.borrow_mut().values_mut() {
            if o["frozen"] == json!(true) {
                continue;
            }
            let mut ended = false;
            if let Some(ends) = o["references"].as_object_mut() {
                for end in WEAK_ENDS {
                    if let Some(a) = ends.get_mut(end).and_then(Value::as_array_mut) {
                        let n = a.len();
                        a.retain(|x| x != id);
                        ended |= a.len() != n;
                    }
                }
            }
            if ended {
                Kernel::bump(o);
            }
        }
    }

    // ---------- rooms and rights ----------

    fn is_room(&self, id: &str) -> bool {
        self.objects
            .borrow()
            .get(id)
            .is_some_and(|o| part(o, ROOM).is_some())
    }

    /// The room and the rooms above it, up to `root`.
    fn ancestors(&self, room: &str) -> Vec<String> {
        let objects = self.objects.borrow();
        let mut out: Vec<String> = vec![];
        let mut cur = Some(room.to_string());
        while let Some(r) = cur {
            if out.contains(&r) {
                break;
            }
            cur = objects.get(&r).and_then(|o| first(o, "parent"));
            out.push(r);
        }
        out
    }

    fn holders(&self, who: &str) -> HashSet<String> {
        let mut h = self.members.borrow().get(who).cloned().unwrap_or_default();
        h.insert(who.to_string());
        h.insert(EVERYONE.to_string());
        h
    }

    /// Does a profile assigned to one of `who`'s holders at one of `rooms` or above give `art` on `t`?
    fn granted(&self, who: &str, art: &str, t: &str, rooms: &[String]) -> bool {
        let holders = self.holders(who);
        let above: HashSet<String> = rooms.iter().flat_map(|r| self.ancestors(r)).collect();
        self.assignments.borrow().iter().any(|(h, p, at)| {
            holders.contains(h)
                && above.contains(at)
                && self.profiles.get(p).is_some_and(|rights| {
                    rights.iter().any(|(arts, types)| {
                        arts.contains(&art) && (types.contains(&t) || types.contains(&"*"))
                    })
                })
        })
    }

    /// The rooms whose rights count for an object: those it lies in, which for a part include the
    /// rooms of its wholes (origin `whole`, see `apply_rules`).
    fn rights_rooms(&self, id: &str) -> Vec<String> {
        self.rooms_of(id)
    }

    /// A room is readable for whoever holds an assignment at it or above it.
    fn reads_room(&self, who: &str, room: &str) -> bool {
        let mut holders = self.holders(who);
        holders.remove(EVERYONE);
        let above = self.ancestors(room);
        self.assignments
            .borrow()
            .iter()
            .any(|(h, _, at)| holders.contains(h) && above.contains(at))
    }

    /// A room as the kernel lists it in `rooms` of a view and answers `may` for it: one of `who`'s
    /// holders has an assignment at the room itself, or a right to read `base:Room` in a room above
    /// it. A right at a room covers what lies in it and below it, not the room itself.
    fn sees_room(&self, who: &str, room: &str) -> bool {
        let mut holders = self.holders(who);
        holders.remove(EVERYONE);
        if self
            .assignments
            .borrow()
            .iter()
            .any(|(h, _, at)| holders.contains(h) && at == room)
        {
            return true;
        }
        let parent = self
            .objects
            .borrow()
            .get(room)
            .and_then(|o| first(o, "parent"));
        parent.is_some_and(|p| self.granted(who, "read", ROOM, &[p]))
    }

    /// `art` (`read` or `write`) on the object, for one type or (without) as `may` asks: `read`
    /// on at least one type, `write` on each.
    fn can(&self, who: &str, art: &str, id: &str, t: Option<&str>) -> bool {
        if self.hidden.get(who).is_some_and(|h| h.contains(id)) {
            return false;
        }
        let Some(o) = self.objects.borrow().get(id).cloned() else {
            return false;
        };
        if !self.world {
            if art == "write" && self.partial_writers.contains(who) {
                return t.is_some();
            }
            return art == "read"
                || (!self.no_write.contains(who) && !self.unwritable.contains(id));
        }
        if part(&o, ROOM).is_some() {
            return art == "read" && self.reads_room(who, id);
        }
        let rooms = self.rights_rooms(id);
        if self.transition_delete && art == "delete" && t.is_none() {
            let carried: Vec<String> = o["parts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p["type"].as_str().map(String::from))
                .collect();
            let origin = self.origin_of(id, &carried);
            return self.granted(who, "delete", "*", &rooms)
                || origin.iter().any(|t| {
                    carried.contains(t)
                        && !FACETS.contains(&t.as_str())
                        && self.granted(who, "delete", t, &rooms)
                        && self.granted(who, "read", t, &rooms)
                });
        }
        let types: Vec<String> = match t {
            Some(t) => vec![t.to_string()],
            None => o["parts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p["type"].as_str().map(String::from))
                .collect(),
        };
        let ok = |t: &String| self.granted(who, art, t, &rooms);
        match art {
            "read" => types.iter().any(ok),
            _ => !types.is_empty() && types.iter().all(ok),
        }
    }

    /// The types `id` was created with and still carries without a break, or every type it carries
    /// where nothing is recorded.
    fn origin_of(&self, id: &str, carried: &[String]) -> Vec<String> {
        self.origin
            .borrow()
            .get(id)
            .cloned()
            .unwrap_or_else(|| carried.to_vec())
    }

    /// Records the types an object carries now as the types it was created with.
    fn created_with_current_types(&self, id: &str) {
        let types: Vec<String> = self.objects.borrow()[id]["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p["type"].as_str().map(String::from))
            .collect();
        self.origin.borrow_mut().insert(id.to_string(), types);
    }

    fn placements_of(&self, id: &str) -> Vec<(String, String)> {
        self.placements
            .borrow()
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    fn rooms_of(&self, id: &str) -> Vec<String> {
        self.placements_of(id).into_iter().map(|(r, _)| r).collect()
    }

    /// The module's placement rules `assigned` and `watched` as a target set for every task: a
    /// placement per holder with a tray, nothing for a holder without one; placements of a rule
    /// that are no longer wanted end; a task left in no room goes to the fallback room `tasks`.
    fn apply_rules(&self) {
        let objects = self.objects.borrow();
        let mut placements = self.placements.borrow_mut();
        for (id, o) in objects.iter().filter(|(_, o)| part(o, TASK).is_some()) {
            let mut want: Vec<(String, String)> = vec![];
            for (end, room_end, origin) in [
                ("assignees", "taskRoom", "rule:tasks:tray"),
                ("escalateTo", "watchRoom", "rule:tasks:watch"),
            ] {
                for h in o["references"][end]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    if let Some(room) = objects
                        .get(h)
                        .filter(|h| part(h, TRAY).is_some())
                        .and_then(|h| first(h, room_end))
                    {
                        want.push((room, origin.to_string()));
                    }
                }
            }
            let list = placements.entry(id.clone()).or_default();
            list.retain(|(r, origin)| {
                !origin.starts_with("rule:") || want.contains(&(r.clone(), origin.clone()))
            });
            for w in want {
                if !list.contains(&w) {
                    list.push(w);
                }
            }
            if list.is_empty() {
                list.push((ROOM_TASKS.to_string(), "fallback".to_string()));
            }
        }
        // parts lie in the rooms of their wholes, up to `INHERIT_DEPTH` levels above them
        let own = |placements: &BTreeMap<String, Vec<(String, String)>>, id: &str| -> Vec<String> {
            placements
                .get(id)
                .into_iter()
                .flatten()
                .filter(|(_, o)| o != "whole")
                .map(|(r, _)| r.clone())
                .collect()
        };
        let mut wholes: Vec<(String, Vec<(String, String)>)> = vec![];
        for (id, o) in objects.iter().filter(|(_, o)| part(o, TASK).is_some()) {
            let mut want: Vec<(String, String)> = vec![];
            let mut cur = first(o, "parent");
            for _ in 0..INHERIT_DEPTH {
                let Some(w) = cur else { break };
                for r in own(&placements, &w) {
                    if !want.iter().any(|(x, _)| *x == r) {
                        want.push((r, "whole".to_string()));
                    }
                }
                cur = objects.get(&w).and_then(|o| first(o, "parent"));
            }
            wholes.push((id.clone(), want));
        }
        for (id, want) in wholes {
            let list = placements.entry(id).or_default();
            list.retain(|(r, origin)| {
                origin != "whole" || want.contains(&(r.clone(), origin.clone()))
            });
            for w in want {
                if !list.contains(&w) {
                    list.push(w);
                }
            }
        }
    }

    fn add_room(&self, id: &str, name: &str, parent: Option<&str>) {
        let refs = match parent {
            Some(p) => json!({ "parent": [p] }),
            None => json!({}),
        };
        self.objects.borrow_mut().insert(id.into(), json!({ "id": id, "parts": [{ "type": ROOM, "attributes": { "name": name } }], "references": refs, "_version": 1 }));
    }

    fn assign(&self, holder: &str, profile: &'static str, room: &str) {
        self.assignments
            .borrow_mut()
            .push((holder.to_string(), profile, room.to_string()));
    }

    fn add_holder(&self, id: &str, group: bool) {
        let mut parts = vec![json!({ "type": HOLDER, "attributes": {} })];
        if group {
            parts.push(json!({ "type": GROUP, "attributes": {} }));
        }
        self.objects.borrow_mut().insert(
            id.into(),
            json!({ "id": id, "parts": parts, "references": {}, "_version": 1 }),
        );
        self.placements
            .borrow_mut()
            .insert(id.into(), vec![(ROOT.to_string(), String::new())]);
    }

    /// A task placed in `room`.
    fn add_task(&self, id: &str, room: &str, attrs: Value, refs: Value) {
        let open = !matches!(attrs["status"].as_str(), Some("done" | "cancelled"))
            || attrs["role"].as_str().is_some_and(|r| !r.trim().is_empty());
        let mut t = task_view(id, attrs);
        if open {
            t = opened(t);
        }
        t.as_object_mut().unwrap().remove("room");
        t["references"] = refs;
        self.objects.borrow_mut().insert(id.into(), t);
        self.created_with_current_types(id);
        self.placements
            .borrow_mut()
            .insert(id.into(), vec![(room.to_string(), String::new())]);
        self.apply_rules();
    }

    /// Attaches a tray to `holder` as the module would: two rooms below `tasks-trays`, the
    /// attachment with both room ends, and the two assignments. Re-evaluates the rules.
    fn give_tray(&self, holder: &str) {
        let (task_room, watch_room) = (format!("{holder}-tasks"), format!("{holder}-watch"));
        self.add_room(&task_room, "tasks", Some(ROOM_TRAYS));
        self.add_room(&watch_room, "watch", Some(ROOM_TRAYS));
        self.set_kind(&task_room, TRAY_KIND);
        self.set_kind(&watch_room, WATCH_KIND);
        {
            let mut objects = self.objects.borrow_mut();
            let h = objects.get_mut(holder).unwrap();
            h["parts"].as_array_mut().unwrap().push(
                json!({ "type": TRAY, "attributes": { TRAY_SINCE: "2026-11-01T00:00:00Z" } }),
            );
            h["references"]["taskRoom"] = json!([task_room]);
            h["references"]["watchRoom"] = json!([watch_room]);
            Kernel::bump(h);
        }
        self.assign(holder, "assignee", &task_room);
        self.assign(holder, "absenceOwner", &task_room);
        self.assign(holder, "escalation", &watch_room);
        self.seat_group(&task_room, SEAT_HOLDER);
        self.seat_group(&watch_room, SEAT_HOLDER);
        self.apply_rules();
    }

    /// Gives an existing room a kind; a task tray carries `base:Folder` as well.
    fn set_kind(&self, room: &str, kind: &str) {
        let mut objects = self.objects.borrow_mut();
        let o = objects.get_mut(room).unwrap();
        o["parts"][0]["attributes"]["kind"] = json!(kind);
        if kind == TRAY_KIND {
            o["parts"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "type": FOLDER, "attributes": {} }));
        }
    }

    /// The profiles of a seat of a room kind, as `module.ts` declares them.
    fn seat_profiles(kind: &str, seat: &str) -> Option<&'static [&'static str]> {
        match (kind, seat) {
            (TRAY_KIND, SEAT_HOLDER) => Some(&["assignee", "absenceOwner"]),
            (TRAY_KIND, SEAT_DEPUTY) => Some(&["deputy"]),
            (WATCH_KIND, SEAT_HOLDER) => Some(&["escalation"]),
            _ => None,
        }
    }

    /// The kind of a room, if it has one.
    fn kind_of(&self, room: &str) -> Option<String> {
        self.objects
            .borrow()
            .get(room)
            .and_then(|o| part(o, ROOM).and_then(|r| r.get("kind").cloned()))
            .and_then(|k| k.as_str().map(String::from))
    }

    /// Who sits on a seat: as the kernel keeps it, a membership in the seat's group, which holds
    /// the seat's profiles at the room; here the first profile of the seat at the room.
    fn seated(&self, room: &str, seat: &str) -> Vec<String> {
        let Some(profiles) = self
            .kind_of(room)
            .and_then(|k| Kernel::seat_profiles(&k, seat))
        else {
            return vec![];
        };
        let mut out: Vec<String> = self
            .assignments
            .borrow()
            .iter()
            .filter(|(_, p, r)| *p == profiles[0] && r == room)
            .map(|(h, _, _)| h.clone())
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Assignments as the kernel derives them from `base:Assignment` objects (holder, profile, room).
    /// The form (ends `holder` and `profile`, the profile named by its name, the room where the
    /// object lies) mirrors the module's assumption in `tray_ops`; it is not yet checked against the
    /// kernel.
    fn sync_assignments(&self) {
        let objects = self.objects.borrow();
        for (id, o) in objects
            .iter()
            .filter(|(_, o)| part(o, ASSIGNMENT).is_some())
        {
            let (Some(holder), Some(profile)) = (first(o, "holder"), first(o, "profile")) else {
                continue;
            };
            let profile: &'static str = match profile.as_str() {
                "tasks:assignee" => "assignee",
                "tasks:escalation" => "escalation",
                _ => continue,
            };
            for room in self.rooms_of(id) {
                let a = (holder.clone(), profile, room);
                if !self.assignments.borrow().contains(&a) {
                    self.assignments.borrow_mut().push(a);
                }
            }
        }
    }

    /// As the kernel keeps a seat: a seat group lying in the room, with an assignment of the
    /// seat's profiles there (here one `base:Assignment` without ends; the assignments themselves
    /// are kept in `assignments`). Made at the first seating.
    fn seat_group(&self, room: &str, seat: &str) {
        let group = format!("seat:{room}:{seat}");
        if self.objects.borrow().contains_key(&group) {
            return;
        }
        let kind = self.kind_of(room).unwrap_or_default();
        // the kernel lists a group with its supertype `base:Carrier`
        for (id, parts) in [
            (
                group.clone(),
                json!([
                    { "type": "base:Carrier", "attributes": {} },
                    { "type": GROUP, "attributes": { "seat": format!("{kind}/{seat}") } },
                ]),
            ),
            (
                format!("{group}:assignment"),
                json!([{ "type": ASSIGNMENT, "attributes": {} }]),
            ),
        ] {
            self.objects.borrow_mut().insert(
                id.clone(),
                json!({ "id": id, "parts": parts, "references": {}, "_version": 1 }),
            );
            self.placements
                .borrow_mut()
                .insert(id, vec![(room.to_string(), String::new())]);
        }
    }

    /// Whether a room holds nothing but assignments and seat groups (which end with it) and no
    /// child room.
    fn room_is_empty(&self, room: &str) -> bool {
        let objects = self.objects.borrow();
        let placed = self.placements.borrow().iter().any(|(o, pl)| {
            pl.iter().any(|(r, _)| r == room)
                && objects.get(o).is_some_and(|o| {
                    part(o, ASSIGNMENT).is_none()
                        && !part(o, GROUP).is_some_and(|g| g.contains_key("seat"))
                })
        });
        let child = objects
            .values()
            .any(|c| part(c, ROOM).is_some() && first(c, "parent").as_deref() == Some(room));
        !placed && !child
    }

    /// The task room and the watch room of a holder's tray.
    fn trays_of(&self, holder: &str) -> (String, String) {
        let o = self.obj(holder);
        (
            first(&o, "taskRoom").unwrap(),
            first(&o, "watchRoom").unwrap(),
        )
    }

    fn join(&self, account: &str, group: &str) {
        self.members
            .borrow_mut()
            .entry(account.into())
            .or_default()
            .insert(group.into());
    }

    fn leave(&self, account: &str, group: &str) {
        self.members
            .borrow_mut()
            .entry(account.into())
            .or_default()
            .remove(group);
    }

    /// The room an order names: an id, or the name of a room of this module.
    fn room_named(&self, room: &str) -> String {
        match room {
            "tasks" => ROOM_TASKS.into(),
            "tasks-trays" => ROOM_TRAYS.into(),
            other => other.into(),
        }
    }
}

/// A kernel with rooms: `root` with the module's rooms `tasks` and `tasks-trays` and the rooms
/// `r1` and `r2`; the module's profiles as the specification gives them; the carrier
/// `tasks:system`, a `worker` and a `reader` assigned at `root`; accounts `h`, `e`, `m`, `n` and a
/// group `g`, readable for everyone.
fn world() -> Kernel {
    let task_types = vec![TASK, DEADLINE];
    let mut k = Kernel {
        world: true,
        ..Kernel::default()
    };
    k.profiles = [
        (
            "reader",
            vec![
                (vec!["read"], task_types.clone()),
                (vec!["read"], vec![OPEN, ESCALATION]),
            ],
        ),
        (
            "writer",
            vec![
                (vec!["read", "write"], task_types.clone()),
                (vec!["read", "write"], vec![OPEN, ESCALATION]),
            ],
        ),
        (
            // as module.ts declares it: `delete` only at the module's rooms (`deleter` below)
            "worker",
            vec![
                (vec!["read", "write", "create"], task_types.clone()),
                (vec!["read", "write"], vec![OPEN, ESCALATION]),
            ],
        ),
        (
            // `delete` of the worker at `tasks` and of the module's account at `tasks` and
            // `tasks-trays`: on the room alone (`*`), and typed on the module's types for detaching
            "deleter",
            vec![(vec!["delete"], vec![TASK, DEADLINE, OPEN, ESCALATION, "*"])],
        ),
        (
            "freezer",
            vec![(vec!["freeze"], vec![TASK, DEADLINE, ESCALATION])],
        ),
        (
            "assignee",
            vec![
                (vec!["read", "write"], task_types.clone()),
                (vec!["read", "write"], vec![OPEN, ESCALATION]),
            ],
        ),
        (
            "escalation",
            vec![
                (vec!["read"], task_types.clone()),
                (vec!["read"], vec![OPEN, ESCALATION]),
            ],
        ),
        (
            "absenceOwner",
            vec![(vec!["read", "create", "write", "delete"], vec![ABSENCE])],
        ),
        (
            "deputy",
            vec![
                (vec!["read"], task_types.clone()),
                (vec!["read"], vec![OPEN, ESCALATION, ABSENCE]),
            ],
        ),
        (
            "accounts",
            vec![(vec!["read"], vec![HOLDER, GROUP, PROFILE])],
        ),
        (
            // as module.ts declares it: `tasks:worker`, reading accounts, creating and deleting the
            // marker and the record anywhere (the tray rights belong to the planned trays);
            // deleting tasks and freezing only at the module's rooms (`deleter`, `freezer`)
            "system",
            vec![
                (vec!["read", "write", "create"], task_types.clone()),
                (
                    vec!["read", "write", "create", "delete"],
                    vec![OPEN, ESCALATION],
                ),
                (vec!["read"], vec![HOLDER, "base:Registered"]),
                (
                    vec!["read"],
                    vec![
                        "base:Account",
                        ACCOUNT,
                        "base:AgentAccount",
                        "base:DroneAccount",
                        GROUP,
                        "base:Delegation",
                    ],
                ),
                (vec!["read", "write", "create", "delete"], vec![TRAY]),
                // the checks find absences wherever they lie
                (vec!["read"], vec![ABSENCE]),
            ],
        ),
        (
            // as module.ts declares it at `tasks-trays`: rooms (a task tray is a folder too),
            // placing for the rules, seating, the absences, and deleting on the room alone
            "trays",
            vec![
                (vec!["place"], vec!["*"]),
                (vec!["read", "create"], vec![ROOM, FOLDER]),
                (vec!["grant"], vec![MEMBERSHIP]),
                (vec!["read", "create", "write"], vec![ABSENCE]),
                (vec!["delete"], vec!["*"]),
            ],
        ),
    ]
    .into();
    k.required = [(TRAY, vec![TRAY_SINCE])].into();
    k.add_room(ROOT, "root", None);
    k.add_room(ROOM_TASKS, "tasks", Some(ROOT));
    k.add_room(ROOM_TRAYS, "tasks-trays", Some(ROOT));
    k.add_room("r1", "r1", Some(ROOT));
    k.add_room("r2", "r2", Some(ROOT));
    k.assign(SYSTEM, "system", ROOT);
    k.assign(SYSTEM, "trays", ROOM_TRAYS);
    k.assign("worker", "worker", ROOT);
    for room in [ROOM_TASKS, ROOM_TRAYS] {
        k.assign(SYSTEM, "deleter", room);
        k.assign(SYSTEM, "freezer", room);
    }
    // workers delete only at `tasks`, never in the trays
    k.assign("worker", "deleter", ROOM_TASKS);
    k.assign("reader", "reader", ROOT);
    k.assign(EVERYONE, "accounts", ROOT);
    for h in ["h", "e", "m", "n"] {
        k.add_holder(h, false);
    }
    k.add_holder("g", true);
    for p in ["tasks:assignee", "tasks:escalation"] {
        k.objects.borrow_mut().insert(p.into(), json!({ "id": p, "parts": [{ "type": PROFILE, "attributes": {} }], "references": {}, "_version": 1 }));
        k.placements
            .borrow_mut()
            .insert(p.into(), vec![(ROOT.to_string(), String::new())]);
    }
    k
}

/// Runs an operation of the module by name, as the component's dispatcher does.
/// One call of module code: a frame of its own, with its own local names.
fn dispatch(h: &As, op: &str, params: &Value) -> Result<Value, String> {
    let outer = h.k.frame_refs.replace(Some(HashSet::new()));
    let out = dispatch_frame(h, op, params);
    *h.k.frame_refs.borrow_mut() = outer;
    out
}

fn dispatch_frame(h: &As, op: &str, params: &Value) -> Result<Value, String> {
    match op {
        "complete" => complete(h, params),
        "onTaskStep" => on_task_step(h, params),
        "checkTasks" => check_tasks(h, params),
        "escalate" => escalate(h),
        "freezeClosed" => freeze_closed(h),
        "onTaskDelete" => on_task_delete(h, params),
        "advance" => advance(h, params),
        "adoptSeries" => adopt_series(h, params),
        "onSeriesStart" => on_series_start(h, params),
        "onSeriesEnd" => on_series_end(h, params),
        "unlinkRoleSeries" => unlink_role_series(h, params),
        "markOpenTasks" => mark_open_tasks(h, params),
        "migrateEscalations" => migrate_escalations_hook(h, params),
        "ensureTray" => ensure_tray_hook(h, params),
        "setUpTrays" => set_up_trays(h, params),
        "trayForAccount" => tray_for_account(h, params),
        "onAbsence" => on_absence(h, params),
        "syncDeputies" => sync_deputies(h),
        "repairTrays" => repair_trays(h),
        other => panic!("no dispatch for {other}"),
    }
}

impl<'a> As<'a> {
    /// `impersonate`: a handle acting as the module's carrier, only inside an operation that names
    /// it. Used by the trait's `as_carrier`.
    fn carrier(&self, name: &str) -> Result<As<'a>, String> {
        if !self.ctx.impersonates || name != "system" {
            return Err(json!({ "error_id": "module.impersonate_denied", "params": { "op": self.ctx.op, "carrier": name } }).to_string());
        }
        Ok(As {
            k: self.k,
            who: SYSTEM,
            ctx: self.ctx,
        })
    }

    /// One call of `order`: applied completely or not at all.
    fn order_once(&self, request: &Value) -> Result<Value, String> {
        let (ops, expect) = match request {
            Value::Array(_) => (request.clone(), Map::new()),
            _ => (
                request["ops"].clone(),
                request["expectVersions"]
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            ),
        };
        for (id, v) in &expect {
            if self.k.objects.borrow().get(id).map(|o| &o["_version"]) != Some(v) {
                return Err(kernel_error("version.changed"));
            }
        }
        self.k.log.borrow_mut().push((self.who, ops.clone()));
        // another order attached the tray first: it is there, and this attach fails
        let meanwhile = self.k.attach_meanwhile.borrow().clone();
        if let Some(h) = meanwhile.filter(|h| {
            ops.as_array()
                .unwrap()
                .iter()
                .any(|op| op["op"] == "attach" && op["id"] == h.as_str())
        }) {
            *self.k.attach_meanwhile.borrow_mut() = None;
            self.k.give_tray(&h);
        }
        for op in ops.as_array().unwrap() {
            // like the kernel: a write-protected object refuses being written; a link or an unlink
            // writes the object at the datum end only (for an unlink at a lookup end, each linked
            // object), seating and creating write the room
            for written in self.k.written_by(op) {
                let room = self.k.protected.borrow().get(&written).cloned();
                if let Some(room) = room {
                    return Err(json!({ "error_id": "room.protected", "status": 403,
                        "params": { "room": room, "art": "write", "id": written } })
                    .to_string());
                }
            }
            for key in ["id", "from"] {
                if let Some(e) = op[key].as_str().and_then(|id| self.k.refuse.get(id)) {
                    if self.k.refuse_anonymous {
                        return Err(json!({ "error_id": e, "params": {} }).to_string());
                    }
                    return Err(json!({ "error_id": e, "params": { "id": op[key] } }).to_string());
                }
            }
        }
        // one call is applied completely or not at all
        let objects = self.k.objects.borrow().clone();
        let placements = self.k.placements.borrow().clone();
        let assignments = self.k.assignments.borrow().clone();
        let out = self.apply(&ops).and_then(|created| {
            self.k.sync_assignments();
            // a tray without its rooms: the placement rules find no target
            if self.k.world
                && self.k.objects.borrow().values().any(|o| {
                    part(o, TRAY).is_some()
                        && (first(o, "taskRoom").is_none() || first(o, "watchRoom").is_none())
                })
            {
                return Err(kernel_error("placement.no_target"));
            }
            self.link_hooks(&ops, &created)?;
            if self.k.rules_on_attach
                && ops
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|op| op["op"] == "attach")
            {
                self.k.apply_rules();
            }
            Ok(created)
        });
        if out.is_err() {
            *self.k.objects.borrow_mut() = objects;
            *self.k.placements.borrow_mut() = placements;
            *self.k.assignments.borrow_mut() = assignments;
        }
        out
    }

    /// An order of transaction `tx`, as the kernel runs it: on the state the transaction sees, with
    /// the hooks it sets off. What it writes stays with the transaction; an error aborts the
    /// transaction unless it is a temporary conflict, which leaves nothing of the order.
    fn tx_order(&self, tx: &str, ops: &Value) -> Result<Value, String> {
        let k = self.k;
        let t = k.open_tx(self.who, tx)?;
        k.clock.set(k.clock.get() + k.tx_order_ms);
        if k.refuse_tx_hooks && !k.no_task_hooks {
            k.txs.borrow_mut().get_mut(tx).unwrap().state = "aborted";
            return Err(upgrade_pending());
        }
        // rooms, assignments and memberships are not written in a transaction yet: deleting a
        // room ends its assignments, seating writes a membership, a new room its tree
        if ops.as_array().into_iter().flatten().any(|op| {
            (op["op"] == "delete" && op["id"].as_str().is_some_and(|id| k.is_room(id)))
                || op["op"] == "seat"
                || op["op"] == "unseat"
                || (op["op"] == "create" && op["types"].get(ROOM).is_some())
        }) {
            k.txs.borrow_mut().get_mut(tx).unwrap().state = "aborted";
            return Err(kernel_error("tx.unsupported"));
        }
        let before = t.objects.clone();
        let (out, after) = k.in_tx(tx, &t, || self.order_once(ops));
        let mut txs = k.txs.borrow_mut();
        let entry = txs.get_mut(tx).unwrap();
        match out {
            Ok(v) => {
                let mut written = entry.written.clone();
                for id in before.keys().chain(after.objects.keys()) {
                    if before.get(id) != after.objects.get(id) {
                        written.insert(id.clone());
                    }
                }
                let max = if k.tx_objects_max == 0 {
                    100_000
                } else {
                    k.tx_objects_max
                };
                if written.len() > max {
                    entry.state = "aborted";
                    return Err(json!({ "error_id": "tx.too_large", "status": 409, "params": { "max": max, "objects": written.len() } }).to_string());
                }
                *entry = after;
                entry.written = written;
                Ok(v)
            }
            Err(e) => {
                if !TEMPORARY
                    .iter()
                    .any(|t| error_id(&e).as_deref() == Some(*t))
                {
                    entry.state = "aborted";
                }
                Err(e)
            }
        }
    }

    /// Notes for `checkTasks` what the order call did to tasks: objects that carry `tasks:Task`
    /// before or after it. `before` is the state before the call.
    fn record_changes(&self, ops: &Value, created: &Value, before: &BTreeMap<String, Value>) {
        let k = self.k;
        let local = |v: &Value| -> String {
            let s = v.as_str().unwrap_or_default();
            created[s].as_str().unwrap_or(s).to_string()
        };
        let task_now = |id: &str| {
            k.objects
                .borrow()
                .get(id)
                .is_some_and(|o| part(o, TASK).is_some())
        };
        let task_before = |id: &str| before.get(id).is_some_and(|o| part(o, TASK).is_some());
        let mut changed = k.changed.borrow_mut();
        let who = self.who;
        let mut note = |id: &str, kind: &'static str| -> Option<String> {
            changed.entry(id.to_string()).or_default().add(kind, who);
            Some(id.to_string())
        };
        let mut types: Vec<(String, &'static str, String)> = vec![];
        let mut deleted: Vec<String> = vec![];
        for op in ops.as_array().unwrap() {
            match op["op"].as_str().unwrap() {
                "create" => {
                    let id = local(&op["ref"]);
                    if task_now(&id) {
                        note(&id, "create");
                    }
                }
                "clone" => {
                    for (id, _, _) in k.clones.borrow().iter() {
                        if task_now(id) {
                            note(id, "create");
                        }
                    }
                }
                "update" | "unlink" => {
                    let id = local(&op["id"]);
                    if task_now(&id) {
                        note(
                            &id,
                            if op["op"] == "update" {
                                "update"
                            } else {
                                "unlink"
                            },
                        );
                    }
                }
                "attach" | "detach" => {
                    let id = local(&op["id"]);
                    if task_now(&id) || task_before(&id) {
                        let kind = if op["op"] == "attach" {
                            "attach"
                        } else {
                            "detach"
                        };
                        note(&id, kind);
                        types.push((id, kind, op["type"].as_str().unwrap().to_string()));
                    }
                }
                "link" => {
                    let (from, to) = (local(&op["from"]), local(&op["to"]));
                    for id in [&from, &to] {
                        if task_now(id) {
                            note(id, "link");
                        }
                    }
                    if op["reference"] == "tasks:Task.parent" && task_now(&to) {
                        note(&to, "part");
                    }
                }
                "delete" => {
                    let id = local(&op["id"]);
                    if task_before(&id) {
                        note(&id, "delete");
                        deleted.push(id);
                    }
                }
                _ => {}
            }
        }
        for (id, kind, t) in types {
            let entry = changed.get_mut(&id).unwrap();
            if kind == "attach" {
                entry.attached.push(t);
            } else {
                entry.detached.push(t);
            }
        }
        for id in deleted {
            changed.get_mut(&id).unwrap().deleted = true;
        }
    }

    /// Runs the object hook `onTaskStep` after each step of the order call that it is declared for,
    /// in the identity of the call, as the kernel does: `create` (also for attaching `tasks:Task`),
    /// `update`, `attach` and `detach` of any type of a task's object, and a link of
    /// `tasks:Task.parent` at both ends. What the hook writes runs the hooks again, up to depth 16.
    fn task_hooks(
        &self,
        ops: &Value,
        created: &Value,
        before: &BTreeMap<String, Value>,
    ) -> Result<(), String> {
        let k = self.k;
        if k.no_task_hooks {
            return Ok(());
        }
        let local = |v: &Value| -> String {
            let s = v.as_str().unwrap_or_default();
            created[s].as_str().unwrap_or(s).to_string()
        };
        let task_now = |id: &str| {
            k.objects
                .borrow()
                .get(id)
                .is_some_and(|o| part(o, TASK).is_some())
        };
        let task_before = |id: &str| before.get(id).is_some_and(|o| part(o, TASK).is_some());
        let mut calls: Vec<Value> = vec![];
        let hook = |on: &str, id: &str, extra: Value| {
            let mut p = json!({ "phase": "after", "on": on, "type": TASK, "id": id, "op": "tasks:onTaskStep" });
            for (key, v) in extra.as_object().unwrap() {
                p[key] = v.clone();
            }
            p
        };
        for op in ops.as_array().unwrap() {
            match op["op"].as_str().unwrap() {
                "create" if op["types"].get(TASK).is_some() => {
                    let id = local(&op["ref"]);
                    calls.push(hook(
                        "create",
                        &id,
                        json!({ "op": { "op": "create", "types": op["types"] } }),
                    ));
                }
                // the create hooks of every object of the clone, with the values taken over and
                // the object's own source
                "clone" => {
                    for (id, src, types) in k.clones.borrow().iter() {
                        if types.get(TASK).is_some() {
                            calls.push(hook(
                                "create",
                                id,
                                json!({ "op": { "op": "create", "types": types }, "clonedFrom": src }),
                            ));
                        }
                    }
                }
                "update" => {
                    let id = local(&op["id"]);
                    if task_now(&id) {
                        let mut o = op.clone();
                        o["id"] = json!(id);
                        calls.push(hook("update", &id, json!({ "op": o })));
                    }
                }
                "attach" => {
                    let id = local(&op["id"]);
                    let t = op["type"].as_str().unwrap();
                    if t == TASK {
                        let values = op.get("values").cloned().unwrap_or(json!({}));
                        calls.push(hook("create", &id, json!({ "op": { "op": "attach", "id": id, "types": { TASK: values } } })));
                    }
                    if task_now(&id) || task_before(&id) {
                        calls.push(hook("attach", &id, json!({ "typeName": t, "op": op })));
                    }
                }
                "detach" => {
                    let id = local(&op["id"]);
                    let t = op["type"].as_str().unwrap();
                    if t == TASK || task_before(&id) {
                        calls.push(hook("detach", &id, json!({ "typeName": t, "op": op })));
                    }
                }
                "link" if op["reference"] == "tasks:Task.parent" => {
                    let (from, to) = (local(&op["from"]), local(&op["to"]));
                    calls.push(hook("link", &from, json!({ "end": "parent", "other": to, "reference": op["reference"], "op": op })));
                    calls.push(hook("link", &to, json!({ "end": "subtasks", "other": from, "reference": op["reference"], "op": op })));
                }
                _ => {}
            }
        }
        for params in calls {
            let depth = k.depth.get() + 1;
            if depth > 16 {
                return Err(json!({ "error_id": "module.depth", "status": 400 }).to_string());
            }
            k.depth.set(depth);
            let out = dispatch(
                &k.handle(self.who, declared("onTaskStep")),
                "onTaskStep",
                &params,
            );
            k.depth.set(depth - 1);
            out?;
        }
        Ok(())
    }

    /// Runs the hook `ensureTray` after every link of `assignees` or `escalateTo` in the identity of
    /// the order, as the kernel does for hooks on `link`.
    fn link_hooks(&self, ops: &Value, created: &Value) -> Result<(), String> {
        if !self.k.hooks {
            return Ok(());
        }
        if self.k.rules_on_attach {
            self.k.apply_rules();
        }
        let local = |v: &Value| -> String {
            let s = v.as_str().unwrap();
            created[s].as_str().unwrap_or(s).to_string()
        };
        for op in ops
            .as_array()
            .unwrap()
            .iter()
            .filter(|op| op["op"] == "link")
        {
            let reference = op["reference"].as_str().unwrap();
            let Some(end) = reference
                .strip_prefix("tasks:Task.")
                .filter(|e| ["assignees", "escalateTo"].contains(e))
            else {
                continue;
            };
            let params = json!({ "phase": "after", "on": "link", "type": TASK, "id": local(&op["from"]), "end": end, "other": local(&op["to"]), "reference": reference, "op": "tasks:ensureTray" });
            dispatch(
                &self.k.handle(self.who, declared("ensureTray")),
                "ensureTray",
                &params,
            )?;
        }
        Ok(())
    }

    /// Checks of a write on an existing object: read, frozen, write, a lock of someone else.
    fn check_write(&self, id: &str) -> Result<(), String> {
        self.check_write_type(id, None)
    }

    /// Checks of deleting an object: as a write, but with `delete` on every explicit type it
    /// carries, as the kernel asks (`@movesWithHost` spares only `place` and `remove`).
    fn check_delete(&self, id: &str) -> Result<(), String> {
        let k = self.k;
        if !k.world {
            return self.check_write(id);
        }
        if !k.objects.borrow().contains_key(id) || !k.can(self.who, "read", id, None) {
            return Err(not_found());
        }
        // a frozen object is deleted as a whole, as any other; a part of a frozen whole is not
        // deleted on its own
        if k.part_of_frozen_whole(id) {
            return Err(json!({ "error_id": "object.frozen", "params": { "id": id } }).to_string());
        }
        if !k.can(self.who, "delete", id, None) {
            return Err(json!({ "error_id": "rights.denied", "params": { "id": id } }).to_string());
        }
        if k.refs_block_delete {
            let objects = k.objects.borrow();
            let by = objects
                .iter()
                .find(|(other, o)| other.as_str() != id && Kernel::protects(o, id));
            if let Some((by, _)) = by {
                return Err(json!({ "error_id": "object.referenced", "status": 409, "params": { "id": id, "by": by } }).to_string());
            }
        }
        Ok(())
    }

    /// As `check_write`, with write needed only on type `t` when given (an end of that type); the
    /// ends of an assignment need `grant`.
    fn check_write_type(&self, id: &str, t: Option<&str>) -> Result<(), String> {
        let k = self.k;
        // whoever may grant an assignment reaches it without reading it
        let reaches = k.can(self.who, "read", id, None)
            || (t == Some(ASSIGNMENT) && k.can(self.who, "grant", id, t));
        if !k.objects.borrow().contains_key(id) || !reaches {
            return Err(not_found());
        }
        if k.objects.borrow()[id]["frozen"] == json!(true) {
            return Err(json!({ "error_id": "object.frozen", "params": { "id": id } }).to_string());
        }
        let art = if t == Some(ASSIGNMENT) {
            "grant"
        } else {
            "write"
        };
        if k.world && !k.can(self.who, art, id, t) {
            return Err(json!({ "error_id": "rights.denied", "params": { "id": id } }).to_string());
        }
        if k.tx_locked(id)
            || k.locks
                .borrow()
                .iter()
                .any(|(o, holder, mode)| o == id && *holder != self.who && *mode != "delete")
        {
            return Err(
                json!({ "error_id": "lock.held", "status": 409, "params": { "id": id } })
                    .to_string(),
            );
        }
        Ok(())
    }

    fn apply(&self, ops: &Value) -> Result<Value, String> {
        let k = self.k;
        let mut created = Map::new();
        let mut detached: Vec<(String, String)> = vec![];
        for op in ops.as_array().unwrap() {
            // the module's task hooks run after each operation, on the state it left
            let before = (!k.no_task_hooks).then(|| k.objects.borrow().clone());
            if before.is_some() {
                self.before_hooks(op, &created)?;
            }
            self.apply_one(op, &mut created, &mut detached)?;
            if let Some(before) = before {
                let done = Value::Object(created.clone());
                let one = json!([op]);
                self.record_changes(&one, &done, &before);
                self.task_hooks(&one, &done, &before)?;
                // the hook after deleting a task, in the identity of the order
                if op["op"] == "delete"
                    && let Some(id) = op["id"].as_str()
                    && before.get(id).is_some_and(|o| part(o, TASK).is_some())
                {
                    let params = json!({ "phase": "after", "on": "delete", "type": TASK, "id": id, "op": { "op": "delete", "id": id } });
                    dispatch(
                        &k.handle(self.who, declared("onTaskDelete")),
                        "onTaskDelete",
                        &params,
                    )?;
                }
            }
        }
        self.check_detached(&detached)?;
        Ok(Value::Object(created))
    }

    /// Runs `onTaskStep` in phase `before` of an update of a task and of detaching `tasks:Task`, as
    /// declared in `module.ts`: in
    /// the identity of the order, on the state before the operation; it only reads and may refuse.
    fn before_hooks(&self, op: &Value, created: &Map<String, Value>) -> Result<(), String> {
        let k = self.k;
        let on = match op["op"].as_str() {
            Some("update") => "update",
            Some("detach") if op["type"] == TASK => "detach",
            Some("delete") => "delete",
            _ => return Ok(()),
        };
        let id = op["id"].as_str().unwrap_or_default();
        let id = created
            .get(id)
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_string();
        if !k
            .objects
            .borrow()
            .get(&id)
            .is_some_and(|o| part(o, TASK).is_some())
        {
            return Ok(());
        }
        let mut o = op.clone();
        o["id"] = json!(id);
        if on == "delete" {
            // the hook before deleting an object that carries a task, in the identity of the order
            let params =
                json!({ "phase": "before", "on": "delete", "type": TASK, "id": id, "op": o });
            return dispatch(
                &k.handle(self.who, declared("onTaskDelete")),
                "onTaskDelete",
                &params,
            )
            .map(|_| ());
        }
        let mut params = json!({ "phase": "before", "on": on, "type": TASK, "id": id, "op": o });
        if on == "detach" {
            params["typeName"] = json!(TASK);
        }
        dispatch(
            &k.handle(self.who, declared("onTaskStep")),
            "onTaskStep",
            &params,
        )
        .map(|_| ())
    }

    /// One operation of an order call.
    fn apply_one(
        &self,
        op: &Value,
        created: &mut Map<String, Value>,
        detached: &mut Vec<(String, String)>,
    ) -> Result<(), String> {
        let k = self.k;
        let resolve = |created: &Map<String, Value>, v: &Value| -> String {
            let s = v.as_str().unwrap();
            created
                .get(s)
                .and_then(Value::as_str)
                .unwrap_or(s)
                .to_string()
        };
        {
            match op["op"].as_str().unwrap() {
                "update" => {
                    let id = op["id"].as_str().unwrap();
                    // assumed: the kernel asks write on each type the update writes, not on every
                    // type of the object (`may(id, "write@ns:Type")` answers for one of them)
                    for t in op["types"].as_object().unwrap().keys() {
                        self.check_write_type(id, Some(t))?;
                    }
                    let mut objects = k.objects.borrow_mut();
                    let o = objects.get_mut(id).ok_or_else(not_found)?;
                    for (t, values) in op["types"].as_object().unwrap() {
                        Kernel::set_part(o, t, values.as_object().unwrap());
                    }
                    Kernel::bump(o);
                }
                "create" => {
                    if let (Some(l), Some(used)) =
                        (op["ref"].as_str(), k.frame_refs.borrow_mut().as_mut())
                        && !used.insert(l.to_string())
                    {
                        return Err(kernel_error("order.duplicate_ref"));
                    }
                    let room = op["room"].as_str().map(|r| {
                        created
                            .get(r)
                            .and_then(Value::as_str)
                            .map(String::from)
                            .unwrap_or_else(|| k.room_named(r))
                    });
                    let types: Vec<String> =
                        op["types"].as_object().unwrap().keys().cloned().collect();
                    // an assignment needs `grant` where it acts
                    let art = |t: &String| if t == ASSIGNMENT { "grant" } else { "create" };
                    let allowed = if k.world {
                        room.as_ref().is_some_and(|r| {
                            types
                                .iter()
                                .all(|t| k.granted(self.who, art(t), t, std::slice::from_ref(r)))
                        })
                    } else {
                        k.creators.contains(self.who)
                    };
                    if !allowed {
                        return Err(kernel_error("rights.denied"));
                    }
                    // a room of a kind: only the kinds of this module, with a folder where the kind
                    // has one
                    if let Some(kind) = op["types"][ROOM]["kind"].as_str() {
                        if ![TRAY_KIND, WATCH_KIND].contains(&kind) {
                            return Err(kernel_error("room.kind_foreign"));
                        }
                        if kind == TRAY_KIND && !types.iter().any(|t| t == FOLDER) {
                            return Err(kernel_error("room.kind_needs_folder"));
                        }
                    }
                    *k.created.borrow_mut() += 1;
                    let id = format!("new-{}", k.created.borrow());
                    let parts: Vec<Value> = op["types"]
                        .as_object()
                        .unwrap()
                        .iter()
                        .map(|(t, a)| json!({ "type": t, "attributes": a }))
                        .collect();
                    let mut o =
                        json!({ "id": id, "parts": parts, "references": {}, "_version": 1 });
                    if k.world && types.iter().any(|t| t == ROOM) {
                        // a room lies in no room; it hangs below its parent
                        o["references"]["parent"] = json!([room.clone().unwrap()]);
                    } else if k.world {
                        k.placements
                            .borrow_mut()
                            .insert(id.clone(), vec![(room.clone().unwrap(), String::new())]);
                    } else {
                        o["room"] = op["room"].clone();
                    }
                    k.objects.borrow_mut().insert(id.clone(), o);
                    k.origin.borrow_mut().insert(id.clone(), types.clone());
                    created.insert(op["ref"].as_str().unwrap().to_string(), json!(id));
                }
                "clone" => {
                    // `{"op": "clone", "id", "ref", "room"?}`, as the kernel documents it
                    let src = resolve(created, &op["id"]);
                    if !k.objects.borrow().contains_key(&src)
                        || !k.can(self.who, "read", &src, None)
                    {
                        return Err(not_found());
                    }
                    let room = op["room"].as_str().map(|r| {
                        created
                            .get(r)
                            .and_then(Value::as_str)
                            .map(String::from)
                            .unwrap_or_else(|| k.room_named(r))
                    });
                    let mut made = vec![];
                    let id = self.clone_one(&src, room.as_deref(), None, &mut made)?;
                    created.insert(op["ref"].as_str().unwrap().to_string(), json!(id));
                    *k.clones.borrow_mut() = made;
                }
                "link" => {
                    let end = op["reference"]
                        .as_str()
                        .unwrap()
                        .rsplit('.')
                        .next()
                        .unwrap()
                        .to_string();
                    let (from, to) = (resolve(created, &op["from"]), resolve(created, &op["to"]));
                    if !k.objects.borrow().contains_key(&to) || !k.can(self.who, "read", &to, None)
                    {
                        return Err(kernel_error("rights.denied"));
                    }
                    let owner = op["reference"]
                        .as_str()
                        .unwrap()
                        .rsplit_once('.')
                        .map(|(t, _)| t.to_string());
                    self.check_write_type(&from, owner.as_deref())?;
                    // a part is hung under its whole only with write on the whole's type
                    if end == "parent" {
                        self.check_write_type(&to, Some(TASK))?;
                    }
                    let mut objects = k.objects.borrow_mut();
                    let o = objects.get_mut(&from).ok_or_else(not_found)?;
                    o["references"]
                        .as_object_mut()
                        .unwrap()
                        .entry(end)
                        .or_insert(json!([]))
                        .as_array_mut()
                        .unwrap()
                        .push(json!(to));
                    Kernel::bump(o);
                }
                "unlink" if op["end"] == "currentOf" => {
                    // the end `currentOf` seen from the occurrence: ends `current` of the template
                    let id = op["id"].as_str().unwrap();
                    for o in k.objects.borrow_mut().values_mut() {
                        if let Some(list) = o["references"]
                            .get_mut("current")
                            .and_then(Value::as_array_mut)
                        {
                            let before = list.len();
                            list.retain(|x| x != id);
                            if list.len() != before {
                                o["references"].as_object_mut().unwrap().remove("current");
                                Kernel::bump(o);
                            }
                        }
                    }
                }
                "unlink" => {
                    // `{"op": "unlink", "id", "end", "target"?}`
                    let id = op["id"].as_str().unwrap();
                    let end = op["end"].as_str().unwrap();
                    // an end a type declares needs write on that type only
                    let owner = [TRAY, TASK]
                        .into_iter()
                        .find(|t| held_ends(t).contains(&end));
                    self.check_write_type(id, owner)?;
                    let mut objects = k.objects.borrow_mut();
                    let o = objects.get_mut(id).ok_or_else(not_found)?;
                    if let Some(list) = o["references"].get_mut(end).and_then(Value::as_array_mut) {
                        match op["target"].as_str() {
                            Some(t) => list.retain(|x| x != t),
                            None => list.clear(),
                        }
                    }
                    Kernel::bump(o);
                }
                "seat" | "unseat" => {
                    // `{"op": "seat" | "unseat", "room", "seat", "holder"}`: seats of this module
                    // are filled only by its carrier from its code (`fill: "operation"`), with
                    // `grant` on memberships at the room and the seat's profiles held itself
                    let room = resolve(created, &op["room"]);
                    let holder = resolve(created, &op["holder"]);
                    let seat = op["seat"].as_str().unwrap();
                    let Some(profiles) = k
                        .kind_of(&room)
                        .and_then(|kind| Kernel::seat_profiles(&kind, seat))
                    else {
                        return Err(kernel_error("seat.unknown"));
                    };
                    if self.who != SYSTEM || self.ctx.op.is_empty() {
                        return Err(kernel_error("seat.operation_only"));
                    }
                    if !k.granted(self.who, "grant", MEMBERSHIP, std::slice::from_ref(&room)) {
                        return Err(kernel_error("rights.denied"));
                    }
                    let Some(h) = k.objects.borrow().get(&holder).cloned() else {
                        return Err(not_found());
                    };
                    if is_delegated(&h) {
                        return Err(kernel_error("seat.holder_invalid"));
                    }
                    let sits = k.seated(&room, seat).contains(&holder);
                    // from 0.13.0-beta.6 on: a deactivated account takes no seat it does not
                    // hold yet; one it holds stays
                    if op["op"] == "seat" && !sits && is_deactivated(&h) {
                        return Err(json!({ "error_id": "seat.holder_invalid",
                            "params": { "holder": holder, "reason": "deactivated" } })
                        .to_string());
                    }
                    if op["op"] == "seat" {
                        k.seat_group(&room, seat);
                        if !sits {
                            for p in profiles {
                                k.assign(&holder, p, &room);
                            }
                        }
                    } else {
                        if !sits {
                            return Err(kernel_error("seat.not_holder"));
                        }
                        k.assignments.borrow_mut().retain(|(h, p, r)| {
                            !(h == &holder && r == &room && profiles.contains(p))
                        });
                    }
                }
                "place" => {
                    // `place` needs read on the object: without it the object is not found
                    let id = op["id"].as_str().unwrap();
                    let room = k.room_named(op["room"].as_str().unwrap());
                    if !k.can(self.who, "read", id, None) {
                        return Err(not_found());
                    }
                    // the marker moves with its task (`@movesWithHost`): no right on it is asked
                    let types: Vec<String> = k.obj(id)["parts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|p| p["type"].as_str().unwrap().to_string())
                        .filter(|t| t != OPEN)
                        .collect();
                    if !types
                        .iter()
                        .all(|t| k.granted(self.who, "place", t, std::slice::from_ref(&room)))
                    {
                        return Err(kernel_error("rights.denied"));
                    }
                    k.placements
                        .borrow_mut()
                        .entry(id.into())
                        .or_default()
                        .push((room, String::new()));
                }
                "attach" => {
                    // `{"op": "attach", "id", "type", "values"?}`: needs create on the type where the
                    // host lies, no write on the host
                    let id = op["id"].as_str().unwrap();
                    let t = op["type"].as_str().unwrap();
                    if !k.can(self.who, "read", id, None) {
                        return Err(not_found());
                    }
                    if part(&k.obj(id), t).is_some() {
                        return Err(json!({ "error_id": "type.already_attached", "status": 409, "params": { "id": id, "type": t } }).to_string());
                    }
                    // attaching writes the object: someone else's lock stops it
                    if k.tx_locked(id)
                        || k.locks.borrow().iter().any(|(o, holder, mode)| {
                            o == id && *holder != self.who && *mode != "delete"
                        })
                    {
                        return Err(json!({ "error_id": "lock.held", "status": 409, "params": { "id": id } }).to_string());
                    }
                    // without rooms the module's carrier and the creators may attach
                    let allowed = if k.world {
                        k.granted(self.who, "create", t, &k.rooms_of(id))
                    } else {
                        self.who == SYSTEM || k.creators.contains(self.who)
                    };
                    if !allowed {
                        return Err(kernel_error("rights.denied"));
                    }
                    for a in k.required.get(t).into_iter().flatten() {
                        if op["values"][*a].is_null() {
                            return Err(json!({ "error_id": "value.required", "status": 422, "params": { "type": t, "attribute": a } }).to_string());
                        }
                    }
                    let mut objects = k.objects.borrow_mut();
                    let o = objects.get_mut(id).unwrap();
                    o["parts"].as_array_mut().unwrap().push(json!({ "type": t, "attributes": op.get("values").cloned().unwrap_or(json!({})) }));
                    Kernel::bump(o);
                }
                "detach" => {
                    // `{"op": "detach", "id", "type"}`: the part goes; the ends it declares must
                    // be unlinked by the end of the order (checked below)
                    let id = op["id"].as_str().unwrap();
                    let t = op["type"].as_str().unwrap();
                    self.check_write_type(id, Some(t))?;
                    // detaching a type deletes its part: it needs `delete` on the type
                    if k.world && !k.can(self.who, "delete", id, Some(t)) {
                        return Err(kernel_error("rights.denied"));
                    }
                    let mut objects = k.objects.borrow_mut();
                    let o = objects.get_mut(id).unwrap();
                    o["parts"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|p| p["type"] != t);
                    Kernel::bump(o);
                    detached.push((id.to_string(), t.to_string()));
                    // a type detached is no longer original, even when attached again
                    let carried: Vec<String> = o["parts"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|p| p["type"].as_str().map(String::from))
                        .collect();
                    let before: Vec<String> =
                        carried.iter().cloned().chain([t.to_string()]).collect();
                    let mut origin = k.origin.borrow_mut();
                    let entry = origin.entry(id.to_string()).or_insert(before);
                    entry.retain(|x| x != t);
                    drop(origin);
                    drop(objects);
                    // detaching re-evaluates the rules for the holder's tasks at once, as attaching does
                    if k.world {
                        k.apply_rules();
                    }
                }
                "freeze" => {
                    // `{"op": "freeze", "id"}`: read, the right `freeze` on each type (without
                    // rooms: write), no lock of someone else, no part held open by the marker
                    let id = op["id"].as_str().unwrap().to_string();
                    if !k.objects.borrow().contains_key(&id) || !k.can(self.who, "read", &id, None)
                    {
                        return Err(not_found());
                    }
                    let art = if k.world { "freeze" } else { "write" };
                    if !k.can(self.who, art, &id, None) {
                        return Err(json!({ "error_id": "rights.denied", "status": 404, "params": { "art": "freeze" } }).to_string());
                    }
                    if k.tx_locked(&id)
                        || k.locks.borrow().iter().any(|(o, holder, mode)| {
                            *o == id && *holder != self.who && *mode != "delete"
                        })
                    {
                        return Err(json!({ "error_id": "lock.held", "status": 409, "params": { "id": id } }).to_string());
                    }
                    if let Some(e) = k.open_part(&id) {
                        return Err(e);
                    }
                    k.freeze(&id);
                    Kernel::bump(k.objects.borrow_mut().get_mut(&id).unwrap());
                }
                "delete" => {
                    // `{"op": "delete", "id"}`: a room only when empty; an assignment ends with it
                    let id = op["id"].as_str().unwrap().to_string();
                    if !k.objects.borrow().contains_key(&id) || !k.can(self.who, "read", &id, None)
                    {
                        return Err(not_found());
                    }
                    let o = k.obj(&id);
                    if part(&o, ROOM).is_some() {
                        if !k.granted(self.who, "delete", ROOM, std::slice::from_ref(&id)) {
                            return Err(kernel_error("rights.denied"));
                        }
                        if !k.room_is_empty(&id) {
                            return Err(json!({ "error_id": "room.not_empty", "status": 409, "params": { "id": id } }).to_string());
                        }
                        // the assignments that lie in the room end with it
                        let inside: Vec<String> = k
                            .placements
                            .borrow()
                            .iter()
                            .filter(|(_, pl)| pl.iter().any(|(r, _)| *r == id))
                            .map(|(o, _)| o.clone())
                            .collect();
                        for o in inside {
                            k.objects.borrow_mut().remove(&o);
                            k.placements.borrow_mut().remove(&o);
                        }
                        k.assignments.borrow_mut().retain(|a| a.2 != id);
                    } else if part(&o, ASSIGNMENT).is_some() {
                        if !k.granted(self.who, "grant", ASSIGNMENT, &k.rooms_of(&id)) {
                            return Err(kernel_error("rights.denied"));
                        }
                        let profile = match first(&o, "profile").as_deref() {
                            Some("tasks:assignee") => "assignee",
                            Some("tasks:escalation") => "escalation",
                            _ => "",
                        };
                        let holder = first(&o, "holder").unwrap_or_default();
                        let rooms = k.rooms_of(&id);
                        k.assignments
                            .borrow_mut()
                            .retain(|a| !(a.0 == holder && a.1 == profile && rooms.contains(&a.2)));
                    } else {
                        self.check_delete(&id)?;
                    }
                    k.deleted_in_order.borrow_mut().push(id.clone());
                    k.objects.borrow_mut().remove(&id);
                    k.placements.borrow_mut().remove(&id);
                    // deleting an object ends its references at both ends (unless the test
                    // models references that protect their target)
                    if k.refs_block_at_end || k.refs_block_delete {
                        k.end_weak_links(&id);
                    } else {
                        for o in k.objects.borrow_mut().values_mut() {
                            if let Some(ends) = o["references"].as_object_mut() {
                                for l in ends.values_mut() {
                                    if let Some(a) = l.as_array_mut() {
                                        a.retain(|x| x != id.as_str());
                                    }
                                }
                            }
                        }
                    }
                }
                other => {
                    return Err(
                        json!({ "error_id": "order.bad_op", "params": { "op": other } })
                            .to_string(),
                    );
                }
            }
        }
        Ok(())
    }

    /// One object of a clone and, below it, its parts (subtasks): the types the caller reads less the
    /// facets marked `@noClone`, less `tasks:Task` (and the ends it holds) when the object carries a
    /// type of another module (`@noClone` on a type that is no facet), the values less the attributes marked so, the ends the source holds
    /// less those marked so, and a link `clonedFrom` to the source. The clone needs `create` on
    /// every type taken over in the target room (without rooms: a creator). A part hangs at the
    /// clone of its whole and lies where it does. Not frozen.
    fn clone_one(
        &self,
        src: &str,
        room: Option<&str>,
        whole: Option<&str>,
        made: &mut Vec<(String, String, Value)>,
    ) -> Result<String, String> {
        let k = self.k;
        if made.len() > MAX_CLONE_PARTS {
            return Err(json!({ "error_id": "clone.too_many_parts", "status": 409, "params": { "max": MAX_CLONE_PARTS } }).to_string());
        }
        let o = k.obj(src);
        let foreign = o["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| !p["type"].as_str().unwrap().starts_with("tasks:"));
        let mut types = Map::new();
        for p in o["parts"].as_array().into_iter().flatten() {
            let t = p["type"].as_str().unwrap();
            if NO_CLONE_TYPES.contains(&t)
                || (foreign && t == TASK)
                || (k.world && !k.can(self.who, "read", src, Some(t)))
            {
                continue;
            }
            let mut values = p["attributes"].as_object().cloned().unwrap_or_default();
            if t == TASK {
                for a in NO_CLONE_ATTRS {
                    values.remove(a);
                }
            }
            types.insert(t.to_string(), Value::Object(values));
        }
        let room = room
            .map(String::from)
            .or_else(|| k.rooms_of(whole.unwrap_or(src)).into_iter().next())
            .unwrap_or_else(|| ROOT.to_string());
        let allowed = if k.world {
            types
                .keys()
                .all(|t| k.granted(self.who, "create", t, std::slice::from_ref(&room)))
        } else {
            k.creators.contains(self.who)
        };
        if !allowed {
            return Err(kernel_error("rights.denied"));
        }
        *k.created.borrow_mut() += 1;
        let id = format!("new-{}", k.created.borrow());
        let mut refs = Map::new();
        for (end, targets) in o["references"].as_object().into_iter().flatten() {
            if !foreign
                && held_ends(TASK).contains(&end.as_str())
                && !NO_CLONE_ENDS.contains(&end.as_str())
            {
                refs.insert(end.clone(), targets.clone());
            }
        }
        if let Some(w) = whole {
            refs.insert("parent".into(), json!([w]));
        }
        refs.insert("clonedFrom".into(), json!([src]));
        let parts: Vec<Value> = types
            .iter()
            .map(|(t, a)| json!({ "type": t, "attributes": a }))
            .collect();
        let mut c = json!({ "id": id, "parts": parts, "references": refs, "_version": 1 });
        if k.world {
            let origin = if whole.is_some() { "whole" } else { "" };
            k.placements
                .borrow_mut()
                .insert(id.clone(), vec![(room.clone(), origin.to_string())]);
        } else {
            c["room"] = json!(room);
        }
        k.objects.borrow_mut().insert(id.clone(), c);
        made.push((id.clone(), src.to_string(), Value::Object(types)));
        let mut subs: Vec<String> = k
            .objects
            .borrow()
            .iter()
            .filter(|(_, x)| first(x, "parent").as_deref() == Some(src))
            .map(|(i, _)| i.clone())
            .filter(|i| !k.world || k.can(self.who, "read", i, None))
            .collect();
        subs.sort();
        for sub in subs {
            self.clone_one(&sub, Some(&room), Some(&id), made)?;
        }
        Ok(id)
    }

    /// Like the kernel: a detached type may leave no live reference it holds behind.
    fn check_detached(&self, detached: &[(String, String)]) -> Result<(), String> {
        let k = self.k;
        for (id, t) in detached {
            let Some(o) = k.objects.borrow().get(id).cloned() else {
                continue;
            };
            if part(&o, t).is_some() {
                continue;
            }
            let lost = held_ends(t).iter().any(|end| {
                o["references"][*end]
                    .as_array()
                    .is_some_and(|a| !a.is_empty())
            });
            if lost {
                return Err(json!({ "error_id": "integrity.violated", "status": 409, "params": { "reason": "reference.type_lost", "id": id, "type": t } }).to_string());
            }
        }
        Ok(())
    }
}

/// The ends a type declares as holder, as far as the test kernel knows them.
fn held_ends(t: &str) -> &'static [&'static str] {
    match t {
        TRAY => &["taskRoom", "watchRoom"],
        TASK => &[
            "assignees",
            "concerns",
            "escalateTo",
            "editor",
            "parent",
            "series",
            "current",
        ],
        _ => &[],
    }
}

impl Host for As<'_> {
    fn get(&self, id: &str) -> Result<Value, String> {
        let k = self.k;
        if k.objects
            .borrow()
            .get(id)
            .is_some_and(|o| part(o, TASK).is_some())
        {
            k.clock.set(k.clock.get() + k.get_ms);
        }
        k.reads.borrow_mut().push((self.who, id.to_string()));
        if !k.can(self.who, "read", id, None) {
            return Err(not_found());
        }
        let mut o = k.objects.borrow().get(id).cloned().ok_or_else(not_found)?;
        if k.world && k.rooms_shape && part(&o, ROOM).is_some() {
            // from kernel 0.12 a room lies in its parent: `rooms` names it, the end goes away
            let parent = o["references"].as_object_mut().unwrap().remove("parent");
            o["rooms"] = parent.unwrap_or(json!([]));
        }
        if k.world && part(&o, ROOM).is_none() {
            // only the parts the identity may read, and the ends of a hidden tray are hidden too
            let parts: Vec<Value> = o["parts"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|p| k.can(self.who, "read", id, p["type"].as_str()))
                .cloned()
                .collect();
            if !parts.iter().any(|p| p["type"] == TRAY) {
                for end in ["taskRoom", "watchRoom"] {
                    o["references"].as_object_mut().unwrap().remove(end);
                }
            }
            o["parts"] = json!(parts);
            // like the kernel: `rooms` lists the rooms the identity may read as rooms, by ID;
            // `room` is the first of them, or empty
            let mut all = k.rooms_of(id);
            all.sort();
            all.dedup();
            let rooms: Vec<String> = all
                .iter()
                .filter(|r| k.sees_room(self.who, r))
                .cloned()
                .collect();
            o["room"] = json!(rooms.first());
            o["rooms"] = json!(rooms);
        }
        // like the kernel: references to objects the identity cannot read are not shown
        if let Some(refs) = o["references"].as_object_mut() {
            for list in refs.values_mut() {
                if let Some(a) = list.as_array_mut() {
                    a.retain(|x| {
                        x.as_str().is_some_and(|x| {
                            if k.world {
                                k.can(self.who, "read", x, None)
                            } else {
                                !k.hidden.get(self.who).is_some_and(|h| h.contains(x))
                            }
                        })
                    });
                }
            }
        }
        if k.freeze_after_get.borrow().as_deref() == Some(id) {
            *k.freeze_after_get.borrow_mut() = None;
            k.freeze(id);
        }
        if let Some(room) = k.protected.borrow().get(id) {
            o["protectedBy"] = json!(room);
        }
        Ok(o)
    }

    /// Stands in for the kernel's `where`. The escalation filters: open, not escalated, marked
    /// `eligible` (the time condition), and for deadlines only those against us. `@held`: tasks
    /// that name a holder; `status.exists()`: all tasks; `traySince.exists()` at `base:Carrier`:
    /// holders with a tray. `@tasks:freezeCandidates`: as `FREEZE_WHERE` declares it. A free filter
    /// that follows a reference end is refused as the kernel refuses it (`follows_reference`); a
    /// named filter alone may follow references. Only what the identity may read.
    fn query(&self, t: &str, filter: &Value) -> Result<Value, String> {
        self.k.clock.set(self.k.clock.get() + self.k.query_ms);
        let limit = filter["limit"].as_u64().unwrap_or(100) as usize;
        let after = filter["after"].as_str().unwrap_or("").to_string();
        let wh = filter["where"].as_str().unwrap_or("").to_string();
        self.k
            .query_log
            .borrow_mut()
            .push((t.to_string(), wh.clone(), filter["after"].clone()));
        if follows_reference(&wh) {
            return Err(
                json!({ "error_id": "query.path_not_allowed", "params": { "where": wh } })
                    .to_string(),
            );
        }
        if self.k.refuse_query == Some(t) {
            return Err(json!({ "error_id": "query.bad_filter", "status": 400,
                "params": { "where": wh } })
            .to_string());
        }
        if let Some(name) = unknown_name(t, &wh) {
            return Err(json!({ "error_id": "path.unknown_step", "status": 400,
                "params": { "type": t, "name": name } })
            .to_string());
        }
        if wh == HELD_FILTER && self.k.no_named_filters {
            // laid out with spaces, as a kernel may answer
            return Err(serde_json::to_string_pretty(
                &json!({ "error_id": "query.filter_unknown", "params": { "where": wh } }),
            )
            .unwrap());
        }
        if wh == format!("{TRAY_SINCE}.exists()") {
            // an attribute of an attached type is no filter on the host
            return Err(
                json!({ "error_id": "path.bad_filter", "params": { "where": wh } }).to_string(),
            );
        }
        if wh == MARK_FILTER && self.k.no_named_filters {
            return Err(
                json!({ "error_id": "query.bad_filter", "params": { "where": wh } }).to_string(),
            );
        }
        let known = [
            "",
            HELD_FILTER,
            ESCALATE_DEADLINES,
            ESCALATE_TASKS,
            MARK_FILTER,
            LEGACY_ESCALATED,
            FREEZE_FILTER,
            ACCOUNTS_WHERE,
            RUNNING_WHERE,
            BEGUN_WHERE,
            EXPIRED_WHERE,
        ]
        .contains(&wh.as_str());
        let today = self.now().date_naive();
        let cutoff = self.now() - Duration::days(FREEZE_AFTER_DAYS);
        if !known {
            return Err(
                json!({ "error_id": "query.bad_filter", "params": { "where": wh } }).to_string(),
            );
        }
        let has = |o: &Value, end: &str| {
            o["references"][end]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        };
        let matches = |o: &Value| -> bool {
            if part(o, t).is_none() {
                return false;
            }
            match wh.as_str() {
                "" => true,
                HELD_FILTER => {
                    part(o, TASK).is_some_and(|t| !is_closed(t))
                        && (has(o, "assignees") || has(o, "escalateTo"))
                }
                ACCOUNTS_WHERE => true,
                RUNNING_WHERE | BEGUN_WHERE | EXPIRED_WHERE => {
                    let a = part(o, ABSENCE).cloned().unwrap_or_default();
                    let (from, until) = (day(a.get("from")), day(a.get("until")));
                    match wh.as_str() {
                        RUNNING_WHERE => {
                            from.is_some_and(|f| f <= today) && until.is_some_and(|u| u >= today)
                        }
                        BEGUN_WHERE => from.is_some_and(|f| f <= today),
                        _ => until.is_some_and(|u| u < today - Duration::days(30)),
                    }
                }
                MARK_FILTER => is_open_attrs(&json!(part(o, TASK).cloned().unwrap_or_default())),
                LEGACY_ESCALATED => {
                    o["frozen"] != json!(true)
                        && part(o, TASK).is_some_and(|t| t.get("escalatedAt").is_some())
                }
                FREEZE_FILTER => {
                    let task = part(o, TASK).cloned().unwrap_or_default();
                    let since = time(task.get("doneAt")).or_else(|| {
                        task.get("doneAt")
                            .is_none()
                            .then(|| time(o.get("created_at")))
                            .flatten()
                    });
                    o["frozen"] != json!(true)
                        && !has(o, "parent")
                        && task.get("role").is_none_or(Value::is_null)
                        && is_closed(&task)
                        && since.is_some_and(|t| t <= cutoff)
                }
                _ => {
                    let task = part(o, TASK).cloned().unwrap_or_default();
                    // `_frozen = false` leaves frozen objects out
                    (!wh.contains("_frozen = false") || o["frozen"] != json!(true))
                        && task.get("status") != Some(&json!("done"))
                        && (!wh.contains("status != 'cancelled'")
                            || task.get("status") != Some(&json!("cancelled")))
                        && task.get("escalatedAt").is_none()
                        && (!wh.contains("escalationAt.empty()") || part(o, ESCALATION).is_none())
                        && task.get("eligible") == Some(&json!(true))
                        && (t != DEADLINE
                            || part(o, DEADLINE).unwrap().get("direction")
                                == Some(&json!("against_us")))
                }
            }
        };
        let candidates: Vec<(String, Value)> = {
            let objects = self.k.objects.borrow();
            let mut c: Vec<(String, Value)> = objects
                .iter()
                .filter(|(id, o)| id.as_str() > after.as_str() && matches(o))
                .map(|(id, o)| (id.clone(), o.clone()))
                .collect();
            c.extend(
                self.k
                    .ghosts
                    .iter()
                    .filter(|g| g["id"].as_str().unwrap() > after.as_str() && matches(g))
                    .map(|g| (g["id"].as_str().unwrap().to_string(), g.clone())),
            );
            c.sort_by(|a, b| a.0.cmp(&b.0));
            c
        };
        // frozen by someone else after the query that found it, before the module reads it
        let late = self.k.freeze_after_query.borrow().clone();
        if let Some(id) = late.filter(|id| candidates.iter().any(|(c, _)| c == id)) {
            *self.k.freeze_after_query.borrow_mut() = None;
            self.k.freeze(&id);
        }
        let mut hits: Vec<Value> = vec![];
        // a query's hits cost no read time of their own
        let clock = self.k.clock.get();
        for (id, raw) in candidates {
            let view = if self.k.objects.borrow().contains_key(&id) {
                // like the kernel: a query's hits name no protection
                self.get(&id).ok().map(|mut v| {
                    if let Some(m) = v.as_object_mut() {
                        m.remove("protectedBy");
                    }
                    v
                })
            } else {
                Some(raw)
            };
            self.k.clock.set(clock);
            if let Some(v) = view {
                hits.push(v);
                if hits.len() > limit {
                    break;
                }
            }
        }
        // references only when asked for, as the kernel gives them
        if filter["references"] != json!(true) || self.k.drop_references {
            for h in hits.iter_mut() {
                if let Some(o) = h.as_object_mut() {
                    for key in ["references", "referencesTruncated", "allReferences"] {
                        o.remove(key);
                    }
                }
            }
        }
        let next = if hits.len() > limit {
            json!(hits[limit - 1]["id"])
        } else {
            Value::Null
        };
        Ok(json!({ "items": hits.into_iter().take(limit).collect::<Vec<_>>(), "next": next }))
    }

    fn ends(&self, id: &str, end: &str, offset: u32, limit: u32) -> Result<Vec<String>, String> {
        self.k
            .ends_log
            .borrow_mut()
            .push((id.to_string(), end.to_string()));
        // the supported kernel lists the ends of an object the same order deleted
        // (`deleted_ends_shown`); without it the mock plays an older kernel that showed none, so
        // that `dissolve_by_blockers` alone is tested
        if self.k.refs_block_at_end
            && !self.k.deleted_ends_shown
            && !self.k.objects.borrow().contains_key(id)
        {
            return Ok(vec![]);
        }
        let all: Vec<String> = if end == "occurrences" {
            self.k.occurrences(id)
        } else if let Some(forward) = match end {
            "subtasks" => Some("parent"),
            "assignedTasks" => Some("assignees"),
            "escalationTasks" => Some("escalateTo"),
            "taskRoomOf" => Some("taskRoom"),
            "watchRoomOf" => Some("watchRoom"),
            _ => None,
        } {
            // a search end: the objects whose forward end names `id`, as far as the identity reads them
            let found: Vec<String> = self
                .k
                .objects
                .borrow()
                .iter()
                .filter(|(_, o)| {
                    o["references"][forward]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|x| x == id))
                })
                .map(|(i, _)| i.clone())
                .collect();
            found
                .into_iter()
                .filter(|i| self.k.can(self.who, "read", i, None))
                .collect()
        } else {
            let o = self.get(id)?;
            let full = &o["allReferences"][end];
            let list = if full.is_array() {
                full
            } else {
                &o["references"][end]
            };
            list.as_array()
                .map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect())
                .unwrap_or_default()
        };
        Ok(all
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect())
    }

    fn order(&self, request: &Value) -> Result<Value, String> {
        assert!(
            !self.ctx.read_only,
            "{} only reads, but wrote {request}",
            self.ctx.op
        );
        self.k.write_attempts.borrow_mut().push((self.who, "order"));
        if let Some(tx) = request["transaction"].as_str() {
            // a request of the transaction: beside the open order, which it does not fail
            return self.tx_order(tx, &request["ops"]);
        }
        let out = self.order_once(request);
        if let Err(e) = &out {
            self.k
                .poisoned
                .borrow_mut()
                .get_or_insert_with(|| e.clone());
        }
        out
    }

    fn generator(&self, request: &Value) -> Result<Value, String> {
        assert!(
            !self.ctx.read_only || request["action"] == "list",
            "{} only reads, but wrote {request}",
            self.ctx.op
        );
        if request["action"] != "list" {
            self.k
                .write_attempts
                .borrow_mut()
                .push((self.who, "generator"));
        }
        let mut gens = self.k.generators.borrow_mut();
        match request["action"].as_str().unwrap() {
            "list" => Ok(gens
                .iter()
                .map(|g| json!({ "id": g.0, "name": g.1, "identity": g.2 }))
                .collect()),
            "create" => {
                if self.k.drones.contains(self.who) {
                    return Err(kernel_error("generator.drone"));
                }
                let name = request["name"].as_str().unwrap().to_string();
                if gens.iter().any(|g| g.1 == name) {
                    return Err(kernel_error("generator.exists"));
                }
                assert_eq!(request["rrule"], GENERATOR_RULE);
                assert_eq!(request["target"]["op"], "tasks:advance");
                let id = format!("g{}", gens.len());
                gens.push((
                    id.clone(),
                    name,
                    self.who,
                    request["target"]["params"].clone(),
                ));
                Ok(json!({ "id": id }))
            }
            "remove" => {
                let id = request["id"].as_str().unwrap();
                self.k.failures.borrow_mut().remove(id);
                gens.retain(|g| g.0 != id);
                Ok(json!({}))
            }
            other => panic!("unexpected generator action {other}"),
        }
    }

    /// `read`, `write`, `art@type`; `create@type` as `may_create`.
    fn may(&self, id: &str, art: &str) -> Result<bool, String> {
        let (a, t) = match art.split_once('@') {
            Some((a, t)) => (a, Some(t)),
            None => (art, None),
        };
        if a == "create" {
            return Ok(self.may_create(id, t.unwrap()));
        }
        if a != "read" && self.k.protected.borrow().contains_key(id) {
            return Ok(false);
        }
        if self.k.world && a == "delete" && self.k.is_room(id) {
            // assumed: the kernel's answer for a room also sees content the identity cannot read
            return Ok(self.k.granted(self.who, "delete", ROOM, &[id.to_string()])
                && self.k.room_is_empty(id));
        }
        if a == "freeze" {
            // as the kernel answers: the right on each type, not frozen, no part held open by the
            // marker; without rooms as a write
            let art = if self.k.world { "freeze" } else { "write" };
            return Ok(self
                .k
                .objects
                .borrow()
                .get(id)
                .is_some_and(|o| o["frozen"] != json!(true))
                && self.k.can(self.who, art, id, None)
                && self.k.open_part(id).is_none());
        }
        if !self.k.world {
            // without rooms, deleting is checked as a write
            assert!(a == "write" || a == "delete", "{art}");
        }
        let frozen = self
            .k
            .objects
            .borrow()
            .get(id)
            .is_some_and(|o| o["frozen"] == json!(true));
        // as the kernel answers: on a frozen object `write` is false, `delete` follows the rights
        // unless the object is a part of a frozen whole
        if t.is_none() && frozen && a == "write" {
            return Ok(false);
        }
        if a == "delete" && self.k.part_of_frozen_whole(id) {
            return Ok(false);
        }
        Ok(self.k.can(self.who, a, id, t))
    }

    /// As the kernel answers: a task of its own beside an object (the right to create in one of
    /// its rooms), a deadline only at a task that has none yet; in a room, the right to create
    /// there, but only for a room the identity may read as a room (no for any other, even where an
    /// order would succeed). Without rooms, a room is no object, and creators may create.
    fn may_create(&self, target: &str, t: &str) -> bool {
        let k = self.k;
        if k.world && k.is_room(target) {
            return k.sees_room(self.who, target)
                && k.granted(self.who, "create", t, &[target.to_string()]);
        }
        if !k.world && !k.objects.borrow().contains_key(target) {
            return k.creators.contains(self.who);
        }
        let o = k
            .objects
            .borrow()
            .get(target)
            .cloned()
            .unwrap_or_else(|| panic!("create@{t} asked at {target}"));
        if t == DEADLINE && (part(&o, TASK).is_none() || part(&o, DEADLINE).is_some()) {
            return false;
        }
        if t == TRAY && (part(&o, HOLDER).is_none() || part(&o, TRAY).is_some()) {
            return false;
        }
        if k.world {
            return k.granted(self.who, "create", t, &k.rooms_of(target));
        }
        k.creators.contains(self.who)
    }

    fn me(&self) -> String {
        self.who.to_string()
    }

    fn now(&self) -> DateTime<Utc> {
        (*self.k.today.borrow()).unwrap_or_else(|| {
            DateTime::parse_from_rfc3339("2026-11-27T15:00:00Z")
                .unwrap()
                .with_timezone(&Utc)
        })
    }

    fn as_carrier(&self, name: &str) -> Result<Box<dyn Host + '_>, String> {
        Ok(Box::new(self.carrier(name)?))
    }

    fn begin_transaction(&self, request: &Value) -> Result<Value, String> {
        let k = self.k;
        assert!(request.is_object(), "a request is a JSON object");
        if k.refuse_begin {
            return Err(json!({ "error_id": "server.busy", "status": 409 }).to_string());
        }
        let ttl_max = if k.tx_ttl_max == 0 {
            3600
        } else {
            k.tx_ttl_max
        };
        if request["ttl"]
            .as_u64()
            .is_some_and(|t| t == 0 || t > ttl_max)
        {
            return Err(json!({ "error_id": "tx.bad_ttl", "status": 400,
                "params": { "min": 1, "max": ttl_max } })
            .to_string());
        }
        let max = if k.tx_open_max == 0 {
            16
        } else {
            k.tx_open_max
        };
        let open = k
            .txs
            .borrow()
            .values()
            .filter(|t| t.owner == self.who && t.state == "open")
            .count();
        if open >= max {
            return Err(
                json!({ "error_id": "tx.too_many", "status": 409, "params": { "max": max } })
                    .to_string(),
            );
        }
        k.tx_seq.set(k.tx_seq.get() + 1);
        let id = format!("tx-{}", k.tx_seq.get());
        k.txs.borrow_mut().insert(
            id.clone(),
            Tx {
                owner: self.who,
                state: "open",
                created: stamp(self.now()),
                objects: k.objects.borrow().clone(),
                placements: k.placements.borrow().clone(),
                written: BTreeSet::new(),
                changed: BTreeMap::new(),
            },
        );
        Ok(json!({ "id": id, "state": "open", "owner": self.who, "objects": 0 }))
    }

    /// The end: the transaction hook on its end state, then what it wrote becomes valid at once.
    /// Any failure aborts it.
    fn end_transaction(&self, id: &str, _request: &Value) -> Result<Value, String> {
        let k = self.k;
        let t = k.open_tx(self.who, id)?;
        k.clock.set(k.clock.get() + k.tx_end_ms);
        let abort = |e: String| {
            k.txs.borrow_mut().get_mut(id).unwrap().state = "aborted";
            Err(e)
        };
        if k.refuse_tx_hooks && !k.no_task_hooks && !t.written.is_empty() {
            return abort(upgrade_pending());
        }
        let refused = k.refuse_end.borrow().clone();
        if let Some((oid, e)) = refused.filter(|(oid, _)| t.written.contains(oid)) {
            let params = if k.refuse_anonymous {
                json!({})
            } else {
                json!({ "id": oid })
            };
            return abort(json!({ "error_id": e, "status": 409, "params": params }).to_string());
        }
        let (out, after) = k.in_tx(id, &t, || {
            if !k.no_task_hooks {
                k.end_of_order()?;
            }
            if k.world && !k.rules_on_attach {
                k.apply_rules();
            }
            Ok(json!({}))
        });
        if let Err(e) = out {
            return abort(e);
        }
        for oid in &t.written {
            let o = after.objects.get(oid).cloned();
            let pl = after.placements.get(oid).cloned();
            Kernel::put(
                &mut k.objects.borrow_mut(),
                &mut k.placements.borrow_mut(),
                oid,
                o.clone(),
                pl.clone(),
            );
            k.committed.borrow_mut().push((oid.clone(), o, pl));
        }
        k.txs.borrow_mut().get_mut(id).unwrap().state = "committed";
        Ok(json!({ "txn": k.tx_seq.get(), "dry_run": false, "_written": t.written.len() }))
    }

    fn rollback_transaction(&self, id: &str) -> Result<Value, String> {
        self.k.open_tx(self.who, id)?;
        self.k.txs.borrow_mut().get_mut(id).unwrap().state = "rolledBack";
        Ok(json!({ "id": id, "state": "rolledBack" }))
    }

    fn transactions(&self, request: &Value) -> Result<Value, String> {
        let items: Vec<Value> = self
            .k
            .txs
            .borrow()
            .iter()
            .rev()
            .filter(|(_, t)| t.owner == self.who)
            .filter(|(_, t)| request["state"].as_str().is_none_or(|s| s == t.state))
            .map(|(id, t)| {
                json!({ "id": id, "state": t.state, "owner": t.owner, "created": t.created })
            })
            .collect();
        Ok(json!({ "items": items }))
    }

    /// As the kernel answers it: the references from live objects outside `ids` (or, for an empty
    /// list, what the order deleted) that are not frozen and point into them, sorted by field and
    /// object, at most 100 of those the identity may read; an id deleted in this order needs no
    /// read right, any other unreadable one is `object.not_found`.
    /// A room protected itself (an entry of `protected`); rooms below it are not derived.
    fn room_protection(&self, room: &str) -> Result<Value, String> {
        let by = self.k.protected.borrow().get(room).cloned();
        Ok(
            json!({ "id": room, "protected": by.is_some(), "protectedBy": by, "_may": { "protect": true } }),
        )
    }

    fn seat_holders(&self, room: &str, seat: &str) -> Result<Vec<String>, String> {
        let k = self.k;
        k.seat_reads
            .borrow_mut()
            .push((room.to_string(), seat.to_string()));
        if !k.sees_room(self.who, room) && !k.reads_room(self.who, room) {
            return Err(not_found());
        }
        if k.kind_of(room).is_none() {
            return Err(kernel_error("seat.unknown"));
        }
        Ok(k.seated(room, seat))
    }

    fn blockers(&self, ids: &[String]) -> Result<Value, String> {
        let k = self.k;
        let set: Vec<String> = if ids.is_empty() {
            k.deleted_in_order.borrow().clone()
        } else {
            ids.to_vec()
        };
        for id in &set {
            let deleted = k.deleted_in_order.borrow().contains(id);
            if !deleted && !k.can(self.who, "read", id, None) {
                return Err(not_found());
            }
            // a room on trial: refused while it holds anything that does not end with it and is
            // not deleted with it
            if k.is_room(id) {
                let objects = k.objects.borrow();
                let held = k.placements.borrow().iter().any(|(o, pl)| {
                    !set.contains(o)
                        && pl.iter().any(|(r, _)| r == id)
                        && objects.get(o).is_some_and(|o| {
                            part(o, ASSIGNMENT).is_none()
                                && !part(o, GROUP).is_some_and(|g| g.contains_key("seat"))
                        })
                });
                if held {
                    return Err(
                        json!({ "error_id": "room.not_empty", "status": 409, "params": {} })
                            .to_string(),
                    );
                }
            }
        }
        let objects = k.objects.borrow();
        let mut all: Vec<(String, String, String, String)> = vec![];
        for (oid, o) in objects.iter() {
            if set.contains(oid) || o["frozen"] == json!(true) {
                continue;
            }
            let t = if part(o, TASK).is_some() {
                TASK.to_string()
            } else {
                "*".to_string()
            };
            for (end, list) in o["references"].as_object().into_iter().flatten() {
                for x in list.as_array().into_iter().flatten() {
                    if let Some(x) = x.as_str().filter(|x| set.iter().any(|s| s == x)) {
                        all.push((end.clone(), oid.clone(), t.clone(), x.to_string()));
                    }
                }
            }
        }
        drop(objects);
        all.sort();
        let seen: Vec<_> = all
            .iter()
            .filter(|(_, o, _, _)| k.can(self.who, "read", o, None))
            .collect();
        let blockers: Vec<Value> = seen
            .iter()
            .take(100)
            .map(|(f, o, t, x)| json!({ "object": o, "type": t, "field": f, "target": x }))
            .collect();
        Ok(
            json!({ "blockers": blockers, "total": seen.len(), "more_hidden": seen.len() < all.len() }),
        )
    }

    fn elapsed_ms(&self) -> u64 {
        self.k.clock.get()
    }

    fn module_rooms(&self) -> Result<Value, String> {
        Ok(json!({ "tasks": ROOM_TASKS, "tasks-trays": ROOM_TRAYS }))
    }

    /// Objects placed directly in the room and child rooms, as far as the identity reads them;
    /// child rooms only with the first page, at most 500.
    fn room_children(&self, room: &str, limit: u32, cursor: &str) -> Result<Value, String> {
        let k = self.k;
        if !k.reads_room(self.who, room) {
            return Err(not_found());
        }
        let ids: Vec<String> = k
            .placements
            .borrow()
            .iter()
            .filter(|(_, pl)| pl.iter().any(|(r, _)| r == room))
            .map(|(id, _)| id.clone())
            .collect();
        let objects: Vec<Value> = ids
            .iter()
            .filter(|id| k.can(self.who, "read", id, None))
            .map(|id| {
                let types: Vec<Value> = k.obj(id)["parts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|p| k.can(self.who, "read", id, p["type"].as_str()))
                    .map(|p| p["type"].clone())
                    .collect();
                json!({ "id": id, "types": types })
            })
            .collect();
        let from: usize = cursor.parse().unwrap_or(0);
        let page: Vec<Value> = objects
            .iter()
            .skip(from)
            .take(limit as usize)
            .cloned()
            .collect();
        let next = if from + (limit as usize) < objects.len() {
            json!((from + limit as usize).to_string())
        } else {
            Value::Null
        };
        let children: Vec<String> = k
            .objects
            .borrow()
            .iter()
            .filter(|(_, o)| part(o, ROOM).is_some() && first(o, "parent").as_deref() == Some(room))
            .map(|(id, _)| id.clone())
            .collect();
        let (rooms, more) = if cursor.is_empty() {
            (
                children
                    .iter()
                    .take(500)
                    .map(|r| json!({ "id": r }))
                    .collect::<Vec<_>>(),
                children.len() > 500,
            )
        } else {
            (vec![], false)
        };
        Ok(json!({ "objects": page, "rooms": rooms, "roomsMore": more, "next": next }))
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
    let mut k = Kernel::with(vec![
        opened(t),
        other("p1"),
        other("g1"),
        other("proj"),
        other("boss"),
        other("p2"),
    ]);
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
    let k = Kernel::with(vec![task_view(
        "t1",
        json!({ "subject": "Call back", "status": "open" }),
    )]);
    let r = complete(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r, json!({ "id": "t1", "changed": true, "next": null }));
    assert_eq!(k.attr("t1", "status"), "done");
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
}

#[test]
fn completing_twice_changes_nothing() {
    let k = Kernel::with(vec![task_view(
        "t1",
        json!({ "status": "done", "doneAt": "2026-11-01T00:00:00Z" }),
    )]);
    assert_eq!(
        complete(&k.who("caller"), &json!({ "id": "t1" })).unwrap(),
        json!({ "id": "t1", "changed": false })
    );
    assert_eq!(k.writes(), 0);
}

#[test]
fn complete_takes_only_id() {
    let k = monthly();
    for key in ["assignees", "escalateTo", "concerns", "parent", "series"] {
        let e = err(complete(
            &k.who("worker"),
            &json!({ "id": "t1", key: ["p2"] }),
        ));
        assert_eq!(e["error_id"], "tasks.bad_params");
        assert_eq!(e["params"]["param"], key);
        assert!(e["hint"].as_str().is_some_and(|h| !h.is_empty()));
    }
    assert_eq!(
        err_id(complete(&k.who("worker"), &json!({}))),
        "tasks.bad_params"
    );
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
    assert_eq!(
        on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap(),
        json!({ "changed": false })
    );
    assert_eq!(k.generators_of("t1").len(), 1);
}

#[test]
fn occurrences_are_no_templates() {
    let mut o = task_view(
        "o1",
        json!({ "status": "open", "recurrence": "FREQ=DAILY" }),
    );
    o["references"] = json!({ "series": ["t0"] });
    let k = Kernel::with(vec![o]);
    assert_eq!(
        on_series_start(&k.who("owner"), &json!({ "id": "o1" })).unwrap(),
        json!({ "changed": false })
    );
    assert!(k.generators.borrow().is_empty());
}

#[test]
fn an_unsupported_rule_is_refused_when_set() {
    let k = Kernel::with(vec![task_view(
        "t1",
        json!({ "status": "open", "recurrence": "FREQ=MONTHLY;BYSETPOS=-1;BYDAY=MO" }),
    )]);
    let e = err(on_series_start(&k.who("owner"), &json!({ "id": "t1" })));
    assert_eq!(e["error_id"], "tasks.unsupported_rrule");
    assert_eq!(e["status"], 422);
    assert!(k.generators.borrow().is_empty());
    // complete reports it before writing anything
    assert_eq!(
        err_id(complete(&k.who("owner"), &json!({ "id": "t1" }))),
        "tasks.unsupported_rrule"
    );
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
    assert_eq!(
        on_series_end(&k.who("caller"), &json!({ "id": "t1" })).unwrap(),
        json!({ "changed": true })
    );
    assert!(k.generators_of("t1").is_empty());
    assert_eq!(
        on_series_end(&k.who("caller"), &json!({ "id": "t1" })).unwrap(),
        json!({ "changed": false })
    );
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
    assert_eq!(
        r,
        json!({ "id": "t1", "changed": true, "next": null, "pending": true })
    );
    assert!(k.occurrences("t1").is_empty());

    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(
        r,
        json!({ "series": "t1", "changed": true, "next": "new-1", "due": "2026-12-07T09:00:00Z" })
    );
    let next = k.obj("new-1");
    assert_eq!(next["room"], "r1");
    assert_eq!(
        part(&next, TASK).unwrap(),
        json!({ "subject": "Monthly report", "status": "open",
        "due": "2026-12-07T09:00:00Z", "plannedAt": "2026-12-04T09:00:00Z" })
        .as_object()
        .unwrap()
    );
    assert_eq!(part(&next, DEADLINE).unwrap(), json!({ "direction": "against_us", "effect": "Penalty", "reminderAt": "2026-11-30T09:00:00Z" }).as_object().unwrap());
    assert_eq!(
        next["references"],
        json!({ "series": ["t1"], "assignees": ["p1"], "concerns": ["g1"], "parent": ["proj"], "escalateTo": ["boss"] })
    );
    assert_eq!(k.refs("t1", "current"), json!(["new-1"]));
    assert_eq!(k.attr("t1", "advancedAt"), "2026-11-27T15:00:00Z");
    // everything after completing was written by the series' owner, in one order; the module's
    // carrier only settled the state of the tasks
    assert_eq!(
        k.log
            .borrow()
            .iter()
            .skip(2)
            .map(|(who, _)| *who)
            .filter(|who| *who != SYSTEM)
            .collect::<Vec<_>>(),
        vec!["owner"]
    );

    // the next hour: nothing to do
    let writes = k.writes();
    assert_eq!(
        advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap(),
        json!({ "series": "t1", "changed": false })
    );
    assert_eq!(k.writes(), writes);
}

#[test]
fn the_owner_gets_the_next_occurrence_at_once() {
    let k = started();
    let r = complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r["next"], "new-1");
    assert_eq!(
        advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap()["changed"],
        false
    );
    assert_eq!(k.occurrences("t1"), vec!["new-1"]);
}

#[test]
fn with_a_deadline_the_generator_follows() {
    let k = start(monthly_deadline());
    assert_eq!(
        complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap()["pending"],
        true
    );
    assert!(k.occurrences("t1").is_empty());
}

#[test]
fn setting_status_done_goes_the_same_way() {
    let k = started();
    k.order_as(
        "owner",
        &json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done" } } }]),
    )
    .unwrap();
    assert_eq!(k.occurrences("t1"), vec!["new-1".to_string()]);
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
    // a later complete changes nothing more
    assert_eq!(
        complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap()["changed"],
        false
    );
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
    assert_eq!(
        complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap()["next"],
        Value::Null
    );
    assert_eq!(k.occurrences("t1").len(), 1);
}

#[test]
fn a_changed_template_aborts_the_whole_order() {
    let k = started();
    complete(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    let s = load_series(&k.who("owner"), "t1").unwrap().unwrap();
    k.who("worker")
        .order(
            &json!([{ "op": "update", "id": "t1", "types": { TASK: { "subject": "Renamed" } } }]),
        )
        .unwrap();
    assert_eq!(err_id(create_next(&k.who("owner"), &s)), "version.changed");
    assert!(k.occurrences("t1").is_empty());
    // the next run reads again and succeeds
    assert_eq!(
        advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap()["next"],
        "new-1"
    );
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
    k.hidden
        .insert("owner", ["g1".to_string(), "boss".to_string()].into());
    complete(&k.who("caller"), &json!({ "id": "t1" })).unwrap();
    advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(
        k.obj("new-1")["references"],
        json!({ "series": ["t1"], "assignees": ["p1"], "parent": ["proj"] })
    );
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
    let mut k = Kernel::with(vec![task_view(
        "t1",
        json!({ "status": "open", "recurrence": "FREQ=WEEKLY;COUNT=2", "due": "2026-11-02T09:00:00Z" }),
    )]);
    k.creators = ["worker"].into();
    on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(
        complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap()["next"],
        "new-1"
    );
    let r = complete(&k.who("worker"), &json!({ "id": "new-1" })).unwrap();
    assert_eq!(r["seriesEnded"], true);
    assert_eq!(k.attr("new-1", "advancedAt"), "2026-11-27T15:00:00Z");
    assert!(k.generators_of("t1").is_empty());
    assert_eq!(k.occurrences("t1").len(), 1);
}

// ---------- frozen series ----------

#[test]
fn a_frozen_template_ends_the_series_on_advance() {
    // the template is the current occurrence and frozen: nothing is created or marked
    let k = started();
    k.who("worker")
        .order(&json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done" } } }]))
        .unwrap();
    k.freeze("t1");
    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(
        r,
        json!({ "series": "t1", "changed": true, "next": null, "seriesEnded": true, "frozen": true })
    );
    assert!(k.generators_of("t1").is_empty());
    assert!(k.occurrences("t1").is_empty());
    assert_eq!(k.attr("t1", "advancedAt"), Value::Null);
    // an open occurrence under a frozen template ends it as well
    let k = started();
    k.freeze("t1");
    assert_eq!(
        advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap()["frozen"],
        true
    );
    assert!(k.generators_of("t1").is_empty());
}

#[test]
fn a_done_occurrence_not_frozen_is_marked_when_its_template_is_frozen() {
    let k = started();
    let first = complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    let occ = first["next"].as_str().unwrap().to_string();
    k.who("worker")
        .order(&json!([{ "op": "update", "id": occ, "types": { TASK: { "status": "done" } } }]))
        .unwrap();
    k.freeze("t1");
    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(r["seriesEnded"], true);
    assert_eq!(r["frozen"], true);
    assert_eq!(k.attr(&occ, "advancedAt"), "2026-11-27T15:00:00Z");
    assert!(k.generators_of("t1").is_empty());
    assert_eq!(k.occurrences("t1"), vec![occ]);
}

#[test]
fn a_frozen_occurrence_gets_a_successor_without_a_mark() {
    let k = started();
    let first = complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    let occ = first["next"].as_str().unwrap().to_string();
    k.who("worker")
        .order(&json!([{ "op": "update", "id": occ, "types": { TASK: { "status": "done" } } }]))
        .unwrap();
    k.freeze(&occ);
    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    let next = r["next"].as_str().unwrap().to_string();
    assert_eq!(k.refs("t1", "current"), json!([next]));
    assert_eq!(k.attr(&occ, "advancedAt"), Value::Null);
    // the second run finds the new current occurrence open and does nothing
    let again = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(again, json!({ "series": "t1", "changed": false }));
    assert_eq!(k.occurrences("t1").len(), 2);
}

#[test]
fn a_frozen_parent_ends_the_series() {
    // the template is not frozen; the done current occurrence hangs under a frozen whole
    let k = started();
    k.who("worker")
        .order(&json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done" } } }]))
        .unwrap();
    k.freeze("proj");
    k.freeze("t1");
    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(r["seriesEnded"], true);
    assert_eq!(r["frozen"], true);
    assert!(k.occurrences("t1").is_empty());
    assert!(k.generators_of("t1").is_empty());
    assert_eq!(k.attr("t1", "advancedAt"), Value::Null);
}

#[test]
fn a_frozen_parent_ends_the_series_on_advance_and_adopting() {
    // freezing the parent freezes the occurrence with it: it can no longer be completed, and the
    // generator's next run ends the series and says so
    let k = started();
    k.freeze("proj");
    assert_eq!(k.obj("t1")["frozen"], true);
    assert_eq!(
        err_id(k.request("owner", "complete", &json!({ "id": "t1" }))),
        "object.frozen"
    );
    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(r["seriesEnded"], true);
    assert_eq!(r["frozen"], true);
    assert_eq!(k.attr("t1", "advancedAt"), Value::Null);
    assert!(k.generators_of("t1").is_empty());
    // adopting a series with a frozen template ends it instead of starting a generator
    let k = started();
    k.freeze("t1");
    let r = adopt_series(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(
        r,
        json!({ "series": "t1", "next": null, "seriesEnded": true, "frozen": true })
    );
    assert!(k.generators_of("t1").is_empty());
}

#[test]
fn a_parent_frozen_after_the_check_makes_completing_fail_and_advance_end_the_series() {
    // someone freezes the parent right after the module looked at it: the order that links the
    // successor to it is refused, and the kernel aborts the whole order, completing included
    let k = started();
    *k.freeze_after_get.borrow_mut() = Some("proj".into());
    assert_eq!(
        err_id(k.request("owner", "complete", &json!({ "id": "t1" }))),
        "object.frozen"
    );
    assert_eq!(k.attr("t1", "status"), "in_progress");
    assert!(k.occurrences("t1").is_empty());
    // the freeze stays (another order made it), and it took the occurrence along as a part: a
    // repeated `complete` fails again, the generator's next run ends the series and says so
    k.freeze("proj");
    assert_eq!(k.obj("t1")["frozen"], true);
    assert_eq!(
        err_id(k.request("owner", "complete", &json!({ "id": "t1" }))),
        "object.frozen"
    );
    let r = k
        .request("owner", "advance", &json!({ "series": "t1" }))
        .unwrap();
    assert_eq!(r["seriesEnded"], true);
    assert_eq!(r["frozen"], true);
    assert!(k.generators_of("t1").is_empty());
}

#[test]
fn count_ends_a_series_without_marking_a_frozen_occurrence() {
    let mut k = Kernel::with(vec![task_view(
        "t1",
        json!({ "status": "open", "recurrence": "FREQ=WEEKLY;COUNT=2", "due": "2026-11-02T09:00:00Z" }),
    )]);
    k.creators = ["worker"].into();
    on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    // closed without the hooks, as a kernel before the change left it, then frozen
    k.no_task_hooks = true;
    k.who("worker")
        .order(&json!([{ "op": "update", "id": "new-1", "types": { TASK: { "status": "done" } } }]))
        .unwrap();
    k.no_task_hooks = false;
    k.freeze("new-1");
    let r = advance(&k.who("worker"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(r["seriesEnded"], true);
    assert_eq!(k.attr("new-1", "advancedAt"), Value::Null);
    assert!(k.generators_of("t1").is_empty());
}

#[test]
fn until_ends_the_series() {
    let mut k = Kernel::with(vec![task_view(
        "t1",
        json!({ "status": "open", "recurrence": "FREQ=MONTHLY;UNTIL=20261231T000000Z", "due": "2026-12-15T09:00:00Z" }),
    )]);
    k.creators = ["worker"].into();
    on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(
        complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap()["seriesEnded"],
        true
    );
    assert!(k.occurrences("t1").is_empty());
}

#[test]
fn a_series_without_due_counts_from_now() {
    let mut k = Kernel::with(vec![task_view(
        "t1",
        json!({ "status": "open", "recurrence": "FREQ=DAILY" }),
    )]);
    k.creators = ["worker"].into();
    on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(
        complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap()["due"],
        "2026-11-28T15:00:00Z"
    );
}

#[test]
fn advance_without_a_template_ends_the_generator() {
    let k = started();
    k.who("worker")
        .order(&json!([{ "op": "update", "id": "t1", "types": { TASK: { "recurrence": null } } }]))
        .unwrap();
    assert_eq!(
        advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap()["seriesEnded"],
        true
    );
    assert!(k.generators_of("t1").is_empty());
}

#[test]
fn a_series_without_generator_asks_to_be_adopted() {
    let k = monthly();
    let r = complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(
        r,
        json!({ "id": "t1", "changed": true, "next": null, "seriesNeedsAdoption": true, "series": "t1" })
    );
    assert!(k.occurrences("t1").is_empty());
}

/// A series from before generators: occurrences with `series` and a copied rule, no `current`.
fn older_series() -> Kernel {
    let k = monthly();
    for (id, due, status) in [
        ("o1", "2026-12-07T09:00:00Z", "done"),
        ("o2", "2027-01-04T09:00:00Z", "open"),
    ] {
        let mut o = task_view(
            id,
            json!({ "status": status, "due": due, "doneAt": if status == "done" { json!("2026-12-07T10:00:00Z") } else { Value::Null }, "recurrence": "FREQ=MONTHLY;BYDAY=1MO" }),
        );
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
    assert_eq!(
        on_series_start(&k.who("worker"), &json!({ "id": "o1" })).unwrap(),
        json!({ "changed": false })
    );
    assert!(k.generators.borrow().is_empty());
}

// ---------- adopting ----------

#[test]
fn adopting_replaces_the_generator() {
    let k = started();
    let r = adopt_series(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(
        r,
        json!({ "series": "t1", "generator": "g0", "replaced": true, "current": "t1" })
    );
    // the new owner now gets the next occurrence at once
    assert_eq!(
        complete(&k.who("worker"), &json!({ "id": "t1" })).unwrap()["next"],
        "new-1"
    );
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
    k.who("worker")
        .order(&json!([{ "op": "update", "id": "o2", "types": { TASK: { "status": "done" } } }]))
        .unwrap();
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
    assert_eq!(
        err_id(adopt_series(&k.who("caller"), &json!({ "id": "t1" }))),
        "tasks.series_needs_create"
    );
    assert_eq!(k.generators_of("t1"), vec![("g0".to_string(), "owner")]);
}

#[test]
fn a_rule_is_checked_whenever_it_is_written() {
    let k = Kernel::with(vec![
        task_view(
            "a",
            json!({ "status": "open", "recurrence": "FREQ=WEEKLY" }),
        ),
        task_view("b", json!({ "status": "open", "recurrence": "   " })),
        task_view(
            "c",
            json!({ "status": "open", "recurrence": "FREQ=SECONDLY" }),
        ),
        task_view("d", json!({ "status": "open" })),
    ]);
    let end = |id: &str| check_end(&k, json!([entry(id, &["link"])]));
    assert!(end("a").is_ok());
    assert_eq!(err_id(end("b")), "tasks.unsupported_rrule");
    assert_eq!(err_id(end("c")), "tasks.unsupported_rrule");
    assert!(end("d").is_ok());
    // through an order: refused as a whole
    assert_eq!(
        err_id(k.order_as(
            "caller",
            &json!([{ "op": "update", "id": "d", "types": { TASK: { "recurrence": "FREQ=SECONDLY" } } }]),
        )),
        "tasks.unsupported_rrule"
    );
    assert_eq!(k.attr("d", "recurrence"), Value::Null);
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
    assert_eq!(
        err_id(adopt_series(&k.who("caller"), &json!({ "id": "t1" }))),
        "tasks.adopt_needs_write"
    );
    assert!(k.generators.borrow().is_empty());
}

// ---------- the hook onDone ----------

#[test]
fn reopening_clears_done_at() {
    let k = Kernel::with(vec![task_view(
        "t1",
        json!({ "status": "done", "doneAt": "2026-11-01T00:00:00Z" }),
    )]);
    let r = step(
        &k,
        "caller",
        &update_with("t1", json!({ "status": "open" })),
    );
    // the hook reads the state the operation left: here still done, so nothing to do
    assert_eq!(r.unwrap(), json!({ "id": "t1", "changed": false }));
    k.order_as(
        "caller",
        &json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "open" } } }]),
    )
    .unwrap();
    assert_eq!(k.attr("t1", "doneAt"), Value::Null);
}

#[test]
fn the_hook_skips_an_unsupported_rule_but_completes() {
    // closed by the update the hook follows: the marker still shows it was open
    let k = Kernel::with(vec![opened(task_view(
        "t1",
        json!({ "status": "done", "recurrence": "FREQ=SECONDLY" }),
    ))]);
    let r = step(
        &k,
        "caller",
        &update_with("t1", json!({ "status": "done" })),
    )
    .unwrap();
    assert_eq!(
        r,
        json!({ "id": "t1", "changed": true, "skipped": "tasks.unsupported_rrule" })
    );
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
}

#[test]
fn the_hook_ignores_open_tasks_and_other_objects() {
    let k = Kernel::with(vec![
        opened(task_view("t1", json!({ "status": "open" }))),
        other("x"),
    ]);
    assert_eq!(
        step(&k, "caller", &update_with("t1", json!({ "subject": "s" }))).unwrap()["changed"],
        false
    );
    assert_eq!(
        step(&k, "caller", &update_with("x", json!({ "subject": "s" }))).unwrap()["changed"],
        false
    );
    assert_eq!(step(&k, "caller", &json!({})).unwrap()["changed"], false);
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
        deadline_task(
            "b-deadline",
            "against_us",
            true,
            json!({ "escalateTo": ["boss"] }),
        ),
        deadline_task(
            "c-for-us",
            "for_us",
            true,
            json!({ "escalateTo": ["boss"] }),
        ),
        task_view("d-not-yet", json!({ "status": "open", "eligible": false })),
        other("p1"),
        other("boss"),
    ]);
    let system = k.handle(SYSTEM, declared("escalate"));
    let r = escalate(&system).unwrap();
    assert_eq!(
        r,
        json!({ "escalated": ["b-deadline", "a-task"], "skipped": [], "failed": [], "stopped": null })
    );
    assert_eq!(
        escalation(&k, "a-task"),
        json!({ "escalationAt": "2026-11-27T15:00:00Z", "escalationTargets": ["p1", "boss"], "escalationReason": "overdue" })
    );
    // a deadline without a due date came by its reminder date
    assert_eq!(escalation(&k, "b-deadline")["escalationReason"], "reminder");
    assert_eq!(k.attr("a-task", "escalatedAt"), Value::Null);
    // one transaction per task, none left open
    assert_eq!((k.txs_in("committed"), k.txs_in("open")), (2, 0));
    assert_eq!(k.refs("a-task", "assignees"), json!(["p1", "boss"]));
    assert_eq!(k.refs("b-deadline", "assignees"), json!(["boss"]));
    assert_eq!(escalation(&k, "c-for-us"), Value::Null);
    assert_eq!(escalation(&k, "d-not-yet"), Value::Null);
    // a second run escalates nothing again
    let writes = k.writes();
    assert_eq!(
        escalate(&system).unwrap(),
        json!({ "escalated": [], "skipped": [], "failed": [], "stopped": null })
    );
    assert_eq!(k.writes(), writes);
}

/// The attributes of `tasks:Escalation` on `id`, or null.
fn escalation(k: &Kernel, id: &str) -> Value {
    part(&k.obj(id), ESCALATION)
        .map(|p| Value::Object(p.clone()))
        .unwrap_or(Value::Null)
}

/// One run of the schedule `escalate`, as the kernel makes it: one order as the module's account.
fn run_escalate(k: &Kernel) -> Value {
    k.request(SYSTEM, "escalate", &json!({})).unwrap()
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
    // the middle one frozen: no candidate, not named
    let k = three_overdue();
    k.freeze("b");
    let r = k
        .atomic(|| escalate(&k.handle(SYSTEM, declared("escalate"))))
        .unwrap();
    assert_eq!(
        r,
        json!({ "escalated": ["a", "c"], "skipped": [], "failed": [], "stopped": null })
    );
    assert!(
        k.query_log
            .borrow()
            .iter()
            .all(|(_, wh, _)| wh.ends_with(" and _frozen = false"))
    );
    assert_eq!(escalation(&k, "b"), Value::Null);

    // frozen between the query and the order: skipped with the reason
    let k = three_overdue();
    *k.freeze_after_query.borrow_mut() = Some("b".into());
    let r = k
        .atomic(|| escalate(&k.handle(SYSTEM, declared("escalate"))))
        .unwrap();
    assert_eq!(
        r,
        json!({ "escalated": ["a", "c"], "skipped": [{ "id": "b", "reason": "frozen" }], "failed": [], "stopped": null })
    );
    assert_eq!(escalation(&k, "b"), Value::Null);
    assert_eq!(k.refs("b", "assignees"), json!([]));
    assert_eq!(escalation(&k, "c")["escalationAt"], "2026-11-27T15:00:00Z");

    // the middle one not writable for the carrier
    let mut k = three_overdue();
    k.unwritable = ["b".to_string()].into();
    let r = k
        .atomic(|| escalate(&k.handle(SYSTEM, declared("escalate"))))
        .unwrap();
    assert_eq!(
        r,
        json!({ "escalated": ["a", "c"], "skipped": [{ "id": "b", "reason": "not_writable" }], "failed": [], "stopped": null })
    );
    assert_eq!(escalation(&k, "b"), Value::Null);
}

#[test]
fn a_frozen_overdue_deadline_is_no_candidate() {
    // ESCALATE_DEADLINES leaves it out; it is neither escalated nor named
    let k = Kernel::with(vec![
        deadline_task("d1", "against_us", true, json!({ "escalateTo": ["boss"] })),
        other("boss"),
    ]);
    k.freeze("d1");
    let r = k
        .atomic(|| escalate(&k.handle(SYSTEM, declared("escalate"))))
        .unwrap();
    assert_eq!(
        r,
        json!({ "escalated": [], "skipped": [], "failed": [], "stopped": null })
    );
    assert_eq!(k.writes(), 0);
}

#[test]
fn an_error_without_params_gets_them() {
    let e: Value =
        serde_json::from_str(&with_param(r#"{"error_id":"x"}"#.into(), "task", "t1")).unwrap();
    assert_eq!(e["params"], json!({ "task": "t1" }));
    assert_eq!(with_param("plain".into(), "task", "t1"), "plain");
}

// ---------- the kernel with rooms ----------

fn placed(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(r, o)| (r.to_string(), o.to_string()))
        .collect()
}

fn assign_op(task: &str, holder: &str) -> Value {
    json!([{ "op": "link", "reference": "tasks:Task.assignees", "from": task, "to": holder }])
}

fn unassign_op(task: &str, holder: &str) -> Value {
    json!([{ "op": "unlink", "id": task, "end": "assignees", "target": holder }])
}

fn rename_op(task: &str, subject: &str) -> Value {
    json!([{ "op": "update", "id": task, "types": { TASK: { "subject": subject } } }])
}

#[test]
fn assigning_places_the_task_in_the_holders_task_room() {
    let k = world();
    k.give_tray("h");
    k.add_task("t", "r1", json!({ "status": "open" }), json!({}));
    let h = k.who("h");
    assert_eq!(err_id(h.get("t")), "object.not_found");
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    assert_eq!(
        k.placements_of("t"),
        placed(&[("r1", ""), ("h-tasks", "rule:tasks:tray")])
    );
    // h reads and writes the task, and sees only the room it may read
    assert_eq!(h.get("t").unwrap()["rooms"], json!(["h-tasks"]));
    assert!(h.may("t", "write").unwrap());
    k.order_as("h", &rename_op("t", "Mine now")).unwrap();
    assert_eq!(k.attr("t", "subject"), "Mine now");
}

#[test]
fn unassigning_takes_the_placement_back() {
    let k = world();
    k.give_tray("h");
    k.add_task("t", "r1", json!({ "status": "open" }), json!({}));
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    k.order_as("worker", &unassign_op("t", "h")).unwrap();
    assert_eq!(k.placements_of("t"), placed(&[("r1", "")]));
    assert_eq!(err_id(k.who("h").get("t")), "object.not_found");
    assert!(!k.who("h").may("t", "write").unwrap());
    // the tray and its rooms stay
    assert!(part(&k.obj("h"), TRAY).is_some());
    assert!(k.is_room("h-tasks") && k.is_room("h-watch"));
}

#[test]
fn a_holder_without_a_tray_is_passed_over() {
    let k = world();
    k.add_task("t", "r1", json!({ "status": "open" }), json!({}));
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    assert_eq!(k.refs("t", "assignees"), json!(["h"]));
    assert_eq!(k.placements_of("t"), placed(&[("r1", "")]));
    assert_eq!(err_id(k.who("h").get("t")), "object.not_found");
}

#[test]
fn the_rights_of_the_whole_pass_to_its_parts() {
    let k = world();
    k.give_tray("h");
    k.add_task(
        "p",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["h"] }),
    );
    k.add_task(
        "u",
        "r2",
        json!({ "status": "open" }),
        json!({ "parent": ["p"] }),
    );
    let h = k.who("h");
    assert!(h.get("u").is_ok());
    assert!(h.may("u", "write").unwrap());
    k.order_as("h", &rename_op("u", "Part")).unwrap();
    assert_eq!(k.attr("u", "subject"), "Part");
    // the part lies in the rooms of its whole as well
    assert_eq!(
        k.placements_of("u"),
        placed(&[("r2", ""), ("r1", "whole"), ("h-tasks", "whole")])
    );
    assert_eq!(k.who("h").get("u").unwrap()["rooms"], json!(["h-tasks"]));
}

#[test]
fn the_tray_is_seen_only_by_the_carrier() {
    // as far as the test kernel goes; the profiles themselves follow with the module file
    let k = world();
    k.give_tray("h");
    k.give_tray("e");
    for who in ["reader", "worker", "h", "e"] {
        let v = k.who(who).get("h").unwrap();
        assert!(part(&v, TRAY).is_none(), "{who}");
        assert!(
            v["references"].get("taskRoom").is_none() && v["references"].get("watchRoom").is_none(),
            "{who}"
        );
    }
    let v = k.who(SYSTEM).get("h").unwrap();
    assert!(part(&v, TRAY).is_some());
    assert_eq!(v["references"]["taskRoom"], json!(["h-tasks"]));
}

#[test]
fn the_deadline_facet_comes_with_the_task() {
    let k = world();
    k.give_tray("h");
    k.add_task("t", "r1", json!({ "status": "open" }), json!({}));
    k.objects.borrow_mut().get_mut("t").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": DEADLINE, "attributes": { "direction": "against_us" } }));
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    let h = k.who("h");
    assert!(part(&h.get("t").unwrap(), DEADLINE).is_some());
    assert!(h.may("t", "write@tasks:Deadline").unwrap());
    k.order_as(
        "h",
        &json!([{ "op": "update", "id": "t", "types": { DEADLINE: { "effect": "Penalty" } } }]),
    )
    .unwrap();
    assert_eq!(part(&k.obj("t"), DEADLINE).unwrap()["effect"], "Penalty");
}

#[test]
fn an_escalated_task_lies_in_both_rooms_of_the_target() {
    let k = world();
    k.give_tray("e");
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({ "escalateTo": ["e"] }),
    );
    let e = k.who("e");
    assert!(e.get("t").is_ok());
    assert!(!e.may("t", "write").unwrap());
    assert_eq!(
        err_id(k.order_as("e", &rename_op("t", "Not mine"))),
        "rights.denied"
    );
    let r = k.request(SYSTEM, "escalate", &json!({})).unwrap();
    assert_eq!(
        r,
        json!({ "escalated": ["t"], "skipped": [], "failed": [], "stopped": null })
    );
    assert_eq!(
        k.placements_of("t"),
        placed(&[
            ("r1", ""),
            ("e-watch", "rule:tasks:watch"),
            ("e-tasks", "rule:tasks:tray")
        ])
    );
    assert!(e.may("t", "write").unwrap());
}

#[test]
fn a_task_with_a_facet_of_another_module_is_escalated() {
    // the carrier has no right on the other module's type, only on tasks:Task
    let k = world();
    k.give_tray("e");
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({ "escalateTo": ["e"] }),
    );
    {
        let mut objects = k.objects.borrow_mut();
        let t = objects.get_mut("t").unwrap();
        t["parts"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "type": "projects:Step", "attributes": {} }));
    }
    let system = k.who(SYSTEM);
    assert!(!system.may("t", "write").unwrap());
    assert!(system.may("t", "write@tasks:Task").unwrap());
    let r = k.request(SYSTEM, "escalate", &json!({})).unwrap();
    assert_eq!(
        r,
        json!({ "escalated": ["t"], "skipped": [], "failed": [], "stopped": null })
    );
    assert_eq!(k.refs("t", "assignees"), json!(["e"]));
}

#[test]
fn members_of_a_group_come_and_go_without_the_module() {
    let k = world();
    k.give_tray("g");
    k.join("m", "g");
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["g"] }),
    );
    assert!(k.who("m").may("t", "write").unwrap());
    assert!(k.who("n").get("t").is_err());
    let writes = k.writes();
    k.join("n", "g");
    k.leave("m", "g");
    assert!(k.who("n").may("t", "write").unwrap());
    k.order_as("n", &rename_op("t", "Ours")).unwrap();
    assert!(k.who("m").get("t").is_err());
    assert_eq!(k.writes(), writes + 1);
}

#[test]
fn a_task_left_in_no_room_goes_to_the_fallback_room() {
    let k = world();
    k.give_tray("h");
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["h"] }),
    );
    // the ordinary placement has ended; only the rule's is left
    k.placements
        .borrow_mut()
        .get_mut("t")
        .unwrap()
        .retain(|p| !p.1.is_empty());
    assert_eq!(
        k.placements_of("t"),
        placed(&[("h-tasks", "rule:tasks:tray")])
    );
    k.order_as("worker", &unassign_op("t", "h")).unwrap();
    assert_eq!(k.placements_of("t"), placed(&[(ROOM_TASKS, "fallback")]));
    assert!(k.who("h").get("t").is_err());
    assert!(k.who("reader").get("t").is_ok());
}

#[test]
fn only_the_modules_account_runs_the_escalation() {
    let k = world();
    k.give_tray("e");
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({ "escalateTo": ["e"] }),
    );
    for who in ["worker", "reader", "caller"] {
        let e = err(k.request(who, "escalate", &json!({})));
        assert_eq!(
            (e["error_id"].clone(), e["status"].clone()),
            (json!("tasks.module_account_only"), json!(422)),
            "{who}"
        );
    }
    // also when the caller's own handle may not impersonate
    assert_eq!(
        err_id(escalate(&k.who(SYSTEM))),
        "tasks.module_account_only"
    );
    assert_eq!(k.writes(), 0);
    assert_eq!(
        k.request(SYSTEM, "escalate", &json!({})).unwrap()["escalated"],
        json!(["t"])
    );
}

#[test]
fn only_operations_that_name_the_carrier_may_impersonate_it() {
    let k = world();
    let e = err(k
        .handle(SYSTEM, declared("complete"))
        .carrier("system")
        .map(|_| json!({})));
    assert_eq!(e["error_id"], "module.impersonate_denied");
    assert!(k.who("worker").carrier("system").is_err());
    let marked = Ctx {
        op: "marked",
        impersonates: true,
        ..Ctx::default()
    };
    let c = k.handle("worker", marked).carrier("system").unwrap();
    assert_eq!(c.me(), SYSTEM);
    assert!(k.handle("worker", marked).carrier("other").is_err());
}

#[test]
fn a_hook_only_operation_runs_only_as_a_hook() {
    let k = world();
    // closed by the update the hook follows: the marker still shows it was open
    k.add_task("t", "r1", json!({ "status": "open" }), json!({}));
    k.objects.borrow_mut().get_mut("t").unwrap()["parts"][0]["attributes"]["status"] =
        json!("done");
    let params = update_with("t", json!({ "status": "done" }));
    for op in ["onTaskStep", "checkTasks", "onSeriesStart", "onSeriesEnd"] {
        let e = err(k.request("worker", op, &params));
        assert_eq!(e["error_id"], "module.hook_only");
        assert_eq!(e["status"], 400);
    }
    assert_eq!(k.writes(), 0);
    assert_eq!(
        k.hook("worker", "onTaskStep", &params).unwrap()["changed"],
        true
    );
    assert_eq!(k.attr("t", "doneAt"), "2026-11-27T15:00:00Z");
}

#[test]
fn place_needs_read() {
    // the kernel's rule, so that the test kernel does not let the module rely on less
    let k = world();
    k.assign("placer", "trays", ROOM_TRAYS);
    k.give_tray("h");
    k.add_task("t", "r1", json!({ "status": "open" }), json!({}));
    let place = json!([{ "op": "place", "id": "t", "room": "h-tasks" }]);
    assert_eq!(err_id(k.order_as("placer", &place)), "object.not_found");
    assert_eq!(k.placements_of("t"), placed(&[("r1", "")]));
    // the carrier reads the task and may place it there
    k.order_as(SYSTEM, &place).unwrap();
    assert_eq!(k.placements_of("t"), placed(&[("r1", ""), ("h-tasks", "")]));
}

#[test]
fn frozen_objects_and_locks_stop_writing() {
    let k = world();
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({}),
    );
    k.add_task(
        "u",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({}),
    );
    k.locks.borrow_mut().push(("t".into(), "m", "write"));
    assert_eq!(
        err_id(k.order_as("worker", &rename_op("t", "x"))),
        "lock.held"
    );
    k.freeze("u");
    assert_eq!(
        err_id(k.order_as("worker", &rename_op("u", "x"))),
        "object.frozen"
    );
    // a frozen object may still be placed
    k.order_as(
        SYSTEM,
        &json!([{ "op": "place", "id": "u", "room": "tasks-trays" }]),
    )
    .unwrap();
    // escalate cannot see the lock beforehand: the kernel refuses that task alone; the frozen
    // one is no candidate
    let r = k.request(SYSTEM, "escalate", &json!({})).unwrap();
    assert_eq!(r["failed"], json!([{ "id": "t", "error": "lock.held" }]));
    assert_eq!(r["escalated"], json!([]));
    assert_eq!(escalation(&k, "t"), Value::Null);
}

// ---------- the room of the next occurrence ----------

/// `world()` with a monthly series template `t1` in `r1`, assigned to `h` (who has no tray, as in
/// the interim version); started by `worker`, who may create tasks everywhere below `root` but
/// reads no rooms as rooms.
fn series_in_rooms() -> Kernel {
    let k = world();
    k.add_task("t1", "r1", json!({ "subject": "Monthly report", "status": "open", "recurrence": "FREQ=MONTHLY;BYDAY=1MO", "due": "2026-11-02T09:00:00Z" }), json!({ "assignees": ["h"] }));
    k.hook("worker", "onSeriesStart", &json!({ "id": "t1" }))
        .unwrap();
    k.write_attempts.borrow_mut().clear();
    k.reads.borrow_mut().clear();
    k
}

/// Places `id` also in `room`, as an ordinary placement.
fn also_in(k: &Kernel, id: &str, room: &str) {
    k.placements
        .borrow_mut()
        .get_mut(id)
        .unwrap()
        .push((room.to_string(), String::new()));
}

/// The room `next_room` picks for the occurrence `id`, as `who` sees it.
fn room_for(k: &Kernel, who: &'static str, id: &str) -> Result<String, String> {
    let h = k.handle(who, declared("advance"));
    let view = h.get(id).unwrap();
    next_room(&h, &view, id)
}

/// Takes the profile `worker` from `who` and leaves `reader` in its place, in `root`.
fn only_reader(k: &Kernel, who: &str) {
    k.assignments
        .borrow_mut()
        .retain(|(h, p, _)| !(h == who && *p == "worker"));
    k.assign(who, "reader", ROOT);
}

#[test]
fn the_test_kernel_answers_may_create_like_the_kernel() {
    // a creator in root who reads no rooms: no for the room, yes beside a task in it, and the
    // order in the room succeeds; the view names no rooms and no `room`
    let k = series_in_rooms();
    let h = k.who("worker");
    assert!(!h.may_create("r1", TASK));
    assert!(!h.may("r1", "create@tasks:Task").unwrap());
    assert!(h.may_create("t1", TASK));
    let view = h.get("t1").unwrap();
    assert_eq!(view["rooms"], json!([]));
    assert_eq!(view["room"], Value::Null);
    let r = h
        .order(&json!([{ "op": "create", "ref": "x", "room": "r1", "types": { TASK: { "subject": "x" } } }]))
        .unwrap();
    assert_eq!(k.rooms_of(r["x"].as_str().unwrap()), vec!["r1"]);
    // an assignment at a room makes the room readable as a room, and `room` names it
    k.assign("w3", "worker", "r1");
    assert!(k.who("w3").may_create("r1", TASK));
    let view = k.who("w3").get("t1").unwrap();
    assert_eq!(view["rooms"], json!(["r1"]));
    assert_eq!(view["room"], "r1");
}

#[test]
fn a_worker_who_reads_no_room_gets_the_successor_in_the_modules_room() {
    // asked beside the occurrence the worker may create; the order names `tasks` by name
    let k = series_in_rooms();
    let r = k
        .request("worker", "complete", &json!({ "id": "t1" }))
        .unwrap();
    assert_eq!(r["next"], "new-1");
    assert_eq!(k.placements_of("new-1"), placed(&[(ROOM_TASKS, "")]));
    assert!(
        k.log
            .borrow()
            .iter()
            .any(|(_, ops)| ops.to_string().contains("\"room\":\"tasks\""))
    );
    // the module's account only settled the state of the tasks: it created nothing
    assert!(no_create_as_carrier(&k));
    assert!(
        k.log
            .borrow()
            .iter()
            .all(|(who, _)| *who == "worker" || *who == SYSTEM)
    );
}

#[test]
fn an_actor_who_reads_the_room_creates_there() {
    let k = series_in_rooms();
    k.assign("w3", "worker", "r1");
    assert_eq!(room_for(&k, "w3", "t1").unwrap(), "r1");
    // rooms may come as objects
    let h = k.handle("w3", declared("advance"));
    assert_eq!(
        next_room(&h, &json!({ "rooms": [{ "id": "r1" }] }), "t1").unwrap(),
        "r1"
    );
}

#[test]
fn advance_and_adopt_choose_the_room_the_same_way() {
    // through advance: w3 completes, the owner's generator follows
    let k = series_in_rooms();
    k.assign("w3", "worker", "r1");
    assert_eq!(
        k.request("w3", "complete", &json!({ "id": "t1" })).unwrap()["pending"],
        true
    );
    assert_eq!(
        k.request("worker", "advance", &json!({ "series": "t1" }))
            .unwrap()["next"],
        "new-1"
    );
    assert_eq!(k.rooms_of("new-1"), vec![ROOM_TASKS]);

    // through adoptSeries: a done occurrence caught up at once, by someone who reads r1
    let k = series_in_rooms();
    k.assign("w3", "worker", "r1");
    k.request("w3", "complete", &json!({ "id": "t1" })).unwrap();
    k.assign("w2", "worker", "r1");
    assert_eq!(
        k.request("w2", "adoptSeries", &json!({ "id": "t1" }))
            .unwrap()["next"],
        "new-1"
    );
    assert_eq!(k.rooms_of("new-1"), vec!["r1"]);
    assert!(no_create_as_carrier(&k));
}

/// Whether the module's account created nothing: it only settles the state of tasks.
fn no_create_as_carrier(k: &Kernel) -> bool {
    k.log
        .borrow()
        .iter()
        .filter(|(who, _)| *who == SYSTEM)
        .all(|(_, ops)| !ops.to_string().contains("\"op\":\"create\""))
}

#[test]
fn an_occurrence_in_two_rooms_gets_a_successor_in_one() {
    // who reads both and may create only in r2 gets r2; r1, refused, is not asked again
    let k = series_in_rooms();
    also_in(&k, "t1", "r2");
    k.assign("w4", "reader", "r1");
    k.assign("w4", "worker", "r2");
    assert_eq!(k.who("w4").get("t1").unwrap()["rooms"], json!(["r1", "r2"]));
    assert_eq!(room_for(&k, "w4", "t1").unwrap(), "r2");
    // who reads neither gets the module room
    k.request("worker", "complete", &json!({ "id": "t1" }))
        .unwrap();
    assert_eq!(k.placements_of("new-1"), placed(&[(ROOM_TASKS, "")]));
}

#[test]
fn without_any_right_to_create_the_successor_stays_pending() {
    // the owner loses the right to create; someone who works in r1 completes
    let k = series_in_rooms();
    k.assign("w3", "worker", "r1");
    only_reader(&k, "worker");
    assert_eq!(
        err_id(room_for(&k, "worker", "t1").map(|r| json!(r))),
        "tasks.no_room"
    );
    let r = k.request("w3", "complete", &json!({ "id": "t1" })).unwrap();
    assert_eq!(
        r,
        json!({ "id": "t1", "changed": true, "next": null, "pending": true })
    );
    // the generator's runs succeed with the reason; it never comes to rest
    for _ in 0..5 {
        let r = k.run_generator("t1").unwrap().unwrap();
        assert_eq!(
            r,
            json!({ "series": "t1", "changed": false, "next": null, "pending": true, "reason": "no_room" })
        );
    }
    let (id, _) = k.generators_of("t1")[0].clone();
    assert!(!k.resting(&id));
    assert!(k.occurrences("t1").is_empty());
    // once the owner may create again, the next run creates the successor
    k.assign("worker", "worker", ROOT);
    assert_eq!(k.run_generator("t1").unwrap().unwrap()["next"], "new-1");
}

#[test]
fn a_generator_that_fails_three_times_rests_until_someone_adopts_the_series() {
    // w7 owns a series in a room below the one it may create in: every run is refused by the
    // kernel (rights.denied), so after three runs the generator rests
    let k = world();
    k.add_room("r1a", "r1a", Some("r1"));
    k.add_task("t1", "r1a", json!({ "subject": "Daily", "status": "done", "recurrence": "FREQ=DAILY", "due": "2026-11-02T09:00:00Z" }), json!({}));
    k.assign("w7", "worker", "r1");
    k.hook("w7", "onSeriesStart", &json!({ "id": "t1" }))
        .unwrap();
    for _ in 0..3 {
        assert_eq!(err_id(k.run_generator("t1").unwrap()), "rights.denied");
    }
    let (id, _) = k.generators_of("t1")[0].clone();
    assert!(k.resting(&id));
    assert!(k.run_generator("t1").is_none());
    // a worker who may write the template and create tasks adopts it: a new, active generator
    // in its identity, and the series goes on
    let r = k
        .request("worker", "adoptSeries", &json!({ "id": "t1" }))
        .unwrap();
    assert_eq!(r["next"], "new-1");
    assert_eq!(k.generators_of("t1")[0].1, "worker");
    assert!(!k.resting(&k.generators_of("t1")[0].0));
}

#[test]
fn tasks_trays_is_never_chosen() {
    // a task created directly in tasks-trays; a holder of tasks:assignee there reaches it
    let k = world();
    k.add_task("t1", ROOM_TRAYS, json!({ "subject": "Weekly", "status": "open", "recurrence": "FREQ=WEEKLY", "due": "2026-11-02T09:00:00Z" }), json!({}));
    k.hook("worker", "onSeriesStart", &json!({ "id": "t1" }))
        .unwrap();
    k.assign("z", "assignee", ROOM_TRAYS);
    assert!(k.who("z").get("t1").is_ok());
    assert!(k.who("z").may("t1", "write").unwrap());
    // who reads tasks-trays and may create only in `tasks`: tasks-trays is left out, and beside
    // the occurrence it may not create
    k.assign("w5", "worker", ROOM_TASKS);
    k.assign("w5", "reader", ROOM_TRAYS);
    assert_eq!(k.who("w5").get("t1").unwrap()["rooms"], json!([ROOM_TRAYS]));
    assert_eq!(
        err_id(room_for(&k, "w5", "t1").map(|r| json!(r))),
        "tasks.no_room"
    );
    // the worker gets the module room
    k.request("worker", "complete", &json!({ "id": "t1" }))
        .unwrap();
    assert_eq!(k.placements_of("new-1"), placed(&[(ROOM_TASKS, "")]));
}

#[test]
fn a_creator_in_one_room_fails_to_complete_in_a_room_below_it() {
    // w7 may create only in r1 and below and does not read the subroom r1a as a room: beside
    // the occurrence it may create, the order names `tasks`, and the kernel refuses it
    let k = world();
    k.add_room("r1a", "r1a", Some("r1"));
    k.add_task("t1", "r1a", json!({ "subject": "Daily", "status": "open", "recurrence": "FREQ=DAILY", "due": "2026-11-02T09:00:00Z" }), json!({}));
    k.assign("w7", "worker", "r1");
    k.hook("w7", "onSeriesStart", &json!({ "id": "t1" }))
        .unwrap();
    assert_eq!(k.who("w7").get("t1").unwrap()["rooms"], json!([]));
    assert_eq!(
        err_id(k.request("w7", "complete", &json!({ "id": "t1" }))),
        "rights.denied"
    );
    assert!(k.occurrences("t1").is_empty());
}

#[test]
fn a_parent_the_actor_may_not_write_leaves_the_successor_pending() {
    // the template t1 in r2 is a subtask of p in r1; w8 reads p and writes only in r2
    let k = world();
    k.add_task(
        "p",
        "r1",
        json!({ "subject": "Project", "status": "open" }),
        json!({}),
    );
    k.add_task("t1", "r2", json!({ "subject": "Weekly", "status": "open", "recurrence": "FREQ=WEEKLY", "due": "2026-11-02T09:00:00Z" }), json!({ "parent": ["p"] }));
    k.assign("w8", "reader", ROOT);
    k.assign("w8", "worker", "r2");
    k.hook("w8", "onSeriesStart", &json!({ "id": "t1" }))
        .unwrap();
    let r = k.request("w8", "complete", &json!({ "id": "t1" })).unwrap();
    assert_eq!(
        r,
        json!({ "id": "t1", "changed": true, "next": null, "pending": true, "reason": "parent_not_writable" })
    );
    let r = k.run_generator("t1").unwrap().unwrap();
    assert_eq!(
        r,
        json!({ "series": "t1", "changed": false, "next": null, "pending": true, "reason": "parent_not_writable" })
    );
    assert!(k.occurrences("t1").is_empty());
    // no order tried to create the successor
    assert!(
        k.log
            .borrow()
            .iter()
            .all(|(_, ops)| !ops.to_string().contains("\"create\""))
    );
}

#[test]
fn a_parent_with_a_type_the_actor_cannot_see_is_left_by_the_successor() {
    // p carries a part of another module that w9 may not read: p counts as that module's and takes
    // no subtasks, so the successor is created without it
    let k = world();
    k.add_task(
        "p",
        "r1",
        json!({ "subject": "Project", "status": "open" }),
        json!({}),
    );
    k.objects.borrow_mut().get_mut("p").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": "other:Thing", "attributes": {} }));
    k.add_task("t1", "r2", json!({ "subject": "Weekly", "status": "open", "recurrence": "FREQ=WEEKLY", "due": "2026-11-02T09:00:00Z" }), json!({ "parent": ["p"] }));
    k.assign("w9", "worker", "r1");
    k.assign("w9", "worker", "r2");
    let h = k.who("w9");
    assert!(!h.may("p", "write").unwrap());
    assert!(h.may("p", "write@tasks:Task").unwrap());
    k.hook("w9", "onSeriesStart", &json!({ "id": "t1" }))
        .unwrap();
    let r = k.request("w9", "complete", &json!({ "id": "t1" })).unwrap();
    let next = r["next"].as_str().unwrap();
    assert_eq!(k.refs(next, "parent"), json!([]));
    assert_eq!(r["parentLeft"], json!(["p"]));
}

#[test]
fn a_parent_the_actor_cannot_read_is_left_out() {
    // known gap: w10 does not see p, so the successor is created without it
    let k = world();
    k.add_task(
        "p",
        "r1",
        json!({ "subject": "Project", "status": "open" }),
        json!({}),
    );
    k.add_task("t1", "r2", json!({ "subject": "Weekly", "status": "open", "recurrence": "FREQ=WEEKLY", "due": "2026-11-02T09:00:00Z" }), json!({ "parent": ["p"] }));
    k.assign("w10", "worker", "r2");
    k.hook("w10", "onSeriesStart", &json!({ "id": "t1" }))
        .unwrap();
    let r = k
        .request("w10", "complete", &json!({ "id": "t1" }))
        .unwrap();
    let next = r["next"].as_str().unwrap();
    assert_eq!(k.refs(next, "parent"), json!([]));
    assert_eq!(k.rooms_of(next), vec!["r2"]);
}

#[test]
fn a_view_with_one_room_keeps_it() {
    // a view that names only `room` (older kernels)
    let k = started();
    let r = complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(k.obj(r["next"].as_str().unwrap())["room"], "r1");
}

#[test]
fn skipped_tasks_do_not_use_up_the_budget() {
    // 201 tasks the carrier may not write come first; the writable one after them is still reached
    let mut tasks: Vec<Value> = (0..201)
        .map(|i| {
            task_view(
                &format!("a{i:03}"),
                json!({ "status": "open", "eligible": true }),
            )
        })
        .collect();
    tasks.push(task_view(
        "z",
        json!({ "status": "open", "eligible": true }),
    ));
    let mut k = Kernel::with(tasks);
    k.unwritable = (0..201).map(|i| format!("a{i:03}")).collect();
    let r = k
        .atomic(|| escalate(&k.handle(SYSTEM, declared("escalate"))))
        .unwrap();
    assert_eq!(r["escalated"], json!(["z"]));
    // the answer names the first REPORT_MAX and counts them all
    assert_eq!(r["skipped"].as_array().unwrap().len(), REPORT_MAX);
    assert_eq!(r["skippedCount"], 201);
    assert_eq!(r["stopped"], Value::Null);
}

#[test]
fn a_task_gone_since_the_query_is_skipped() {
    let mut k = three_overdue();
    let b = k.objects.borrow_mut().remove("b").unwrap();
    k.ghosts.push(b);
    let r = k
        .atomic(|| escalate(&k.handle(SYSTEM, declared("escalate"))))
        .unwrap();
    assert_eq!(
        r,
        json!({ "escalated": ["a", "c"], "skipped": [{ "id": "b", "reason": "gone" }], "failed": [], "stopped": null })
    );
}

#[test]
fn params_that_are_no_object_are_kept() {
    let e: Value = serde_json::from_str(&with_param(
        r#"{"error_id":"x","params":"why"}"#.into(),
        "task",
        "t1",
    ))
    .unwrap();
    assert_eq!(e["params"], json!({ "detail": "why", "task": "t1" }));
}

#[test]
fn rights_of_a_whole_reach_four_levels_down() {
    let k = world();
    k.give_tray("h");
    k.add_task(
        "l0",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["h"] }),
    );
    for i in 1..=5 {
        k.add_task(
            &format!("l{i}"),
            "r2",
            json!({ "status": "open" }),
            json!({ "parent": [format!("l{}", i - 1)] }),
        );
    }
    let h = k.who("h");
    for i in 1..=4 {
        assert!(h.may(&format!("l{i}"), "write").unwrap(), "level {i}");
    }
    assert!(h.get("l5").is_err());
    assert!(!k.rooms_of("l5").contains(&"h-tasks".to_string()));
}

#[test]
fn rules_are_evaluated_once_at_the_end_of_the_order() {
    let k = world();
    k.give_tray("h");
    k.add_task("t", "r1", json!({ "status": "open" }), json!({}));
    let out = k.atomic(|| {
        k.who("worker").order(&assign_op("t", "h"))?;
        // within the order the rule has not placed the task yet
        assert_eq!(k.placements_of("t"), placed(&[("r1", "")]));
        Ok(json!({}))
    });
    out.unwrap();
    assert_eq!(
        k.placements_of("t"),
        placed(&[("r1", ""), ("h-tasks", "rule:tasks:tray")])
    );
}

#[test]
fn attaching_a_tray_by_order_places_the_holders_tasks() {
    let k = world();
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["h"] }),
    );
    k.add_room("h-tasks", "tasks", Some(ROOM_TRAYS));
    k.add_room("h-watch", "watch", Some(ROOM_TRAYS));
    let attach = json!([
        { "op": "attach", "id": "h", "type": TRAY, "values": { TRAY_SINCE: "2026-12-01T00:00:00Z" } },
        { "op": "link", "reference": "tasks:Tray.taskRoom", "from": "h", "to": "h-tasks" },
        { "op": "link", "reference": "tasks:Tray.watchRoom", "from": "h", "to": "h-watch" },
    ]);
    // a worker may not attach a tray; the carrier may, without write on the account, but not
    // without its required attribute
    assert_eq!(err_id(k.order_as("worker", &attach)), "rights.denied");
    let e = err(k.order_as(
        SYSTEM,
        &json!([{ "op": "attach", "id": "h", "type": TRAY }]),
    ));
    assert_eq!(e["error_id"], "value.required");
    assert_eq!(e["params"]["attribute"], TRAY_SINCE);
    k.order_as(SYSTEM, &attach).unwrap();
    assert_eq!(
        k.placements_of("t"),
        placed(&[("r1", ""), ("h-tasks", "rule:tasks:tray")])
    );
    let e = err(k.order_as(SYSTEM, &json!([{ "op": "attach", "id": "h", "type": TRAY, "values": { TRAY_SINCE: "2026-12-01T00:00:00Z" } }])));
    assert_eq!(e["error_id"], "type.already_attached");
    assert_eq!(e["status"], 409);
    assert_eq!(
        err_id(k.order_as(SYSTEM, &json!([{ "op": "move", "id": "t", "room": "r2" }]))),
        "order.bad_op"
    );
}

// ---------- trays ----------

/// `world()` with the module's link hooks on and a task `t` in `r1`.
fn hooked() -> Kernel {
    let mut k = world();
    k.hooks = true;
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({}),
    );
    k
}

/// The orders the carrier wrote.
fn carrier_orders(k: &Kernel) -> Vec<Value> {
    k.log
        .borrow()
        .iter()
        .filter(|(who, _)| *who == SYSTEM)
        .map(|(_, ops)| ops.clone())
        .collect()
}

#[test]
fn a_first_assignment_gives_a_group_its_tray() {
    let k = hooked();
    k.join("m", "g");
    k.order_as("worker", &assign_op("t", "g")).unwrap();
    assert!(part(&k.obj("g"), TRAY).is_some());
    let (task_room, watch_room) = k.trays_of("g");
    assert!(
        k.assignments
            .borrow()
            .contains(&("g".to_string(), "assignee", task_room.clone()))
    );
    assert!(
        k.assignments
            .borrow()
            .contains(&("g".to_string(), "escalation", watch_room.clone()))
    );
    // both rooms lie in tasks-trays, named without the holder
    for (room, name) in [(&task_room, "tasks"), (&watch_room, "watch")] {
        assert_eq!(first(&k.obj(room), "parent").unwrap(), ROOM_TRAYS);
        assert_eq!(part(&k.obj(room), ROOM).unwrap()["name"], name);
    }
    assert!(
        k.placements_of("t")
            .contains(&(task_room, "rule:tasks:tray".to_string()))
    );
    assert!(k.who("m").may("t", "write").unwrap());
    k.order_as("m", &rename_op("t", "Ours")).unwrap();
}

#[test]
fn an_escalation_target_reads_but_does_not_write() {
    let k = hooked();
    k.order_as(
        "worker",
        &json!([{ "op": "link", "reference": "tasks:Task.escalateTo", "from": "t", "to": "e" }]),
    )
    .unwrap();
    let (_, watch_room) = k.trays_of("e");
    assert_eq!(
        k.placements_of("t"),
        placed(&[("r1", ""), (watch_room.as_str(), "rule:tasks:watch")])
    );
    assert!(k.who("e").get("t").is_ok());
    assert!(!k.who("e").may("t", "write").unwrap());
    assert_eq!(k.refs("t", "assignees"), json!([]));
}

#[test]
fn the_tray_comes_in_one_order_and_its_attachment_places_the_task() {
    // the rules run before the hook and pass over h; they are not evaluated at the end of the
    // order, so only the re-evaluation when the tray is attached can place the task
    let mut k = hooked();
    k.rules_on_attach = true;
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    let orders = carrier_orders(&k);
    assert_eq!(orders.len(), 1);
    let ops = orders[0].as_array().unwrap();
    let creates = ops.iter().filter(|o| o["op"] == "create").count();
    let attaches = ops.iter().filter(|o| o["op"] == "attach").count();
    assert_eq!(
        (creates, attaches),
        (2, 1),
        "two rooms and the attached tray; the seats give the profiles"
    );
    let (task_room, _) = k.trays_of("h");
    assert_eq!(
        k.placements_of("t"),
        placed(&[("r1", ""), (task_room.as_str(), "rule:tasks:tray")])
    );
    assert!(k.who("h").may("t", "write").unwrap());
    // the tray carries when it was attached
    assert_eq!(
        part(&k.obj("h"), TRAY).unwrap()[TRAY_SINCE],
        "2026-11-27T15:00:00Z"
    );
}

#[test]
fn a_holder_with_a_tray_gets_nothing_new() {
    let k = hooked();
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    k.add_task("t2", "r1", json!({ "status": "open" }), json!({}));
    k.add_task("t3", "r1", json!({ "status": "open" }), json!({}));
    k.reads.borrow_mut().clear();
    // a second task, and two more in one order
    k.order_as("worker", &assign_op("t2", "h")).unwrap();
    let two = json!([assign_op("t3", "h")[0], { "op": "link", "reference": "tasks:Task.escalateTo", "from": "t2", "to": "h" }]);
    k.order_as("worker", &two).unwrap();
    assert_eq!(carrier_orders(&k).len(), 1);
    assert_eq!(k.objects.borrow().values().filter(|o| part(o, ROOM).is_some() && first(o, "parent").as_deref() == Some(ROOM_TRAYS)).count(), 2);
    // each hook read the holder once as the carrier, and besides only the tasks it settles
    let carrier_reads: Vec<String> = k
        .reads
        .borrow()
        .iter()
        .filter(|(who, id)| *who == SYSTEM && !["t", "t2", "t3"].contains(&id.as_str()))
        .map(|(_, id)| id.clone())
        .collect();
    assert_eq!(carrier_reads, vec!["h", "h", "h"]);
    let (task_room, _) = k.trays_of("h");
    assert!(k.rooms_of("t3").contains(&task_room));
}

#[test]
fn ensure_tray_answers_what_it_did() {
    let k = world();
    let hook = |other: &str| {
        k.hook("worker", "ensureTray", &json!({ "phase": "after", "on": "link", "type": TASK, "id": "t", "end": "assignees", "other": other }))
    };
    assert_eq!(hook("h").unwrap(), json!({ "tray": "created" }));
    assert_eq!(hook("h").unwrap(), json!({ "tray": "exists" }));
    // from the holder's side the holder is `id`
    let r = k.hook("worker", "ensureTray", &json!({ "phase": "after", "on": "link", "type": HOLDER, "id": "e", "end": "assignedTasks", "other": "t" })).unwrap();
    assert_eq!(r, json!({ "tray": "created" }));
    assert_eq!(
        err_id(k.hook(
            "worker",
            "ensureTray",
            &json!({ "end": "concerns", "other": "h" })
        )),
        "tasks.bad_params"
    );
}

#[test]
fn a_target_that_takes_no_tray_is_refused() {
    // a task carries no base:Carrier, and the kernel would not attach a tray to it
    let k = hooked();
    let carrier = k.handle(SYSTEM, declared("ensureTray"));
    let e = err(ensure_tray(&carrier, "t").map(|o| json!(o.as_str())));
    assert_eq!(e["error_id"], "tasks.not_a_holder");
    assert_eq!(e["status"], 422);
    assert!(carrier_orders(&k).is_empty());
}

#[test]
fn a_holder_the_carrier_cannot_read_gets_no_tray() {
    // as the kernel keeps an invited agent's account: out of the module's account's sight
    let mut k = hooked();
    k.hidden.insert(SYSTEM, ["h".to_string()].into());
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    assert_eq!(k.refs("t", "assignees"), json!(["h"]));
    assert!(part(&k.obj("h"), TRAY).is_none());
}

#[test]
fn hooks_run_directly_only_as_hooks() {
    let k = world();
    let e = err(k.request(
        "worker",
        "ensureTray",
        &json!({ "end": "assignees", "other": "h" }),
    ));
    assert_eq!(e["error_id"], "module.hook_only");
    assert!(part(&k.obj("h"), TRAY).is_none());
}

#[test]
fn escalating_gives_the_target_its_tray_and_both_rooms() {
    let k = hooked();
    k.add_task(
        "u",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({ "escalateTo": ["e"] }),
    );
    let r = k.request(SYSTEM, "escalate", &json!({})).unwrap();
    assert_eq!(r["escalated"], json!(["t", "u"]));
    let (task_room, watch_room) = k.trays_of("e");
    assert_eq!(
        k.placements_of("u"),
        placed(&[
            ("r1", ""),
            (task_room.as_str(), "rule:tasks:tray"),
            (watch_room.as_str(), "rule:tasks:watch")
        ])
    );
    assert!(k.who("e").may("u", "write").unwrap());
}

#[test]
fn a_failed_tray_fails_the_assignment() {
    let k = hooked();
    // the carrier may no longer create rooms in tasks-trays
    k.assignments
        .borrow_mut()
        .retain(|(h, p, _)| !(h == SYSTEM && *p == "trays"));
    let e = err(k.order_as("worker", &assign_op("t", "h")));
    assert_eq!(e["error_id"], "tasks.tray_failed");
    // only the kernel's error ID reaches the assigning user
    assert_eq!(
        e["params"],
        json!({ "holder": "h", "error": "rights.denied" })
    );
    assert_eq!(k.refs("t", "assignees"), json!([]));
    assert!(part(&k.obj("h"), TRAY).is_none());
    assert_eq!(k.placements_of("t"), placed(&[("r1", "")]));
}

#[test]
fn a_tray_attached_meanwhile_is_a_conflict_to_repeat() {
    let k = hooked();
    *k.attach_meanwhile.borrow_mut() = Some("h".to_string());
    let e = err(k.order_as("worker", &assign_op("t", "h")));
    assert_eq!(e["error_id"], "tasks.tray_conflict");
    assert_eq!(e["status"], 409);
    assert_eq!(e["params"]["holder"], "h");
    assert_eq!(k.refs("t", "assignees"), json!([]));
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    assert!(part(&k.obj("h"), TRAY).is_some());

    // the same kernel error without a tray to be seen is no conflict
    let mut k = hooked();
    k.refuse = [("h".to_string(), "type.already_attached")].into();
    let e = err(k.order_as("worker", &assign_op("t", "h")));
    assert_eq!(e["error_id"], "tasks.tray_failed");
    assert_eq!(e["params"]["error"], "type.already_attached");
}

#[test]
fn the_deadline_lies_with_its_task_in_the_new_tray_room() {
    let k = hooked();
    k.objects.borrow_mut().get_mut("t").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": DEADLINE, "attributes": { "direction": "against_us" } }));
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    assert!(k.who("h").may("t", "write@tasks:Deadline").unwrap());
}

#[test]
fn a_failed_order_fails_the_operation_even_when_swallowed() {
    let k = world();
    k.add_task("t", "r1", json!({ "status": "open" }), json!({}));
    let out = k.atomic(|| {
        k.who("worker").order(&rename_op("t", "Kept?"))?;
        // module code that ignores a refused order: the kernel still aborts the whole order
        let _ = k.who("reader").order(&rename_op("t", "Refused"));
        Ok(json!({ "fine": true }))
    });
    assert_eq!(err_id(out), "rights.denied");
    assert_eq!(k.attr("t", "subject"), Value::Null);
}

#[test]
fn without_a_room_closing_succeeds_and_leaves_the_successor_pending() {
    // the owner may create nowhere any more and sets the task done itself
    let k = series_in_rooms();
    only_reader(&k, "worker");
    k.assign("worker", "writer", "r1");
    k.order_as(
        "worker",
        &json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done" } } }]),
    )
    .unwrap();
    assert_eq!(k.attr("t1", "status"), "done");
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
    assert!(k.attr("t1", "advancedAt").is_null());
    assert!(k.occurrences("t1").is_empty());
}

/// A task `id` escalating to `boss` (without a tray) with `n` subtasks.
fn with_subtasks(k: &Kernel, id: &str, n: usize) {
    with_subtasks_to(k, id, n, "boss");
}

/// A task `id` escalating to `target` (without a tray) with `n` subtasks.
fn with_subtasks_to(k: &Kernel, id: &str, n: usize, target: &str) {
    if !k.objects.borrow().contains_key(target) {
        k.objects.borrow_mut().insert(target.into(), other(target));
    }
    let mut t = task_view(id, json!({ "status": "open", "eligible": true }));
    t["references"] = json!({ "escalateTo": [target] });
    k.objects.borrow_mut().insert(id.into(), t);
    for i in 0..n {
        let mut sub = task_view(&format!("{id}-sub{i:04}"), json!({ "status": "open" }));
        sub["references"] = json!({ "parent": [id] });
        k.objects
            .borrow_mut()
            .insert(sub["id"].as_str().unwrap().into(), sub);
    }
}

// ---------- migration ----------

/// A task placed in `room` with references, without evaluating the rules (call `apply_rules`).
fn put_task(k: &Kernel, id: &str, room: &str, refs: Value) {
    let mut t = task_view(id, json!({ "status": "open" }));
    t.as_object_mut().unwrap().remove("room");
    t["references"] = refs;
    k.objects.borrow_mut().insert(id.into(), t);
    k.placements
        .borrow_mut()
        .insert(id.into(), vec![(room.to_string(), String::new())]);
}

/// `n` subtasks of `parent`.
fn put_subtasks(k: &Kernel, parent: &str, n: usize) {
    for i in 0..n {
        put_task(
            k,
            &format!("{parent}-s{i:04}"),
            "r1",
            json!({ "parent": [parent] }),
        );
    }
}

fn upgrade(k: &Kernel, from: Value, state: Value) -> Result<Value, String> {
    k.hook(
        SYSTEM,
        "setUpTrays",
        &json!({ "on": "upgrade", "module": "tasks", "from": from, "to": "0.6.0", "state": state }),
    )
    .map(bare)
}

fn activate(k: &Kernel) -> Result<Value, String> {
    k.hook(
        SYSTEM,
        "setUpTrays",
        &json!({ "on": "activate", "module": "tasks", "version": "0.6.0" }),
    )
    .map(bare)
}

/// A lifecycle hook's answer without its running totals (`report`, `state.report`).
fn bare(mut v: Value) -> Value {
    if let Some(m) = v.as_object_mut() {
        m.remove("report");
    }
    if let Some(m) = v.get_mut("state").and_then(Value::as_object_mut) {
        m.remove("report");
    }
    v
}

/// Runs the upgrade section by section; the trays each section created.
fn upgrade_all(k: &Kernel, from: Value) -> Vec<usize> {
    let mut state = json!({});
    let mut sections = vec![];
    loop {
        let before = carrier_orders(k).len();
        let r = upgrade(k, from.clone(), state.clone()).unwrap();
        sections.push(carrier_orders(k).len() - before);
        if r["more"] != json!(true) {
            return sections;
        }
        assert!(sections.len() < 50, "the migration does not end");
        state = r["state"].clone();
    }
}

/// The holders named by tasks of the filter that have no tray, counted as the carrier reads them.
fn holders_without_tray(k: &Kernel) -> Vec<String> {
    let c = k.handle(SYSTEM, declared("repairTrays"));
    let mut missing = vec![];
    let mut after = Value::Null;
    loop {
        let page = c
            .query(
                TASK,
                &json!({ "where": HELD_FILTER, "after": after, "limit": 100 }),
            )
            .unwrap();
        for item in page["items"].as_array().unwrap() {
            let id = item["id"].as_str().unwrap();
            for end in ["assignees", "escalateTo"] {
                for h in c.ends(id, end, 0, 500).unwrap() {
                    if part(&c.get(&h).unwrap(), TRAY).is_none() && !missing.contains(&h) {
                        missing.push(h);
                    }
                }
            }
        }
        after = page["next"].clone();
        if after.is_null() {
            return missing;
        }
    }
}

/// `world()` with holders `p00` … and one task each, assigned to it.
fn holders_with_one_task(n: usize) -> Kernel {
    let k = world();
    for i in 0..n {
        k.add_holder(&format!("p{i:02}"), false);
        put_task(
            &k,
            &format!("t{i:02}"),
            "r1",
            json!({ "assignees": [format!("p{i:02}")] }),
        );
    }
    k.apply_rules();
    k
}

#[test]
fn the_migration_gives_every_holder_its_tray() {
    let k = world();
    put_task(
        &k,
        "t-a",
        "r1",
        json!({ "assignees": ["h"], "escalateTo": ["g"] }),
    );
    put_task(&k, "t-b", "r1", json!({ "assignees": ["e"] }));
    put_task(&k, "t-c", "r2", json!({ "escalateTo": ["h"] }));
    k.objects.borrow_mut().get_mut("t-b").unwrap()["parts"][0]["attributes"]["status"] =
        json!("done");
    k.freeze("t-c");
    k.apply_rules();
    // only open tasks count: e holds only a done one and gets no tray here (as a person account
    // it gets one in the accounts phase; here it is none)
    assert_eq!(
        upgrade(&k, Value::Null, json!({})).unwrap(),
        json!({ "trays": 2, "tasks": 2 })
    );
    assert!(part(&k.obj("e"), TRAY).is_none());
    for h in ["h", "g"] {
        assert_eq!(
            part(&k.obj(h), TRAY).unwrap()[TRAY_SINCE],
            "2026-11-27T15:00:00Z",
            "{h}"
        );
    }
    // no order wrote a task; the frozen one lies in its holder's watch room all the same
    for ops in carrier_orders(&k) {
        for op in ops.as_array().unwrap() {
            for key in ["id", "from"] {
                assert!(
                    !op[key].as_str().is_some_and(|x| x.starts_with("t-")),
                    "{op}"
                );
            }
        }
    }
    let (_, watch) = k.trays_of("h");
    assert!(
        k.placements_of("t-c")
            .contains(&(watch, "rule:tasks:watch".to_string()))
    );
    assert!(holders_without_tray(&k).is_empty());
}

#[test]
fn a_second_migration_writes_nothing_and_a_current_one_reads_nothing() {
    let k = holders_with_one_task(3);
    upgrade(&k, Value::Null, json!({})).unwrap();
    let orders = carrier_orders(&k).len();
    assert_eq!(
        upgrade(&k, json!("0.5.0"), json!({})).unwrap(),
        json!({ "trays": 0, "tasks": 3 })
    );
    assert_eq!(carrier_orders(&k).len(), orders);
    let queries = k.query_log.borrow().len();
    for from in ["0.9.0-alpha.1", "0.9.1", "1.0.0"] {
        assert_eq!(
            upgrade(&k, json!(from), json!({})).unwrap(),
            json!({ "skipped": "current" })
        );
    }
    assert_eq!(k.query_log.borrow().len(), queries);
}

#[test]
fn the_migration_goes_in_sections_by_cost_and_by_reads() {
    // 45 holders with one task each: 21 per tray, 19 fit into 400
    let k = holders_with_one_task(45);
    assert_eq!(upgrade_all(&k, Value::Null), vec![19, 19, 7]);
    assert!(holders_without_tray(&k).is_empty());
    let trays = k
        .objects
        .borrow()
        .values()
        .filter(|o| part(o, ROOM).is_some() && first(o, "parent").as_deref() == Some(ROOM_TRAYS))
        .count();
    assert_eq!(trays, 90, "two rooms per holder, no holder twice");

    // 20 holders with ten tasks of four subtasks each: 50 placements, 70 per tray, five per section
    let k = world();
    for h in 0..20 {
        k.add_holder(&format!("p{h:02}"), false);
        for t in 0..10 {
            let id = format!("q{h:02}-{t}");
            put_task(&k, &id, "r1", json!({ "assignees": [format!("p{h:02}")] }));
            put_subtasks(&k, &id, 4);
        }
    }
    k.apply_rules();
    assert_eq!(upgrade_all(&k, Value::Null), vec![5, 5, 5, 5]);

    // 400 tasks of a holder that has its tray: the section ends after 300 read, without an order
    let k = world();
    k.give_tray("h");
    for i in 0..400 {
        put_task(&k, &format!("t{i:03}"), "r1", json!({ "assignees": ["h"] }));
    }
    k.apply_rules();
    let r = upgrade(&k, Value::Null, json!({})).unwrap();
    assert_eq!(
        r,
        json!({ "more": true, "state": { "phase": "tasks", "after": "t299" } })
    );
    assert!(carrier_orders(&k).is_empty());
    assert_eq!(
        upgrade(&k, Value::Null, r["state"].clone()).unwrap(),
        json!({ "trays": 0, "tasks": 100 })
    );
}

#[test]
fn a_refused_tray_ends_the_migration_with_the_kernels_error() {
    let mut k = holders_with_one_task(3);
    k.refuse = [("p01".to_string(), "placement.denied")].into();
    let e = err(upgrade(&k, Value::Null, json!({})));
    assert_eq!(e["error_id"], "placement.denied");
    assert_eq!(e["params"]["holder"], "p01");
    // the hook's order failed as a whole: nothing stays
    assert!(part(&k.obj("p00"), TRAY).is_none());
    k.refuse.clear();
    assert_eq!(
        upgrade(&k, Value::Null, json!({})).unwrap(),
        json!({ "trays": 3, "tasks": 3 })
    );

    // the hook on a link wraps the same refusal
    let mut k = hooked();
    k.refuse = [("h".to_string(), "placement.denied")].into();
    let e = err(k.order_as("worker", &assign_op("t", "h")));
    assert_eq!(e["error_id"], "tasks.tray_failed");
    assert_eq!(e["status"], 409);
    assert_eq!(
        e["params"],
        json!({ "holder": "h", "error": "placement.denied" })
    );
}

#[test]
fn activate_works_in_sections_like_the_upgrade() {
    /// Runs `activate` section by section; the trays each section created.
    fn activate_all(k: &Kernel) -> Vec<usize> {
        let mut state = json!({});
        let mut sections = vec![];
        loop {
            let before = carrier_orders(k).len();
            let r = k
                .hook(
                    SYSTEM,
                    "setUpTrays",
                    &json!({ "on": "activate", "module": "tasks", "version": "0.9.0", "state": state }),
                )
                .unwrap();
            sections.push(carrier_orders(k).len() - before);
            if r["more"] != json!(true) {
                return sections;
            }
            assert!(sections.len() < 50, "activate does not end");
            state = r["state"].clone();
        }
    }
    // 30 holders do not fit one section: two sections, as for an upgrade
    let k = holders_with_one_task(30);
    assert_eq!(activate_all(&k), vec![19, 11]);
    assert!(holders_without_tray(&k).is_empty());
    // five holders fit one section; a new tenant ends at once
    let k = holders_with_one_task(5);
    assert_eq!(activate(&k).unwrap(), json!({ "trays": 5, "tasks": 5 }));
    let k = world();
    assert_eq!(activate(&k).unwrap(), json!({ "trays": 0, "tasks": 0 }));
    assert!(carrier_orders(&k).is_empty());
    // an unreadable `from` migrates
    let k = holders_with_one_task(2);
    assert_eq!(
        upgrade(&k, json!("not-a-version"), json!({})).unwrap(),
        json!({ "trays": 2, "tasks": 2 })
    );
    // 2,000 tasks; all holders but three have their trays: sections of 300 tasks, few writes
    let k = world();
    for i in 0..20 {
        let h = format!("w{i:02}");
        k.add_holder(&h, false);
        k.give_tray(&h);
    }
    for i in 0..1997 {
        put_task(
            &k,
            &format!("t{i:04}"),
            "r1",
            json!({ "assignees": [format!("w{:02}", i % 20)] }),
        );
    }
    for (i, h) in ["h", "e", "g"].iter().enumerate() {
        put_task(&k, &format!("u{i}"), "r1", json!({ "assignees": [h] }));
    }
    k.apply_rules();
    assert_eq!(activate_all(&k).iter().sum::<usize>(), 3);
    assert!(holders_without_tray(&k).is_empty());
}

#[test]
fn an_oversized_holder_is_left_out_of_the_migration_and_named() {
    let k = world();
    put_task(&k, "a", "r1", json!({ "assignees": ["e"] }));
    put_task(&k, "z", "r1", json!({ "assignees": ["h"] }));
    put_subtasks(&k, "z", OVERSIZED);
    k.apply_rules();
    // the first section gives e its tray and stops before h
    let r = upgrade(&k, Value::Null, json!({})).unwrap();
    assert_eq!(r["more"], true);
    assert!(part(&k.obj("e"), TRAY).is_some());
    let orders = carrier_orders(&k).len();
    // h is named and left out: a failed upgrade would lock the module in the tenant
    let r = upgrade(&k, Value::Null, r["state"].clone()).unwrap();
    assert_eq!(
        r["oversized"],
        json!([{ "holder": "h", "placements": OVERSIZED + 1 }])
    );
    assert_eq!(carrier_orders(&k).len(), orders);
    assert!(part(&k.obj("h"), TRAY).is_none());
    // the earlier section stays written
    assert!(part(&k.obj("e"), TRAY).is_some());
}

#[test]
fn queries_follow_no_reference_and_fall_back_without_the_named_filter() {
    let mut k = holders_with_one_task(3);
    k.no_named_filters = true;
    assert_eq!(
        upgrade(&k, Value::Null, json!({})).unwrap(),
        json!({ "trays": 3, "tasks": 3 })
    );
    // the refusal came laid out with spaces; the scan went on over all tasks, without a filter
    assert!(k.query_log.borrow().iter().any(|(_, w, _)| w.is_empty()));
    assert!(
        k.query_log
            .borrow()
            .iter()
            .all(|(_, w, _)| w == HELD_FILTER || w == ACCOUNTS_WHERE || w.is_empty())
    );
    let c = k.handle(SYSTEM, declared("repairTrays"));
    assert_eq!(
        err_id(c.query(HOLDER, &json!({ "where": "assignedTasks.exists()" }))),
        "query.path_not_allowed"
    );
    // the holders carrying a tray come from a query of the attached type, not from its attribute
    assert_eq!(
        err_id(c.query(
            HOLDER,
            &json!({ "where": format!("{TRAY_SINCE}.exists()") })
        )),
        "path.bad_filter"
    );
    let with_tray: Vec<Value> = c.query(TRAY, &json!({})).unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].clone())
        .collect();
    assert_eq!(with_tray, vec![json!("p00"), json!("p01"), json!("p02")]);
}

// ---------- repairTrays ----------

#[test]
fn repair_gives_a_tray_to_a_holder_the_hook_missed() {
    let k = world();
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["h"] }),
    );
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["created"], 1);
    assert_eq!(r["truncated"], false);
    let (task_room, _) = k.trays_of("h");
    assert!(k.rooms_of("t").contains(&task_room));
}

#[test]
fn repair_runs_only_as_the_carrier() {
    let k = world();
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["h"] }),
    );
    let e = err(k.request("worker", "repairTrays", &json!({})));
    assert_eq!(e["error_id"], "tasks.module_account_only");
    assert_eq!(e["status"], 422);
    assert!(part(&k.obj("h"), TRAY).is_none());
}

/// An ID in the form the kernel uses, spread evenly over the 256 start points.
fn spread_id(i: usize, n: usize) -> String {
    format!("{:02x}{:06x}-0000-0000-0000-000000000000", i * 256 / n, i)
}

#[test]
fn repair_moves_its_window_with_the_day() {
    let k = world();
    k.give_tray("e");
    let lonely = 777;
    for i in 0..1000 {
        let holder = if i == lonely { "h" } else { "e" };
        put_task(
            &k,
            &spread_id(i, 1000),
            "r1",
            json!({ "assignees": [holder] }),
        );
    }
    k.apply_rules();
    let epoch = DateTime::parse_from_rfc3339("2026-01-01T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let mut got = None;
    for day in 0..256 {
        *k.today.borrow_mut() = Some(epoch + Duration::days(day));
        let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
        assert_eq!(r["truncated"], true, "day {day}");
        if r["created"] == 1 {
            assert!(got.is_none());
            got = Some(day);
        }
    }
    // found on a day whose window of 300 tasks reaches the task
    let day = got.expect("the holder never got its tray");
    let start = day as usize * 1000 / 256;
    assert!(
        (start..start + 300).contains(&lonely) || start + 300 > 1000 && lonely < start + 300 - 1000,
        "day {day}"
    );
    // every start point is an ID of the kernel's form
    for (_, w, after) in k.query_log.borrow().iter() {
        if w == HELD_FILTER
            && let Some(a) = after.as_str()
        {
            assert_eq!(a.len(), 36, "{a}");
            assert!(a.chars().all(|c| c.is_ascii_hexdigit() || c == '-'), "{a}");
        }
    }

    // up to 300 tasks one run sees all of them
    let k = world();
    k.give_tray("e");
    for i in 0..200 {
        put_task(
            &k,
            &spread_id(i, 200),
            "r1",
            json!({ "assignees": [if i == 150 { "h" } else { "e" }] }),
        );
    }
    k.apply_rules();
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(
        (
            r["created"].clone(),
            r["truncated"].clone(),
            r["scanned"].clone()
        ),
        (json!(1), json!(false), json!(200))
    );
}

#[test]
fn repair_takes_down_the_trays_of_holders_no_longer_eligible() {
    let k = hooked();
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    k.add_task("t2", "r1", json!({ "status": "open" }), json!({}));
    k.order_as("worker", &assign_op("t2", "h")).unwrap();
    let (task_room, watch_room) = k.trays_of("h");
    assert!(k.who("h").get("t").is_ok());
    let none = |_: &Value| false;
    let h = k.handle(SYSTEM, declared("repairTrays"));
    let policy = Repair {
        eligible: &none,
        teardown: true,
    };
    // first run: the tray is detached and the rules take the placements back
    let r = k.atomic(|| repair_trays_with(&h, &policy)).unwrap();
    assert_eq!(
        (r["removed"].clone(), r["rooms"].clone()),
        (json!(1), json!(0))
    );
    assert!(part(&k.obj("h"), TRAY).is_none());
    assert!(k.who("h").get("t").is_err() && k.who("h").get("t2").is_err());
    assert!(k.objects.borrow().contains_key("t") && k.objects.borrow().contains_key("t2"));
    // a later run clears the rooms, and with them the assignments in them, without reading those
    let r = k.atomic(|| repair_trays_with(&h, &policy)).unwrap();
    assert_eq!(
        (r["removed"].clone(), r["rooms"].clone()),
        (json!(0), json!(2))
    );
    assert!(
        !k.objects.borrow().contains_key(&task_room)
            && !k.objects.borrow().contains_key(&watch_room)
    );
    assert!(!k.assignments.borrow().iter().any(|a| a.0 == "h"));
    // while eligible admits everyone, the schedule takes nothing down
    let k = world();
    k.give_tray("h");
    assert_eq!(
        k.request(SYSTEM, "repairTrays", &json!({})).unwrap()["removed"],
        0
    );
    assert!(part(&k.obj("h"), TRAY).is_some());
}

#[test]
fn a_tray_is_detached_only_with_its_ends_unlinked_in_the_same_order() {
    let k = hooked();
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    let (task_room, watch_room) = k.trays_of("h");
    // a bare detach leaves the ends behind: the kernel refuses the whole order
    let e = err(k.order_as(
        SYSTEM,
        &json!([{ "op": "detach", "id": "h", "type": TRAY }]),
    ));
    assert_eq!(
        (e["error_id"].clone(), e["params"]["reason"].clone()),
        (json!("integrity.violated"), json!("reference.type_lost"))
    );
    assert!(part(&k.obj("h"), TRAY).is_some());
    assert_eq!(first(&k.obj("h"), "taskRoom"), Some(task_room.clone()));
    // unlinking both ends first lets the detach through
    k.order_as(
        SYSTEM,
        &json!([
            { "op": "unlink", "id": "h", "end": "taskRoom" },
            { "op": "unlink", "id": "h", "end": "watchRoom" },
            { "op": "detach", "id": "h", "type": TRAY },
        ]),
    )
    .unwrap();
    assert!(part(&k.obj("h"), TRAY).is_none());
    // no tray names the rooms any more: they are orphans for the clean-up
    let h = k.handle(SYSTEM, declared("repairTrays"));
    assert!(
        h.ends(&task_room, END_TASK_ROOM_OF, 0, 1)
            .unwrap()
            .is_empty()
    );
    assert!(
        h.ends(&watch_room, END_WATCH_ROOM_OF, 0, 1)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn repair_writes_one_big_holder_per_run_and_names_the_oversized() {
    let k = world();
    k.add_holder("b1", false);
    k.add_holder("b2", false);
    put_task(&k, "a-o", "r1", json!({ "assignees": ["h"] }));
    put_subtasks(&k, "a-o", OVERSIZED);
    put_task(&k, "b-1", "r1", json!({ "assignees": ["b1"] }));
    put_subtasks(&k, "b-1", 449);
    put_task(&k, "c-2", "r1", json!({ "assignees": ["b2"] }));
    put_subtasks(&k, "c-2", 449);
    k.apply_rules();
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(
        (
            r["created"].clone(),
            r["oversized"].clone(),
            r["truncated"].clone()
        ),
        (json!(1), json!(["h"]), json!(true))
    );
    assert!(part(&k.obj("b1"), TRAY).is_some() && part(&k.obj("b2"), TRAY).is_none());
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(
        (r["created"].clone(), r["oversized"].clone()),
        (json!(1), json!(["h"]))
    );
    assert!(part(&k.obj("b2"), TRAY).is_some() && part(&k.obj("h"), TRAY).is_none());
}

/// Deletes a holder as the kernel would: its attachment, ends and assignments go, its rooms stay.
fn delete_holder(k: &Kernel, holder: &str) {
    k.objects.borrow_mut().remove(holder);
    k.placements.borrow_mut().remove(holder);
    k.assignments.borrow_mut().retain(|a| a.0 != holder);
}

#[test]
fn repair_clears_orphaned_rooms_only_when_it_created_nothing() {
    let k = world();
    k.add_holder("x", false);
    k.give_tray("x");
    let (a, b) = k.trays_of("x");
    delete_holder(&k, "x");
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["h"] }),
    );
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(
        (r["created"].clone(), r["rooms"].clone()),
        (json!(1), json!(0))
    );
    assert!(k.is_room(&a) && k.is_room(&b));
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(
        (
            r["created"].clone(),
            r["rooms"].clone(),
            r["roomsMore"].clone()
        ),
        (json!(0), json!(2), json!(false))
    );
    assert!(!k.objects.borrow().contains_key(&a) && !k.objects.borrow().contains_key(&b));
    // h's rooms are owned and stay
    let (task_room, _) = k.trays_of("h");
    assert!(k.is_room(&task_room));
}

#[test]
fn repair_keeps_rooms_with_content_and_sees_only_the_first_500() {
    let k = world();
    for i in 0..501 {
        k.add_room(&format!("o{i:03}"), "tasks", Some(ROOM_TRAYS));
    }
    put_task(&k, "t", "o000", json!({}));
    k.apply_rules();
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["roomsMore"], true);
    assert_eq!(r["notEmpty"], json!(["o000"]));
    assert_eq!(r["rooms"], ORPHAN_ROOMS_MAX);
    assert_eq!(r["truncated"], true);
    assert!(k.is_room("o000"));
}

#[test]
fn queries_give_references_only_when_asked() {
    let k = holders_with_one_task(1);
    let c = k.handle(SYSTEM, declared("setUpTrays"));
    let plain = c.query(TASK, &json!({ "where": HELD_FILTER })).unwrap();
    assert!(plain["items"][0].get("references").is_none());
    let asked = c
        .query(TASK, &json!({ "where": HELD_FILTER, "references": true }))
        .unwrap();
    assert_eq!(asked["items"][0]["references"]["assignees"], json!(["p00"]));
    // a kernel that leaves them out trips the guard instead of passing every holder over
    let mut k = holders_with_one_task(1);
    k.drop_references = true;
    let e = err(upgrade(&k, Value::Null, json!({})));
    assert_eq!(e["error_id"], "tasks.internal");
    assert!(carrier_orders(&k).is_empty());
}

#[test]
fn counting_placements_stops_reading_at_the_limit() {
    let k = world();
    for i in 0..5000 {
        put_task(&k, &format!("t{i:04}"), "r1", json!({ "assignees": ["h"] }));
    }
    k.apply_rules();
    k.ends_log.borrow_mut().clear();
    let r = upgrade(&k, Value::Null, json!({})).unwrap();
    assert_eq!(r["oversized"][0]["holder"], "h", "{r}");
    let pages = k
        .ends_log
        .borrow()
        .iter()
        .filter(|(id, end)| id == "h" && end == END_ASSIGNED)
        .count();
    assert!(pages <= (OVERSIZED + 1).div_ceil(500), "{pages} pages");
    assert_eq!(
        k.ends_log
            .borrow()
            .iter()
            .filter(|(id, end)| id == "h" && end == END_ESCALATIONS)
            .count(),
        0
    );
}

#[test]
fn repair_goes_on_past_holders_it_cannot_serve() {
    // (a holder the carrier cannot read does not even show in the references)
    let k = world();
    put_task(&k, "t-a", "r1", json!({}));
    // a task named as assignee: no holder of rights
    put_task(&k, "t-b", "r1", json!({ "assignees": ["t-a"] }));
    put_task(&k, "t-c", "r1", json!({ "assignees": ["h"] }));
    k.apply_rules();
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["created"], 1);
    assert_eq!(
        r["failed"],
        json!([{ "holder": "t-a", "error": "refused" }])
    );
    assert!(part(&k.obj("h"), TRAY).is_some());
}

#[test]
fn a_tray_from_another_order_ends_the_run() {
    // the kernel aborts the open order after the failed attach: migrate and repair end at once
    let k = holders_with_one_task(2);
    *k.attach_meanwhile.borrow_mut() = Some("p00".to_string());
    let e = err(upgrade(&k, Value::Null, json!({})));
    assert_eq!(e["error_id"], "tasks.tray_conflict");
    assert_eq!(e["params"]["holder"], "p00");
    assert!(part(&k.obj("p01"), TRAY).is_none());
    // the next run continues
    assert_eq!(
        upgrade(&k, Value::Null, json!({})).unwrap(),
        json!({ "trays": 2, "tasks": 2 })
    );

    let k = holders_with_one_task(1);
    *k.attach_meanwhile.borrow_mut() = Some("p00".to_string());
    assert_eq!(
        err_id(k.request(SYSTEM, "repairTrays", &json!({}))),
        "tasks.tray_conflict"
    );
}

#[test]
fn repair_keeps_a_room_with_content_it_cannot_see() {
    let k = world();
    k.add_room("o-a", "tasks", Some(ROOM_TRAYS));
    k.add_room("o-b", "tasks", Some(ROOM_TRAYS));
    // something of another module the carrier cannot read lies in o-a
    k.objects.borrow_mut().insert("x".into(), json!({ "id": "x", "parts": [{ "type": "other:Thing", "attributes": {} }], "references": {}, "_version": 1 }));
    k.placements
        .borrow_mut()
        .insert("x".into(), vec![("o-a".to_string(), String::new())]);
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(
        (r["rooms"].clone(), r["notEmpty"].clone()),
        (json!(1), json!(["o-a"]))
    );
    assert!(k.is_room("o-a") && !k.is_room("o-b"));
}

#[test]
fn the_window_of_rooms_moves_by_its_size_each_day() {
    let k = world();
    for i in 0..250 {
        k.add_room(&format!("o{i:03}"), "tasks", Some(ROOM_TRAYS));
        // something the carrier sees lies in each room, so none is deleted and all are named
        put_task(&k, &format!("x{i:03}"), &format!("o{i:03}"), json!({}));
    }
    k.apply_rules();
    let epoch = DateTime::parse_from_rfc3339("2026-01-01T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let mut firsts = vec![];
    for day in 0..3 {
        *k.today.borrow_mut() = Some(epoch + Duration::days(day));
        let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
        assert_eq!(r["notEmpty"].as_array().unwrap().len(), ROOMS_CHECKED);
        firsts.push(r["notEmpty"][0].clone());
    }
    assert_eq!(firsts, vec![json!("o000"), json!("o100"), json!("o200")]);
}

#[test]
fn teardown_passes_over_an_oversized_holder() {
    let k = world();
    k.give_tray("h");
    k.give_tray("e");
    put_task(&k, "a", "r1", json!({ "assignees": ["e"] }));
    put_subtasks(&k, "a", OVERSIZED);
    put_task(&k, "b", "r1", json!({ "assignees": ["h"] }));
    k.apply_rules();
    let none = |_: &Value| false;
    let c = k.handle(SYSTEM, declared("repairTrays"));
    let r = k
        .atomic(|| {
            repair_trays_with(
                &c,
                &Repair {
                    eligible: &none,
                    teardown: true,
                },
            )
        })
        .unwrap();
    assert_eq!(
        (r["removed"].clone(), r["oversized"].clone()),
        (json!(1), json!(["e"]))
    );
    assert!(part(&k.obj("h"), TRAY).is_none() && part(&k.obj("e"), TRAY).is_some());
}

/// An object of another module with `tasks:Task` attached: `foreign` is the module's type. An open
/// task, and one with a role, carry the marker `tasks:Open` as the module leaves them.
fn attached(id: &str, foreign: &str, task: Value, refs: Value) -> Value {
    let open = !matches!(task["status"].as_str(), Some("done" | "cancelled"))
        || task["role"].as_str().is_some_and(|r| !r.trim().is_empty());
    let mut parts = vec![
        json!({ "type": foreign, "attributes": {} }),
        json!({ "type": TASK, "attributes": task }),
    ];
    if open {
        parts.push(json!({ "type": OPEN, "attributes": {} }));
    }
    json!({ "id": id, "room": "r1", "_version": 1, "references": refs, "parts": parts })
}

/// `t` with the marker `tasks:Open`.
fn opened(mut t: Value) -> Value {
    let parts = t["parts"].as_array_mut().unwrap();
    if !parts.iter().any(|p| p["type"] == OPEN) {
        parts.push(json!({ "type": OPEN, "attributes": {} }));
    }
    t
}

/// `onTaskStep` as the kernel runs it: in the identity of the step, inside the hook's operation.
fn step(k: &Kernel, who: &'static str, params: &Value) -> Result<Value, String> {
    on_task_step(&k.handle(who, declared("onTaskStep")), params)
}

/// `checkTasks` as the kernel runs it at the end of an order: as the carrier, only reading.
fn check_end(k: &Kernel, changed: Value) -> Result<Value, String> {
    let params =
        json!({ "phase": "transaction", "type": TASK, "changed": changed, "page": 0, "pages": 1 });
    check_tasks(&k.handle(SYSTEM, declared("checkTasks")), &params)
}

/// One entry of `changed`: the object and what happened to it in the order.
fn entry(id: &str, kinds: &[&str]) -> Value {
    json!({ "id": id, "kinds": kinds, "attached": [], "detached": [], "by": "caller", "deleted": false })
}

/// The entry of an object that `tasks:Task` was attached to.
fn attached_entry(id: &str) -> Value {
    let mut e = entry(id, &["attach"]);
    e["attached"] = json!([TASK]);
    e
}

/// The parameters of `onTaskStep` after `tasks:Task` was attached with `values`: the kernel runs
/// the create hooks for it, with the operation in the shape of a create.
fn attach_with(id: &str, values: Value) -> Value {
    json!({ "phase": "after", "on": "create", "type": TASK, "id": id,
            "op": { "op": "attach", "id": id, "types": { TASK: values } } })
}

fn attach_op(id: &str) -> Value {
    attach_with(id, json!({ "subject": "s", "status": "open" }))
}

/// The parameters of `onTaskStep` after one update of the task with `values`.
/// The parameters of `onTaskStep` in phase `before` of an update of the task with `values`, on
/// the state before it.
fn before_update(id: &str, values: Value) -> Value {
    json!({ "phase": "before", "on": "update", "type": TASK, "id": id,
            "op": { "op": "update", "id": id, "types": { TASK: values } } })
}

fn update_with(id: &str, values: Value) -> Value {
    json!({ "phase": "after", "on": "update", "type": TASK, "id": id,
            "op": { "op": "update", "id": id, "types": { TASK: values } } })
}

/// The parameters of `onTaskStep` after a link of `tasks:Task.parent`, at the end `end` of `id`.
fn linked(id: &str, end: &str, other: &str) -> Value {
    let (from, to) = if end == "parent" {
        (id, other)
    } else {
        (other, id)
    };
    json!({ "phase": "after", "on": "link", "type": TASK, "id": id, "end": end, "other": other,
            "reference": "tasks:Task.parent",
            "op": { "op": "link", "reference": "tasks:Task.parent", "from": from, "to": to } })
}

/// The parameters of `onTaskStep` after `tasks:Task` was detached.
fn detached_params(id: &str) -> Value {
    json!({ "phase": "after", "on": "detach", "type": TASK, "id": id, "typeName": TASK,
            "op": { "op": "detach", "id": id, "type": TASK } })
}

#[test]
fn a_task_attached_to_an_object_needs_someone_responsible() {
    let k = Kernel::with(vec![
        attached(
            "c1",
            "dms:Channel",
            json!({ "subject": "Channel failing", "status": "open" }),
            json!({}),
        ),
        attached(
            "c2",
            "dms:Channel",
            json!({ "subject": "Channel failing", "status": "open", "role": "dms:channelOwner" }),
            json!({}),
        ),
        attached(
            "c3",
            "dms:Channel",
            json!({ "subject": "Channel failing", "status": "open" }),
            json!({ "assignees": ["p1"] }),
        ),
        attached(
            "c4",
            "dms:Channel",
            json!({ "subject": "Channel failing", "status": "open", "role": "  " }),
            json!({}),
        ),
    ]);
    assert_eq!(
        err_id(check_end(&k, json!([attached_entry("c1")]))),
        "tasks.no_responsible"
    );
    assert!(check_end(&k, json!([attached_entry("c2")])).is_ok());
    assert!(check_end(&k, json!([attached_entry("c3")])).is_ok());
    // a blank role is no role
    assert_eq!(
        err_id(check_end(&k, json!([attached_entry("c4")]))),
        "tasks.no_responsible"
    );
    // created together with the object (a project step, an approval): no one needs to be named
    let mut created = attached_entry("c1");
    created["kinds"] = json!(["create", "attach"]);
    assert!(check_end(&k, json!([created])).is_ok());
    // nor on a later update
    assert!(check_end(&k, json!([entry("c1", &["update"])])).is_ok());
}

#[test]
fn a_role_must_name_a_profile_of_a_module_the_object_carries() {
    let k = Kernel::with(vec![
        attached(
            "ok",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "mail:processOwner" }),
            json!({}),
        ),
        attached(
            "ns",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "dms:clerk" }),
            json!({}),
        ),
        attached(
            "own",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "tasks:worker" }),
            json!({}),
        ),
        attached(
            "form",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "processOwner" }),
            json!({}),
        ),
        attached(
            "upper",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "Mail:processOwner" }),
            json!({}),
        ),
        attached(
            "empty",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "mail:" }),
            json!({}),
        ),
        opened(task_view(
            "plain",
            json!({ "subject": "s", "status": "open", "role": "mail:processOwner" }),
        )),
    ]);
    k.objects
        .borrow_mut()
        .insert("mail-carrier".into(), carrier("mail-carrier", "mail"));
    let role_of = |id: &str| {
        k.objects.borrow()[id]["parts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["type"] == TASK)
            .unwrap()["attributes"]["role"]
            .clone()
    };
    let attach = |id: &str| {
        attach_with(
            id,
            json!({ "subject": "s", "status": "open", "role": role_of(id) }),
        )
    };
    assert!(step(&k, "mail-carrier", &attach("ok")).is_ok());
    for id in ["ns", "own", "form", "upper", "empty", "plain"] {
        assert_eq!(
            err_id(step(&k, "mail-carrier", &attach(id))),
            "tasks.role_invalid",
            "{id}"
        );
        // an update to such a role is checked before it, from a valid one (`plain` has the
        // valid role, but on an object without the module's type)
        if role_of(id) != role_of("ok") {
            let update = before_update("ok", json!({ "role": role_of(id) }));
            let e = err_id(step(&k, "mail-carrier", &update));
            assert!(
                e == "tasks.role_invalid" || e == "tasks.role_reserved",
                "{id}: {e}"
            );
        }
        // the value it has passes the update; the end of the order refuses it
        let same = before_update(id, json!({ "role": role_of(id) }));
        assert!(step(&k, "mail-carrier", &same).is_ok(), "{id}");
    }
    // a malformed role is refused at the end of any order that changes the task
    assert_eq!(
        err_id(check_end(&k, json!([entry("form", &["update"])]))),
        "tasks.role_invalid"
    );
    assert!(check_end(&k, json!([entry("ok", &["update"])])).is_ok());
}

#[test]
fn an_assignee_who_cannot_see_the_modules_type_may_still_work_on_the_task() {
    // the view of an assignee who reads only the task part: the module's type is not shown
    let k = Kernel::with(vec![opened(task_view(
        "m1",
        json!({ "subject": "Release the mailing", "status": "open", "role": "massmail:approver" }),
    ))]);
    assert!(
        step(
            &k,
            "caller",
            &update_with("m1", json!({ "status": "in_progress" }))
        )
        .is_ok()
    );
    // changing the role is the module's, whether or not the writer sees its type
    let set = before_update("m1", json!({ "role": "massmail:other" }));
    assert_eq!(err_id(step(&k, "caller", &set)), "tasks.role_reserved");
}

#[test]
fn an_attach_without_anyone_responsible_is_refused_at_the_end_of_the_order() {
    let mut k = Kernel::with(vec![
        json!({ "id": "c1", "room": "r1", "_version": 1, "references": {},
            "parts": [{ "type": "dms:Channel", "attributes": {} }] }),
        carrier("dms-carrier", "dms"),
        other("p1"),
    ]);
    k.creators = ["dms-carrier"].into();
    let attach = json!({ "op": "attach", "id": "c1", "type": TASK, "values": { "subject": "Channel failing", "status": "open" } });
    assert_eq!(
        err_id(k.order_as("dms-carrier", &json!([attach]))),
        "tasks.no_responsible"
    );
    assert!(part(&k.obj("c1"), TASK).is_none());
    assert!(part(&k.obj("c1"), OPEN).is_none());
    // the assignee linked by a later operation of the same order counts
    let assignee =
        json!({ "op": "link", "reference": "tasks:Task.assignees", "from": "c1", "to": "p1" });
    k.order_as("dms-carrier", &json!([attach, assignee]))
        .unwrap();
    assert!(part(&k.obj("c1"), TASK).is_some());
    assert!(part(&k.obj("c1"), OPEN).is_some());
}

#[test]
fn a_task_with_a_role_is_no_series_and_no_part_of_a_tree() {
    let mut sub = task_view("sub", json!({ "subject": "s", "status": "open" }));
    sub["references"] = json!({ "parent": ["withRole"] });
    let mut free = task_view("free", json!({ "subject": "s", "status": "open" }));
    free["references"] = json!({ "parent": ["plainParent"] });
    let k = Kernel::with(vec![
        attached(
            "series",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "mail:processOwner", "recurrence": "FREQ=WEEKLY" }),
            json!({}),
        ),
        attached(
            "child",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "mail:processOwner" }),
            json!({ "parent": ["p"] }),
        ),
        attached(
            "whole",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "mail:processOwner" }),
            json!({ "subtasks": ["s1"] }),
        ),
        attached(
            "withRole",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "role": "mail:processOwner" }),
            json!({}),
        ),
        task_view("plainParent", json!({ "subject": "s", "status": "open" })),
        sub,
        free,
    ]);
    let with = |id: &str| -> Value {
        let e = check_end(&k, json!([entry(id, &["link"])])).unwrap_err();
        serde_json::from_str::<Value>(&e).unwrap()["params"]["with"].clone()
    };
    assert_eq!(with("series"), json!("recurrence"));
    assert_eq!(with("child"), json!("parent"));
    assert_eq!(with("whole"), json!("subtasks"));
    // a subtask under a task with a role is refused at the subtask
    assert_eq!(
        err_id(check_end(&k, json!([entry("sub", &["link"])]))),
        "tasks.role_not_allowed"
    );
    assert!(check_end(&k, json!([entry("free", &["link"])])).is_ok());
    assert!(check_end(&k, json!([entry("withRole", &["link"])])).is_ok());
}

#[test]
fn without_trays_escalating_costs_one_link_per_target() {
    // this version places nothing: 100 overdue tasks to one target cost 2 each and go in one run
    let k = Kernel::with(vec![other("boss")]);
    for i in 0..100 {
        with_subtasks(&k, &format!("t{i:03}"), 0);
    }
    let r = k
        .atomic(|| escalate(&k.handle(SYSTEM, declared("escalate"))))
        .unwrap();
    assert_eq!(r["escalated"].as_array().unwrap().len(), 100);
    assert_eq!(r["skipped"], json!([]));
}

// ---------- cancelled and due on a day ----------

#[test]
fn cancelling_a_task_closes_it_and_the_series_goes_on() {
    let k = started();
    k.order_as(
        "owner",
        &json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "cancelled" } } }]),
    )
    .unwrap();
    assert_eq!(k.occurrences("t1"), vec!["new-1".to_string()]);
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
    assert_eq!(k.attr("new-1", "status"), "open");
    // done after cancelled changes nothing more
    k.order_as(
        "owner",
        &json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done" } } }]),
    )
    .unwrap();
    assert_eq!(k.occurrences("t1").len(), 1);
}

#[test]
fn opening_a_cancelled_task_again_clears_done_at() {
    let k = Kernel::with(vec![task_view(
        "t1",
        json!({ "status": "cancelled", "doneAt": "2026-11-01T00:00:00Z" }),
    )]);
    // another write on the closed task keeps it
    k.order_as(
        "caller",
        &json!([{ "op": "update", "id": "t1", "types": { TASK: { "subject": "x" } } }]),
    )
    .unwrap();
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-01T00:00:00Z");
    assert!(part(&k.obj("t1"), OPEN).is_none());
    k.order_as(
        "caller",
        &json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "open" } } }]),
    )
    .unwrap();
    assert_eq!(k.attr("t1", "doneAt"), Value::Null);
    assert!(part(&k.obj("t1"), OPEN).is_some());
}

#[test]
fn a_cancelled_task_is_not_escalated() {
    let mut cancelled = task_view("a-task", json!({ "status": "cancelled", "eligible": true }));
    cancelled["references"] = json!({ "escalateTo": ["boss"] });
    let mut open = task_view("b-task", json!({ "status": "open", "eligible": true }));
    open["references"] = json!({ "escalateTo": ["boss"] });
    let k = Kernel::with(vec![cancelled, open, other("boss")]);
    let r = escalate(&k.handle(SYSTEM, declared("escalate"))).unwrap();
    assert_eq!(r["escalated"], json!(["b-task"]));
    assert_eq!(escalation(&k, "a-task"), Value::Null);
    for f in [ESCALATE_TASKS, ESCALATE_DEADLINES] {
        assert!(f.contains("status != 'cancelled'"));
        assert!(f.contains("dueDate < today() or due < now()"));
    }
}

#[test]
fn completing_a_cancelled_occurrence_makes_it_done_without_a_second_successor() {
    let k = started();
    k.order_as(
        "owner",
        &json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "cancelled" } } }]),
    )
    .unwrap();
    assert_eq!(k.occurrences("t1"), vec!["new-1".to_string()]);
    let r = k
        .request("owner", "complete", &json!({ "id": "t1" }))
        .unwrap();
    assert_eq!(r["changed"], true);
    assert_eq!(r["next"], Value::Null);
    assert_eq!(k.attr("t1", "status"), "done");
    assert_eq!(k.occurrences("t1"), vec!["new-1".to_string()]);
}

#[test]
fn a_task_due_both_at_a_time_and_on_a_day_is_refused() {
    let k = Kernel::with(vec![
        task_view(
            "t1",
            json!({ "status": "open", "dueDate": "2026-12-24", "due": "2026-12-24T09:00:00Z" }),
        ),
        task_view("t2", json!({ "status": "open", "dueDate": "2026-12-24" })),
        // as 0.7.0-alpha.3 wrote a task due on a day: `due` at noon UTC of the day
        task_view(
            "legacy",
            json!({ "status": "open", "dueDate": "2026-12-24", "due": "2026-12-24T12:00:00Z" }),
        ),
    ]);
    let e = check_end(&k, json!([entry("t1", &["link"])])).unwrap_err();
    assert_eq!(
        err_id(Err::<Value, String>(e.clone())),
        "tasks.due_and_due_date"
    );
    assert!(e.contains("\"status\":422"));
    assert!(check_end(&k, json!([entry("t2", &["link"])])).is_ok());
    // completing or escalating such a task of an earlier version is not stuck on it
    assert!(check_end(&k, json!([entry("legacy", &["link"])])).is_ok());
}

fn with_due_day(k: Kernel, day: &str) -> Kernel {
    {
        let mut o = k.objects.borrow_mut();
        let t = o.get_mut("t1").unwrap()["parts"][0]["attributes"]
            .as_object_mut()
            .unwrap();
        t.remove("due");
        t.insert("dueDate".into(), json!(day));
    }
    k
}

#[test]
fn the_successor_of_a_task_due_on_a_day_is_due_on_a_day_without_a_time() {
    let k = start(with_due_day(monthly(), "2026-11-02"));
    let r = complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    assert_eq!(r["next"], "new-1");
    assert_eq!(r["dueDate"], "2026-12-07");
    assert_eq!(k.attr("new-1", "dueDate"), "2026-12-07");
    assert_eq!(k.attr("new-1", "due"), Value::Null);
    // plannedAt moves by as much as the day: from noon UTC of one day to noon UTC of the next
    assert_eq!(k.attr("new-1", "plannedAt"), "2026-12-04T09:00:00Z");
}

#[test]
fn a_successor_from_a_rule_with_an_hour_is_due_on_the_day_of_the_rules_date() {
    let task = json!({ "subject": "S", "dueDate": "2026-11-02" });
    let due = DateTime::parse_from_rfc3339("2026-11-02T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let next = DateTime::parse_from_rfc3339("2026-11-09T07:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let v = next_occurrence(task.as_object().unwrap(), None, Some(due), next);
    assert_eq!(v[TASK]["dueDate"], "2026-11-09");
    assert!(v[TASK].get("due").is_none());
}

#[test]
fn the_latest_occurrence_is_found_by_its_day_too() {
    let k = with_due_day(monthly(), "2026-11-02");
    let mut o1 = task_view("o1", json!({ "status": "done", "dueDate": "2026-12-07" }));
    o1["references"] = json!({ "series": ["t1"] });
    let mut o2 = task_view(
        "o2",
        json!({ "status": "open", "due": "2026-12-06T09:00:00Z" }),
    );
    o2["references"] = json!({ "series": ["t1"] });
    k.objects.borrow_mut().insert("o1".into(), o1);
    k.objects.borrow_mut().insert("o2".into(), o2);
    assert_eq!(
        latest_occurrence(&k.who("owner"), "t1").unwrap(),
        Some("o1".to_string())
    );
}

#[test]
fn linking_a_task_with_a_role_under_a_parent_is_refused_from_either_end() {
    let k = Kernel::with(vec![
        attached(
            "channel",
            "dms:Channel",
            json!({ "subject": "s", "status": "open", "role": "dms:intakeResponsible" }),
            json!({ "parent": ["mine"] }),
        ),
        {
            let mut t = task_view("mine", json!({ "subject": "m", "status": "open" }));
            t["references"] = json!({ "subtasks": ["channel"] });
            t
        },
    ]);
    // the subtask is changed (`link`), its whole gets `part`
    let e = check_end(
        &k,
        json!([entry("channel", &["link"]), entry("mine", &["part"])]),
    )
    .unwrap_err();
    assert_eq!(
        err_id(Err::<Value, String>(e.clone())),
        "tasks.role_not_allowed"
    );
    assert!(e.contains("\"with\":\"parent\""));
    // from the parent's end only a role on the parent counts, and this parent has none
    assert!(check_end(&k, json!([entry("mine", &["part"])])).is_ok());
}

#[test]
fn another_modules_object_cannot_be_hung_under_a_task_by_a_link() {
    let k = Kernel::with(vec![
        attached(
            "record",
            "dms:Record",
            json!({ "subject": "s", "status": "open" }),
            json!({ "parent": ["mine"], "assignees": ["p1"] }),
        ),
        {
            let mut t = task_view("plain", json!({ "subject": "p", "status": "open" }));
            t["references"] = json!({ "parent": ["mine"] });
            t
        },
        task_view("mine", json!({ "subject": "m", "status": "open" })),
        other("p1"),
        carrier("dms-carrier", "dms"),
    ]);
    let e = step(&k, "dms-carrier", &linked("record", "parent", "mine")).unwrap_err();
    assert_eq!(
        err_id(Err::<Value, String>(e.clone())),
        "tasks.part_not_allowed"
    );
    assert!(e.contains("\"type\":\"dms:Record\""));
    assert!(step(&k, "dms-carrier", &linked("plain", "parent", "mine")).is_ok());
    // creating or attaching it under a parent is refused like the link
    assert_eq!(
        err_id(step(&k, "dms-carrier", &attach_op("record"))),
        "tasks.part_not_allowed"
    );
    // an object of an earlier version is not stuck on its updates
    let update = update_with("record", json!({ "subject": "t" }));
    assert!(step(&k, "dms-carrier", &update).is_ok());
}

#[test]
fn a_task_on_an_object_with_base_types_may_be_hung_under_a_task() {
    let k = Kernel::with(vec![
        attached(
            "person",
            "base:Person",
            json!({ "subject": "s", "status": "open" }),
            json!({ "parent": ["mine"], "assignees": ["p1"] }),
        ),
        task_view("mine", json!({ "subject": "m", "status": "open" })),
        other("p1"),
    ]);
    assert!(step(&k, "caller", &linked("person", "parent", "mine")).is_ok());
    assert!(step(&k, "caller", &linked("mine", "subtasks", "person")).is_ok());
}

#[test]
fn both_dates_are_refused_only_at_the_end_of_the_order() {
    let k = Kernel::with(vec![task_view(
        "t2",
        json!({ "subject": "s", "status": "open", "dueDate": "2026-12-24" }),
    )]);
    // from a day to a time in two operations: both dates only in between
    k.order_as(
        "caller",
        &json!([
            { "op": "update", "id": "t2", "types": { TASK: { "due": "2026-12-24T09:00:00Z" } } },
            { "op": "update", "id": "t2", "types": { TASK: { "dueDate": null } } }
        ]),
    )
    .unwrap();
    assert_eq!(k.attr("t2", "due"), "2026-12-24T09:00:00Z");
    assert_eq!(k.attr("t2", "dueDate"), Value::Null);
    // both at the end: the whole order is refused
    assert_eq!(
        err_id(k.order_as(
            "caller",
            &json!([{ "op": "update", "id": "t2", "types": { TASK: { "dueDate": "2026-12-31" } } }]),
        )),
        "tasks.due_and_due_date"
    );
    assert_eq!(k.attr("t2", "dueDate"), Value::Null);
}

#[test]
fn a_rule_of_the_end_state_lets_a_later_operation_settle_it() {
    let k = Kernel::with(vec![
        attached(
            "series",
            "mail:CutRecord",
            json!({ "subject": "s", "status": "open", "recurrence": "FREQ=WEEKLY" }),
            json!({}),
        ),
        carrier("mail-carrier", "mail"),
    ]);
    let role = json!({ "op": "update", "id": "series", "types": { TASK: { "role": "mail:processOwner" } } });
    let no_rule =
        json!({ "op": "update", "id": "series", "types": { TASK: { "recurrence": null } } });
    // a role on a series: refused at the end of the order
    assert_eq!(
        err_id(k.order_as("mail-carrier", &json!([role]))),
        "tasks.role_not_allowed"
    );
    assert_eq!(k.attr("series", "role"), Value::Null);
    // a later operation of the same order clears the rule: passes
    k.order_as("mail-carrier", &json!([role, no_rule])).unwrap();
    assert_eq!(k.attr("series", "role"), "mail:processOwner");
}

#[test]
fn another_modules_object_linked_under_a_task_is_refused_after_the_link() {
    let k = Kernel::with(vec![
        attached(
            "record",
            "dms:Record",
            json!({ "subject": "s", "status": "open", "role": "dms:intakeResponsible" }),
            json!({}),
        ),
        task_view("mine", json!({ "subject": "m", "status": "open" })),
    ]);
    let link =
        json!([{ "op": "link", "reference": "tasks:Task.parent", "from": "record", "to": "mine" }]);
    // with a role it is a rule of the end state; without one the step refuses it
    assert_eq!(
        err_id(k.order_as("caller", &link)),
        "tasks.role_not_allowed"
    );
    k.objects.borrow_mut().get_mut("record").unwrap()["parts"][1]["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("role");
    assert_eq!(
        err_id(k.order_as("caller", &link)),
        "tasks.part_not_allowed"
    );
    assert_eq!(k.refs("record", "parent"), json!([]));
}

#[test]
fn only_the_carrier_of_the_objects_module_writes_its_role() {
    let k = Kernel::with(vec![
        attached(
            "chan",
            "dms:Channel",
            json!({ "subject": "s", "status": "open", "role": "dms:stockResponsible" }),
            json!({}),
        ),
        task_view("plain", json!({ "subject": "s", "status": "open" })),
        carrier("dms-carrier", "dms"),
        carrier("mail-carrier", "mail"),
    ]);
    let writes = |values: Value| update_with("chan", values);
    let role = before_update("chan", json!({ "role": "dms:other" }));
    // the holder of the role hands the task on within the same module: refused
    assert_eq!(err_id(step(&k, "caller", &role)), "tasks.role_reserved");
    assert_eq!(
        err_id(step(&k, "mail-carrier", &role)),
        "tasks.role_reserved"
    );
    assert!(step(&k, "dms-carrier", &role).is_ok());
    // clearing the role is the module's, too
    let cleared = before_update("chan", json!({ "role": null }));
    assert_eq!(err_id(step(&k, "caller", &cleared)), "tasks.role_reserved");
    assert!(step(&k, "dms-carrier", &cleared).is_ok());
    // the role sent back as it is changes nothing and passes
    let same = before_update(
        "chan",
        json!({ "role": "dms:stockResponsible", "status": "waiting" }),
    );
    assert!(step(&k, "caller", &same).is_ok());
    // work on the task without the role stays open to the holder
    assert!(step(&k, "caller", &writes(json!({ "status": "in_progress" }))).is_ok());
    // a person's order that writes the role is refused as a whole
    assert_eq!(
        err_id(k.order_as(
            "caller",
            &json!([{ "op": "update", "id": "chan", "types": { TASK: { "role": "dms:other", "subject": "x" } } }]),
        )),
        "tasks.role_reserved"
    );
    assert_eq!(k.attr("chan", "subject"), "s");
}

#[test]
fn an_account_the_hook_cannot_read_is_no_carrier() {
    let k = Kernel::with(vec![attached(
        "chan",
        "dms:Channel",
        json!({ "subject": "s", "status": "open", "role": "dms:stockResponsible" }),
        json!({}),
    )]);
    // "ghost" is not among the objects: reading the account fails
    let role = before_update("chan", json!({ "role": "dms:other" }));
    assert_eq!(err_id(step(&k, "ghost", &role)), "tasks.role_reserved");
}

#[test]
fn the_carrier_is_recognised_through_the_modules_own_carrier_inside_the_hook() {
    let mut k = Kernel::with(vec![
        attached(
            "chan",
            "dms:Channel",
            json!({ "subject": "s", "status": "open", "role": "dms:stockResponsible" }),
            json!({}),
        ),
        carrier("dms-carrier", "dms"),
    ]);
    let role = before_update("chan", json!({ "role": "dms:other" }));
    // a carrier does not see `base:Registered` on its own account; the carrier of tasks does
    k.hidden
        .insert("dms-carrier", ["dms-carrier".to_string()].into());
    assert!(step(&k, "dms-carrier", &role).is_ok());
    // without the carrier of tasks (a handle that may not impersonate) it is not recognised
    assert_eq!(
        err_id(on_task_step(&k.who("dms-carrier"), &role)),
        "tasks.role_reserved"
    );
    assert_eq!(err_id(step(&k, "caller", &role)), "tasks.role_reserved");
    assert_eq!(err_id(step(&k, "ghost", &role)), "tasks.role_reserved");
}

#[test]
fn attaching_again_does_not_bring_back_the_old_run() {
    let k = Kernel::with(vec![
        attached(
            "rec",
            "dms:Record",
            json!({ "subject": "new message", "status": "done", "doneAt": "2026-12-01T10:00:00Z",
                "escalatedAt": "2026-12-02T10:00:00Z", "due": "2026-12-01T09:00:00Z", "role": "dms:intakeResponsible",
                "description": "old notes" }),
            json!({}),
        ),
        carrier("dms-carrier", "dms"),
    ]);
    let attach = attach_with(
        "rec",
        json!({ "subject": "new message", "role": "dms:intakeResponsible", "dueDate": "2026-12-24" }),
    );
    {
        let mut o = k.objects.borrow_mut();
        o.get_mut("rec").unwrap()["parts"][1]["attributes"]["dueDate"] = json!("2026-12-24");
    }
    assert!(step(&k, "dms-carrier", &attach).is_ok());
    let t = k.objects.borrow()["rec"]["parts"][1]["attributes"].clone();
    assert_eq!(t["status"], "open");
    assert!(t.get("description").is_none_or(Value::is_null));
    assert!(t.get("doneAt").is_none_or(Value::is_null));
    assert!(t.get("escalatedAt").is_none_or(Value::is_null));
    // the old time is gone, the day the attach wrote stays: no refusal for both dates
    assert!(t.get("due").is_none_or(Value::is_null));
    assert_eq!(t["dueDate"], "2026-12-24");
    assert_eq!(t["role"], "dms:intakeResponsible");
    // an update is no attach: nothing is reset
    let update = update_with("rec", json!({ "status": "in_progress" }));
    k.objects.borrow_mut().get_mut("rec").unwrap()["parts"][1]["attributes"]["escalatedAt"] =
        json!("2026-12-03T10:00:00Z");
    assert!(step(&k, "dms-carrier", &update).is_ok());
    assert_eq!(
        k.objects.borrow()["rec"]["parts"][1]["attributes"]["escalatedAt"],
        "2026-12-03T10:00:00Z"
    );
}

#[test]
fn a_first_attach_writes_nothing() {
    let k = Kernel::with(vec![
        attached(
            "fresh",
            "dms:Record",
            json!({ "subject": "s", "status": "open", "role": "dms:intakeResponsible" }),
            json!({}),
        ),
        attached(
            "closed",
            "dms:Record",
            json!({ "subject": "s", "status": "done", "doneAt": "2026-12-01T10:00:00Z" }),
            json!({}),
        ),
        carrier("dms-carrier", "dms"),
    ]);
    let before = k.objects.borrow()["fresh"].clone();
    let fresh = attach_with(
        "fresh",
        json!({ "subject": "s", "status": "open", "role": "dms:intakeResponsible" }),
    );
    assert!(step(&k, "dms-carrier", &fresh).is_ok());
    assert_eq!(k.objects.borrow()["fresh"], before);
    assert_eq!(k.writes(), 0);
    // a status the attach writes stays, so does what it writes of the run
    let closed = attach_with(
        "closed",
        json!({ "subject": "s", "status": "done", "doneAt": "2026-12-01T10:00:00Z" }),
    );
    assert!(step(&k, "dms-carrier", &closed).is_ok());
    let t = k.objects.borrow()["closed"]["parts"][1]["attributes"].clone();
    assert_eq!(t["status"], "done");
    assert_eq!(t["doneAt"], "2026-12-01T10:00:00Z");
    assert_eq!(k.writes(), 0);
}

#[test]
fn a_role_brought_back_is_cleared_only_when_the_modules_carrier_attaches() {
    let mut k = Kernel::with(vec![
        attached(
            "rec",
            "dms:Record",
            json!({ "subject": "s", "status": "open", "role": "dms:intakeResponsible" }),
            json!({ "assignees": ["p1"] }),
        ),
        carrier("dms-carrier", "dms"),
        other("p1"),
    ]);
    k.partial_writers = ["caller", "dms-carrier"].into();
    let attach = attach_with("rec", json!({ "subject": "s" }));
    let role = || k.objects.borrow()["rec"]["parts"][1]["attributes"]["role"].clone();
    // a person who may not write the dms part does not attach the task at all, so the role stays
    assert_eq!(err_id(step(&k, "caller", &attach)), "tasks.part_reserved");
    assert_eq!(role(), "dms:intakeResponsible");
    assert!(step(&k, "dms-carrier", &attach).is_ok());
    assert!(role().is_null());
}

#[test]
fn a_task_with_a_role_is_not_closed_by_anyone() {
    let k = Kernel::with(vec![
        attached(
            "rec",
            "dms:Record",
            json!({ "subject": "s", "status": "done", "role": "dms:intakeResponsible" }),
            json!({}),
        ),
        carrier("dms-carrier", "dms"),
    ]);
    let writes = |status: &str| update_with("rec", json!({ "status": status }));
    for who in ["caller", "dms-carrier"] {
        assert_eq!(
            err_id(step(&k, who, &writes("done"))),
            "tasks.status_reserved"
        );
    }
    k.objects.borrow_mut().get_mut("rec").unwrap()["parts"][1]["attributes"]["status"] =
        json!("cancelled");
    assert_eq!(
        err_id(step(&k, "caller", &writes("cancelled"))),
        "tasks.status_reserved"
    );
    // working on it stays open, and a task closed before is not stuck on other writes
    k.objects.borrow_mut().get_mut("rec").unwrap()["parts"][1]["attributes"]["status"] =
        json!("waiting");
    assert!(step(&k, "caller", &writes("waiting")).is_ok());
    k.objects.borrow_mut().get_mut("rec").unwrap()["parts"][1]["attributes"]["status"] =
        json!("done");
    let note = update_with("rec", json!({ "subject": "t" }));
    assert!(step(&k, "caller", &note).is_ok());
    // through an order: refused as a whole, also through complete
    k.objects.borrow_mut().get_mut("rec").unwrap()["parts"][1]["attributes"]["status"] =
        json!("in_progress");
    assert_eq!(
        err_id(k.request("caller", "complete", &json!({ "id": "rec" }))),
        "tasks.status_reserved"
    );
    assert_eq!(k.attr("rec", "status"), "in_progress");
}

#[test]
fn waiting_for_written_while_the_task_does_not_wait_is_refused_not_dropped() {
    let k = Kernel::with(vec![
        task_view("o", json!({ "subject": "s", "status": "open" })),
        task_view(
            "w",
            json!({ "subject": "s", "status": "waiting", "waitingFor": "the customer" }),
        ),
    ]);
    let update = |id: &str, values: Value| {
        k.order_as(
            "caller",
            &json!([{ "op": "update", "id": id, "types": { TASK: values } }]),
        )
    };
    // on an open task: refused with the reason, nothing written
    let e = err(update("o", json!({ "waitingFor": "the customer" })));
    assert_eq!(
        (
            e["error_id"].clone(),
            e["status"].clone(),
            e["params"].clone()
        ),
        (
            json!("tasks.waiting_for_needs_waiting"),
            json!(422),
            json!({ "id": "o", "status": "open" })
        )
    );
    assert!(k.attr("o", "waitingFor").is_null());
    // together with status waiting it is kept
    update(
        "o",
        json!({ "status": "waiting", "waitingFor": "the customer" }),
    )
    .unwrap();
    assert_eq!(k.attr("o", "waitingFor"), "the customer");
    // a new value while the status leaves waiting: refused
    assert_eq!(
        err_id(update(
            "w",
            json!({ "status": "open", "waitingFor": "the supplier" })
        )),
        "tasks.waiting_for_needs_waiting"
    );
    // the value it has, sent back with the new status: passes and is cleared as before
    update(
        "w",
        json!({ "status": "open", "waitingFor": "the customer" }),
    )
    .unwrap();
    assert!(k.attr("w", "waitingFor").is_null());
    // clearing it is always fine
    update("o", json!({ "status": "open", "waitingFor": null })).unwrap();
    assert!(k.attr("o", "waitingFor").is_null());
    // an empty or blank text counts as no value, as null does
    for blank in ["", "   "] {
        update("o", json!({ "status": "open", "waitingFor": blank })).unwrap();
        update("o", json!({ "waitingFor": blank })).unwrap();
        assert!(
            k.attr("o", "waitingFor")
                .as_str()
                .is_none_or(|s| s.trim().is_empty()),
            "{blank:?}"
        );
    }
}

#[test]
fn waiting_for_is_cleared_once_the_task_waits_no_more() {
    let k = Kernel::with(vec![
        task_view(
            "w",
            json!({ "subject": "s", "status": "waiting", "waitingFor": "the customer" }),
        ),
        task_view(
            "still",
            json!({ "subject": "s", "status": "waiting", "waitingFor": "the customer" }),
        ),
        task_view(
            "closed",
            json!({ "subject": "s", "status": "waiting", "waitingFor": "the customer" }),
        ),
    ]);
    let update = |id: &str, values: Value| {
        k.order_as(
            "caller",
            &json!([{ "op": "update", "id": id, "types": { TASK: values } }]),
        )
        .unwrap()
    };
    update("w", json!({ "status": "open" }));
    assert!(k.attr("w", "waitingFor").is_null());
    update("still", json!({ "subject": "t" }));
    assert_eq!(k.attr("still", "waitingFor"), "the customer");
    // a task closed while it still waited: waitingFor goes, doneAt comes, in one write
    let writes = k.writes();
    update("closed", json!({ "status": "done" }));
    assert!(k.attr("closed", "waitingFor").is_null());
    assert_eq!(k.attr("closed", "doneAt"), "2026-11-27T15:00:00Z");
    // the status, then doneAt and waitingFor in one write, then the marker off
    assert_eq!(k.writes(), writes + 3);
}

#[test]
fn a_drone_of_the_module_writes_its_role_like_the_carrier() {
    // from kernel 0.12.9 a drone account of a module's form carries `<module>:drone:<form>`
    let drone = json!({ "id": "backup-drone", "parts": [{ "type": "base:Registered",
        "attributes": { "key": "backup:drone:runner" } }], "references": {}, "_version": 1 });
    let k = Kernel::with(vec![
        attached(
            "run",
            "backup:Run",
            json!({ "subject": "s", "status": "open", "role": "backup:operator" }),
            json!({}),
        ),
        drone,
        carrier("dms-carrier", "dms"),
    ]);
    let role = before_update("run", json!({ "role": "backup:other" }));
    assert!(step(&k, "backup-drone", &role).is_ok());
    assert_eq!(
        err_id(step(&k, "dms-carrier", &role)),
        "tasks.role_reserved"
    );
    // a drone does not close the task either
    let done = update_with("run", json!({ "status": "done" }));
    k.objects.borrow_mut().get_mut("run").unwrap()["parts"][1]["attributes"]["status"] =
        json!("done");
    assert_eq!(
        err_id(step(&k, "backup-drone", &done)),
        "tasks.status_reserved"
    );
}

#[test]
fn a_task_with_a_role_is_no_part_of_a_series() {
    let k = Kernel::with(vec![
        attached(
            "run",
            "backup:Run",
            json!({ "subject": "s", "status": "open", "role": "backup:operator" }),
            json!({ "occurrences": ["plain"] }),
        ),
        {
            let mut t = task_view("plain", json!({ "subject": "p", "status": "open" }));
            t["references"] = json!({ "series": ["run"] });
            t
        },
        attached(
            "occ",
            "backup:Run",
            json!({ "subject": "o", "status": "open", "role": "backup:operator" }),
            json!({ "series": ["tpl"] }),
        ),
        {
            let mut t = task_view("tpl", json!({ "subject": "t", "status": "open" }));
            t["references"] = json!({ "occurrences": ["occ"] });
            t
        },
    ]);
    let with = |id: &str| {
        let e = check_end(&k, json!([entry(id, &["link"])])).unwrap_err();
        assert_eq!(
            err_id(Err::<Value, String>(e.clone())),
            "tasks.role_not_allowed"
        );
        serde_json::from_str::<Value>(&e).unwrap()["params"]["with"].clone()
    };
    // the role task as the template: refused at its end, the plain occurrence passes
    assert_eq!(with("run"), "occurrences");
    assert!(check_end(&k, json!([entry("plain", &["link"])])).is_ok());
    // the role task as the occurrence
    assert_eq!(with("occ"), "series");
    // the pointer to the current occurrence counts as well, at both ends
    k.objects.borrow_mut().get_mut("run").unwrap()["references"] = json!({ "current": ["plain"] });
    assert_eq!(with("run"), "current");
    k.objects.borrow_mut().get_mut("occ").unwrap()["references"] = json!({ "currentOf": ["tpl"] });
    assert_eq!(with("occ"), "currentOf");
}

#[test]
fn the_upgrade_unlinks_series_links_of_tasks_with_a_role() {
    let k = Kernel::with(vec![
        attached(
            "run",
            "backup:Run",
            json!({ "subject": "s", "status": "open", "role": "backup:operator" }),
            json!({ "occurrences": ["plain"], "current": ["plain"] }),
        ),
        {
            let mut t = task_view("plain", json!({ "subject": "p", "status": "open" }));
            t["references"] = json!({ "series": ["run"], "currentOf": ["run"] });
            t
        },
        {
            // a series without a role keeps its links
            let mut t = task_view(
                "tpl",
                json!({ "subject": "t", "status": "open", "recurrence": "FREQ=DAILY" }),
            );
            t["references"] = json!({ "occurrences": ["occ"], "current": ["occ"] });
            t
        },
        {
            let mut t = task_view("occ", json!({ "subject": "o", "status": "open" }));
            t["references"] = json!({ "series": ["tpl"], "currentOf": ["tpl"] });
            t
        },
    ]);
    let c = k.who("tasks-system");
    let answer =
        unlink_role_series(&c, &json!({ "on": "upgrade", "module": "tasks", "from": "0.7.0-alpha.9", "to": "0.7.0-alpha.11" }))
            .unwrap();
    assert!(answer.get("more").is_none());
    assert_eq!(
        answer["unlinked"],
        json!([{ "id": "run", "ends": ["occurrences", "current"] }])
    );
    assert_eq!(answer["failed"], json!([]));
    let o = k.objects.borrow();
    for end in ["occurrences", "current"] {
        assert!(
            o["run"]["references"][end]
                .as_array()
                .is_none_or(|a| a.is_empty()),
            "{end}"
        );
    }
    assert_eq!(o["tpl"]["references"]["occurrences"], json!(["occ"]));
    assert_eq!(o["tpl"]["references"]["current"], json!(["occ"]));
    drop(o);
    // run again: nothing left
    let again = unlink_role_series(
        &c,
        &json!({ "on": "activate", "module": "tasks", "version": "0.7.0-alpha.11" }),
    )
    .unwrap();
    assert_eq!(again["unlinked"], json!([]));
}

#[test]
fn the_upgrade_from_a_version_that_ran_the_hook_does_nothing() {
    let k = Kernel::with(vec![]);
    let c = k.who("tasks-system");
    for from in ["0.7.0-alpha.11", "0.7.0-alpha.12", "0.7.0", "0.8.1"] {
        let a = unlink_role_series(&c, &json!({ "on": "upgrade", "from": from })).unwrap();
        assert_eq!(a["skipped"], "current", "{from}");
    }
    assert!(k.query_log.borrow().is_empty());
    // 0.7.0-alpha.10 refuses the links but did not remove them
    for from in [
        json!("0.7.0-alpha.10"),
        json!("0.7.0-alpha.9"),
        json!("0.6.0"),
        json!(null),
        json!("x"),
    ] {
        let a = unlink_role_series(&c, &json!({ "on": "upgrade", "from": from })).unwrap();
        assert!(a.get("skipped").is_none(), "{from}");
    }
}

#[test]
fn a_section_ends_after_a_few_orders_and_goes_on_from_there() {
    let mut objects = vec![];
    for i in 0..(ROLE_SERIES_ORDERS * 2 + 3) {
        objects.push(attached(
            &format!("r{i:03}"),
            "backup:Run",
            json!({ "subject": "s", "status": "open", "role": "backup:operator" }),
            json!({ "occurrences": ["x"] }),
        ));
    }
    let k = Kernel::with(objects);
    let c = k.who("tasks-system");
    let mut params = json!({ "on": "upgrade", "from": "0.7.0-alpha.9" });
    let mut total = 0;
    let mut sections = 0;
    loop {
        let a = unlink_role_series(&c, &params).unwrap();
        let n = a["unlinked"].as_array().unwrap().len();
        assert!(n <= ROLE_SERIES_ORDERS);
        total += n;
        sections += 1;
        if a.get("more").is_none() {
            break;
        }
        params["state"] = a["state"].clone();
        params["section"] = json!(sections);
    }
    assert_eq!(total, ROLE_SERIES_ORDERS * 2 + 3);
    assert_eq!(sections, 3);
}

#[test]
fn the_upgrade_works_in_sections() {
    let mut objects = vec![];
    for i in 0..(ROLE_SERIES_PAGES * 100 + 5) {
        objects.push(task_view(
            &format!("t{i:05}"),
            json!({ "subject": "s", "status": "open" }),
        ));
    }
    let k = Kernel::with(objects);
    let c = k.who("tasks-system");
    let first =
        unlink_role_series(&c, &json!({ "on": "upgrade", "from": "0.7.0-alpha.9" })).unwrap();
    assert_eq!(first["more"], true);
    let next = json!({ "on": "upgrade", "from": "0.7.0-alpha.9", "state": first["state"].clone(), "section": 1 });
    let second = unlink_role_series(&c, &next).unwrap();
    assert!(second.get("more").is_none());
}

/// An object of several modules with a task part.
fn shared_object(id: &str, types: &[&str]) -> Value {
    let mut parts: Vec<Value> = types
        .iter()
        .map(|t| json!({ "type": t, "attributes": {} }))
        .collect();
    parts.push(json!({ "type": TASK, "attributes": { "subject": "s", "status": "open" } }));
    json!({ "id": id, "room": "r1", "_version": 1, "references": {}, "parts": parts })
}

#[test]
fn the_task_of_another_modules_object_is_attached_and_detached_only_by_its_modules() {
    let drone = json!({ "id": "dms-drone", "parts": [{ "type": "base:Registered",
        "attributes": { "key": "dms:drone:intake" } }], "references": {}, "_version": 1 });
    // a drone account a tenant made itself, under a login that looks like a form's: the kernel
    // registers none, so it counts as no carrier
    let lookalike = json!({ "id": "lookalike-drone", "parts": [{ "type": "base:Account",
        "attributes": { "login": "drone:dms:intake" } }], "references": {}, "_version": 1 });
    let mut k = Kernel::with(vec![
        shared_object("doc", &["dms:Document", "tpl:Rendering"]),
        shared_object("mail", &["mail:Mail", "dms:Document"]),
        shared_object("note", &["base:Note"]),
        carrier("dms-carrier", "dms"),
        carrier("tpl-carrier", "tpl"),
        carrier("mail-carrier", "mail"),
        carrier("crm-carrier", "crm"),
        drone,
        lookalike,
        other("p1"),
    ]);
    // nobody here may write the whole objects: the modules' carriers only write their own types
    k.partial_writers = [
        "p1",
        "dms-carrier",
        "tpl-carrier",
        "mail-carrier",
        "crm-carrier",
        "dms-drone",
        "lookalike-drone",
    ]
    .into();
    let attach =
        |who: &'static str, id: &str| step(&k, who, &attach_with(id, json!({ "subject": "s" })));
    // after a detach the object no longer carries the task: the hook sees it so
    let detach = |who: &'static str, id: &str| {
        let saved = k.obj(id);
        k.objects.borrow_mut().get_mut(id).unwrap()["parts"]
            .as_array_mut()
            .unwrap()
            .retain(|p| p["type"] != TASK);
        let out = step(&k, who, &detached_params(id));
        k.objects.borrow_mut().insert(id.to_string(), saved);
        out
    };
    type By<'a> = &'a dyn Fn(&'static str, &str) -> Result<Value, String>;
    let ways: [By; 2] = [&attach, &detach];
    for by in ways {
        // every module whose type the object carries: tpl on a dms document, and dms itself
        assert!(by("tpl-carrier", "doc").is_ok());
        assert!(by("dms-carrier", "doc").is_ok());
        assert!(by("dms-drone", "doc").is_ok());
        assert_eq!(err_id(by("lookalike-drone", "doc")), "tasks.part_reserved");
        // a person, or a module the object has nothing of
        assert_eq!(err_id(by("p1", "doc")), "tasks.part_reserved");
        assert_eq!(err_id(by("crm-carrier", "doc")), "tasks.part_reserved");
        assert_eq!(err_id(by("mail-carrier", "doc")), "tasks.part_reserved");
        // dms on a mail, and mail itself
        assert!(by("dms-carrier", "mail").is_ok());
        assert!(by("mail-carrier", "mail").is_ok());
        assert_eq!(err_id(by("tpl-carrier", "mail")), "tasks.part_reserved");
        // an object without another module's type: anyone who may write it
        assert!(by("other-writer", "note").is_ok());
        // whoever may write the whole object, e.g. a module's operation in its user's identity
        assert!(by("other-writer", "doc").is_ok());
        // each type it sees writable, the whole not: a type it cannot see, so another module's
        assert_eq!(err_id(by("p1", "note")), "tasks.part_reserved");
    }
    // deleting the whole object is the kernel's to decide
    let delete = json!({ "phase": "after", "on": "delete", "type": TASK, "id": "doc",
        "op": { "op": "delete", "id": "doc" } });
    assert!(step(&k, "p1", &delete).is_ok());
}

#[test]
fn an_object_of_base_types_the_caller_may_not_write_stays_free() {
    let mut k = Kernel::with(vec![shared_object("note", &["base:Note"])]);
    // without write at all: not hidden, only base, so tasks leaves it to the kernel's rights
    k.no_write = ["p1"].into();
    assert!(step(&k, "p1", &attach_with("note", json!({ "subject": "s" }))).is_ok());
}

// ---------- the hooks onTaskStep and checkTasks ----------

/// An update of `t1`'s status, as one operation of an order.
fn status_op(id: &str, status: &str) -> Value {
    json!({ "op": "update", "id": id, "types": { TASK: { "status": status } } })
}

#[test]
fn closing_and_reopening_in_one_order_keeps_one_occurrence_and_both_stay_open() {
    let k = started();
    k.order_as(
        "owner",
        &json!([status_op("t1", "done"), status_op("t1", "open")]),
    )
    .unwrap();
    assert_eq!(k.occurrences("t1"), vec!["new-1".to_string()]);
    assert_eq!(k.attr("t1", "status"), "open");
    assert_eq!(k.attr("new-1", "status"), "open");
    assert!(k.attr("t1", "doneAt").is_null());
    assert_eq!(k.attr("t1", "advancedAt"), "2026-11-27T15:00:00Z");
    assert_eq!(k.refs("t1", "current"), json!(["new-1"]));
    for id in ["t1", "new-1"] {
        assert!(part(&k.obj(id), OPEN).is_some(), "{id}");
    }
}

#[test]
fn closing_reopening_and_closing_again_creates_one_occurrence() {
    let k = started();
    k.order_as(
        "owner",
        &json!([
            status_op("t1", "done"),
            status_op("t1", "open"),
            status_op("t1", "done")
        ]),
    )
    .unwrap();
    assert_eq!(k.occurrences("t1"), vec!["new-1".to_string()]);
    // also over several orders
    k.order_as("owner", &json!([status_op("t1", "open")]))
        .unwrap();
    k.order_as("owner", &json!([status_op("t1", "cancelled")]))
        .unwrap();
    assert_eq!(k.occurrences("t1"), vec!["new-1".to_string()]);
    assert_eq!(k.attr("t1", "status"), "cancelled");
}

#[test]
fn a_closer_without_the_right_to_create_closes_and_the_generator_follows() {
    let mut k = started();
    k.creators.remove("owner");
    let r = k
        .request("owner", "complete", &json!({ "id": "t1" }))
        .unwrap();
    assert_eq!(
        r,
        json!({ "id": "t1", "changed": true, "next": null, "pending": true })
    );
    assert_eq!(k.attr("t1", "status"), "done");
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
    assert!(k.attr("t1", "advancedAt").is_null());
    assert!(k.occurrences("t1").is_empty());
    assert!(part(&k.obj("t1"), OPEN).is_none());
    // once the right is back, the generator's next run creates it
    k.creators.insert("owner");
    assert_eq!(k.run_generator("t1").unwrap().unwrap()["next"], "new-1");
}

#[test]
fn switching_between_done_and_cancelled_creates_no_occurrence() {
    // the first closing could not create it: the switch does not try again, the generator does
    let mut k = started();
    k.creators.remove("owner");
    k.order_as("owner", &json!([status_op("t1", "done")]))
        .unwrap();
    k.creators.insert("owner");
    k.order_as("owner", &json!([status_op("t1", "cancelled")]))
        .unwrap();
    k.order_as("owner", &json!([status_op("t1", "done")]))
        .unwrap();
    assert!(k.occurrences("t1").is_empty());
    assert!(k.attr("t1", "advancedAt").is_null());
    // after an occurrence was created: still one
    let k = started();
    k.order_as("owner", &json!([status_op("t1", "done")]))
        .unwrap();
    k.order_as("owner", &json!([status_op("t1", "cancelled")]))
        .unwrap();
    assert_eq!(k.occurrences("t1").len(), 1);
}

#[test]
fn a_used_up_rule_only_marks_the_occurrence_and_removes_the_generator() {
    for rule in ["FREQ=WEEKLY;COUNT=1", "FREQ=MONTHLY;UNTIL=20261231T000000Z"] {
        let mut k = Kernel::with(vec![task_view(
            "t1",
            json!({ "subject": "s", "status": "open", "recurrence": rule, "due": "2026-12-15T09:00:00Z" }),
        )]);
        k.creators = ["worker"].into();
        on_series_start(&k.who("worker"), &json!({ "id": "t1" })).unwrap();
        let r = k
            .request("worker", "complete", &json!({ "id": "t1" }))
            .unwrap();
        assert_eq!(r["seriesEnded"], true, "{rule}");
        assert!(k.occurrences("t1").is_empty(), "{rule}");
        assert_eq!(k.attr("t1", "advancedAt"), "2026-11-27T15:00:00Z", "{rule}");
        assert!(k.generators_of("t1").is_empty(), "{rule}");
    }
}

/// A mail of the module `mail` with a task of its own, the marker and (as a later version
/// attaches it) an escalation; the carriers of `mail` and `dms`, and a person.
fn mail_with_task() -> Kernel {
    let mut mail = attached(
        "m",
        "mail:Mail",
        json!({ "subject": "Delivery unclear: send again?", "status": "open", "role": "mail:processOwner" }),
        json!({}),
    );
    mail["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": ESCALATION, "attributes": {} }));
    let mut k = Kernel::with(vec![
        mail,
        carrier("mail-carrier", "mail"),
        carrier("dms-carrier", "dms"),
        other("p1"),
    ]);
    // the carriers write their own types only, not the whole mail
    k.partial_writers = ["mail-carrier", "dms-carrier", "p1"].into();
    k.creators = ["mail-carrier", "p1"].into();
    k
}

#[test]
fn only_the_objects_module_detaches_its_task_and_the_escalation_goes_with_it() {
    let k = mail_with_task();
    let detach = json!([{ "op": "detach", "id": "m", "type": TASK }]);
    for who in ["dms-carrier", "p1"] {
        assert_eq!(
            err_id(k.order_as(who, &detach)),
            "tasks.part_reserved",
            "{who}"
        );
        assert!(part(&k.obj("m"), TASK).is_some());
    }
    k.order_as("mail-carrier", &detach).unwrap();
    let m = k.obj("m");
    for t in [TASK, OPEN, ESCALATION] {
        assert!(part(&m, t).is_none(), "{t}");
    }
    assert!(part(&m, "mail:Mail").is_some());
}

#[test]
fn a_person_writing_the_role_is_refused_as_a_whole() {
    let k = mail_with_task();
    let role = json!([{ "op": "update", "id": "m", "types": { TASK: { "role": "mail:other", "description": "mine now" } } }]);
    assert_eq!(err_id(k.order_as("p1", &role)), "tasks.role_reserved");
    assert_eq!(k.attr("m", "role"), "mail:processOwner");
    assert!(k.attr("m", "description").is_null());
    k.order_as("mail-carrier", &role).unwrap();
    assert_eq!(k.attr("m", "role"), "mail:other");
}

#[test]
fn a_task_with_a_role_is_no_occurrence_at_the_end_of_the_order() {
    let k = mail_with_task();
    k.objects.borrow_mut().insert(
        "tpl".into(),
        opened(task_view(
            "tpl",
            json!({ "subject": "t", "status": "open" }),
        )),
    );
    let link = json!({ "op": "link", "reference": "tasks:Task.series", "from": "m", "to": "tpl" });
    let e = k.order_as("mail-carrier", &json!([link])).unwrap_err();
    assert_eq!(
        err_id(Err::<Value, String>(e.clone())),
        "tasks.role_not_allowed"
    );
    assert!(e.contains("\"with\":\"series\""));
    assert_eq!(k.refs("m", "series"), json!([]));
    // linked and unlinked again within the order: only the end counts
    let unlink = json!({ "op": "unlink", "id": "m", "end": "series" });
    k.order_as("mail-carrier", &json!([link, unlink])).unwrap();
}

#[test]
fn a_task_at_another_modules_object_takes_no_subtasks_and_is_detached_without_them() {
    // the module attaches a task with an assignee to its mail
    let mut k = Kernel::with(vec![
        json!({ "id": "m", "room": "r1", "_version": 1, "references": {},
            "parts": [{ "type": "mail:Mail", "attributes": {} }] }),
        carrier("mail-carrier", "mail"),
        other("p1"),
    ]);
    k.partial_writers = ["mail-carrier"].into();
    k.creators = ["mail-carrier", "p1"].into();
    k.order_as(
        "mail-carrier",
        &json!([
            { "op": "attach", "id": "m", "type": TASK, "values": { "subject": "Send again?", "status": "open" } },
            { "op": "link", "reference": "tasks:Task.assignees", "from": "m", "to": "p1" }
        ]),
    )
    .unwrap();
    assert!(part(&k.obj("m"), OPEN).is_some());
    // the person hangs a subtask under it: refused, with or without a role on the task
    let sub = json!([
        { "op": "create", "ref": "s", "room": "r1", "types": { TASK: { "subject": "Ask the provider", "status": "open" } } },
        { "op": "link", "reference": "tasks:Task.parent", "from": "s", "to": "m" }
    ]);
    let e = k.order_as("p1", &sub).unwrap_err();
    assert_eq!(
        err_id(Err::<Value, String>(e.clone())),
        "tasks.subtask_not_allowed"
    );
    assert!(e.contains("\"type\":\"mail:Mail\""));
    assert!(k.objects.borrow().keys().all(|id| !id.starts_with("new-")));
    // the module takes its task off: the ends first, then the type, in one order
    let detach = json!([
        { "op": "detach", "id": "m", "type": TASK }
    ]);
    assert_eq!(
        err_id(k.order_as("mail-carrier", &detach)),
        "integrity.violated"
    );
    k.order_as(
        "mail-carrier",
        &json!([
            { "op": "unlink", "id": "m", "end": "assignees" },
            { "op": "detach", "id": "m", "type": TASK }
        ]),
    )
    .unwrap();
    let m = k.obj("m");
    assert!(part(&m, TASK).is_none());
    assert!(part(&m, OPEN).is_none());
}

#[test]
fn the_marker_holds_open_tasks_and_tasks_with_a_role_and_freezing_waits_for_it() {
    let mut k = Kernel::with(vec![
        attached(
            "rec",
            "dms:Record",
            json!({ "subject": "s", "status": "open", "role": "dms:intakeResponsible" }),
            json!({}),
        ),
        carrier("dms-carrier", "dms"),
    ]);
    k.creators = ["caller"].into();
    // a new task gets the marker in the order that creates it, a subtask too
    k.order_as(
        "caller",
        &json!([
            { "op": "create", "ref": "a", "room": "r1", "types": { TASK: { "subject": "a", "status": "open" } } },
            { "op": "create", "ref": "b", "room": "r1", "types": { TASK: { "subject": "b", "status": "in_progress" } } },
            { "op": "link", "reference": "tasks:Task.parent", "from": "b", "to": "a" }
        ]),
    )
    .unwrap();
    let (a, b) = ("new-1", "new-2");
    for id in [a, b] {
        assert!(part(&k.obj(id), OPEN).is_some(), "{id}");
    }
    // an open task, or an open part of it, holds the object open
    let e = err(k.atomic(|| k.freeze_order(b).map(|_| json!({}))));
    assert_eq!(e["error_id"], "object.no_freeze");
    assert_eq!(e["params"]["type"], OPEN);
    k.order_as("caller", &json!([status_op(a, "done")]))
        .unwrap();
    assert!(part(&k.obj(a), OPEN).is_none());
    let e = err(k.atomic(|| k.freeze_order(a).map(|_| json!({}))));
    assert_eq!(e["params"]["id"], b);
    assert_eq!(e["params"]["whole"], a);
    // closed with all its parts, a task of one's own is frozen
    k.order_as("caller", &json!([status_op(b, "cancelled")]))
        .unwrap();
    assert!(part(&k.obj(b), OPEN).is_none());
    k.freeze_order(a).unwrap();
    assert_eq!(k.obj(b)["frozen"], true);
    // a task with a role keeps the marker until its module detaches the task
    assert!(part(&k.obj("rec"), OPEN).is_some());
    assert_eq!(
        err(k.atomic(|| k.freeze_order("rec").map(|_| json!({}))))["error_id"],
        "object.no_freeze"
    );
    // only the module whose role it is detaches the task
    assert_eq!(
        err_id(k.order_as(
            "caller",
            &json!([{ "op": "detach", "id": "rec", "type": TASK }]),
        )),
        "tasks.part_reserved"
    );
    k.order_as(
        "dms-carrier",
        &json!([{ "op": "detach", "id": "rec", "type": TASK }]),
    )
    .unwrap();
    assert!(part(&k.obj("rec"), OPEN).is_none());
    k.freeze_order("rec").unwrap();
}

#[test]
fn the_marker_put_on_a_closed_task_by_hand_is_refused_at_the_end() {
    let mut k = Kernel::with(vec![task_view(
        "t",
        json!({ "subject": "s", "status": "done", "doneAt": "2026-11-01T00:00:00Z" }),
    )]);
    k.creators = ["caller"].into();
    // the hook's own write would take it off again; without the hooks the end state shows it
    k.no_task_hooks = true;
    k.who("caller")
        .order(&json!([{ "op": "attach", "id": "t", "type": OPEN, "values": {} }]))
        .unwrap();
    k.no_task_hooks = false;
    let mut e = entry("t", &["attach"]);
    e["attached"] = json!([OPEN]);
    let refused = err(check_end(&k, json!([e])));
    assert_eq!(refused["error_id"], "tasks.open_marker");
    assert_eq!(
        refused["params"],
        json!({ "id": "t", "open": false, "marker": true })
    );
    // through the hooks the marker comes off in the same order
    k.order_as(
        "caller",
        &json!([{ "op": "update", "id": "t", "types": { TASK: { "subject": "t" } } }]),
    )
    .unwrap();
    assert!(part(&k.obj("t"), OPEN).is_none());
}

#[test]
fn check_tasks_only_reads_in_pages_of_a_hundred() {
    let mut objects = vec![];
    for i in 0..230 {
        objects.push(task_view(
            &format!("t{i:03}"),
            json!({ "subject": "s", "status": "open" }),
        ));
    }
    let k = Kernel::with(objects);
    let ops: Vec<Value> = (0..230)
        .map(|i| json!({ "op": "update", "id": format!("t{i:03}"), "types": { TASK: { "description": "d" } } }))
        .collect();
    // the test kernel fails the test on any write of a transaction hook
    k.order_as("caller", &json!(ops)).unwrap();
    assert_eq!(
        *k.check_pages.borrow(),
        vec![(0, 3, 100), (1, 3, 100), (2, 3, 30)]
    );
    for i in 0..230 {
        assert!(part(&k.obj(&format!("t{i:03}")), OPEN).is_some());
    }
}

#[test]
#[should_panic(expected = "checkTasks only reads")]
fn a_write_of_the_transaction_hook_fails_the_test() {
    let k = Kernel::with(vec![task_view("t", json!({ "status": "open" }))]);
    let h = k.handle(SYSTEM, declared("checkTasks"));
    let _ = h.order(&json!([{ "op": "update", "id": "t", "types": { TASK: { "subject": "x" } } }]));
}

#[test]
fn an_order_without_tasks_runs_no_check() {
    let k = Kernel::with(vec![other("x")]);
    k.order_as(
        "caller",
        &json!([{ "op": "update", "id": "x", "types": { "base:Note": { "text": "n" } } }]),
    )
    .unwrap();
    assert!(k.reads.borrow().iter().all(|(who, _)| *who != SYSTEM));
}

// ---------- deleting, the upgrade, the carrier's reach, foreign types, closing ----------

#[test]
fn a_worker_deletes_an_open_task_with_its_marker() {
    let k = world();
    for (id, room) in [("t", ROOM_TASKS), ("u", "r1")] {
        k.add_task(
            id,
            room,
            json!({ "subject": "s", "status": "open" }),
            json!({}),
        );
    }
    assert!(part(&k.obj("t"), OPEN).is_some());
    k.order_as("worker", &json!([{ "op": "delete", "id": "t" }]))
        .unwrap();
    assert!(!k.objects.borrow().contains_key("t"));
    // the worker deletes only in the module's rooms; elsewhere it takes a right at that room
    assert_eq!(
        err_id(k.order_as("worker", &json!([{ "op": "delete", "id": "u" }]))),
        "rights.denied"
    );
    k.assign("worker", "deleter", "r1");
    k.order_as("worker", &json!([{ "op": "delete", "id": "u" }]))
        .unwrap();
}

#[test]
fn another_modules_account_deletes_its_object_after_detaching_the_task() {
    let mut k = world();
    k.profiles.insert(
        "dms",
        vec![(
            vec!["read", "write", "create", "delete"],
            vec![TASK, "dms:Record"],
        )],
    );
    k.assign("dms-carrier", "dms", ROOT);
    k.objects
        .borrow_mut()
        .insert("dms-carrier".into(), carrier("dms-carrier", "dms"));
    k.placements.borrow_mut().insert(
        "dms-carrier".into(),
        vec![(ROOT.to_string(), String::new())],
    );
    k.add_task(
        "rec",
        "r1",
        json!({ "subject": "s", "status": "open", "role": "dms:intakeResponsible" }),
        json!({}),
    );
    k.objects.borrow_mut().get_mut("rec").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": "dms:Record", "attributes": {} }));
    // the kernel asks `delete` on every type, the marker included
    let delete = json!({ "op": "delete", "id": "rec" });
    assert_eq!(
        err(k.order_as("dms-carrier", &json!([delete])))["error_id"],
        "rights.denied"
    );
    assert!(k.objects.borrow().contains_key("rec"));
    // detaching the task first takes the marker with it
    k.order_as(
        "dms-carrier",
        &json!([{ "op": "detach", "id": "rec", "type": TASK }, delete]),
    )
    .unwrap();
    assert!(!k.objects.borrow().contains_key("rec"));
}

/// The parameters of an upgrade from `from`.
fn upgrade_from(from: &str) -> Value {
    json!({ "on": "upgrade", "module": "tasks", "from": from, "to": "0.8.0-alpha.1" })
}

#[test]
fn the_upgrade_marks_open_tasks_of_earlier_versions() {
    let k = Kernel::with(vec![
        legacy(task_view("a", json!({ "subject": "s", "status": "open" }))),
        legacy(task_view("b", json!({ "subject": "s", "status": "done" }))),
        legacy(attached(
            "r",
            "mail:Mail",
            json!({ "subject": "s", "status": "done", "role": "mail:processOwner" }),
            json!({}),
        )),
        task_view("c", json!({ "subject": "s", "status": "waiting" })),
        {
            let mut f = legacy(task_view("f", json!({ "subject": "s", "status": "open" })));
            f["frozen"] = json!(true);
            f
        },
    ]);
    let h = k.handle(SYSTEM, declared("markOpenTasks"));
    let r = mark_open_tasks(&h, &upgrade_from("0.7.0-alpha.12")).unwrap();
    assert_eq!(r["marked"], json!(["a", "r"]));
    assert_eq!(r["frozen"], 1);
    assert_eq!(r["failed"], json!([]));
    assert!(r.get("more").is_none());
    for id in ["a", "r", "c"] {
        assert!(part(&k.obj(id), OPEN).is_some(), "{id}");
    }
    for id in ["b", "f"] {
        assert!(part(&k.obj(id), OPEN).is_none(), "{id}");
    }
    // run again (a section twice), and from this version on: nothing to do
    let again = mark_open_tasks(&h, &upgrade_from("0.7.0-alpha.12")).unwrap();
    assert_eq!(again["marked"], json!([]));
    assert_eq!(
        mark_open_tasks(&h, &upgrade_from("0.8.0-alpha.1")).unwrap(),
        json!({ "skipped": "current" })
    );
}

#[test]
fn marking_open_tasks_works_in_sections() {
    let objects: Vec<Value> = (0..120)
        .map(|i| {
            legacy(task_view(
                &format!("t{i:03}"),
                json!({ "subject": "s", "status": "open" }),
            ))
        })
        .collect();
    let k = Kernel::with(objects);
    let h = k.handle(SYSTEM, declared("markOpenTasks"));
    let first = mark_open_tasks(&h, &upgrade_from("0.7.0-alpha.12")).unwrap();
    assert_eq!(first["more"], true);
    // ten orders a section, well within the kernel's time limit for one order
    assert_eq!(first["marked"].as_array().unwrap().len(), 10);
    let mut params = upgrade_from("0.7.0-alpha.12");
    params["state"] = first["state"].clone();
    let mut marked = 10;
    loop {
        let r = mark_open_tasks(&h, &params).unwrap();
        marked += r["marked"].as_array().unwrap().len();
        if r.get("more").is_none() {
            break;
        }
        params["state"] = r["state"].clone();
    }
    assert_eq!(marked, 120);
}

#[test]
fn any_step_on_an_object_of_an_earlier_version_attaches_the_marker() {
    let mut deadline = legacy(task_view("d", json!({ "subject": "s", "status": "open" })));
    deadline["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": DEADLINE, "attributes": { "direction": "for_us" } }));
    let k = Kernel::with(vec![
        deadline,
        legacy(attached(
            "m",
            "mail:Mail",
            json!({ "subject": "s", "status": "open", "role": "mail:processOwner" }),
            json!({}),
        )),
        carrier("mail-carrier", "mail"),
    ]);
    k.order_as(
        "caller",
        &json!([{ "op": "update", "id": "d", "types": { DEADLINE: { "effect": "Penalty" } } }]),
    )
    .unwrap();
    assert!(part(&k.obj("d"), OPEN).is_some());
    k.order_as(
        "mail-carrier",
        &json!([{ "op": "update", "id": "m", "types": { "mail:Mail": { "state": "x" } } }]),
    )
    .unwrap();
    assert!(part(&k.obj("m"), OPEN).is_some());
}

#[test]
fn where_the_carrier_cannot_read_the_task_closing_still_works_and_says_so() {
    let mut k = started();
    k.hidden.insert(SYSTEM, ["t1".to_string()].into());
    let r = k
        .request("owner", "complete", &json!({ "id": "t1" }))
        .unwrap();
    assert_eq!(r["next"], "new-1");
    // doneAt is written by the account of the order, the marker cannot be kept
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-27T15:00:00Z");
    assert!(part(&k.obj("t1"), OPEN).is_some());
    assert!(
        k.log
            .borrow()
            .iter()
            .any(|(who, ops)| *who == "owner" && ops.to_string().contains("doneAt"))
    );
    // the hook says so
    let k = Kernel::with(vec![task_view(
        "t",
        json!({ "subject": "s", "status": "done" }),
    )]);
    let mut k = k;
    k.hidden.insert(SYSTEM, ["t".to_string()].into());
    let r = step(&k, "caller", &update_with("t", json!({ "status": "done" }))).unwrap();
    assert_eq!(r["marker"], "not_readable");
    assert_eq!(k.attr("t", "doneAt"), "2026-11-27T15:00:00Z");
}

#[test]
fn attaching_another_modules_type_to_a_task_in_a_tree_is_refused() {
    let mut k = Kernel::with(vec![
        {
            let mut t = task_view("child", json!({ "subject": "c", "status": "open" }));
            t["references"] = json!({ "parent": ["top"] });
            t
        },
        {
            let mut t = task_view("top", json!({ "subject": "t", "status": "open" }));
            t["references"] = json!({ "subtasks": ["child"] });
            t
        },
        carrier("dms-carrier", "dms"),
    ]);
    k.creators = ["dms-carrier"].into();
    let attach =
        |id: &str| json!([{ "op": "attach", "id": id, "type": "dms:Record", "values": {} }]);
    assert_eq!(
        err_id(k.order_as("dms-carrier", &attach("child"))),
        "tasks.part_not_allowed"
    );
    assert_eq!(
        err_id(k.order_as("dms-carrier", &attach("top"))),
        "tasks.subtask_not_allowed"
    );
    assert!(part(&k.obj("top"), "dms:Record").is_none());
    // a type of tasks or base is no other module's
    k.order_as(
        "dms-carrier",
        &json!([{ "op": "attach", "id": "top", "type": DEADLINE, "values": { "direction": "for_us" } }]),
    )
    .unwrap();
}

#[test]
fn an_occurrence_under_another_modules_task_gets_its_successor_without_that_parent() {
    let k = started();
    k.objects.borrow_mut().insert(
        "proj".into(),
        attached(
            "proj",
            "mail:Mail",
            json!({ "subject": "p", "status": "open" }),
            json!({ "subtasks": ["t1"], "assignees": ["p2"] }),
        ),
    );
    let r = k
        .request("owner", "complete", &json!({ "id": "t1" }))
        .unwrap();
    assert_eq!(r["next"], "new-1");
    assert_eq!(r["parentLeft"], json!(["proj"]));
    assert_eq!(k.attr("t1", "status"), "done");
    assert_eq!(k.refs("new-1", "parent"), json!([]));
    assert_eq!(k.refs("new-1", "assignees"), json!(["p1"]));
}

#[test]
fn done_at_written_with_the_closing_counts_as_closing() {
    let k = started();
    k.order_as(
        "owner",
        &json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done", "doneAt": "2026-11-20T08:00:00Z" } } }]),
    )
    .unwrap();
    assert_eq!(k.attr("t1", "doneAt"), "2026-11-20T08:00:00Z");
    assert_eq!(k.occurrences("t1"), vec!["new-1".to_string()]);
    assert!(part(&k.obj("t1"), OPEN).is_none());
}

#[test]
fn a_task_created_closed_is_not_closed_again_by_switching() {
    let mut k = Kernel::with(vec![]);
    k.creators = ["caller"].into();
    k.order_as(
        "caller",
        &json!([{ "op": "create", "ref": "t", "room": "r1", "types": { TASK: { "subject": "s", "status": "done" } } }]),
    )
    .unwrap();
    let id = "new-1";
    assert!(k.attr(id, "doneAt").is_null());
    assert!(part(&k.obj(id), OPEN).is_none());
    for status in ["cancelled", "done"] {
        k.order_as("caller", &json!([status_op(id, status)]))
            .unwrap();
        assert!(k.attr(id, "doneAt").is_null(), "{status}");
    }
}

#[test]
fn an_order_that_only_unlinks_runs_no_check() {
    let k = Kernel::with(vec![
        {
            let mut t = task_view("t", json!({ "subject": "s", "status": "open" }));
            t["references"] = json!({ "assignees": ["p1"] });
            t
        },
        other("p1"),
    ]);
    k.order_as(
        "caller",
        &json!([{ "op": "unlink", "id": "t", "end": "assignees" }]),
    )
    .unwrap();
    assert!(k.check_pages.borrow().is_empty());
}

#[test]
fn the_upgrade_asks_only_for_open_tasks_and_falls_back_to_all() {
    let mut k = Kernel::with(vec![
        legacy(task_view("a", json!({ "subject": "s", "status": "open" }))),
        legacy(task_view("b", json!({ "subject": "s", "status": "done" }))),
    ]);
    let h = k.handle(SYSTEM, declared("markOpenTasks"));
    let r = mark_open_tasks(&h, &upgrade_from("0.7.0-alpha.12")).unwrap();
    assert_eq!(r["marked"], json!(["a"]));
    assert!(
        k.query_log
            .borrow()
            .iter()
            .all(|(_, wh, _)| wh == MARK_FILTER)
    );
    // a kernel that refuses the filter: all tasks, the same outcome
    let mut objects = vec![
        legacy(task_view("a", json!({ "subject": "s", "status": "open" }))),
        legacy(task_view("b", json!({ "subject": "s", "status": "done" }))),
    ];
    k = Kernel::with(std::mem::take(&mut objects));
    k.no_named_filters = true;
    let h = k.handle(SYSTEM, declared("markOpenTasks"));
    let r = mark_open_tasks(&h, &upgrade_from("0.7.0-alpha.12")).unwrap();
    assert_eq!(r["marked"], json!(["a"]));
    assert!(k.query_log.borrow().iter().any(|(_, wh, _)| wh.is_empty()));
}

#[test]
fn a_creator_who_may_not_write_leaves_the_consequences_to_the_module() {
    let mut k = world();
    k.profiles.insert(
        "creator",
        vec![(vec!["read", "create"], vec![TASK, DEADLINE])],
    );
    k.assign("c", "creator", ROOT);
    k.order_as(
        "c",
        &json!([{ "op": "create", "ref": "t", "room": "r1", "types": { TASK: {
            "subject": "s", "status": "open", "waitingFor": "the customer", "doneAt": "2026-11-01T00:00:00Z" } } }]),
    )
    .unwrap();
    let id = k
        .objects
        .borrow()
        .iter()
        .find(|(_, o)| part(o, TASK).is_some_and(|t| t["subject"] == "s"))
        .map(|(id, _)| id.clone())
        .unwrap();
    assert!(k.attr(&id, "waitingFor").is_null());
    assert!(k.attr(&id, "doneAt").is_null());
    assert!(part(&k.obj(&id), OPEN).is_some());
    // written by the module's account, not by the creator
    assert!(
        k.log
            .borrow()
            .iter()
            .all(|(who, ops)| { *who != "c" || !ops.to_string().contains("waitingFor\":null") })
    );
}

#[test]
fn an_order_that_only_marks_an_old_task_is_not_held_to_its_other_rules() {
    let both = json!({ "subject": "s", "status": "open", "dueDate": "2026-12-24", "due": "2026-12-24T09:00:00Z" });
    let k = Kernel::with(vec![
        legacy(task_view("a", both.clone())),
        legacy(task_view("b", both)),
    ]);
    let mark = |id: &str| json!({ "op": "attach", "id": id, "type": OPEN, "values": {} });
    k.order_as(SYSTEM, &json!([mark("a")])).unwrap();
    assert!(part(&k.obj("a"), OPEN).is_some());
    // the same order with a change of the task: the end state is checked in full
    let update = json!({ "op": "update", "id": "b", "types": { TASK: { "subject": "t" } } });
    assert_eq!(
        err_id(k.order_as(SYSTEM, &json!([mark("b"), update]))),
        "tasks.due_and_due_date"
    );
    assert!(part(&k.obj("b"), OPEN).is_none());
}

// ---------- transactions of module code ----------

#[test]
fn a_transaction_keeps_its_writes_pending_until_its_end() {
    // the test kernel's model of the kernel's explicit transactions, which the module relies on
    let k = Kernel::with(vec![
        task_view("a", json!({ "subject": "old", "status": "open" })),
        task_view("b", json!({ "subject": "old", "status": "open" })),
    ]);
    let system = k.who(SYSTEM);
    let tx = system.begin_transaction(&json!({ "ttl": 60 })).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    system
        .order(&json!({ "ops": [rename_op("a", "new")[0].clone()], "transaction": tx }))
        .unwrap();
    // nobody sees it, the module's open order neither; whoever else writes it waits for the end
    assert_eq!(k.attr("a", "subject"), "old");
    assert_eq!(
        k.who("worker").get("a").unwrap()["parts"][0]["attributes"]["subject"],
        "old"
    );
    assert_eq!(
        err_id(k.order_as("worker", &rename_op("a", "x"))),
        "lock.held"
    );
    k.order_as("worker", &rename_op("b", "other")).unwrap();
    assert_eq!(
        system.transactions(&json!({ "state": "open" })).unwrap()["items"][0]["id"],
        tx.as_str()
    );
    system.end_transaction(&tx, &json!({})).unwrap();
    assert_eq!(k.attr("a", "subject"), "new");
    assert_eq!(k.attr("b", "subject"), "other");
    assert_eq!(
        err_id(system.end_transaction(&tx, &json!({}))),
        "tx.not_open"
    );

    // rolled back: nothing of it stays
    let tx = system.begin_transaction(&json!({})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    system
        .order(&json!({ "ops": [rename_op("a", "gone")[0].clone()], "transaction": tx }))
        .unwrap();
    system.rollback_transaction(&tx).unwrap();
    assert_eq!(k.attr("a", "subject"), "new");
    k.order_as("worker", &rename_op("a", "free")).unwrap();
    // a refused order aborts it, without failing the open order; another account does not see it
    let tx = system.begin_transaction(&json!({})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        err_id(k.who("worker").rollback_transaction(&tx)),
        "tx.not_found"
    );
    let bad = json!([{ "op": "update", "id": "nope", "types": { TASK: { "subject": "x" } } }]);
    assert_eq!(
        err_id(system.order(&json!({ "ops": bad, "transaction": tx }))),
        "object.not_found"
    );
    assert!(k.poisoned.borrow().is_none());
    assert_eq!(
        err_id(system.end_transaction(&tx, &json!({}))),
        "tx.not_open"
    );
}

#[test]
fn a_transaction_has_the_kernels_limits() {
    let tasks: Vec<Value> = (0..5)
        .map(|i| {
            task_view(
                &format!("t{i}"),
                json!({ "subject": "s", "status": "open" }),
            )
        })
        .collect();
    let mut k = Kernel::with(tasks);
    k.tx_objects_max = 3;
    k.tx_open_max = 2;
    let system = k.who(SYSTEM);
    let tx = system.begin_transaction(&json!({})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let ops: Vec<Value> = (0..4)
        .map(|i| rename_op(&format!("t{i}"), "x")[0].clone())
        .collect();
    assert_eq!(
        err_id(system.order(&json!({ "ops": ops, "transaction": tx }))),
        "tx.too_large"
    );
    assert_eq!(
        err_id(system.end_transaction(&tx, &json!({}))),
        "tx.not_open"
    );
    system.begin_transaction(&json!({})).unwrap();
    system.begin_transaction(&json!({})).unwrap();
    assert_eq!(err_id(system.begin_transaction(&json!({}))), "tx.too_many");
    // a temporary conflict leaves it open
    let mut k = Kernel::with(vec![task_view(
        "t",
        json!({ "subject": "s", "status": "open" }),
    )]);
    k.refuse = [("t".to_string(), "lock.held")].into();
    let system = k.who(SYSTEM);
    let tx = system.begin_transaction(&json!({})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        err_id(system.order(&json!({ "ops": rename_op("t", "x"), "transaction": tx }))),
        "lock.held"
    );
    assert_eq!(k.txs_in("open"), 1);
}

// ---------- escalation per task ----------

#[test]
fn a_refused_task_does_not_hold_back_the_others() {
    for refusal in ["lock.held", "placement.denied"] {
        let mut k = three_overdue();
        k.refuse = [("b".to_string(), refusal)].into();
        let r = run_escalate(&k);
        assert_eq!(r["escalated"], json!(["a", "c"]), "{refusal}");
        assert_eq!(r["failed"], json!([{ "id": "b", "error": refusal }]));
        assert_eq!(escalation(&k, "b"), Value::Null);
        assert_eq!(k.refs("b", "assignees"), json!([]));
        assert_eq!(k.refs("c", "assignees"), json!(["boss"]));
        // nothing is left open
        assert_eq!(k.txs_in("open"), 0);
        // the next run finds only what is missing
        k.refuse.clear();
        let r = run_escalate(&k);
        assert_eq!(r["escalated"], json!(["b"]));
        assert_eq!(r["failed"], json!([]));
        assert_eq!(run_escalate(&k)["escalated"], json!([]));
    }
}

#[test]
fn a_refused_end_leaves_the_task_unescalated() {
    let k = three_overdue();
    *k.refuse_end.borrow_mut() = Some(("b".into(), "integrity.violated"));
    let r = run_escalate(&k);
    assert_eq!(r["escalated"], json!(["a", "c"]));
    assert_eq!(
        r["failed"],
        json!([{ "id": "b", "error": "integrity.violated" }])
    );
    assert_eq!(escalation(&k, "b"), Value::Null);
}

#[test]
fn a_run_stops_before_the_deadline_and_the_next_goes_on() {
    let tasks: Vec<Value> = (0..30)
        .map(|i| {
            task_view(
                &format!("t{i:02}"),
                json!({ "status": "open", "eligible": true }),
            )
        })
        .collect();
    let mut k = Kernel::with(tasks);
    // a task takes half a second: 8 begin before 4 s
    k.tx_order_ms = 300;
    k.tx_end_ms = 200;
    let r = run_escalate(&k);
    assert_eq!(r["escalated"].as_array().unwrap().len(), 8);
    assert_eq!(r["stopped"], "deadline");
    assert_eq!(r["escalated"][7], "t07");
    for first in ["t08", "t16"] {
        let r = run_escalate(&k);
        assert_eq!(r["escalated"][0], first);
        assert_eq!(r["escalated"].as_array().unwrap().len(), 8);
    }
    let r = run_escalate(&k);
    assert_eq!(
        r["escalated"],
        json!(["t24", "t25", "t26", "t27", "t28", "t29"])
    );
    assert_eq!(r["stopped"], Value::Null);
}

#[test]
fn escalated_closed_frozen_and_deadlines_for_us_are_left_out() {
    let mut escalated = task_view("a", json!({ "status": "open", "eligible": true }));
    escalated["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": ESCALATION,
        "attributes": { "escalationAt": "2026-11-01T00:00:00Z", "escalationTargets": [], "escalationReason": "overdue" } }));
    let old = task_view(
        "b",
        json!({ "status": "open", "eligible": true, "escalatedAt": "2026-11-01T00:00:00Z" }),
    );
    let k = Kernel::with(vec![
        escalated,
        old,
        task_view("c", json!({ "status": "done", "eligible": true })),
        task_view("d", json!({ "status": "open", "eligible": true })),
        deadline_task("e", "for_us", true, json!({})),
        task_view("f", json!({ "status": "open", "eligible": true })),
    ]);
    k.freeze("d");
    // `b` is migrated, not escalated again
    let r = run_escalate(&k);
    assert_eq!(r["escalated"], json!(["f"]));
    assert_eq!(r["migration"]["migrated"], 1);
    assert_eq!(escalation(&k, "a")["escalationAt"], "2026-11-01T00:00:00Z");
    assert_eq!(escalation(&k, "b")["escalationAt"], "2026-11-01T00:00:00Z");
    for id in ["c", "d", "e"] {
        assert_eq!(escalation(&k, id), Value::Null, "{id}");
    }
}

#[test]
fn leftover_transactions_are_rolled_back_first() {
    let k = three_overdue();
    let system = k.who(SYSTEM);
    let tx = system.begin_transaction(&json!({})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    system
        .order(&json!({ "ops": rename_op("a", "half done"), "transaction": tx }))
        .unwrap();
    // a young one may belong to a call that still runs: it stays, and `a` stays locked
    let r = run_escalate(&k);
    assert!(r.get("leftovers").is_none());
    assert_eq!(r["failed"], json!([{ "id": "a", "error": "lock.held" }]));
    assert_eq!(k.txs_in("open"), 1);
    // older than LEFTOVER_AGE_S it is a leftover
    let later = system.now() + Duration::seconds(LEFTOVER_AGE_S + 1);
    *k.today.borrow_mut() = Some(later);
    let r = run_escalate(&k);
    assert_eq!(r["leftovers"], 1);
    assert_eq!(r["escalated"], json!(["a"]));
    assert_eq!(k.attr("a", "subject"), Value::Null);
}

#[test]
fn a_run_without_transactions_stops_and_writes_nothing() {
    let mut k = three_overdue();
    k.refuse_begin = true;
    let r = run_escalate(&k);
    assert_eq!(r["escalated"], json!([]));
    assert_eq!(r["stopped"], "server.busy");
    assert_eq!(k.writes(), 0);
}

#[test]
fn deleting_a_target_named_in_an_escalation_is_not_blocked() {
    let mut k = world();
    k.refs_block_delete = true;
    k.profiles
        .insert("admin", vec![(vec!["read", "delete"], vec![HOLDER])]);
    k.assign("admin", "admin", ROOT);
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({ "escalateTo": ["e"] }),
    );
    assert_eq!(run_escalate(&k)["escalated"], json!(["t"]));
    assert_eq!(escalation(&k, "t")["escalationTargets"], json!(["e"]));
    let delete = json!([{ "op": "delete", "id": "e" }]);
    // `escalateTo` and `assignees` are weak: the delete ends both links; the record names the
    // target as text and keeps it
    let version = k.obj("t")["_version"].clone();
    k.order_as("admin", &delete).unwrap();
    assert!(!k.objects.borrow().contains_key("e"));
    assert_eq!(k.obj("t")["references"]["escalateTo"], json!([]));
    assert_eq!(k.obj("t")["references"]["assignees"], json!([]));
    assert_ne!(k.obj("t")["_version"], version);
    assert_eq!(escalation(&k, "t")["escalationTargets"], json!(["e"]));
}

#[test]
fn deleting_an_assignee_or_a_concerned_object_ends_only_its_link() {
    for at_end in [false, true] {
        let mut k = world();
        if at_end {
            k.refs_block_at_end = true;
        } else {
            k.refs_block_delete = true;
        }
        k.profiles
            .insert("admin", vec![(vec!["read", "delete"], vec![HOLDER])]);
        k.assign("admin", "admin", ROOT);
        k.add_task(
            "t",
            "r1",
            json!({ "subject": "s", "status": "open" }),
            json!({ "assignees": ["h", "m"], "escalateTo": ["e"], "concerns": ["n"], "editor": ["h"] }),
        );
        k.add_task(
            "lone",
            "r1",
            json!({ "subject": "s", "status": "in_progress" }),
            json!({ "assignees": ["h"] }),
        );
        // a frozen task keeps its link, which protects nothing
        k.add_task(
            "old",
            "r1",
            json!({ "subject": "s", "status": "done" }),
            json!({ "assignees": ["h"] }),
        );
        k.objects.borrow_mut().get_mut("old").unwrap()["frozen"] = json!(true);
        k.order_as("admin", &json!([{ "op": "delete", "id": "h" }]))
            .unwrap();
        // in a list only the link to the deleted target ends
        assert_eq!(
            k.obj("t")["references"]["assignees"],
            json!(["m"]),
            "{at_end}"
        );
        assert_eq!(k.obj("t")["references"]["editor"], json!([]));
        assert_eq!(k.obj("t")["references"]["escalateTo"], json!(["e"]));
        // a task that lost its last assignee stays open, with its marker; the module adds nobody
        assert_eq!(k.obj("lone")["references"]["assignees"], json!([]));
        assert_eq!(k.attr("lone", "status"), "in_progress");
        assert!(part(&k.obj("lone"), OPEN).is_some());
        assert_eq!(k.obj("old")["references"]["assignees"], json!(["h"]));
        // any object the task is about: its delete ends `concerns`
        k.order_as("admin", &json!([{ "op": "delete", "id": "n" }]))
            .unwrap();
        assert_eq!(k.obj("t")["references"]["concerns"], json!([]));
        // a series link is no weak end: the occurrence still protects its template
        k.add_task(
            "tpl",
            "r1",
            json!({ "subject": "s", "status": "open" }),
            json!({}),
        );
        k.add_task(
            "occ",
            "r1",
            json!({ "subject": "s", "status": "open" }),
            json!({ "series": ["tpl"] }),
        );
        assert!(Kernel::protects(&k.obj("occ"), "tpl"));
        assert!(!Kernel::protects(&k.obj("t"), "m"));
    }
}

#[test]
fn an_attached_task_whose_last_assignee_the_kernel_unlinked_passes_the_end_check() {
    // the kernel ends a weak link without hooks; should the order's check see the task, it
    // finds nothing to refuse: only attaching a task needs someone responsible
    let k = Kernel::with(vec![opened(attached(
        "doc",
        "dms:Document",
        json!({ "subject": "s", "status": "open" }),
        json!({ "assignees": [] }),
    ))]);
    for kinds in [&["unlink"][..], &["reference"][..], &[][..]] {
        assert!(
            check_end(&k, json!([entry("doc", kinds)])).is_ok(),
            "{kinds:?}"
        );
    }
    // attaching it so is refused, as before
    assert_eq!(
        err_id(check_end(&k, json!([attached_entry("doc")]))),
        "tasks.no_responsible"
    );
}

#[test]
fn the_escalation_goes_with_the_task_and_detaching_it_arms_the_task_again() {
    let k = world();
    k.add_task(
        "t",
        ROOM_TASKS,
        json!({ "status": "open", "eligible": true }),
        json!({ "escalateTo": ["e"] }),
    );
    run_escalate(&k);
    assert!(escalation(&k, "t").is_object());
    // a worker detaches the record: the next run escalates the task again
    k.order_as(
        "worker",
        &json!([{ "op": "detach", "id": "t", "type": ESCALATION }]),
    )
    .unwrap();
    assert_eq!(run_escalate(&k)["escalated"], json!(["t"]));
    // a reader may read it, not detach it
    assert_eq!(
        err_id(k.order_as(
            "reader",
            &json!([{ "op": "detach", "id": "t", "type": ESCALATION }])
        )),
        "rights.denied"
    );
    assert!(
        k.who("reader").get("t").unwrap()["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["type"] == ESCALATION)
    );
    // outside the module's rooms the worker needs a right to delete at that room to detach it
    k.add_task(
        "u",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({ "escalateTo": ["e"] }),
    );
    run_escalate(&k);
    assert!(escalation(&k, "u").is_object());
    assert_eq!(
        err_id(k.order_as(
            "worker",
            &json!([{ "op": "detach", "id": "u", "type": ESCALATION }])
        )),
        "rights.denied"
    );
}

// ---------- migration of escalatedAt ----------

/// A task an earlier version escalated at `at`, due at `due`, escalating to `targets`.
fn escalated_before(id: &str, at: &str, due: &str, targets: Value) -> Value {
    let mut t = task_view(
        id,
        json!({ "subject": "s", "status": "open", "due": due, "escalatedAt": at }),
    );
    t["references"] = json!({ "escalateTo": targets });
    t
}

#[test]
fn the_migration_turns_escalated_at_into_the_record() {
    let mut deadline = escalated_before(
        "b",
        "2026-11-20T08:00:00Z",
        "2026-11-30T00:00:00Z",
        json!(["boss"]),
    );
    deadline["parts"].as_array_mut().unwrap().push(
        json!({ "type": DEADLINE, "attributes": { "direction": "against_us", "reminderAt": "2026-11-20T00:00:00Z" } }),
    );
    let mut on_a_day = task_view(
        "d",
        json!({ "subject": "s", "status": "open", "dueDate": "2026-11-19", "escalatedAt": "2026-11-20T08:00:00Z" }),
    );
    on_a_day["references"] = json!({});
    let k = Kernel::with(vec![
        escalated_before(
            "a",
            "2026-11-20T08:00:00Z",
            "2026-11-19T09:00:00Z",
            json!(["boss", "p1"]),
        ),
        deadline,
        escalated_before(
            "c",
            "2026-11-20T08:00:00Z",
            "2026-11-19T09:00:00Z",
            json!([]),
        ),
        on_a_day,
        other("boss"),
        other("p1"),
    ]);
    k.freeze("c");
    let r = run_escalate(&k);
    assert_eq!(
        r["migration"],
        json!({ "migrated": 3, "sections": 1, "discarded": 0, "skipped": [], "failed": [] })
    );
    assert_eq!(r["escalated"], json!([]));
    assert_eq!(
        escalation(&k, "a"),
        json!({ "escalationAt": "2026-11-20T08:00:00Z", "escalationTargets": ["boss", "p1"], "escalationReason": "overdue" })
    );
    assert_eq!(escalation(&k, "b")["escalationReason"], "reminder");
    assert_eq!(escalation(&k, "d")["escalationReason"], "overdue");
    for id in ["a", "b", "d"] {
        assert_eq!(k.attr(id, "escalatedAt"), Value::Null, "{id}");
    }
    // a frozen task keeps the old form
    assert_eq!(k.attr("c", "escalatedAt"), "2026-11-20T08:00:00Z");
    assert_eq!(escalation(&k, "c"), Value::Null);
    // a second run finds nothing to do and opens no transaction
    let committed = k.txs_in("committed");
    let r = run_escalate(&k);
    assert!(r.get("migration").is_none());
    assert_eq!(k.txs_in("committed"), committed);
}

#[test]
fn a_task_with_both_forms_only_loses_the_old_one() {
    let mut t = escalated_before(
        "a",
        "2026-11-20T08:00:00Z",
        "2026-11-19T09:00:00Z",
        json!([]),
    );
    t["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": ESCALATION,
        "attributes": { "escalationAt": "2026-11-21T00:00:00Z", "escalationTargets": [], "escalationReason": "overdue" } }));
    let k = Kernel::with(vec![t]);
    assert_eq!(run_escalate(&k)["migration"]["migrated"], 1);
    assert_eq!(escalation(&k, "a")["escalationAt"], "2026-11-21T00:00:00Z");
    assert_eq!(k.attr("a", "escalatedAt"), Value::Null);
}

/// `n` tasks an earlier version escalated, `e000` …
fn escalated_stock(n: usize) -> Kernel {
    let mut objects: Vec<Value> = (0..n)
        .map(|i| {
            escalated_before(
                &format!("e{i:03}"),
                "2026-11-20T08:00:00Z",
                "2026-11-19T09:00:00Z",
                json!(["boss"]),
            )
        })
        .collect();
    objects.push(other("boss"));
    Kernel::with(objects)
}

fn migrated(k: &Kernel) -> usize {
    k.objects
        .borrow()
        .values()
        .filter(|o| part(o, ESCALATION).is_some())
        .count()
}

#[test]
fn the_migration_goes_in_sections_and_loses_no_task_at_their_borders() {
    let k = escalated_stock(MIGRATE_SECTION + 20);
    let r = run_escalate(&k);
    assert_eq!(r["migration"]["migrated"], MIGRATE_SECTION + 20);
    assert_eq!(r["migration"]["sections"], 2);
    assert_eq!(migrated(&k), MIGRATE_SECTION + 20);
    assert_eq!(k.txs_in("committed"), 2);
    // each section in orders of MIGRATE_BATCH tasks
    let orders = k
        .log
        .borrow()
        .iter()
        .filter(|(_, ops)| {
            ops.as_array()
                .unwrap()
                .iter()
                .filter(|op| op["type"] == ESCALATION)
                .count()
                == MIGRATE_BATCH
        })
        .count();
    assert_eq!(orders, (MIGRATE_SECTION + 20) / MIGRATE_BATCH);
}

#[test]
fn the_migration_ends_its_section_in_time_and_the_next_run_goes_on() {
    let mut k = escalated_stock(320);
    // an order of 25 tasks takes a second: five fit before 4.5 s, half of the call's 9 s
    k.tx_order_ms = 1000;
    let mut runs = vec![];
    loop {
        let r = run_escalate(&k);
        let n = r["migration"]["migrated"].as_u64().unwrap_or(0);
        if n == 0 {
            break;
        }
        assert_eq!(r["migration"]["sections"], 1);
        runs.push(n);
    }
    assert_eq!(runs, vec![125, 125, 70]);
    assert_eq!(migrated(&k), 320);
    assert!(
        k.objects
            .borrow()
            .values()
            .all(|o| part(o, TASK).is_none_or(|t| t.get("escalatedAt").is_none()))
    );
}

#[test]
fn a_refused_task_stays_old_and_holds_back_no_other() {
    // an end the kernel refuses for a task it names: the section again without it; a lock
    // refuses only its order: the batch again without the task, in the same transaction
    for (how, refusal, sections, discarded) in [
        ("end", "integrity.violated", 2, 1),
        ("order", "lock.held", 1, 0),
    ] {
        let mut k = escalated_stock(5);
        if how == "end" {
            *k.refuse_end.borrow_mut() = Some(("e002".into(), refusal));
        } else {
            k.refuse = [("e002".to_string(), refusal)].into();
        }
        let r = run_escalate(&k);
        assert_eq!(
            r["migration"],
            json!({ "migrated": 4, "sections": sections, "discarded": discarded, "skipped": [], "failed": [{ "id": "e002", "error": refusal }] }),
            "{how}"
        );
        assert_eq!(escalation(&k, "e002"), Value::Null);
        assert_eq!(k.attr("e002", "escalatedAt"), "2026-11-20T08:00:00Z");
        assert_eq!(k.txs_in("open"), 0);
        // until it is migrated it counts as escalated: it is not escalated again
        assert_eq!(r["escalated"], json!([]));
        // the next run takes it again
        *k.refuse_end.borrow_mut() = None;
        k.refuse.clear();
        assert_eq!(run_escalate(&k)["migration"]["migrated"], 1);
        assert_eq!(migrated(&k), 5);
    }
}

#[test]
fn a_refused_end_that_names_no_task_sends_the_section_one_by_one() {
    let mut k = escalated_stock(5);
    k.refuse_anonymous = true;
    *k.refuse_end.borrow_mut() = Some(("e002".into(), "integrity.violated"));
    let r = run_escalate(&k);
    assert_eq!(
        r["migration"],
        json!({ "migrated": 4, "sections": 1, "discarded": 1, "skipped": [], "failed": [{ "id": "e002", "error": "integrity.violated" }] })
    );
    assert_eq!(k.txs_in("open"), 0);
}

#[test]
fn the_migration_skips_a_task_the_module_may_not_write() {
    let mut k = escalated_stock(3);
    k.unwritable = ["e001".to_string()].into();
    let r = run_escalate(&k);
    assert_eq!(
        r["migration"],
        json!({ "migrated": 2, "sections": 1, "discarded": 0, "skipped": [{ "id": "e001", "reason": "not_writable" }], "failed": [] })
    );
    assert_eq!(k.attr("e001", "escalatedAt"), "2026-11-20T08:00:00Z");
}

// ---------- upgrades on an empty stock ----------

#[test]
fn an_upgrade_or_a_run_on_an_empty_stock_does_nothing() {
    let k = Kernel::with(vec![]);
    for from in ["0.7.0-alpha.1", "0.7.0-alpha.12", "0.8.0-alpha.1"] {
        let params = upgrade_from(from);
        for op in ["unlinkRoleSeries", "markOpenTasks", "migrateEscalations"] {
            let r = k.hook(SYSTEM, op, &params).unwrap();
            assert!(r.get("more").is_none(), "{op} from {from}: {r}");
        }
    }
    for op in ["unlinkRoleSeries", "markOpenTasks", "migrateEscalations"] {
        assert!(
            k.hook(
                SYSTEM,
                op,
                &json!({ "on": "activate", "module": "tasks", "version": "0.8.0-alpha.2" })
            )
            .unwrap()
            .get("more")
            .is_none()
        );
    }
    assert_eq!(
        run_escalate(&k),
        json!({ "escalated": [], "skipped": [], "failed": [], "stopped": null })
    );
    assert_eq!(k.writes(), 0);
    assert!(k.txs.borrow().is_empty());
}

// ---------- review: queries, rights on the record, limits ----------

#[test]
fn the_filters_name_only_what_the_kernel_resolves_on_their_type() {
    assert_eq!(unknown_name(DEADLINE, ESCALATE_DEADLINES), None);
    assert_eq!(unknown_name(TASK, ESCALATE_TASKS), None);
    assert_eq!(unknown_name(TASK, LEGACY_ESCALATED), None);
    assert_eq!(unknown_name(TASK, MARK_FILTER), None);
    // the record is attachable to the task, not to the deadline
    assert_eq!(
        unknown_name(DEADLINE, "escalationAt.empty()"),
        Some("escalationAt".to_string())
    );
    assert_eq!(unknown_name(TASK, "status = 'unknownName'"), None);
}

#[test]
fn a_refused_query_ends_only_its_own_pass() {
    let mut objects = vec![deadline_task(
        "d",
        "against_us",
        true,
        json!({ "escalateTo": ["boss"] }),
    )];
    let mut t = task_view("t", json!({ "status": "open", "eligible": true }));
    t["references"] = json!({ "escalateTo": ["boss"] });
    objects.push(t);
    objects.push(escalated_before(
        "old",
        "2026-11-20T08:00:00Z",
        "2026-11-19T09:00:00Z",
        json!([]),
    ));
    objects.push(other("boss"));
    let mut k = Kernel::with(objects);
    k.refuse_query = Some(DEADLINE);
    let r = run_escalate(&k);
    assert_eq!(r["escalated"], json!(["t"]));
    assert_eq!(r["stopped"], "query");
    assert_eq!(
        r["queryFailed"],
        json!([{ "type": DEADLINE, "error": "query.bad_filter" }])
    );
    // the migration still runs
    assert_eq!(r["migration"]["migrated"], 1);
    k.refuse_query = None;
    let r = run_escalate(&k);
    assert_eq!(r["escalated"], json!(["d"]));
    assert_eq!(escalation(&k, "d")["escalationReason"], "reminder");
    assert_eq!(r["stopped"], Value::Null);
}

#[test]
fn only_the_module_writes_the_record_and_escalated_at_is_only_cleared() {
    let k = world();
    k.give_tray("h");
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open", "escalatedAt": null }),
        json!({ "assignees": ["h"] }),
    );
    // setting escalatedAt is refused, also to a worker; clearing it is not
    let set = json!([{ "op": "update", "id": "t", "types": { TASK: { "escalatedAt": "2026-11-20T08:00:00Z" } } }]);
    let e = k.who("worker").order(&set).unwrap_err();
    assert!(e.contains("tasks.escalated_at_reserved"), "{e}");
    let clear = json!([{ "op": "update", "id": "t", "types": { TASK: { "escalatedAt": null } } }]);
    assert!(k.who("worker").order(&clear).is_ok());
    // the module's account attaches the record; nobody else updates it
    let attach = json!([{ "op": "attach", "id": "t", "type": ESCALATION, "values": {
        "escalationAt": "2026-11-20T08:00:00Z", "escalationTargets": [], "escalationReason": "overdue" } }]);
    k.who(SYSTEM).order(&attach).unwrap();
    let update = json!([{ "op": "update", "id": "t", "types": { ESCALATION: { "escalationReason": "reminder" } } }]);
    let e = k.who("worker").order(&update).unwrap_err();
    assert!(e.contains("tasks.escalation_reserved"), "{e}");
    assert_eq!(escalation(&k, "t")["escalationReason"], "overdue");
    // detaching it arms the escalation again, for whoever may delete at a room of the task: a
    // worker only at `tasks`, so not here, unless given the right at the task's room
    let detach = json!([{ "op": "detach", "id": "t", "type": ESCALATION }]);
    assert!(k.who("worker").order(&detach).is_err());
    k.assign("worker", "deleter", "r1");
    assert!(k.who("worker").order(&detach).is_ok());
    assert_eq!(escalation(&k, "t"), Value::Null);
}

#[test]
fn a_tenant_with_a_short_lifetime_gets_the_kernels_default() {
    let mut k = three_overdue();
    k.tx_ttl_max = 30;
    let r = run_escalate(&k);
    assert_eq!(r["escalated"], json!(["a", "b", "c"]));
    assert_eq!(r["stopped"], Value::Null);
}

#[test]
fn a_long_list_of_refusals_is_cut_and_counted() {
    let mut objects: Vec<Value> = (0..60)
        .map(|i| {
            task_view(
                &format!("t{i:02}"),
                json!({ "status": "open", "eligible": true }),
            )
        })
        .collect();
    objects.push(other("boss"));
    let mut k = Kernel::with(objects);
    k.refuse = (0..60).map(|i| (format!("t{i:02}"), "lock.held")).collect();
    let r = run_escalate(&k);
    assert_eq!(r["failed"].as_array().unwrap().len(), REPORT_MAX);
    assert_eq!(r["failedCount"], 60);
    assert!(r.get("skippedCount").is_none());
}

#[test]
fn a_task_without_a_deadline_is_migrated_as_overdue_and_an_unreadable_time_is_skipped() {
    let mut odd = escalated_before(
        "b",
        "2026-11-20T08:00:00Z",
        "2026-11-19T09:00:00Z",
        json!([]),
    );
    odd["parts"][0]["attributes"]["escalatedAt"] = json!("yesterday");
    let k = Kernel::with(vec![
        // due after it was escalated, but no deadline: no reminder date to come by
        escalated_before(
            "a",
            "2026-11-20T08:00:00Z",
            "2026-11-30T09:00:00Z",
            json!([]),
        ),
        odd,
    ]);
    let r = run_escalate(&k);
    assert_eq!(
        r["migration"],
        json!({ "migrated": 1, "sections": 1, "discarded": 0,
            "skipped": [{ "id": "b", "reason": "unreadable" }], "failed": [] })
    );
    assert_eq!(escalation(&k, "a")["escalationReason"], "overdue");
    assert_eq!(k.attr("b", "escalatedAt"), "yesterday");
}

#[test]
fn a_discarded_section_is_reported_even_when_nothing_was_migrated() {
    let mut k = escalated_stock(3);
    // the kernel names no task: the section's tasks go one by one
    k.refuse_anonymous = true;
    *k.refuse_end.borrow_mut() = Some(("e001".into(), "integrity.violated"));
    // the tasks one by one would take longer than their window
    k.tx_end_ms = 2 * MIGRATE_ALONE_MS;
    let r = run_escalate(&k);
    assert_eq!(r["migration"]["discarded"], 1);
    assert_eq!(r["migration"]["migrated"], 1);
    assert_eq!(k.txs_in("open"), 0);
    assert_eq!(migrated(&k), 1);
}

#[test]
fn escalation_comes_before_the_migration() {
    let mut objects: Vec<Value> = (0..2)
        .map(|i| {
            task_view(
                &format!("t{i}"),
                json!({ "status": "open", "eligible": true }),
            )
        })
        .collect();
    objects.push(escalated_before(
        "old",
        "2026-11-20T08:00:00Z",
        "2026-11-19T09:00:00Z",
        json!([]),
    ));
    let mut k = Kernel::with(objects);
    // a task takes 3 s: both are escalated first, and the migration writes in half of the rest
    k.tx_order_ms = 3_000;
    let r = run_escalate(&k);
    assert_eq!(r["escalated"], json!(["t0", "t1"]));
    assert_eq!(r["migration"]["migrated"], 1);
    let first = |pred: &dyn Fn(&Value) -> bool| {
        k.log
            .borrow()
            .iter()
            .position(|(_, ops)| ops.as_array().unwrap().iter().any(pred))
            .unwrap()
    };
    let escalating = first(&|op| op["type"] == ESCALATION && op["id"] == "t0");
    let migrating = first(&|op| op["type"] == ESCALATION && op["id"] == "old");
    assert!(escalating < migrating);
    // the window of the migration: half of what is left until MIGRATE_DONE_MS
    assert_eq!(migrate_until(0), 4_500);
    assert_eq!(migrate_until(6_000), 7_500);
    assert_eq!(migrate_until(9_500), 9_500);
}

// ---------- whose role it is, whatever the writer may read ----------

/// A task of the module `ext` on an object of its type `ext:Request`, which neither `worker` nor
/// the module's account reads; the carrier of `ext` reads and writes it.
fn foreign_request() -> Kernel {
    let mut k = world();
    k.profiles.insert(
        "ext",
        vec![(
            vec!["read", "write", "delete"],
            vec!["ext:Request", TASK, OPEN, ESCALATION],
        )],
    );
    k.add_task(
        "req",
        "r1",
        json!({ "subject": "s", "status": "open", "role": "ext:owner" }),
        json!({}),
    );
    k.objects.borrow_mut().get_mut("req").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": "ext:Request", "attributes": {} }));
    k.objects
        .borrow_mut()
        .insert("ext-carrier".into(), carrier("ext-carrier", "ext"));
    k.placements.borrow_mut().insert(
        "ext-carrier".into(),
        vec![(ROOT.to_string(), String::new())],
    );
    k.assign("ext-carrier", "ext", ROOT);
    k
}

#[test]
fn a_writer_who_cannot_read_the_modules_type_does_not_change_its_role() {
    let k = foreign_request();
    // the worker sees only the task: it may work on it
    assert!(part(&k.who("worker").get("req").unwrap(), "ext:Request").is_none());
    for role in [json!(null), json!("ext:other"), json!("tasks:mine")] {
        let op = json!([{ "op": "update", "id": "req", "types": { TASK: { "role": role } } }]);
        let e = k.who("worker").order(&op).unwrap_err();
        assert!(e.contains("tasks.role_reserved"), "{role}: {e}");
        assert_eq!(k.attr("req", "role"), "ext:owner");
    }
    let work =
        json!([{ "op": "update", "id": "req", "types": { TASK: { "status": "in_progress" } } }]);
    assert!(k.who("worker").order(&work).is_ok());
    // the module's carrier goes on: another role of its own, and clearing it
    let op = json!([{ "op": "update", "id": "req", "types": { TASK: { "role": "ext:other" } } }]);
    k.who("ext-carrier").order(&op).unwrap();
    assert_eq!(k.attr("req", "role"), "ext:other");
    let op = json!([{ "op": "update", "id": "req", "types": { TASK: { "role": null } } }]);
    k.who("ext-carrier").order(&op).unwrap();
    assert_eq!(k.attr("req", "role"), Value::Null);
}

#[test]
fn without_a_role_a_hidden_type_still_reserves_setting_one() {
    let k = foreign_request();
    let op = json!([{ "op": "update", "id": "req", "types": { TASK: { "role": null } } }]);
    k.who("ext-carrier").order(&op).unwrap();
    // no role before the step, and no type of another module the worker sees
    let op = json!([{ "op": "update", "id": "req", "types": { TASK: { "role": "ext:owner" } } }]);
    let e = k.who("worker").order(&op).unwrap_err();
    assert!(
        e.contains("tasks.role_reserved") || e.contains("tasks.role_invalid"),
        "{e}"
    );
    assert_eq!(k.attr("req", "role"), Value::Null);
}

#[test]
fn work_with_the_role_or_escalated_at_sent_back_unchanged_passes() {
    let k = foreign_request();
    k.objects.borrow_mut().get_mut("req").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["type"] == TASK)
        .unwrap()["attributes"]["escalatedAt"] = json!("2026-11-20T08:00:00Z");
    // a client that sends the whole part back: role and escalatedAt as they are
    let op = json!([{ "op": "update", "id": "req", "types": { TASK: {
        "status": "in_progress", "role": "ext:owner", "escalatedAt": "2026-11-20T08:00:00Z" } } }]);
    k.who("worker").order(&op).unwrap();
    assert_eq!(k.attr("req", "status"), "in_progress");
    // the same instant in another RFC 3339 text passes too
    for same in ["2026-11-20T08:00:00+00:00", "2026-11-20T09:00:00.000+01:00"] {
        let op =
            json!([{ "op": "update", "id": "req", "types": { TASK: { "escalatedAt": same } } }]);
        k.who("worker").order(&op).unwrap();
    }
    // a changed value is still refused
    let op = json!([{ "op": "update", "id": "req", "types": { TASK: { "escalatedAt": "2026-11-21T08:00:00Z" } } }]);
    let e = k.who("worker").order(&op).unwrap_err();
    assert!(e.contains("tasks.escalated_at_reserved"), "{e}");
}

#[test]
fn a_task_with_a_role_of_another_module_is_detached_only_by_its_carrier() {
    let k = foreign_request();
    let op = json!([{ "op": "detach", "id": "req", "type": TASK }]);
    let e = k.who("worker").order(&op).unwrap_err();
    assert!(e.contains("tasks.part_reserved"), "{e}");
    assert!(part(&k.obj("req"), TASK).is_some());
    k.who("ext-carrier").order(&op).unwrap();
    assert!(part(&k.obj("req"), TASK).is_none());
}

#[test]
fn a_hidden_type_makes_the_object_another_modules_for_subtasks_and_parents() {
    let k = foreign_request();
    // without the role, only the type nobody of tasks reads tells whose object it is
    let clear = json!([{ "op": "update", "id": "req", "types": { TASK: { "role": null } } }]);
    k.who("ext-carrier").order(&clear).unwrap();
    k.add_task(
        "plain",
        "r1",
        json!({ "subject": "p", "status": "open" }),
        json!({}),
    );
    // no subtask under it
    let op =
        json!([{ "op": "link", "reference": "tasks:Task.parent", "from": "plain", "to": "req" }]);
    let e = k.who("worker").order(&op).unwrap_err();
    assert!(e.contains("tasks.subtask_not_allowed"), "{e}");
    // and it hangs under no task
    let op =
        json!([{ "op": "link", "reference": "tasks:Task.parent", "from": "req", "to": "plain" }]);
    let e = k.who("worker").order(&op).unwrap_err();
    assert!(
        e.contains("tasks.part_not_allowed") || e.contains("tasks.subtask_not_allowed"),
        "{e}"
    );
    assert_eq!(k.refs("req", "parent"), json!([]));
    assert_eq!(k.refs("plain", "parent"), json!([]));
}

#[test]
fn a_role_of_another_module_makes_the_object_its_own_for_subtasks() {
    let k = world();
    // the module's type gone (or never seen), the role stays
    k.add_task(
        "r",
        "r1",
        json!({ "subject": "s", "status": "open", "role": "ext:owner" }),
        json!({}),
    );
    k.add_task(
        "plain",
        "r1",
        json!({ "subject": "p", "status": "open" }),
        json!({}),
    );
    let op =
        json!([{ "op": "link", "reference": "tasks:Task.parent", "from": "plain", "to": "r" }]);
    let e = k.who("worker").order(&op).unwrap_err();
    assert!(
        e.contains("tasks.subtask_not_allowed") || e.contains("tasks.role_not_allowed"),
        "{e}"
    );
    assert_eq!(k.refs("plain", "parent"), json!([]));
}

#[test]
fn errors_name_only_what_the_caller_reads_itself() {
    let mut k = foreign_request();
    // the module's account reads the other module's type, the worker does not
    k.profiles
        .insert("peek", vec![(vec!["read"], vec!["ext:Request"])]);
    k.assign(SYSTEM, "peek", ROOT);
    assert!(part(&k.who(SYSTEM).get("req").unwrap(), "ext:Request").is_some());
    assert!(part(&k.who("worker").get("req").unwrap(), "ext:Request").is_none());
    let clear = json!([{ "op": "update", "id": "req", "types": { TASK: { "role": null } } }]);
    k.who("ext-carrier").order(&clear).unwrap();
    k.add_task(
        "plain",
        "r1",
        json!({ "subject": "p", "status": "open" }),
        json!({}),
    );
    // refused on what the module's account reads, the type left out of the answer
    let op =
        json!([{ "op": "link", "reference": "tasks:Task.parent", "from": "plain", "to": "req" }]);
    let e = err(k.who("worker").order(&op));
    assert_eq!(e["error_id"], "tasks.subtask_not_allowed");
    assert_eq!(e["params"]["type"], Value::Null, "{e}");
    let op = json!([{ "op": "detach", "id": "req", "type": TASK }]);
    // detaching needs `delete` on the type, which workers hold only in the module's rooms
    k.assign("worker", "deleter", "r1");
    let e = err(k.who("worker").order(&op));
    assert_eq!(e["error_id"], "tasks.part_reserved");
    assert_eq!(e["params"]["modules"], json!([]), "{e}");
    assert!(part(&k.obj("req"), TASK).is_some());
    // whoever reads the type is told it
    let e = err(k.who("ext-carrier").order(&json!([{ "op": "link",
        "reference": "tasks:Task.parent", "from": "plain", "to": "req" }])));
    assert_eq!(e["error_id"], "tasks.subtask_not_allowed");
    assert_eq!(e["params"]["type"], "ext:Request", "{e}");
}

// ---------- the migration: a locked task holds back no other ----------

#[test]
fn a_locked_task_is_named_at_once_and_its_section_goes_on() {
    for anonymous in [false, true] {
        let mut k = escalated_stock(MIGRATE_SECTION);
        k.refuse = [("e150".to_string(), "lock.held")].into();
        k.refuse_anonymous = anonymous;
        let r = run_escalate(&k);
        assert_eq!(
            r["migration"],
            json!({ "migrated": MIGRATE_SECTION - 1, "sections": 1, "discarded": 0, "skipped": [], "failed": [{ "id": "e150", "error": "lock.held" }] }),
            "anonymous: {anonymous}"
        );
        assert_eq!(k.attr("e150", "escalatedAt"), "2026-11-20T08:00:00Z");
        assert_eq!(k.txs_in("open"), 0);
        assert_eq!(k.txs_in("committed"), 1);
        // once the lock is gone the next run takes it
        k.refuse.clear();
        assert_eq!(run_escalate(&k)["migration"]["migrated"], 1);
        assert_eq!(migrated(&k), MIGRATE_SECTION);
    }
}

#[test]
fn a_locked_task_costs_its_section_one_order_and_no_more() {
    // orders take time: the run migrates as far as its window goes, with the lock as without it
    let run = |locked: Option<&str>| {
        let mut k = escalated_stock(2 * MIGRATE_SECTION);
        k.tx_order_ms = 200;
        if let Some(id) = locked {
            k.refuse = [(id.to_string(), "lock.held")].into();
        }
        let r = run_escalate(&k);
        r["migration"].clone()
    };
    let free = run(None)["migrated"].as_u64().unwrap();
    let held = run(Some("e010"));
    assert!(free > MIGRATE_SECTION as u64, "{free}");
    assert_eq!(
        held["failed"],
        json!([{ "id": "e010", "error": "lock.held" }])
    );
    assert_eq!(held["discarded"], 0);
    let n = held["migrated"].as_u64().unwrap();
    // the refused order and the one that fills the section up again
    assert!(
        n + 2 * MIGRATE_BATCH as u64 >= free,
        "with the lock {n}, without {free}"
    );
}

#[test]
fn an_order_that_aborts_its_section_sends_only_its_own_tasks_one_by_one() {
    let mut k = escalated_stock(100);
    k.refuse = [("e060".to_string(), "integrity.violated")].into();
    let r = run_escalate(&k);
    assert_eq!(
        r["migration"],
        json!({ "migrated": 99, "sections": 2, "discarded": 1, "skipped": [], "failed": [{ "id": "e060", "error": "integrity.violated" }] })
    );
    assert_eq!(migrated(&k), 99);
    assert_eq!(k.txs_in("open"), 0);
    // one transaction per task only for the 25 of the refused order
    assert_eq!(k.txs_in("committed"), 1 + (MIGRATE_BATCH - 1));
}

// ---------- freezing closed trees ----------

/// Closed before the cut-off of a run at the test's day (30 days before 2026-11-27T15:00:00Z).
const LONG_AGO: &str = "2026-10-01T10:00:00Z";
/// Closed within the last 30 days.
const LATELY: &str = "2026-11-20T10:00:00Z";

/// A task done at `done_at`, below `parent` if given.
fn done_task(id: &str, done_at: &str, parent: Option<&str>) -> Value {
    let mut t = task_view(
        id,
        json!({ "subject": id, "status": "done", "doneAt": done_at }),
    );
    if let Some(p) = parent {
        t["references"] = json!({ "parent": [p] });
    }
    t
}

fn open_task(id: &str, parent: Option<&str>) -> Value {
    let mut t = task_view(id, json!({ "subject": id, "status": "open" }));
    if let Some(p) = parent {
        t["references"] = json!({ "parent": [p] });
    }
    t
}

/// One run of the schedule `freezeClosed`, as the kernel makes it: one order as the module's
/// account.
fn run_freeze(k: &Kernel) -> Value {
    k.request(SYSTEM, "freezeClosed", &json!({})).unwrap()
}

/// The entries of a run's list in a fixed order: the start of a run moves on from hour to hour.
fn sorted(v: &Value) -> Value {
    let mut list = v.as_array().cloned().unwrap_or_default();
    list.sort_by_key(|x| x.to_string());
    Value::Array(list)
}

/// Midnight UTC of the tests' day: a run then starts at the first candidate.
fn midnight() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-11-27T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn is_frozen_in(k: &Kernel, id: &str) -> bool {
    k.obj(id)["frozen"] == json!(true)
}

#[test]
fn only_a_whole_tree_closed_for_thirty_days_is_frozen() {
    let k = Kernel::with(vec![
        done_task("a", LONG_AGO, None),
        done_task("a1", LONG_AGO, Some("a")),
        done_task("a2", LONG_AGO, Some("a1")),
        done_task("b", LONG_AGO, None),
        open_task("b1", Some("b")),
        done_task("c", LONG_AGO, None),
        done_task("c1", LATELY, Some("c")),
        done_task("d", LATELY, None),
    ]);
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!(["a"]));
    assert_eq!(
        r["skipped"],
        json!([{ "id": "b", "reason": "open", "task": "b1" }, { "id": "c", "reason": "recent", "task": "c1" }])
    );
    assert_eq!(r["failed"], json!([]));
    assert_eq!(r["stopped"], Value::Null);
    for id in ["a", "a1", "a2"] {
        assert!(is_frozen_in(&k, id), "{id}");
    }
    for id in ["b", "b1", "c", "c1", "d"] {
        assert!(!is_frozen_in(&k, id), "{id}");
    }
    // one transaction for the tree, one order `freeze` of its top task
    assert_eq!(k.txs_in("committed"), 1);
    let freezes: Vec<Value> = k
        .log
        .borrow()
        .iter()
        .flat_map(|(_, ops)| ops.as_array().unwrap().clone())
        .filter(|op| op["op"] == "freeze")
        .collect();
    assert_eq!(freezes, vec![json!({ "op": "freeze", "id": "a" })]);
    // the next run finds nothing new to freeze
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!([]));
    assert_eq!(r["skipped"].as_array().unwrap().len(), 2);
}

#[test]
fn thirty_days_count_from_done_at_or_for_a_task_created_closed_from_its_creation() {
    let mut created_old = task_view("g", json!({ "subject": "g", "status": "cancelled" }));
    created_old["created_at"] = json!(LONG_AGO);
    let mut created_lately = task_view("h", json!({ "subject": "h", "status": "done" }));
    created_lately["created_at"] = json!(LATELY);
    let mut sub_created_lately = task_view("j1", json!({ "subject": "j1", "status": "done" }));
    sub_created_lately["created_at"] = json!(LATELY);
    sub_created_lately["references"] = json!({ "parent": ["j"] });
    let mut cancelled = done_task("i", LONG_AGO, None);
    Kernel::set_part(
        &mut cancelled,
        TASK,
        json!({ "status": "cancelled" }).as_object().unwrap(),
    );
    let k = Kernel::with(vec![
        // exactly 30 days before the run, and one second less
        done_task("e", "2026-10-28T15:00:00Z", None),
        done_task("f", "2026-10-28T15:00:01Z", None),
        created_old,
        created_lately,
        cancelled,
        done_task("j", LONG_AGO, None),
        sub_created_lately,
    ]);
    let r = run_freeze(&k);
    assert_eq!(sorted(&r["frozen"]), json!(["e", "g", "i"]));
    assert_eq!(
        r["skipped"],
        json!([{ "id": "j", "reason": "recent", "task": "j1" }])
    );
    for id in ["f", "h", "j", "j1"] {
        assert!(!is_frozen_in(&k, id), "{id}");
    }
}

/// A template `t` with the rule `FREQ=WEEKLY`, done long ago, whose current occurrence is
/// `current` (none: the template itself).
fn template(t: &str, current: Option<&str>) -> Value {
    let mut v = task_view(
        t,
        json!({ "subject": t, "status": "done", "doneAt": LONG_AGO, "recurrence": "FREQ=WEEKLY", "advancedAt": LONG_AGO }),
    );
    if let Some(c) = current {
        v["references"] = json!({ "current": [c] });
    }
    v
}

fn occurrence(id: &str, series: &str, attrs: Value) -> Value {
    let mut v = task_view(id, attrs);
    v["references"] = json!({ "series": [series] });
    v
}

#[test]
fn the_template_and_current_occurrence_of_a_running_series_wait_until_it_ends() {
    let mut rule_cleared = template("v", Some("v2"));
    Kernel::set_part(
        &mut rule_cleared,
        TASK,
        json!({ "recurrence": null }).as_object().unwrap(),
    );
    let mut without_occurrence = template("x", None);
    Kernel::set_part(
        &mut without_occurrence,
        TASK,
        json!({ "advancedAt": null }).as_object().unwrap(),
    );
    let k = Kernel::with(vec![
        // running: the current occurrence is open
        template("s", Some("s2")),
        occurrence(
            "s1",
            "s",
            json!({ "subject": "s1", "status": "done", "doneAt": LONG_AGO, "advancedAt": LONG_AGO }),
        ),
        occurrence("s2", "s", json!({ "subject": "s2", "status": "open" })),
        // ended: the current occurrence is closed and marked advanced (COUNT or UNTIL reached)
        template("u", Some("u2")),
        occurrence(
            "u2",
            "u",
            json!({ "subject": "u2", "status": "done", "doneAt": LONG_AGO, "advancedAt": LONG_AGO }),
        ),
        // ended: the rule was cleared
        rule_cleared,
        occurrence("v2", "v", json!({ "subject": "v2", "status": "open" })),
        // pending: the current occurrence is closed, its successor not yet created
        template("w", Some("w2")),
        occurrence(
            "w2",
            "w",
            json!({ "subject": "w2", "status": "done", "doneAt": LONG_AGO }),
        ),
        // a template without occurrences whose successor is pending
        without_occurrence,
    ]);
    let r = run_freeze(&k);
    assert_eq!(sorted(&r["frozen"]), json!(["s1", "u", "u2", "v"]));
    assert_eq!(
        sorted(&r["skipped"]),
        json!([
            { "id": "s", "reason": "running_series" },
            { "id": "w", "reason": "running_series" },
            { "id": "w2", "reason": "running_series" },
            { "id": "x", "reason": "running_series" },
        ])
    );
    assert!(!is_frozen_in(&k, "s"));
}

#[test]
fn tasks_with_a_role_and_tasks_of_another_modules_object_are_not_frozen() {
    let mut role_top = done_task("r", LONG_AGO, None);
    Kernel::set_part(
        &mut role_top,
        TASK,
        json!({ "role": "mail:owner" }).as_object().unwrap(),
    );
    let mut role_sub = done_task("p1", LONG_AGO, Some("p"));
    Kernel::set_part(
        &mut role_sub,
        TASK,
        json!({ "role": "mail:owner" }).as_object().unwrap(),
    );
    let mut foreign = done_task("q", LONG_AGO, None);
    foreign["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": "mail:Mail", "attributes": {} }));
    let k = Kernel::with(vec![
        role_top,
        done_task("p", LONG_AGO, None),
        role_sub,
        foreign,
    ]);
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!([]));
    // a top task with a role is no candidate at all
    assert_eq!(
        sorted(&r["skipped"]),
        json!([{ "id": "p", "reason": "role", "task": "p1" }, { "id": "q", "reason": "foreign" }])
    );
    assert_eq!(k.writes(), 0);
}

#[test]
fn frozen_trees_are_left_alone_and_a_part_frozen_before_does_not_hold_its_tree() {
    let mut frozen = done_task("x", LONG_AGO, None);
    frozen["frozen"] = json!(true);
    let mut part = done_task("y1", LONG_AGO, Some("y"));
    part["frozen"] = json!(true);
    let k = Kernel::with(vec![frozen, done_task("y", LONG_AGO, None), part]);
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!(["y"]));
    assert_eq!(r["skipped"], json!([]));
    assert!(is_frozen_in(&k, "y1"));
    // the frozen one is not even found
    assert!(
        !k.log
            .borrow()
            .iter()
            .any(|(_, ops)| ops.to_string().contains("\"x\""))
    );
}

#[test]
fn the_freezing_stops_before_the_deadline_and_the_next_run_goes_on() {
    let mut k = Kernel::with(
        ["a", "b", "c", "d", "e"]
            .iter()
            .map(|id| done_task(id, LONG_AGO, None))
            .collect(),
    );
    // a tree takes 1.5 s: trees begin at 0, 1.5 and 3 s, the fourth would begin at 4.5 s
    k.tx_order_ms = 1500;
    *k.today.borrow_mut() = Some(midnight());
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!(["a", "b", "c"]));
    assert_eq!(r["stopped"], "deadline");
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!(["d", "e"]));
    assert_eq!(r["stopped"], Value::Null);
    assert_eq!(k.txs_in("open"), 0);
}

#[test]
fn only_the_modules_account_freezes() {
    let k = Kernel::with(vec![done_task("a", LONG_AGO, None)]);
    for who in ["worker", "reader", "caller"] {
        let e = err(k.request(who, "freezeClosed", &json!({})));
        assert_eq!(
            (e["error_id"].clone(), e["status"].clone()),
            (json!("tasks.module_account_only"), json!(422)),
            "{who}"
        );
    }
    // also when the caller's own handle may not impersonate
    assert_eq!(
        err_id(freeze_closed(&k.who(SYSTEM))),
        "tasks.module_account_only"
    );
    assert_eq!(k.writes(), 0);
    assert!(k.query_log.borrow().is_empty());
    assert!(!is_frozen_in(&k, "a"));
}

#[test]
fn a_refused_tree_holds_back_no_other_and_leftovers_are_rolled_back_first() {
    let k = Kernel::with(vec![
        done_task("a", LONG_AGO, None),
        done_task("b", LONG_AGO, None),
    ]);
    let system = k.who(SYSTEM);
    let tx = system.begin_transaction(&json!({})).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    system
        .order(&json!({ "ops": rename_op("a", "half done"), "transaction": tx }))
        .unwrap();
    // a young transaction may belong to a call that still runs: it stays, `a` stays locked
    let r = run_freeze(&k);
    assert!(r.get("leftovers").is_none());
    assert_eq!(r["frozen"], json!(["b"]));
    assert_eq!(r["failed"], json!([{ "id": "a", "error": "lock.held" }]));
    assert!(!is_frozen_in(&k, "a"));
    // older than LEFTOVER_AGE_S it is a leftover
    let later = system.now() + Duration::seconds(LEFTOVER_AGE_S + 1);
    *k.today.borrow_mut() = Some(later);
    let r = run_freeze(&k);
    assert_eq!(r["leftovers"], 1);
    assert_eq!(r["frozen"], json!(["a"]));
    assert_eq!(k.attr("a", "subject"), "a");
    assert_eq!(k.txs_in("open"), 0);
}

#[test]
fn the_modules_account_freezes_with_its_profile_only_in_the_modules_rooms() {
    let k = world();
    for (id, room) in [("t", ROOM_TASKS), ("u", "r1")] {
        k.add_task(
            id,
            room,
            json!({ "subject": id, "status": "done", "doneAt": LONG_AGO }),
            json!({}),
        );
    }
    k.add_task(
        "t1",
        ROOM_TASKS,
        json!({ "subject": "t1", "status": "done", "doneAt": LONG_AGO }),
        json!({ "parent": ["t"] }),
    );
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!(["t"]));
    assert!(is_frozen_in(&k, "t1"));
    // `freeze` is given only at the module's rooms: a tree in another room is skipped, not tried
    assert_eq!(
        r["skipped"],
        json!([{ "id": "u", "reason": "not_freezable" }])
    );
    assert!(!is_frozen_in(&k, "u"));
    assert_eq!(k.txs_in("open"), 0);
}

// ---------- deleting a template dissolves its series ----------

/// A series: template `s` with the occurrences `o1` (done) and `o2` (open, current), in a kernel
/// that ends the references of a deleted object at both ends, as documented.
fn series_to_delete_plain() -> Kernel {
    Kernel::with(vec![
        template("s", Some("o2")),
        occurrence(
            "o1",
            "s",
            json!({ "subject": "o1", "status": "done", "doneAt": LATELY, "advancedAt": LATELY }),
        ),
        occurrence("o2", "s", json!({ "subject": "o2", "status": "open" })),
    ])
}

/// The same series on a kernel where references protect their target: deleting is refused at the
/// end of the order (after the delete hooks) while a live object refers to what it deleted.
fn series_to_delete() -> Kernel {
    let mut k = Kernel::with(vec![
        template("s", Some("o2")),
        occurrence(
            "o1",
            "s",
            json!({ "subject": "o1", "status": "done", "doneAt": LATELY, "advancedAt": LATELY }),
        ),
        occurrence("o2", "s", json!({ "subject": "o2", "status": "open" })),
    ]);
    k.refs_block_at_end = true;
    k
}

#[test]
fn forward_compat_deleting_a_template_unlinks_its_occurrences_with_the_deleters_rights() {
    let k = series_to_delete();
    k.order_as("worker", &json!([{ "op": "delete", "id": "s" }]))
        .unwrap();
    assert!(!k.objects.borrow().contains_key("s"));
    for o in ["o1", "o2"] {
        assert_eq!(k.refs(o, "series"), json!([]), "{o}");
        assert_eq!(part(&k.obj(o), TASK).unwrap()["subject"], o);
    }
    // the unlinking was written in the deleter's identity
    let unlinks: Vec<(&str, Value)> = k
        .log
        .borrow()
        .iter()
        .filter(|(_, ops)| ops.to_string().contains("\"unlink\""))
        .cloned()
        .collect();
    assert_eq!(
        unlinks,
        vec![(
            "worker",
            json!([{ "op": "unlink", "id": "o1", "end": "series" }, { "op": "unlink", "id": "o2", "end": "series" }])
        )]
    );
}

#[test]
fn forward_compat_an_occurrence_the_deleter_may_not_write_keeps_holding_the_template() {
    let mut k = series_to_delete();
    k.unwritable = ["o1".to_string()].into();
    let e = err(k.order_as("worker", &json!([{ "op": "delete", "id": "s" }])));
    assert_eq!(e["error_id"], "object.referenced");
    assert_eq!(e["params"]["by"], "o1");
    // nothing of the order stays
    assert!(k.objects.borrow().contains_key("s"));
    assert_eq!(k.refs("o2", "series"), json!(["s"]));
    // and the hook tells which occurrence it left
    let r = k
        .hook(
            "worker",
            "onTaskDelete",
            &json!({ "phase": "after", "on": "delete", "type": TASK, "id": "s", "op": { "op": "delete", "id": "s" } }),
        )
        .unwrap();
    assert_eq!(r["left"], json!(["o1"]));
    assert_eq!(r["unlinked"], json!(["o2"]));
}

#[test]
fn forward_compat_a_frozen_occurrence_does_not_hold_the_template_and_keeps_its_reference() {
    let k = series_to_delete();
    k.freeze("o1");
    k.order_as("worker", &json!([{ "op": "delete", "id": "s" }]))
        .unwrap();
    assert_eq!(k.refs("o1", "series"), json!(["s"]));
    assert_eq!(k.refs("o2", "series"), json!([]));
}

/// A template `s` with `n` occurrences on a kernel where references protect their target and that
/// shows no ends of a deleted object.
fn big_series(n: usize) -> Kernel {
    let mut objects = vec![template("s", Some("o000"))];
    for i in 0..n {
        objects.push(occurrence(
            &format!("o{i:03}"),
            "s",
            json!({ "subject": "o", "status": "done", "doneAt": LATELY, "advancedAt": LATELY }),
        ));
    }
    let mut k = Kernel::with(objects);
    k.refs_block_at_end = true;
    k
}

#[test]
fn a_template_is_deleted_although_the_kernel_shows_no_ends_of_it() {
    for n in [3, 250] {
        let k = big_series(n);
        k.order_as("worker", &json!([{ "op": "delete", "id": "s" }]))
            .unwrap();
        assert!(!k.objects.borrow().contains_key("s"), "{n}");
        assert!(k.occurrences("s").is_empty(), "{n}");
        // the occurrences stay as tasks of their own
        assert_eq!(k.objects.borrow().len(), n, "{n}");
        // found through `blockers`, unlinked in the deleter's identity, at most 100 per order
        let unlinks: Vec<(&str, usize)> = k
            .log
            .borrow()
            .iter()
            .filter(|(_, ops)| ops.to_string().contains("\"unlink\""))
            .map(|(who, ops)| (*who, ops.as_array().unwrap().len()))
            .collect();
        assert!(
            unlinks.iter().all(|(who, m)| *who == "worker" && *m <= 100),
            "{unlinks:?}"
        );
        assert_eq!(unlinks.iter().map(|(_, m)| m).sum::<usize>(), n);
    }
}

#[test]
fn occurrences_the_deleter_cannot_read_or_write_keep_the_template_from_being_deleted() {
    // one the deleter may not write, one it cannot even read (the module's account finds both)
    for hidden in [false, true] {
        let mut k = big_series(3);
        if hidden {
            k.hidden.insert("worker", ["o001".to_string()].into());
        } else {
            k.unwritable = ["o001".to_string()].into();
        }
        let e = err(k.order_as("worker", &json!([{ "op": "delete", "id": "s" }])));
        assert_eq!(e["error_id"], "object.referenced", "hidden: {hidden}");
        assert_eq!(e["params"]["by"], "o001", "hidden: {hidden}");
        // nothing of the order stays, and the module's account unlinked nothing
        assert!(k.objects.borrow().contains_key("s"));
        assert_eq!(k.occurrences("s").len(), 3);
        assert!(
            !k.log
                .borrow()
                .iter()
                .any(|(who, ops)| *who == SYSTEM && ops.to_string().contains("\"unlink\""))
        );
        // the hook names the occurrence it left only to a deleter who can read it
        let r = k
            .hook(
                "worker",
                "onTaskDelete",
                &json!({ "phase": "after", "on": "delete", "type": TASK, "id": "s", "op": { "op": "delete", "id": "s" } }),
            )
            .unwrap();
        let left = if hidden { json!([]) } else { json!(["o001"]) };
        assert_eq!(r["left"], left, "hidden: {hidden}");
        // the way out: unlink `series` at that occurrence first, as someone who may write it
        k.unwritable.clear();
        k.hidden.clear();
        k.order_as(
            "worker",
            &json!([{ "op": "unlink", "id": "o001", "end": "series" }, { "op": "delete", "id": "s" }]),
        )
        .unwrap();
        assert!(!k.objects.borrow().contains_key("s"));
        assert!(k.occurrences("s").is_empty());
    }
}

#[test]
fn a_template_with_more_occurrences_than_one_delete_unlinks_is_refused_as_a_whole() {
    let n = UNLINK_MAX + 5;
    let k = big_series(n);
    let e = err(k.order_as("worker", &json!([{ "op": "delete", "id": "s" }])));
    assert_eq!(e["error_id"], "object.referenced");
    // the whole order is rolled back: the template and every link stay, and deleting again gets
    // no further
    assert!(k.objects.borrow().contains_key("s"));
    assert_eq!(k.occurrences("s").len(), n);
    assert_eq!(
        err_id(k.order_as("worker", &json!([{ "op": "delete", "id": "s" }]))),
        "object.referenced"
    );
    assert_eq!(k.occurrences("s").len(), n);
    // the way out: unlink `series` at some occurrences first, in an order of their own
    let ops: Vec<Value> = (UNLINK_MAX..n)
        .map(|i| json!({ "op": "unlink", "id": format!("o{i:03}"), "end": "series" }))
        .collect();
    k.order_as("worker", &json!(ops)).unwrap();
    k.order_as("worker", &json!([{ "op": "delete", "id": "s" }]))
        .unwrap();
    assert!(!k.objects.borrow().contains_key("s"));
    assert!(k.occurrences("s").is_empty());
}

#[test]
fn a_frozen_occurrence_keeps_its_reference_and_does_not_hold_the_template_back() {
    let k = big_series(3);
    k.freeze("o001");
    k.order_as("worker", &json!([{ "op": "delete", "id": "s" }]))
        .unwrap();
    assert!(!k.objects.borrow().contains_key("s"));
    assert_eq!(k.refs("o001", "series"), json!(["s"]));
    assert_eq!(k.occurrences("s"), vec!["o001".to_string()]);
}

#[test]
fn where_the_kernel_shows_the_ends_of_a_deleted_template_they_are_read_first() {
    let mut k = big_series(3);
    k.deleted_ends_shown = true;
    k.order_as("worker", &json!([{ "op": "delete", "id": "s" }]))
        .unwrap();
    assert!(k.occurrences("s").is_empty());
    assert!(
        k.ends_log
            .borrow()
            .iter()
            .any(|(id, end)| id == "s" && end == "occurrences")
    );
    let unlinks = k
        .log
        .borrow()
        .iter()
        .filter(|(_, ops)| ops.to_string().contains("\"unlink\""))
        .count();
    assert_eq!(unlinks, 1);
}

#[test]
fn detaching_the_task_type_or_deleting_a_task_without_occurrences_changes_nothing() {
    let k = series_to_delete();
    let detach = json!({ "phase": "after", "on": "delete", "type": TASK, "id": "s",
        "op": { "op": "detach", "id": "s", "type": TASK } });
    assert_eq!(
        k.hook("worker", "onTaskDelete", &detach).unwrap(),
        json!({ "changed": false })
    );
    let r = k
        .hook(
            "worker",
            "onTaskDelete",
            &json!({ "phase": "after", "on": "delete", "type": TASK, "id": "o2", "op": { "op": "delete", "id": "o2" } }),
        )
        .unwrap();
    assert_eq!(r, json!({ "changed": false, "unlinked": [], "left": [] }));
    assert_eq!(k.writes(), 0);
}

// ---------- a task's rights never delete another module's object ----------

/// A world with `doc`: an object of the module `mail` (`mail:Mail`) carrying an open task, and
/// `own`, a task of the module's own, both in the module's room `tasks`; `elsewhere`, a task in
/// `r1`; `mailer`: the account of the carrier of `mail`.
/// `mailread` reads mail objects, `maildel` also deletes them.
fn mail_world() -> Kernel {
    let mut k = world();
    k.transition_delete = true;
    k.profiles
        .insert("mailread", vec![(vec!["read"], vec!["mail:Mail"])]);
    k.profiles.insert(
        "maildel",
        vec![(vec!["read", "write", "delete"], vec!["mail:Mail"])],
    );
    k.add_task(
        "doc",
        ROOM_TASKS,
        json!({ "subject": "reply", "status": "open" }),
        json!({}),
    );
    k.objects.borrow_mut().get_mut("doc").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": "mail:Mail", "attributes": {} }));
    k.add_task(
        "own",
        ROOM_TASKS,
        json!({ "subject": "own", "status": "open" }),
        json!({}),
    );
    k.add_task(
        "elsewhere",
        "r1",
        json!({ "subject": "elsewhere", "status": "open" }),
        json!({}),
    );
    k.objects
        .borrow_mut()
        .insert("mailer".into(), carrier("mailer", "mail"));
    k.placements
        .borrow_mut()
        .insert("mailer".into(), vec![(ROOT.to_string(), String::new())]);
    k.assign("mailer", "reader", ROOT);
    k.assign("mailer", "mailread", ROOT);
    k
}

fn delete_as(k: &Kernel, who: &'static str, id: &str) -> Result<Value, String> {
    k.order_as(who, &json!([{ "op": "delete", "id": id }]))
}

#[test]
fn whoever_may_delete_a_task_of_the_modules_own_deletes_it() {
    let k = mail_world();
    delete_as(&k, "worker", "own").unwrap();
    assert!(!k.objects.borrow().contains_key("own"));
    // workers delete only in the module's rooms: elsewhere it takes a right at that room
    assert_eq!(
        err_id(delete_as(&k, "worker", "elsewhere")),
        "rights.denied"
    );
    assert!(k.objects.borrow().contains_key("elsewhere"));
}

#[test]
fn an_open_task_the_deleter_cannot_see_is_not_deleted_with_its_object() {
    // the carrier of mail may delete its object but cannot see the task on it
    let k = mail_world();
    k.assign("mailer", "maildel", ROOT);
    let before = json!({ "phase": "before", "on": "delete", "type": TASK, "id": "doc",
        "op": { "op": "delete", "id": "doc" } });
    // mailer holds the tasks reader in mail_world: it sees the task and deletes knowingly
    assert_eq!(
        k.hook("mailer", "onTaskDelete", &before).unwrap(),
        json!({ "changed": false })
    );
    // a second carrier of mail without any right on tasks: refused, naming nothing of the task
    k.objects
        .borrow_mut()
        .insert("mailer2".into(), carrier("mailer2", "mail"));
    k.placements
        .borrow_mut()
        .insert("mailer2".into(), vec![(ROOT.to_string(), String::new())]);
    k.assign("mailer2", "maildel", ROOT);
    let e = err(k.hook("mailer2", "onTaskDelete", &before));
    assert_eq!(
        (
            e["error_id"].clone(),
            e["status"].clone(),
            e["params"].clone()
        ),
        (
            json!("tasks.open_task_hidden"),
            json!(422),
            json!({ "id": "doc" })
        )
    );
    assert!(!e.to_string().contains("reply"), "{e}");
    // closed, the task goes with the object
    k.objects.borrow_mut().get_mut("doc").unwrap()["parts"][0]["attributes"]["status"] =
        json!("done");
    assert_eq!(
        k.hook("mailer2", "onTaskDelete", &before).unwrap(),
        json!({ "changed": false })
    );
}

/// The parameters of `onTaskStep` before a link of `tasks:Task.parent` from `from` to `to` (as the
/// op names them), at the end `end` of `id`.
fn linking(id: &str, end: &str, other: &str, from: &str, to: &str) -> Value {
    json!({ "phase": "before", "on": "link", "type": TASK, "id": id, "end": end, "other": other,
            "reference": "tasks:Task.parent",
            "op": { "op": "link", "reference": "tasks:Task.parent", "from": from, "to": to } })
}

#[test]
fn an_existing_task_is_not_hung_under_a_parent_the_identity_may_delete_but_not_the_task() {
    // the worker deletes at `tasks` only: `x` in `r1` it may write but not delete
    let mut k = world();
    k.transition_delete = true;
    let open = json!({ "subject": "s", "status": "open" });
    k.add_task("x", "r1", open.clone(), json!({}));
    k.add_task("p", ROOM_TASKS, open.clone(), json!({}));
    k.add_task("q", "r2", open.clone(), json!({}));
    k.add_task("y", ROOM_TASKS, open.clone(), json!({}));
    for params in [
        linking("x", "parent", "p", "x", "p"),
        linking("p", "subtasks", "x", "x", "p"),
    ] {
        let e = err(step(&k, "worker", &params));
        assert_eq!(
            (
                e["error_id"].clone(),
                e["status"].clone(),
                e["params"].clone()
            ),
            (
                json!("tasks.part_not_deletable"),
                json!(422),
                json!({ "id": "x", "parent": "p" })
            )
        );
    }
    // the module's account deletes at `tasks` but not at `r1` either
    assert_eq!(
        err_id(step(&k, SYSTEM, &linking("x", "parent", "p", "x", "p"))),
        "tasks.part_not_deletable"
    );
    // a parent the worker may not delete either: moving subtasks around stays open
    assert!(step(&k, "worker", &linking("x", "parent", "q", "x", "q")).is_ok());
    assert!(step(&k, "worker", &linking("q", "subtasks", "x", "x", "q")).is_ok());
    // a task the worker may delete, under any parent
    assert!(step(&k, "worker", &linking("y", "parent", "p", "y", "p")).is_ok());
    assert!(step(&k, "worker", &linking("y", "parent", "q", "y", "q")).is_ok());
    // a placement earlier in the same order shows in the hook: `x` placed at `tasks` as well is a
    // task the worker may delete there, so the link passes; that placement needs `place` at
    // `tasks`, which the worker lacks, and whoever holds it may place and delete `x` directly
    k.placements
        .borrow_mut()
        .get_mut("x")
        .unwrap()
        .push((ROOM_TASKS.to_string(), String::new()));
    assert!(step(&k, "worker", &linking("x", "parent", "p", "x", "p")).is_ok());
    k.placements
        .borrow_mut()
        .get_mut("x")
        .unwrap()
        .retain(|(r, _)| r != ROOM_TASKS);
    assert_eq!(
        err_id(step(&k, "worker", &linking("x", "parent", "p", "x", "p"))),
        "tasks.part_not_deletable"
    );
    // whoever may delete at `r1` too may hang `x` there
    k.assign("worker", "deleter", "r1");
    assert!(step(&k, "worker", &linking("x", "parent", "p", "x", "p")).is_ok());
}

#[test]
fn an_existing_task_named_by_its_id_in_another_spelling_is_still_checked() {
    let x = "0a1b2c3d-0000-4000-8000-00000000000a";
    let mut k = world();
    k.transition_delete = true;
    let open = json!({ "subject": "s", "status": "open" });
    k.add_task(x, "r1", open.clone(), json!({}));
    k.add_task("p", ROOM_TASKS, open, json!({}));
    for spelled in [
        x.to_uppercase(),
        x.replace('-', ""),
        format!("{{{x}}}"),
        format!("urn:uuid:{x}"),
        format!("URN:UUID:{}", x.to_uppercase()),
    ] {
        assert_eq!(
            err_id(step(
                &k,
                "worker",
                &linking(x, "parent", "p", &spelled, "p")
            )),
            "tasks.part_not_deletable",
            "{spelled}"
        );
        assert_eq!(
            err_id(step(
                &k,
                "worker",
                &linking("p", "subtasks", x, &spelled, "p")
            )),
            "tasks.part_not_deletable",
            "{spelled}"
        );
    }
    assert_eq!(canonical_uuid("new-task"), None);
    // a local name with characters beyond ASCII is no id, and no reason to fail
    assert_eq!(canonical_uuid("teilaufgäbe"), None);
    assert_eq!(canonical_uuid("urn:uuid:ä"), None);
    assert_eq!(canonical_uuid(&x.to_uppercase()).as_deref(), Some(x));
}

#[test]
fn a_new_task_may_be_hung_under_a_parent_the_identity_may_delete() {
    let mut k = world();
    k.transition_delete = true;
    let open = json!({ "subject": "s", "status": "open" });
    k.add_task("x", "r1", open.clone(), json!({}));
    k.add_task("p", ROOM_TASKS, open.clone(), json!({}));
    // an explicit link naming the subtask by the local name of the create in the same order
    assert!(step(&k, "worker", &linking("x", "parent", "p", "next", "p")).is_ok());
    assert!(step(&k, "worker", &linking("p", "subtasks", "x", "next", "p")).is_ok());
    // the links the kernel makes for a `create` with `sameWholeAs` or a clone: `op` is the create
    let create = json!({ "phase": "before", "on": "link", "type": TASK, "id": "x", "end": "parent",
        "other": "p", "reference": "tasks:Task.parent",
        "op": { "op": "create", "room": "r1", "sameWholeAs": "y", "types": { TASK: open } } });
    assert!(step(&k, "worker", &create).is_ok());
    // where the kernel names the new side (`new`), that decides, whatever the op says
    let mut new_part = linking("x", "parent", "p", "x", "p");
    new_part["new"] = json!("id");
    assert!(step(&k, "worker", &new_part).is_ok());
    let mut new_part = linking("p", "subtasks", "x", "x", "p");
    new_part["new"] = json!("other");
    assert!(step(&k, "worker", &new_part).is_ok());
    // the new side is the whole: the existing part is checked
    let mut new_whole = linking("x", "parent", "p", "x", "p");
    new_whole["new"] = json!("other");
    assert_eq!(
        err_id(step(&k, "worker", &new_whole)),
        "tasks.part_not_deletable"
    );
    // the check runs before the link only: after it the task lies in the parent's room
    assert!(step(&k, "worker", &linked("x", "parent", "p")).is_ok());
}

#[test]
fn an_open_subtask_the_deleter_cannot_see_is_not_deleted_with_its_parent() {
    // `doc` carries a closed task; below it `sub` and below that `subsub`, tasks of their own the
    // second carrier of mail cannot see
    let k = mail_world();
    k.assign("mailer", "maildel", ROOT);
    k.objects
        .borrow_mut()
        .insert("mailer2".into(), carrier("mailer2", "mail"));
    k.placements
        .borrow_mut()
        .insert("mailer2".into(), vec![(ROOT.to_string(), String::new())]);
    k.assign("mailer2", "maildel", ROOT);
    k.objects.borrow_mut().get_mut("doc").unwrap()["parts"][0]["attributes"]["status"] =
        json!("done");
    k.add_task(
        "sub",
        "r1",
        json!({ "subject": "sub", "status": "done" }),
        json!({ "parent": ["doc"] }),
    );
    k.add_task(
        "subsub",
        "r1",
        json!({ "subject": "deep", "status": "open" }),
        json!({ "parent": ["sub"] }),
    );
    let before = json!({ "phase": "before", "on": "delete", "type": TASK, "id": "doc",
        "op": { "op": "delete", "id": "doc" } });
    let e = err(k.hook("mailer2", "onTaskDelete", &before));
    assert_eq!(
        (e["error_id"].clone(), e["params"].clone()),
        (json!("tasks.open_task_hidden"), json!({ "id": "doc" }))
    );
    assert!(
        !e.to_string().contains("subsub") && !e.to_string().contains("deep"),
        "{e}"
    );
    // who sees the task of `doc` deletes it knowingly, with its subtasks
    assert_eq!(
        k.hook("mailer", "onTaskDelete", &before).unwrap(),
        json!({ "changed": false })
    );
    // closed all the way down, the tree goes with the object
    k.objects.borrow_mut().get_mut("subsub").unwrap()["parts"][0]["attributes"]["status"] =
        json!("done");
    assert_eq!(
        k.hook("mailer2", "onTaskDelete", &before).unwrap(),
        json!({ "changed": false })
    );
    // an open subtask the deleter does see does not hold it back
    k.objects.borrow_mut().get_mut("sub").unwrap()["parts"][0]["attributes"]["status"] =
        json!("open");
    k.assign("mailer2", "reader", "r1");
    assert_eq!(
        k.hook("mailer2", "onTaskDelete", &before).unwrap(),
        json!({ "changed": false })
    );
}

#[test]
fn the_right_to_delete_at_the_room_deletes_another_modules_object_with_its_task() {
    // deleting is a right on the room alone: the worker deletes at `tasks` whatever the object
    // carries, whether it sees the other module's type or not, frozen or not
    for (read, frozen) in [(false, false), (true, false), (false, true)] {
        let k = mail_world();
        if read {
            k.assign("worker", "mailread", ROOT);
        }
        if frozen {
            k.objects.borrow_mut().get_mut("doc").unwrap()["parts"][0]["attributes"]["status"] =
                json!("done");
            k.objects.borrow_mut().get_mut("doc").unwrap()["parts"]
                .as_array_mut()
                .unwrap()
                .retain(|p| p["type"] != OPEN);
            k.freeze("doc");
        }
        delete_as(&k, "worker", "doc").unwrap();
        assert!(
            !k.objects.borrow().contains_key("doc"),
            "read: {read}, frozen: {frozen}"
        );
    }
    // the hook lets every identity pass that sees the open task: the module's own account, the
    // carrier of another module, a reader with the right to delete at `tasks`
    let k = mail_world();
    let before = json!({ "phase": "before", "on": "delete", "type": TASK, "id": "doc",
        "op": { "op": "delete", "id": "doc" } });
    for who in [SYSTEM, "mailer", "worker"] {
        assert_eq!(
            k.hook(who, "onTaskDelete", &before).unwrap(),
            json!({ "changed": false }),
            "{who}"
        );
    }
    k.assign("reader", "deleter", ROOM_TASKS);
    delete_as(&k, "reader", "doc").unwrap();
    assert!(!k.objects.borrow().contains_key("doc"));
    // detaching the task is checked elsewhere
    let detach = json!({ "phase": "before", "on": "delete", "type": TASK, "id": "own",
        "op": { "op": "detach", "id": "own", "type": TASK } });
    assert!(k.hook("worker", "onTaskDelete", &detach).is_ok());
}

#[test]
fn a_documents_task_goes_with_the_document_under_the_transition_rule() {
    for id in ["together", "later", "docfirst"] {
        let k = dms_world();
        delete_as(&k, "worker", id).unwrap();
        assert!(!k.objects.borrow().contains_key(id), "{id}");
    }
}

#[test]
fn workers_delete_nothing_in_the_trays() {
    let k = world();
    k.give_tray("h");
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["h"] }),
    );
    let (task_room, _) = k.trays_of("h");
    assert!(k.rooms_of("t").contains(&task_room));
    // the task lies in `r1` and in the tray: the worker deletes only at `tasks`
    assert_eq!(err_id(delete_as(&k, "worker", "t")), "rights.denied");
    // nor does the holder delete what lies in its tray
    assert_eq!(err_id(delete_as(&k, "h", "t")), "rights.denied");
    assert!(k.objects.borrow().contains_key("t"));
}

// ---------- the delete guard under the kernel's transition rule for deleting ----------

/// A world with the transition rule: `together` (a `dms:Document` created with its open task),
/// `later` (a task of the module's own to which a document was attached afterwards) and
/// `docfirst` (a document to which a task was attached afterwards), all in the module's room
/// `tasks`; `own`, a task of the module's own; `dmser`, the carrier of `dms`.
/// `dmsread` reads documents, `dmsdel` also deletes them.
fn dms_world() -> Kernel {
    let mut k = world();
    k.transition_delete = true;
    k.profiles
        .insert("dmsread", vec![(vec!["read"], vec!["dms:Document"])]);
    k.profiles.insert(
        "dmsdel",
        vec![(vec!["read", "write", "delete"], vec!["dms:Document"])],
    );
    for id in ["together", "later", "docfirst", "own"] {
        k.add_task(
            id,
            ROOM_TASKS,
            json!({ "subject": id, "status": "open" }),
            json!({}),
        );
    }
    for id in ["together", "later", "docfirst"] {
        k.objects.borrow_mut().get_mut(id).unwrap()["parts"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "type": "dms:Document", "attributes": {} }));
    }
    k.created_with_current_types("together");
    k.origin
        .borrow_mut()
        .insert("docfirst".into(), vec!["dms:Document".into()]);
    k.objects
        .borrow_mut()
        .insert("dmser".into(), carrier("dmser", "dms"));
    k.placements
        .borrow_mut()
        .insert("dmser".into(), vec![(ROOT.to_string(), String::new())]);
    k.assign("dmser", "reader", ROOT);
    k.assign("dmser", "dmsread", ROOT);
    k
}

#[test]
fn a_task_of_the_modules_own_stays_deletable_under_the_transition_rule_frozen_or_not() {
    let k = dms_world();
    delete_as(&k, "worker", "own").unwrap();
    assert!(!k.objects.borrow().contains_key("own"));
    let k = dms_world();
    k.objects.borrow_mut().get_mut("own").unwrap()["parts"][0]["attributes"]["status"] =
        json!("done");
    k.objects.borrow_mut().get_mut("own").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .retain(|p| p["type"] != OPEN);
    k.freeze("own");
    assert!(!k.who("worker").may("own", "write").unwrap());
    delete_as(&k, "worker", "own").unwrap();
    assert!(!k.objects.borrow().contains_key("own"));
}

// ---------- deleting a template, with the kernel ending its links ----------

#[test]
fn the_kernel_ends_the_links_of_a_deleted_template_and_the_hook_sends_nothing() {
    for unwritable in [false, true] {
        let mut k = series_to_delete_plain();
        if unwritable {
            k.unwritable = ["o1".to_string()].into();
        }
        k.order_as("worker", &json!([{ "op": "delete", "id": "s" }]))
            .unwrap();
        assert!(!k.objects.borrow().contains_key("s"));
        for o in ["o1", "o2"] {
            assert_eq!(k.refs(o, "series"), json!([]), "{o}");
        }
        // the occurrences no longer show the link: no unlinking was sent
        assert!(
            !k.log
                .borrow()
                .iter()
                .any(|(_, ops)| ops.to_string().contains("\"unlink\"")),
            "unwritable: {unwritable}"
        );
    }
}

#[test]
fn the_hook_after_a_delete_looks_at_a_bounded_number_of_occurrences() {
    let n = UNLINK_MAX + 5;
    let mut objects = vec![template("s", Some("o000"))];
    for i in 0..n {
        objects.push(occurrence(
            &format!("o{i:03}"),
            "s",
            json!({ "subject": "o", "status": "done", "doneAt": LATELY, "advancedAt": LATELY }),
        ));
    }
    let k = Kernel::with(objects);
    let r = k
        .hook(
            "worker",
            "onTaskDelete",
            &json!({ "phase": "after", "on": "delete", "type": TASK, "id": "s", "op": { "op": "delete", "id": "s" } }),
        )
        .unwrap();
    assert_eq!(r["unlinked"].as_array().unwrap().len(), UNLINK_MAX);
    assert_eq!(r["more"], 5);
}

// ---------- the delete guard rests on `delete`, not `write` ----------

#[test]
fn a_frozen_task_of_the_modules_own_is_deleted_by_whoever_may_delete_it() {
    let k = mail_world();
    k.freeze("own");
    // on a frozen object `write` is false whatever the rights: the guard does not rest on it
    assert!(!k.who("worker").may("own", "write").unwrap());
    delete_as(&k, "worker", "own").unwrap();
    assert!(!k.objects.borrow().contains_key("own"));
}

#[test]
fn a_part_of_a_frozen_whole_is_left_to_the_kernel() {
    let k = mail_world();
    k.add_task(
        "own1",
        ROOM_TASKS,
        json!({ "subject": "own1", "status": "done", "doneAt": LONG_AGO }),
        json!({ "parent": ["own"] }),
    );
    k.freeze("own");
    assert!(is_frozen_in(&k, "own1"));
    assert_eq!(err_id(delete_as(&k, "worker", "own1")), "object.frozen");
}

#[test]
fn a_kernel_type_the_modules_account_cannot_read_does_not_hide_anything_from_a_full_deleter() {
    // a task of the module's own at a `base:Company` the module's account may not read
    let company = |transition: bool| {
        let mut k = mail_world();
        k.transition_delete = transition;
        k.profiles.insert(
            "companyadmin",
            vec![(vec!["read", "write", "delete"], vec!["base:Company"])],
        );
        k.profiles
            .insert("companyread", vec![(vec!["read"], vec!["base:Company"])]);
        k.objects.borrow_mut().get_mut("own").unwrap()["parts"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "type": "base:Company", "attributes": {} }));
        assert!(k.who(SYSTEM).get("own").is_ok());
        assert!(!k.who(SYSTEM).may("own", "write").unwrap());
        k
    };
    for transition in [false, true] {
        // who sees and may write and delete everything on it deletes it
        let k = company(transition);
        k.assign("worker", "companyadmin", ROOT);
        assert!(k.who("worker").may("own", "write").unwrap());
        delete_as(&k, "worker", "own").unwrap();
        assert!(
            !k.objects.borrow().contains_key("own"),
            "transition: {transition}"
        );
        // who sees the company but may not write it is not told of a hidden type: the kernel's
        // rights answer
        let k = company(transition);
        k.assign("worker", "companyread", ROOT);
        if let Err(e) = delete_as(&k, "worker", "own") {
            assert_ne!(
                err_id(Err(e)),
                "tasks.delete_reserved",
                "transition: {transition}"
            );
        }
    }
}

// ---------- free queries follow no reference end ----------

#[test]
fn free_queries_follow_no_reference_end_and_freezing_uses_the_named_filter() {
    let k = world();
    let s = k.who(SYSTEM);
    // the kernel refuses reference ends in a free query, also as `empty()` or `exists()`
    for wh in [
        FREEZE_WHERE,
        "parent.empty()",
        "series.empty() and status = 'done'",
        "subtasks.exists()",
        "_room.name = 'x'",
    ] {
        assert_eq!(
            err_id(s.query(TASK, &json!({ "where": wh }))),
            "query.path_not_allowed",
            "{wh}"
        );
    }
    // the free filters of the module follow none; a named filter alone may
    for wh in [ESCALATE_TASKS, LEGACY_ESCALATED, MARK_FILTER] {
        assert!(!follows_reference(wh), "{wh}");
    }
    assert!(!follows_reference(ESCALATE_DEADLINES));
    assert!(!follows_reference(FREEZE_FILTER));
    assert!(!follows_reference("assignees = %me"));
    assert!(follows_reference("assignees = %me and parent.empty()"));
    assert!(s.query(TASK, &json!({ "where": FREEZE_FILTER })).is_ok());
    // a run queries the named filter, never the text
    k.add_task(
        "t",
        ROOM_TASKS,
        json!({ "subject": "t", "status": "done", "doneAt": LONG_AGO }),
        json!({}),
    );
    k.query_log.borrow_mut().clear();
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!(["t"]));
    assert_eq!(r.get("queryFailed"), None);
    let log = k.query_log.borrow();
    assert!(log.iter().any(|(_, w, _)| w == FREEZE_FILTER));
    assert!(log.iter().all(|(_, w, _)| w != FREEZE_WHERE));
}

// ---------- freezing: hidden types, the moving start, the deadline in a tree ----------

#[test]
fn a_type_the_modules_account_cannot_see_keeps_the_tree_from_freezing() {
    let k = world();
    k.add_task(
        "t",
        ROOM_TASKS,
        json!({ "subject": "t", "status": "done", "doneAt": LONG_AGO }),
        json!({}),
    );
    k.add_task(
        "t1",
        ROOM_TASKS,
        json!({ "subject": "t1", "status": "done", "doneAt": LONG_AGO }),
        json!({ "parent": ["t"] }),
    );
    k.objects.borrow_mut().get_mut("t1").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": "hr:Secret", "attributes": {} }));
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!([]));
    assert_eq!(
        r["skipped"],
        json!([{ "id": "t", "reason": "foreign", "task": "t1" }])
    );
    assert!(!is_frozen_in(&k, "t"));
}

#[test]
fn the_start_of_a_run_moves_on_from_hour_to_hour() {
    let n = FREEZE_ROTATION as usize;
    let ids: Vec<String> = (0..n).map(|i| format!("a{i:02}")).collect();
    let mut k = Kernel::with(ids.iter().map(|id| done_task(id, LONG_AGO, None)).collect());
    // three trees per run
    k.tx_order_ms = 1500;
    // at midnight UTC the hour is a multiple of FREEZE_ROTATION hours: the run starts at the first
    let midnight = midnight();
    assert_eq!(
        midnight
            .timestamp()
            .div_euclid(3_600)
            .rem_euclid(FREEZE_ROTATION),
        0
    );
    // an hour later it starts a FREEZE_ROTATIONth of the list on
    *k.today.borrow_mut() = Some(midnight + Duration::hours(1));
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!(["a01", "a02", "a03"]));
    assert_eq!(r["stopped"], "deadline");
    // the next hour goes on from there, past what the last run froze
    *k.today.borrow_mut() = Some(midnight + Duration::hours(2));
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!(["a04", "a05", "a06"]));
    // trees held back for good at the start of the list (an open subtask each) do not take up
    // every run: reads take time, and without moving on no run would get past them
    let mut objects = vec![];
    for i in 0..16 {
        let id = format!("b{i:02}");
        objects.push(done_task(&id, LONG_AGO, None));
        if i < 8 {
            let mut sub = task_view(
                &format!("{id}x"),
                json!({ "subject": "x", "status": "open" }),
            );
            sub["references"] = json!({ "parent": [id] });
            objects.push(sub);
        }
    }
    let mut k = Kernel::with(objects);
    k.get_ms = 600;
    *k.today.borrow_mut() = Some(midnight);
    assert_eq!(run_freeze(&k)["frozen"], json!([]));
    let mut frozen = vec![];
    // within one day of hourly runs
    for h in 1..FREEZE_ROTATION {
        *k.today.borrow_mut() = Some(midnight + Duration::hours(h));
        let r = run_freeze(&k);
        frozen.extend(r["frozen"].as_array().unwrap().iter().cloned());
    }
    assert_eq!(frozen.len(), 8, "{frozen:?}");
}

#[test]
fn a_run_stops_inside_a_tree_at_the_deadline_and_leaves_nothing_open() {
    let mut objects = vec![done_task("a", LONG_AGO, None)];
    for i in 0..100 {
        objects.push(done_task(&format!("a{i:03}"), LONG_AGO, Some("a")));
    }
    let mut k = Kernel::with(objects);
    k.get_ms = 100;
    let r = run_freeze(&k);
    assert_eq!(r["stopped"], "deadline");
    assert_eq!(r["frozen"], json!([]));
    assert_eq!(r["skipped"], json!([]));
    assert_eq!(k.txs_in("open"), 0);
    assert!(!is_frozen_in(&k, "a"));
    // a tree larger than FREEZE_TREE_MAX is skipped as a whole
    let mut objects = vec![done_task("b", LONG_AGO, None)];
    for i in 0..FREEZE_TREE_MAX {
        objects.push(done_task(&format!("b{i:03}"), LONG_AGO, Some("b")));
    }
    let k = Kernel::with(objects);
    let r = run_freeze(&k);
    assert_eq!(r["skipped"], json!([{ "id": "b", "reason": "too_large" }]));
}

// ---------- the migration keeps its window ----------

#[test]
fn the_migration_sends_no_order_past_its_window_and_ends_what_it_wrote() {
    let mut k = escalated_stock(MIGRATE_SECTION);
    // a lock the kernel names no task for: the first batch goes task by task, and orders take long
    k.refuse = [("e024".to_string(), "lock.held")].into();
    k.refuse_anonymous = true;
    k.tx_order_ms = 200;
    let r = run_escalate(&k);
    let m = &r["migration"];
    let n = m["migrated"].as_u64().unwrap() as usize;
    // the batch stopped at the window, before its 25 tasks were through
    assert!(n < MIGRATE_BATCH - 1, "{m}");
    assert_eq!(migrated(&k), n);
    assert_eq!(k.txs_in("open"), 0);
    assert_eq!(k.txs_in("committed"), 1);
    assert_eq!(m["failed"], json!([]));
    // the next run goes on
    k.refuse.clear();
    k.tx_order_ms = 0;
    run_escalate(&k);
    assert_eq!(migrated(&k), MIGRATE_SECTION);
}

/// Cloning (kernel feature `clone`): the kernel leaves out the facets, attributes and ends marked
/// `@noClone` and runs the create hooks of every object of the clone with `clonedFrom`.
fn clone_op(src: &str) -> Value {
    json!([{ "op": "clone", "id": src, "ref": "c", "room": "tasks" }])
}

/// The id of the clone the last `clone` operation made, and those of its parts.
fn clone_ids(k: &Kernel) -> Vec<String> {
    k.clones
        .borrow()
        .iter()
        .map(|(id, _, _)| id.clone())
        .collect()
}

#[test]
fn a_clone_of_a_closed_escalated_task_starts_open_without_its_run() {
    let k = world();
    k.add_task(
        "t",
        ROOM_TASKS,
        json!({ "subject": "Report", "status": "done", "doneAt": "2026-12-01T10:00:00Z",
                "advancedAt": "2026-12-01T10:00:00Z", "escalatedAt": "2026-11-30T08:00:00Z",
                "due": "2026-11-30T00:00:00Z", "origin": "meeting" }),
        json!({ "assignees": ["h"] }),
    );
    k.objects.borrow_mut().get_mut("t").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": ESCALATION, "attributes": { "escalationAt": "2026-11-30T09:00:00Z", "escalationReason": "overdue" } }));
    k.order_as("worker", &clone_op("t")).unwrap();
    let c = clone_ids(&k)[0].clone();
    let task = part(&k.obj(&c), TASK).cloned().unwrap();
    assert_eq!(task["status"], "open");
    for a in ["doneAt", "advancedAt", "escalatedAt"] {
        assert!(task.get(a).is_none_or(Value::is_null), "{a}");
    }
    // what is not the run comes along: the subject, the due date, where it came from, the assignees
    assert_eq!(task["subject"], "Report");
    assert_eq!(task["due"], "2026-11-30T00:00:00Z");
    assert_eq!(task["origin"], "meeting");
    assert_eq!(k.refs(&c, "assignees"), json!(["h"]));
    // the copy is open work: it carries the marker, and no escalation
    assert!(part(&k.obj(&c), OPEN).is_some());
    assert!(part(&k.obj(&c), ESCALATION).is_none());
    // the source is left as it was
    assert_eq!(k.attr("t", "status"), "done");
    assert!(part(&k.obj("t"), ESCALATION).is_some());
}

#[test]
fn a_clone_of_a_waiting_task_is_open_and_waits_for_nobody() {
    let k = world();
    k.add_task(
        "t",
        ROOM_TASKS,
        json!({ "subject": "s", "status": "waiting", "waitingFor": "the customer" }),
        json!({}),
    );
    k.order_as("worker", &clone_op("t")).unwrap();
    let c = clone_ids(&k)[0].clone();
    assert_eq!(k.attr(&c, "status"), "open");
    assert!(k.attr(&c, "waitingFor").is_null());
    assert_eq!(k.attr("t", "waitingFor"), "the customer");
}

#[test]
fn a_clone_of_an_open_task_is_written_no_more_than_the_marker() {
    let k = world();
    k.add_task(
        "t",
        ROOM_TASKS,
        json!({ "subject": "s", "status": "open", "plannedAt": "2026-12-28T09:00:00Z" }),
        json!({}),
    );
    k.order_as("worker", &clone_op("t")).unwrap();
    let c = clone_ids(&k)[0].clone();
    assert_eq!(k.attr(&c, "status"), "open");
    assert_eq!(k.attr(&c, "plannedAt"), "2026-12-28T09:00:00Z");
    assert!(part(&k.obj(&c), OPEN).is_some());
    // no update of the task part: only the marker was attached
    let updates = k
        .log
        .borrow()
        .iter()
        .flat_map(|(_, ops)| ops.as_array().cloned().unwrap_or_default())
        .filter(|op| op["op"] == "update" && op["id"] == c.as_str())
        .count();
    assert_eq!(updates, 0);
}

#[test]
fn a_clone_of_a_project_opens_every_cloned_subtask() {
    let k = world();
    k.add_task(
        "p",
        ROOM_TASKS,
        json!({ "subject": "Move", "status": "in_progress" }),
        json!({}),
    );
    k.add_task(
        "s1",
        ROOM_TASKS,
        json!({ "subject": "Pack", "status": "done", "doneAt": "2026-12-01T10:00:00Z" }),
        json!({ "parent": ["p"] }),
    );
    k.add_task(
        "s2",
        ROOM_TASKS,
        json!({ "subject": "Carry", "status": "cancelled", "doneAt": "2026-12-02T10:00:00Z" }),
        json!({ "parent": ["p"] }),
    );
    k.order_as("worker", &clone_op("p")).unwrap();
    let ids = clone_ids(&k);
    assert_eq!(ids.len(), 3, "the clone and its two subtasks");
    let (c, parts) = (&ids[0], &ids[1..]);
    for id in &ids {
        assert_eq!(k.attr(id, "status"), "open", "{id}");
        assert!(k.attr(id, "doneAt").is_null(), "{id}");
        assert!(part(&k.obj(id), OPEN).is_some(), "{id}");
    }
    for id in parts {
        assert_eq!(k.refs(id, "parent"), json!([c]));
    }
    // each cloned part links to its own source part
    let sources: Vec<String> = k
        .clones
        .borrow()
        .iter()
        .map(|(_, s, _)| s.clone())
        .collect();
    assert_eq!(sources, ["p", "s1", "s2"]);
    for id in ["s1", "s2"] {
        assert_eq!(k.refs(id, "parent"), json!(["p"]));
        assert!(part(&k.obj(id), OPEN).is_none());
    }
}

#[test]
fn a_clone_of_an_occurrence_is_a_single_task_and_of_a_template_a_series_of_its_own() {
    let k = world();
    k.add_task(
        "tpl",
        ROOM_TASKS,
        json!({ "subject": "Report", "status": "done", "recurrence": "FREQ=MONTHLY",
                "doneAt": "2026-11-01T10:00:00Z", "advancedAt": "2026-11-01T10:00:00Z" }),
        json!({ "current": ["occ"] }),
    );
    k.add_task(
        "occ",
        ROOM_TASKS,
        json!({ "subject": "Report", "status": "open" }),
        json!({ "series": ["tpl"] }),
    );
    k.order_as("worker", &clone_op("occ")).unwrap();
    let single = clone_ids(&k)[0].clone();
    assert_eq!(k.refs(&single, "series"), json!([]));
    assert_eq!(k.occurrences("tpl"), ["occ"]);
    k.order_as("worker", &clone_op("tpl")).unwrap();
    let tpl = clone_ids(&k)[0].clone();
    // the rule comes along, the current occurrence and the run of the old series do not
    assert_eq!(k.attr(&tpl, "recurrence"), "FREQ=MONTHLY");
    assert_eq!(k.refs(&tpl, "current"), json!([]));
    assert_eq!(k.attr(&tpl, "status"), "open");
    assert!(k.attr(&tpl, "advancedAt").is_null());
    assert_eq!(k.refs("tpl", "current"), json!(["occ"]));
}

#[test]
fn a_clone_leaves_the_deadline_out() {
    // a weighted deadline belongs to one matter: the copy is a plain task with the same due date
    let k = world();
    k.add_task(
        "t",
        ROOM_TASKS,
        json!({ "subject": "Appeal", "status": "done", "due": "2027-01-15T00:00:00Z",
                "doneAt": "2026-12-20T10:00:00Z" }),
        json!({}),
    );
    k.objects.borrow_mut().get_mut("t").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": DEADLINE, "attributes": { "direction": "against_us", "reminderAt": "2027-01-08T00:00:00Z" } }));
    k.order_as("worker", &clone_op("t")).unwrap();
    let c = clone_ids(&k)[0].clone();
    assert!(part(&k.obj(&c), DEADLINE).is_none());
    assert_eq!(k.attr(&c, "due"), "2027-01-15T00:00:00Z");
    assert_eq!(k.attr(&c, "status"), "open");
    // the source keeps its deadline
    assert_eq!(
        part(&k.obj("t"), DEADLINE).unwrap()["direction"],
        "against_us"
    );
}

#[test]
fn a_clone_of_another_modules_object_leaves_its_task_and_the_deadline_out() {
    // the task is left out (`@noClone` on `tasks:Task`), and with it every facet that requires it;
    // a deadline kept without its task would fail the order (`type.precondition`)
    let mut k = world();
    k.profiles.insert(
        "records",
        vec![(vec!["read", "write", "create"], vec!["records:Record"])],
    );
    k.assign("worker", "records", ROOT);
    k.add_task(
        "r",
        ROOM_TASKS,
        json!({ "subject": "Answer the claim", "status": "open", "due": "2027-01-15T00:00:00Z" }),
        json!({ "assignees": ["h"] }),
    );
    {
        let mut objects = k.objects.borrow_mut();
        let parts = objects.get_mut("r").unwrap()["parts"]
            .as_array_mut()
            .unwrap();
        parts.push(json!({ "type": "records:Record", "attributes": { "title": "Claim" } }));
        parts.push(json!({ "type": DEADLINE, "attributes": { "direction": "against_us" } }));
    }
    k.order_as("worker", &clone_op("r")).unwrap();
    let c = clone_ids(&k)[0].clone();
    let copy = k.obj(&c);
    assert_eq!(part(&copy, "records:Record").unwrap()["title"], "Claim");
    for t in [TASK, DEADLINE, OPEN, ESCALATION] {
        assert!(part(&copy, t).is_none(), "{t}");
    }
    assert_eq!(k.refs(&c, "assignees"), json!([]));
    // the source keeps its task and its deadline
    assert!(part(&k.obj("r"), TASK).is_some());
    assert!(part(&k.obj("r"), DEADLINE).is_some());
}

#[test]
fn a_clone_needs_the_right_to_create_tasks() {
    let k = world();
    k.add_task(
        "t",
        ROOM_TASKS,
        json!({ "subject": "s", "status": "done" }),
        json!({}),
    );
    assert_eq!(
        err_id(k.order_as("reader", &clone_op("t"))),
        "rights.denied"
    );
    assert!(clone_ids(&k).is_empty());
}

#[test]
fn a_clone_takes_the_role_over_without_its_writer_being_the_modules_carrier() {
    let k = Kernel::with(vec![
        attached(
            "chan",
            "dms:Channel",
            json!({ "subject": "s", "status": "waiting", "role": "dms:stockResponsible" }),
            json!({}),
        ),
        attached(
            "source",
            "dms:Channel",
            json!({ "subject": "s", "status": "waiting", "role": "dms:stockResponsible" }),
            json!({}),
        ),
        attached(
            "other",
            "dms:Channel",
            json!({ "subject": "s", "status": "waiting", "role": "dms:otherResponsible" }),
            json!({}),
        ),
        carrier("dms-carrier", "dms"),
    ]);
    let values = json!({ "subject": "s", "status": "waiting", "role": "dms:stockResponsible" });
    let created = json!({ "phase": "after", "on": "create", "type": TASK, "id": "chan",
        "op": { "op": "create", "types": { "dms:Channel": {}, TASK: values } } });
    // a create that writes the role is the module's carrier's
    assert_eq!(err_id(step(&k, "caller", &created)), "tasks.role_reserved");
    // a clone takes the role over from its source: the kernel ran the source's checks
    let mut cloned = created.clone();
    cloned["clonedFrom"] = json!("source");
    assert!(step(&k, "caller", &cloned).is_ok());
    assert_eq!(k.attr("chan", "status"), "open");
    assert_eq!(k.attr("chan", "role"), "dms:stockResponsible");
    // a source the caller cannot read is read as the module's account
    let mut k = k;
    k.hidden.insert("caller", ["source".to_string()].into());
    assert!(step(&k, "caller", &cloned).is_ok());
    k.hidden.clear();
    // a clone whose role is not its source's, or whose source nobody here reads, is checked as any
    // other write of the role
    for src in ["other", "missing"] {
        let mut c = created.clone();
        c["clonedFrom"] = json!(src);
        assert_eq!(
            err_id(step(&k, "caller", &c)),
            "tasks.role_reserved",
            "{src}"
        );
    }
    // the role's module must still be on the clone (a type the caller could not read is left out)
    k.objects.borrow_mut().get_mut("chan").unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .retain(|p| p["type"] != "dms:Channel");
    assert_eq!(err_id(step(&k, "caller", &cloned)), "tasks.role_invalid");
}

#[test]
fn clonedfrom_counts_only_for_a_create() {
    assert!(is_clone(
        &json!({ "op": { "op": "create" }, "clonedFrom": "x" })
    ));
    assert!(!is_clone(&json!({ "op": { "op": "create" } })));
    assert!(!is_clone(
        &json!({ "op": { "op": "create" }, "clonedFrom": "" })
    ));
    assert!(!is_clone(
        &json!({ "op": { "op": "update" }, "clonedFrom": "x" })
    ));
}

// ---------- the migration and the unlinking in the upgrade, in transactions ----------

/// Runs a lifecycle hook as the kernel does: each call in an order of its own, called again with
/// `state` and `section` while it answers `more`. Answers every call's answer.
fn run_sections(k: &Kernel, op: &str, params: &Value) -> Vec<Value> {
    let mut params = params.clone();
    let mut out = vec![];
    for section in 1..200 {
        let a = k.hook(SYSTEM, op, &params).unwrap();
        let more = a["more"] == json!(true);
        if more {
            params["state"] = a["state"].clone();
            params["section"] = json!(section);
        }
        out.push(a);
        if !more {
            break;
        }
    }
    out
}

fn legacy_count(k: &Kernel) -> usize {
    k.objects
        .borrow()
        .values()
        .filter(|o| {
            part(o, TASK).is_some_and(|t| t.get("escalatedAt").is_some_and(|v| !v.is_null()))
        })
        .count()
}

#[test]
fn the_upgrade_turns_escalated_at_into_the_record_in_transactions() {
    let k = escalated_stock(MIGRATE_SECTION + 20);
    // the first call writes nothing and asks for a section of its own
    let first = k
        .hook(SYSTEM, "migrateEscalations", &upgrade_from("0.7.0"))
        .unwrap();
    assert_eq!(first["more"], true, "{first}");
    assert!(first["state"]["since"].is_string());
    assert!(k.txs.borrow().is_empty());
    assert_eq!(migrated(&k), 0);
    let answers = run_sections(&k, "migrateEscalations", &upgrade_from("0.7.0"));
    let last = answers.last().unwrap();
    assert!(last.get("more").is_none(), "{last}");
    assert!(last.get("deferred").is_none(), "{last}");
    assert_eq!(migrated(&k), MIGRATE_SECTION + 20);
    assert_eq!(legacy_count(&k), 0);
    // sections of at most MIGRATE_SECTION tasks, each one transaction
    assert_eq!(k.txs_in("committed"), 2);
    assert_eq!(k.txs_in("open"), 0);
    // the hourly run finds nothing left
    assert!(run_escalate(&k).get("migration").is_none());
}

#[test]
fn the_upgrade_migration_goes_on_in_the_kernels_sections() {
    let mut k = escalated_stock(320);
    // an order of 25 tasks takes a second: a call converts five orders
    k.tx_order_ms = 1000;
    let answers = run_sections(&k, "migrateEscalations", &upgrade_from("0.7.0"));
    assert!(answers.len() >= 4, "{answers:?}");
    for a in &answers[1..] {
        assert_eq!(a["migration"]["sections"], 1, "{a}");
        assert!(a["migration"]["migrated"].as_u64().unwrap() > 0, "{a}");
    }
    assert!(answers.last().unwrap().get("deferred").is_none());
    assert_eq!(migrated(&k), 320);
    assert_eq!(legacy_count(&k), 0);
}

#[test]
fn a_kernel_that_refuses_the_transactions_in_the_upgrade_leaves_the_migration_to_the_hourly_run() {
    let mut k = escalated_stock(30);
    k.refuse_tx_hooks = true;
    let answers = run_sections(&k, "migrateEscalations", &upgrade_from("0.7.0"));
    assert_eq!(answers.len(), 2, "{answers:?}");
    let a = &answers[1];
    assert_eq!(a["deferred"], "module.upgrade_pending", "{a}");
    assert_eq!(a["migration"]["refused"], true);
    assert_eq!(a["migration"]["migrated"], 0);
    assert_eq!(a["migration"]["failed"], json!([]));
    assert!(a.get("more").is_none());
    // nothing written, nothing left open, no task tried one by one
    assert_eq!(migrated(&k), 0);
    assert_eq!(legacy_count(&k), 30);
    assert_eq!(k.txs_in("open"), 0);
    assert_eq!(k.txs_in("committed"), 0);
    assert_eq!(k.txs.borrow().len(), 1);
    // once the module runs again, the hourly run converts them
    k.refuse_tx_hooks = false;
    assert_eq!(run_escalate(&k)["migration"]["migrated"], 30);
    assert_eq!(legacy_count(&k), 0);
}

#[test]
fn the_upgrade_migration_ends_within_its_budget() {
    let k = escalated_stock(3);
    let since = "2026-11-27T15:00:00Z";
    let late = json!({ "on": "upgrade", "from": "0.7.0", "state": { "since": since },
        "section": UPGRADE_MIGRATE_SECTIONS + 1 });
    let a = k.hook(SYSTEM, "migrateEscalations", &late).unwrap();
    assert_eq!(a["deferred"], "budget");
    assert!(a.get("more").is_none());
    let old = json!({ "on": "upgrade", "from": "0.7.0",
        "state": { "since": "2026-11-27T14:50:00Z" }, "section": 2 });
    let a = k.hook(SYSTEM, "migrateEscalations", &old).unwrap();
    assert_eq!(a["deferred"], "budget");
    assert!(k.txs.borrow().is_empty());
    assert_eq!(legacy_count(&k), 3);
}

#[test]
fn the_upgrade_migration_stops_when_a_call_converts_nothing_and_never_fails_the_upgrade() {
    let mut k = escalated_stock(3);
    k.unwritable = ["e001".to_string(), "e002".to_string()].into();
    let answers = run_sections(&k, "migrateEscalations", &upgrade_from("0.7.0"));
    assert_eq!(answers.len(), 3, "{answers:?}");
    assert_eq!(answers[1]["migration"]["migrated"], 1);
    assert_eq!(answers[1]["more"], true);
    assert_eq!(answers[2]["deferred"], "no_progress");
    assert_eq!(legacy_count(&k), 2);
    // a refused query ends the hook without an error
    let mut k = escalated_stock(3);
    k.refuse_query = Some(TASK);
    let a = k
        .hook(SYSTEM, "migrateEscalations", &upgrade_from("0.7.0"))
        .unwrap();
    assert_eq!(a["deferred"], "query.bad_filter");
    assert!(a.get("more").is_none());
    let a = k
        .hook(
            SYSTEM,
            "migrateEscalations",
            &json!({ "on": "upgrade", "from": "0.7.0",
            "state": { "since": "2026-11-27T15:00:00Z" }, "section": 1 }),
        )
        .unwrap();
    assert_eq!(a["deferred"], "query.bad_filter", "{a}");
}

/// `n` tasks with a role and a series link, `r000` …
fn role_series_stock(n: usize) -> Kernel {
    Kernel::with(
        (0..n)
            .map(|i| {
                attached(
                    &format!("r{i:03}"),
                    "backup:Run",
                    json!({ "subject": "s", "status": "open", "role": "backup:operator" }),
                    json!({ "occurrences": ["x"] }),
                )
            })
            .collect(),
    )
}

fn still_linked(k: &Kernel) -> usize {
    k.objects
        .borrow()
        .values()
        .filter(|o| {
            o["references"]["occurrences"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        })
        .count()
}

#[test]
fn the_upgrade_unlinks_each_task_in_a_transaction_of_its_own() {
    let mut k = role_series_stock(4);
    k.refuse = [("r001".to_string(), "lock.held")].into();
    k.freeze("r002");
    let a = k
        .hook(SYSTEM, "unlinkRoleSeries", &upgrade_from("0.7.0-alpha.9"))
        .unwrap();
    assert!(a.get("more").is_none(), "{a}");
    assert_eq!(a["mode"], "transaction");
    assert_eq!(
        a["unlinked"],
        json!([{ "id": "r000", "ends": ["occurrences"] }, { "id": "r003", "ends": ["occurrences"] }])
    );
    // a refused task holds back neither the others nor the upgrade
    assert_eq!(a["failed"], json!([{ "id": "r001", "error": "lock.held" }]));
    assert_eq!(a["frozen"], 1);
    assert_eq!(k.txs_in("committed"), 2);
    assert_eq!(k.txs_in("open"), 0);
    assert_eq!(still_linked(&k), 2);
}

#[test]
fn a_kernel_that_refuses_the_transactions_gets_the_unlinking_in_the_order_of_the_section() {
    let mut k = role_series_stock(ROLE_SERIES_ORDERS * 2 + 3);
    k.refuse_tx_hooks = true;
    let answers = run_sections(&k, "unlinkRoleSeries", &upgrade_from("0.7.0-alpha.9"));
    assert_eq!(answers.len(), 3, "{answers:?}");
    let total: usize = answers
        .iter()
        .map(|a| a["unlinked"].as_array().unwrap().len())
        .sum();
    assert_eq!(total, ROLE_SERIES_ORDERS * 2 + 3);
    for a in &answers {
        assert_eq!(a["mode"], "order", "{a}");
    }
    // the sections after the refusal try no transaction any more
    assert_eq!(answers[0]["state"]["direct"], true);
    assert_eq!(k.txs.borrow().len(), 1);
    assert_eq!(still_linked(&k), 0);
}

// ---------- trays as room kinds with seats ----------

/// Makes an existing holder a person's account (`base:PersonAccount`).
fn person(k: &Kernel, id: &str) {
    k.objects.borrow_mut().get_mut(id).unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": ACCOUNT, "attributes": { "login": id } }));
}

/// Switches an existing account off (`deactivated` on its account type).
fn deactivate(k: &Kernel, id: &str) {
    let mut objects = k.objects.borrow_mut();
    for p in objects.get_mut(id).unwrap()["parts"]
        .as_array_mut()
        .unwrap()
    {
        if p["type"] == "base:Account" {
            p["attributes"]["deactivated"] = json!(true);
            return;
        }
    }
    // like the kernel: the flag lies on `base:Account`, which every account view lists
    objects.get_mut(id).unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": "base:Account", "attributes": { "deactivated": true } }));
}

/// Turns an existing holder into an agent's account (no person's account), with a `purpose` when
/// given (a host's controller account has `host`).
fn agent(k: &Kernel, id: &str, purpose: Option<&str>) {
    let mut objects = k.objects.borrow_mut();
    let parts = objects.get_mut(id).unwrap()["parts"]
        .as_array_mut()
        .unwrap();
    parts.retain(|p| p["type"] != ACCOUNT);
    let mut attrs = json!({ "login": id });
    if let Some(p) = purpose {
        // a free label; only `host` marks a controller account
        attrs["purpose"] = json!(p);
    }
    parts.push(json!({ "type": "base:Account", "attributes": { "login": id } }));
    parts.push(json!({ "type": "base:AgentAccount", "attributes": attrs }));
}

/// Makes an existing holder a drone's account (`base:DroneAccount`), which no seat of a tray takes.
fn drone(k: &Kernel, id: &str) {
    k.objects.borrow_mut().get_mut(id).unwrap()["parts"]
        .as_array_mut()
        .unwrap()
        .extend([
            json!({ "type": "base:Account", "attributes": { "login": id } }),
            json!({ "type": "base:AgentAccount", "attributes": { "login": id } }),
            json!({ "type": "base:DroneAccount", "attributes": {} }),
        ]);
}

/// Makes an existing holder an agent a person invited (a delegated account).
fn delegated(k: &Kernel, id: &str) {
    let mut objects = k.objects.borrow_mut();
    let o = objects.get_mut(id).unwrap();
    o["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": "base:AgentAccount", "attributes": { "login": id } }));
    o["references"]["delegation"] = json!(["d-1"]);
    drop(objects);
    k.objects.borrow_mut().insert(
        "d-1".into(),
        json!({ "id": "d-1", "parts": [{ "type": "base:Delegation", "attributes": {} }], "references": {}, "_version": 1 }),
    );
    k.placements
        .borrow_mut()
        .insert("d-1".into(), vec![(ROOT.to_string(), String::new())]);
}

#[test]
fn the_tray_order_makes_rooms_of_the_kinds_links_both_and_seats_the_holder() {
    let k = hooked();
    k.order_as("worker", &assign_op("t", "h")).unwrap();
    let orders = carrier_orders(&k);
    assert_eq!(orders.len(), 1);
    let ops = orders[0].as_array().unwrap();
    let kinds: Vec<&str> = ops.iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        ["create", "create", "attach", "link", "link", "seat", "seat"]
    );
    // the task tray is a room of the kind `tasks:tray` and a folder; the watch room only a room
    assert_eq!(ops[0]["types"][ROOM]["kind"], TRAY_KIND);
    assert!(ops[0]["types"].get(FOLDER).is_some());
    assert_eq!(ops[1]["types"][ROOM]["kind"], WATCH_KIND);
    assert!(ops[1]["types"].get(FOLDER).is_none());
    // the module neither places nor assigns: the kernel's rules place, the seats give the rights
    assert!(!ops.iter().any(|o| o["op"] == "place"));
    assert!(!orders[0].to_string().contains(ASSIGNMENT));
    let (task_room, watch_room) = k.trays_of("h");
    assert_eq!(k.seated(&task_room, SEAT_HOLDER), ["h"]);
    assert_eq!(k.seated(&watch_room, SEAT_HOLDER), ["h"]);
    assert!(k.seated(&task_room, SEAT_DEPUTY).is_empty());
    assert_eq!(k.kind_of(&task_room).as_deref(), Some(TRAY_KIND));
    assert!(part(&k.obj(&task_room), FOLDER).is_some());
    assert!(
        k.placements_of("t")
            .contains(&(task_room, "rule:tasks:tray".to_string()))
    );
}

#[test]
fn a_tray_whose_rooms_are_not_linked_in_the_same_order_fails_the_rules() {
    let k = world();
    k.add_room("h-tasks", "tasks", Some(ROOM_TRAYS));
    let e = err(k.order_as(
        SYSTEM,
        &json!([
            { "op": "attach", "id": "h", "type": TRAY, "values": { TRAY_SINCE: "2026-12-01T00:00:00Z" } },
            { "op": "link", "reference": "tasks:Tray.taskRoom", "from": "h", "to": "h-tasks" },
        ]),
    ));
    assert_eq!(e["error_id"], "placement.no_target");
    assert!(part(&k.obj("h"), TRAY).is_none());
    // the module's order always links both
    let ops = tray_ops(
        "h",
        DateTime::parse_from_rfc3339("2026-11-27T15:00:00Z")
            .unwrap()
            .with_timezone(&Utc),
    );
    let links: Vec<&Value> = ops
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["op"] == "link")
        .collect();
    assert_eq!(links.len(), 2);
}

#[test]
fn only_the_modules_code_seats_and_never_a_delegated_account() {
    let k = world();
    k.give_tray("h");
    let (task_room, _) = k.trays_of("h");
    let seat = json!([{ "op": "seat", "room": task_room, "seat": SEAT_DEPUTY, "holder": "e" }]);
    // the seats are filled only by the module's code, not by an order of anyone
    assert_eq!(err_id(k.order_as("worker", &seat)), "seat.operation_only");
    assert_eq!(err_id(k.order_as(SYSTEM, &seat)), "seat.operation_only");
    // an invited agent gets no tray: it would sit on no seat
    let k = hooked();
    delegated(&k, "e");
    k.order_as("worker", &assign_op("t", "e")).unwrap();
    assert!(part(&k.obj("e"), TRAY).is_none());
    assert_eq!(k.refs("t", "assignees"), json!(["e"]));
    assert!(carrier_orders(&k).is_empty());
}

#[test]
fn a_person_account_gets_its_tray_when_it_is_created() {
    let k = world();
    person(&k, "h");
    let params = json!({ "phase": "after", "on": "create", "type": ACCOUNT, "id": "h" });
    assert_eq!(
        k.hook("admin", "trayForAccount", &params).unwrap(),
        json!({ "tray": "created" })
    );
    let (task_room, watch_room) = k.trays_of("h");
    assert_eq!(k.seated(&task_room, SEAT_HOLDER), ["h"]);
    assert_eq!(k.seated(&watch_room, SEAT_HOLDER), ["h"]);
    assert_eq!(
        k.hook("admin", "trayForAccount", &params).unwrap(),
        json!({ "tray": "exists" })
    );
    assert_eq!(
        err_id(k.hook("admin", "trayForAccount", &json!({}))),
        "tasks.bad_params"
    );
    // a failure refuses creating the account, naming only the kernel's error
    let k = world();
    person(&k, "h");
    k.assignments
        .borrow_mut()
        .retain(|(h, p, _)| !(h == SYSTEM && *p == "trays"));
    let e = err(k.hook("admin", "trayForAccount", &params));
    assert_eq!(e["error_id"], "tasks.tray_failed");
    assert_eq!(
        e["params"],
        json!({ "holder": "h", "error": "rights.denied" })
    );
    assert!(part(&k.obj("h"), TRAY).is_none());
}

#[test]
fn escalating_to_a_target_without_a_tray_gives_it_one_through_the_link() {
    let k = hooked();
    k.add_task(
        "u",
        "r1",
        json!({ "status": "open", "eligible": true }),
        json!({ "escalateTo": ["e"] }),
    );
    // the target came in before trays existed: no tray yet
    assert!(part(&k.obj("e"), TRAY).is_none());
    k.request(SYSTEM, "escalate", &json!({})).unwrap();
    let (task_room, _) = k.trays_of("e");
    assert_eq!(k.seated(&task_room, SEAT_HOLDER), ["e"]);
    assert!(k.rooms_of("u").contains(&task_room));
}

/// Runs `setUpTrays` for `on` section by section; the answers.
fn set_up_all(k: &Kernel, on: &str, from: Value) -> Vec<Value> {
    let mut state = json!({});
    let mut out = vec![];
    loop {
        let r = k
            .hook(
                SYSTEM,
                "setUpTrays",
                &json!({ "on": on, "module": "tasks", "from": from, "state": state }),
            )
            .map(bare)
            .unwrap();
        out.push(r.clone());
        if r["more"] != json!(true) {
            return out;
        }
        assert!(out.len() < 50, "setUpTrays does not end");
        state = r["state"].clone();
    }
}

#[test]
fn the_lifecycle_gives_every_person_and_every_holder_of_an_open_task_its_trays() {
    for on in ["activate", "upgrade"] {
        let k = world();
        for p in ["h", "e"] {
            person(&k, p);
        }
        // a group with an open task, an account with only a closed one
        k.add_task(
            "open",
            "r1",
            json!({ "status": "open" }),
            json!({ "assignees": ["g"] }),
        );
        k.add_task(
            "closed",
            "r1",
            json!({ "status": "done" }),
            json!({ "assignees": ["m"] }),
        );
        let answers = set_up_all(&k, on, json!("0.8.0-alpha.8"));
        // the accounts and the open task fit one section
        assert_eq!(answers.len(), 1, "{on}");
        assert_eq!(answers[0], json!({ "trays": 3, "tasks": 1 }), "{on}");
        for h in ["h", "e", "g"] {
            let (task_room, _) = k.trays_of(h);
            assert_eq!(k.seated(&task_room, SEAT_HOLDER), [h], "{on} {h}");
        }
        assert!(part(&k.obj("m"), TRAY).is_none(), "{on}");
        assert!(part(&k.obj("n"), TRAY).is_none(), "{on}");
        // the kernel places the open task into the group's tray
        let (task_room, _) = k.trays_of("g");
        assert!(k.rooms_of("open").contains(&task_room), "{on}");
        // a second run writes nothing
        let before = carrier_orders(&k).len();
        set_up_all(&k, on, json!("0.8.0-alpha.8"));
        assert_eq!(carrier_orders(&k).len(), before, "{on}");
    }
}

#[test]
fn an_upgrade_from_a_version_with_trays_ends_at_once() {
    let k = world();
    person(&k, "h");
    for from in ["0.9.0-alpha.1", "0.9.0", "1.0.0"] {
        let r = k
            .hook(
                SYSTEM,
                "setUpTrays",
                &json!({ "on": "upgrade", "module": "tasks", "from": from }),
            )
            .unwrap();
        assert_eq!(r, json!({ "skipped": "current" }), "{from}");
    }
    assert!(part(&k.obj("h"), TRAY).is_none());
}

// ---------- absences and deputies ----------

/// `world()` with the person accounts `h`, `e`, `m` and `n`, trays for `h` and the group `g`, and
/// an open task `t` assigned to `h`.
fn absent_world() -> Kernel {
    let k = world();
    for p in ["h", "e", "m", "n"] {
        person(&k, p);
    }
    k.give_tray("h");
    k.give_tray("g");
    k.add_task(
        "t",
        "r1",
        json!({ "status": "open" }),
        json!({ "assignees": ["h"] }),
    );
    k
}

/// An absence `id` in `room` (an object that carries only `tasks:Absence`).
fn put_absence(k: &Kernel, id: &str, room: &str, from: &str, until: &str, deputy: Option<&str>) {
    let mut attrs = json!({ "from": from, "until": until });
    if let Some(d) = deputy {
        attrs["deputy"] = json!(d);
    }
    k.objects.borrow_mut().insert(
        id.into(),
        json!({ "id": id, "parts": [{ "type": ABSENCE, "attributes": attrs }], "references": {}, "_version": 1 }),
    );
    k.placements
        .borrow_mut()
        .insert(id.into(), vec![(room.to_string(), String::new())]);
}

fn set_today(k: &Kernel, day: &str) {
    *k.today.borrow_mut() = Some(
        DateTime::parse_from_rfc3339(&format!("{day}T12:00:00Z"))
            .unwrap()
            .with_timezone(&Utc),
    );
}

fn sync(k: &Kernel) -> Value {
    k.request(SYSTEM, "syncDeputies", &json!({})).unwrap()
}

#[test]
fn a_running_absence_seats_its_deputy_and_its_end_unseats_it() {
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "a1", &tray, "2026-11-26", "2026-11-28", Some("e"));
    // not yet begun: nothing
    set_today(&k, "2026-11-25");
    assert_eq!(sync(&k)["seated"], 0);
    assert!(k.who("e").get("t").is_err());
    // begun: the deputy sits and reads the tray, but writes nothing
    set_today(&k, "2026-11-26");
    let r = sync(&k);
    assert_eq!(
        (r["trays"].clone(), r["seated"].clone()),
        (json!(1), json!(1))
    );
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e"]);
    assert!(k.who("e").get("t").is_ok());
    assert!(!k.who("e").may("t", "write").unwrap());
    assert!(k.who("e").get("a1").is_ok());
    // again: nothing changes
    assert_eq!(sync(&k)["seated"], 0);
    // the last day is included
    set_today(&k, "2026-11-28");
    assert_eq!(sync(&k)["unseated"], 0);
    // ended: the deputy goes, in the open order
    set_today(&k, "2026-11-29");
    assert_eq!(sync(&k)["unseated"], 1);
    assert!(k.seated(&tray, SEAT_DEPUTY).is_empty());
    assert!(k.who("e").get("t").is_err());
}

#[test]
fn overlapping_absences_keep_a_deputy_while_one_of_them_runs() {
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "a1", &tray, "2026-11-20", "2026-11-27", Some("e"));
    put_absence(&k, "a2", &tray, "2026-11-25", "2026-11-30", Some("e"));
    put_absence(&k, "a3", &tray, "2026-11-25", "2026-11-27", Some("m"));
    sync(&k);
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e", "m"]);
    set_today(&k, "2026-11-28");
    sync(&k);
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e"]);
}

#[test]
fn deputies_that_may_not_stand_in_are_passed_over() {
    let k = absent_world();
    delegated(&k, "n");
    let (tray, _) = k.trays_of("h");
    for (id, deputy) in [
        ("a1", "gone"),
        ("a2", "g"),
        ("a3", "h"),
        ("a4", "n"),
        ("a5", "t"),
    ] {
        put_absence(&k, id, &tray, "2026-11-27", "2026-11-27", Some(deputy));
    }
    put_absence(&k, "a6", &tray, "2026-11-27", "2026-11-27", None);
    let r = sync(&k);
    assert_eq!(r["seated"], 0);
    assert_eq!(r["failed"], json!([]));
    assert!(k.seated(&tray, SEAT_DEPUTY).is_empty());
}

#[test]
fn sync_deputies_runs_only_as_the_modules_account() {
    let k = absent_world();
    assert_eq!(
        err_id(k.request("worker", "syncDeputies", &json!({}))),
        "tasks.module_account_only"
    );
}

#[test]
fn writing_an_absence_seats_at_once_and_refuses_what_may_not_stand_in() {
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "a1", &tray, "2026-11-27", "2026-12-03", Some("e"));
    let params = json!({ "phase": "after", "on": "create", "type": ABSENCE, "id": "a1" });
    let r = k.hook("h", "onAbsence", &params).unwrap();
    assert_eq!(r, json!({ "seated": 1, "unseated": 0 }));
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e"]);
    // shortened to yesterday: the deputy goes at once
    k.objects.borrow_mut().get_mut("a1").unwrap()["parts"][0]["attributes"]["until"] =
        json!("2026-11-26");
    let r = k
        .hook(
            "h",
            "onAbsence",
            &json!({ "phase": "after", "on": "update", "type": ABSENCE, "id": "a1" }),
        )
        .unwrap();
    assert_eq!(r, json!({ "seated": 0, "unseated": 1 }));
    // a group as the deputy is refused before anything is seated
    put_absence(&k, "a2", &tray, "2026-11-27", "2026-11-27", Some("g"));
    let e = err(k.hook(
        "h",
        "onAbsence",
        &json!({ "phase": "after", "on": "create", "type": ABSENCE, "id": "a2" }),
    ));
    assert_eq!(
        (e["error_id"].clone(), e["params"]["reason"].clone()),
        (json!("tasks.deputy_invalid"), json!("group"))
    );
    assert!(k.seated(&tray, SEAT_DEPUTY).is_empty());
    // an invited agent's order seats nobody
    delegated(&k, "n");
    put_absence(&k, "a3", &tray, "2026-11-27", "2026-11-27", Some("e"));
    assert_eq!(
        err_id(k.hook(
            "n",
            "onAbsence",
            &json!({ "phase": "after", "on": "create", "type": ABSENCE, "id": "a3" })
        )),
        "tasks.deputy_by_agent"
    );
    // a deleted absence the module can no longer read is left to the hourly run
    assert_eq!(
        k.hook(
            "h",
            "onAbsence",
            &json!({ "phase": "after", "on": "delete", "type": ABSENCE, "id": "gone" })
        )
        .unwrap(),
        json!({ "skipped": "gone" })
    );
}

/// `checkTasks` on one absence entry written by `by`.
fn check_absence_entry(k: &Kernel, id: &str, by: &str) -> Result<Value, String> {
    let mut e = entry(id, &["create"]);
    e["by"] = json!(by);
    let params =
        json!({ "phase": "transaction", "type": ABSENCE, "changed": [e], "page": 0, "pages": 1 });
    k.atomic(|| check_tasks(&k.handle(SYSTEM, declared("checkTasks")), &params))
}

#[test]
fn an_absence_lies_in_a_persons_tray_and_names_a_deputy_who_may_stand_in() {
    let k = absent_world();
    delegated(&k, "n");
    let (tray, _) = k.trays_of("h");
    let (group_tray, _) = k.trays_of("g");
    put_absence(&k, "ok", &tray, "2026-11-27", "2026-11-30", Some("e"));
    put_absence(&k, "none", &tray, "2026-11-27", "2026-11-27", None);
    put_absence(&k, "loose", "r1", "2026-11-27", "2026-11-27", None);
    put_absence(&k, "ingroup", &group_tray, "2026-11-27", "2026-11-27", None);
    put_absence(&k, "reversed", &tray, "2026-11-28", "2026-11-27", None);
    put_absence(&k, "self", &tray, "2026-11-27", "2026-11-27", Some("h"));
    put_absence(&k, "group", &tray, "2026-11-27", "2026-11-27", Some("g"));
    put_absence(&k, "agent", &tray, "2026-11-27", "2026-11-27", Some("n"));
    put_absence(&k, "unknown", &tray, "2026-11-27", "2026-11-27", Some("x"));
    assert!(check_absence_entry(&k, "ok", "h").is_ok());
    assert!(check_absence_entry(&k, "none", "h").is_ok());
    for id in ["loose", "ingroup"] {
        assert_eq!(
            err_id(check_absence_entry(&k, id, "h")),
            "tasks.absence_misplaced",
            "{id}"
        );
    }
    assert_eq!(
        err_id(check_absence_entry(&k, "reversed", "h")),
        "tasks.absence_dates"
    );
    // at the end of the order the writer learns only that it named itself, or `unknown`: the
    // check reads as the module's account, not as the writer
    for (id, reason) in [
        ("self", "holder"),
        ("group", "unknown"),
        ("agent", "unknown"),
        ("unknown", "unknown"),
    ] {
        let e = err(check_absence_entry(&k, id, "h"));
        assert_eq!(e["error_id"], "tasks.deputy_invalid", "{id}");
        assert_eq!(e["params"]["reason"], reason, "{id}");
    }
    // the module's own writes are told the reason
    for (id, reason) in [("group", "group"), ("agent", "delegated")] {
        let e = err(check_absence_entry(&k, id, SYSTEM));
        assert_eq!(e["params"]["reason"], reason, "{id}");
    }
    // an invited agent writes no absence, also a valid one
    assert_eq!(
        err_id(check_absence_entry(&k, "ok", "n")),
        "tasks.deputy_by_agent"
    );
}

#[test]
fn an_invited_agent_the_module_cannot_read_writes_no_absence() {
    let mut k = absent_world();
    delegated(&k, "n");
    // as in the kernel: an invited agent's account lies where the module's account does not read it
    k.hidden.entry(SYSTEM).or_default().insert("n".to_string());
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "later", &tray, "2026-12-01", "2026-12-05", Some("e"));
    assert_eq!(
        err_id(check_absence_entry(&k, "later", "n")),
        "tasks.deputy_by_agent"
    );
    assert_eq!(
        err_id(k.hook(
            "n",
            "onAbsence",
            &json!({ "phase": "after", "on": "update", "type": ABSENCE, "id": "later" })
        )),
        "tasks.deputy_by_agent"
    );
    // a person the module reads and the module's own account still write absences
    assert!(check_absence_entry(&k, "later", "h").is_ok());
    assert!(check_absence_entry(&k, "later", SYSTEM).is_ok());
}

#[test]
fn an_absence_on_a_task_in_two_trays_seats_nobody() {
    let k = absent_world();
    k.give_tray("e");
    let (tray_h, _) = k.trays_of("h");
    let (tray_e, _) = k.trays_of("e");
    // a task assigned to h and e lies in both trays; h attaches an absence naming itself
    put_absence(&k, "shared", &tray_e, "2026-11-27", "2026-11-30", Some("h"));
    {
        let mut objects = k.objects.borrow_mut();
        objects.get_mut("shared").unwrap()["parts"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "type": TASK, "attributes": { "subject": "s", "status": "open" } }));
    }
    k.placements
        .borrow_mut()
        .get_mut("shared")
        .unwrap()
        .push((tray_h.clone(), String::new()));
    let r = k
        .hook(
            "h",
            "onAbsence",
            &json!({ "phase": "after", "on": "update", "type": ABSENCE, "id": "shared" }),
        )
        .unwrap();
    assert_eq!(r, json!({ "skipped": "no_tray" }));
    assert!(k.seated(&tray_e, SEAT_DEPUTY).is_empty());
    // an absence alone in one tray is one
    put_absence(&k, "own", &tray_h, "2026-11-27", "2026-11-30", None);
    assert!(check_absence_entry(&k, "own", "h").is_ok());
    // nor does one lying in two trays count, even alone
    put_absence(&k, "twice", &tray_h, "2026-11-27", "2026-11-30", None);
    k.placements
        .borrow_mut()
        .get_mut("twice")
        .unwrap()
        .push((tray_e, String::new()));
    assert_eq!(
        err_id(check_absence_entry(&k, "twice", "h")),
        "tasks.absence_misplaced"
    );
}

#[test]
fn a_deputy_the_writer_cannot_read_is_unknown_to_it() {
    let mut k = absent_world();
    // h does not read the accounts e and g: it still names e, a person, as its deputy
    k.hidden.entry("h").or_default().insert("e".to_string());
    k.hidden.entry("h").or_default().insert("g".to_string());
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "a", &tray, "2026-11-27", "2026-11-30", Some("e"));
    k.hook(
        "h",
        "onAbsence",
        &json!({ "phase": "after", "on": "create", "type": ABSENCE, "id": "a" }),
    )
    .unwrap();
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), vec!["e".to_string()]);
    // a group it does not read is refused without telling it is a group
    put_absence(&k, "g1", &tray, "2026-11-27", "2026-11-30", Some("g"));
    let e = err(k.hook(
        "h",
        "onAbsence",
        &json!({ "phase": "after", "on": "create", "type": ABSENCE, "id": "g1" }),
    ));
    assert_eq!(
        (e["error_id"].clone(), e["params"]["reason"].clone()),
        (json!("tasks.deputy_invalid"), json!("unknown"))
    );
    // the order's end tells an object that is no account apart from nothing at all neither
    put_absence(&k, "b", &tray, "2026-11-27", "2026-11-30", Some("r1"));
    let e = err(check_absence_entry(&k, "b", "h"));
    assert_eq!(e["params"]["reason"], "unknown");
}

#[test]
fn the_repair_deletes_expired_absences_and_the_trays_of_holders_that_are_gone() {
    let k = absent_world();
    // every person has its trays: a run that gives trays cleans up nothing
    for p in ["e", "m", "n"] {
        k.give_tray(p);
    }
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "old", &tray, "2026-10-01", "2026-10-27", Some("e"));
    put_absence(&k, "recent", &tray, "2026-10-01", "2026-10-28", None);
    // a tray room of a holder that is gone, with its absence left
    k.add_room("gone-tasks", "tasks", Some(ROOM_TRAYS));
    k.set_kind("gone-tasks", TRAY_KIND);
    put_absence(&k, "orphan", "gone-tasks", "2026-11-20", "2026-11-30", None);
    // its seat groups stay in the rooms when the holder is deleted, and end with them
    k.seat_group("gone-tasks", SEAT_HOLDER);
    k.add_room("gone-watch", "watch", Some(ROOM_TRAYS));
    k.set_kind("gone-watch", WATCH_KIND);
    k.seat_group("gone-watch", SEAT_HOLDER);
    let c = k.handle(SYSTEM, declared("repairTrays"));
    let seen = c.room_children("gone-watch", 50, "").unwrap();
    assert!(
        seen["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["id"] == "seat:gone-watch:holder"),
        "{seen}"
    );
    // a room with a group that is no seat group stays
    k.add_room("gone-other", "tasks", Some(ROOM_TRAYS));
    k.set_kind("gone-other", TRAY_KIND);
    k.add_holder("plain-group", true);
    k.placements.borrow_mut().insert(
        "plain-group".into(),
        vec![("gone-other".to_string(), String::new())],
    );
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["expired"], 1);
    assert!(!k.objects.borrow().contains_key("old"));
    assert!(k.objects.borrow().contains_key("recent"));
    assert_eq!(r["rooms"], 2, "{r}");
    assert!(!k.objects.borrow().contains_key("gone-tasks"));
    assert!(!k.objects.borrow().contains_key("gone-watch"));
    assert!(!k.objects.borrow().contains_key("seat:gone-watch:holder"));
    assert!(!k.objects.borrow().contains_key("orphan"));
    assert_eq!(r["notEmpty"], json!(["gone-other"]), "{r}");
    assert!(k.objects.borrow().contains_key("gone-other"));
    // the trays of living holders stay
    assert!(k.objects.borrow().contains_key(&tray));
}

// ---------- ends that hold at most one object ----------

#[test]
fn an_end_of_at_most_one_with_several_objects_is_refused_not_read_as_its_first() {
    let view = |refs: Value| json!({ "id": "t", "references": refs });
    assert_eq!(single_end(&view(json!({})), "t", "parent").unwrap(), None);
    assert_eq!(
        single_end(&view(json!({ "parent": [] })), "t", "parent").unwrap(),
        None
    );
    assert_eq!(
        single_end(&view(json!({ "parent": ["p1"] })), "t", "parent").unwrap(),
        Some("p1".to_string())
    );
    let e = err(
        single_end(&view(json!({ "parent": ["p1", "p2"] })), "t", "parent").map(|_| json!(null)),
    );
    assert_eq!(
        (e["error_id"].clone(), e["params"].clone()),
        (
            json!("tasks.end_ambiguous"),
            json!({ "id": "t", "end": "parent" })
        )
    );
    // a truncated end holds more than it shows
    let mut v = view(json!({ "series": ["s1"] }));
    v["referencesTruncated"] = json!(["series"]);
    assert_eq!(
        err_id(single_end(&v, "t", "series").map(|_| json!(null))),
        "tasks.end_ambiguous"
    );
}

#[test]
fn a_series_whose_template_shows_two_current_occurrences_is_refused() {
    let k = started();
    k.objects.borrow_mut().get_mut("t1").unwrap()["references"]["current"] = json!(["p1", "p2"]);
    let before = k.writes();
    assert_eq!(
        err_id(advance(&k.who("owner"), &json!({ "series": "t1" }))),
        "tasks.end_ambiguous"
    );
    assert_eq!(k.writes(), before);
}

#[test]
fn completing_an_occurrence_of_two_series_is_refused_before_anything_is_written() {
    let mut o = task_view("o1", json!({ "status": "open" }));
    o["references"] = json!({ "series": ["t1", "t9"] });
    let k = Kernel::with(vec![o]);
    assert_eq!(
        err_id(complete(&k.who("owner"), &json!({ "id": "o1" }))),
        "tasks.end_ambiguous"
    );
    assert_eq!(k.writes(), 0);
}

#[test]
fn deleting_a_template_refuses_an_occurrence_that_shows_a_second_series() {
    let k = series_to_delete();
    k.objects.borrow_mut().get_mut("o1").unwrap()["references"]["series"] = json!(["s", "x"]);
    let e = err(k.hook(
        "worker",
        "onTaskDelete",
        &json!({ "phase": "after", "on": "delete", "type": TASK, "id": "s", "op": { "op": "delete", "id": "s" } }),
    ));
    assert_eq!(
        (e["error_id"].clone(), e["params"]["id"].clone()),
        (json!("tasks.end_ambiguous"), json!("o1"))
    );
}

#[test]
fn an_absence_in_a_room_that_is_the_tray_of_two_holders_seats_nobody() {
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    // a second holder at the room's end `taskRoomOf`, as an order could show it for a while
    k.objects.borrow_mut().get_mut("m").unwrap()["references"]["taskRoom"] = json!([tray]);
    put_absence(&k, "a1", &tray, "2026-11-27", "2026-12-03", Some("e"));
    let params = json!({ "phase": "after", "on": "create", "type": ABSENCE, "id": "a1" });
    assert_eq!(
        err_id(k.hook("h", "onAbsence", &params)),
        "tasks.end_ambiguous"
    );
    assert!(k.seated(&tray, SEAT_DEPUTY).is_empty());
    assert_eq!(
        err_id(check_absence_entry(&k, "a1", "h")),
        "tasks.end_ambiguous"
    );
}

#[test]
fn a_task_created_as_a_part_of_another_modules_task_is_refused_without_a_link_hook() {
    let mut k = Kernel::with(vec![
        json!({ "id": "m", "room": "r1", "_version": 1, "references": {},
            "parts": [{ "type": "mail:Mail", "attributes": {} }] }),
        carrier("mail-carrier", "mail"),
        other("p1"),
    ]);
    k.partial_writers = ["mail-carrier"].into();
    k.creators = ["mail-carrier", "p1"].into();
    k.order_as(
        "mail-carrier",
        &json!([
            { "op": "attach", "id": "m", "type": TASK, "values": { "subject": "Send again?", "status": "open" } },
            { "op": "link", "reference": "tasks:Task.assignees", "from": "m", "to": "p1" }
        ]),
    )
    .unwrap();
    // a create that makes the task a part of the mail's task at once (as `sameWholeAs` or a clone
    // of a subtask does): the kernel links `parent` inside the create and runs no link hook
    let mut s = task_view(
        "s",
        json!({ "subject": "Ask the provider", "status": "open" }),
    );
    s["references"] = json!({ "parent": ["m"] });
    k.objects.borrow_mut().insert("s".into(), s);
    let params = json!({ "phase": "after", "on": "create", "type": TASK, "id": "s",
        "op": { "op": "create", "types": { TASK: { "subject": "Ask the provider", "status": "open" } } } });
    assert_eq!(
        err_id(k.hook("p1", "onTaskStep", &params)),
        "tasks.subtask_not_allowed"
    );
    // under a task of its own module the same create passes
    let mut t = task_view("t", json!({ "subject": "Plain", "status": "open" }));
    t["references"] = json!({ "subtasks": ["s2"] });
    let mut s2 = task_view("s2", json!({ "subject": "Step", "status": "open" }));
    s2["references"] = json!({ "parent": ["t"] });
    k.objects.borrow_mut().insert("t".into(), t);
    k.objects.borrow_mut().insert("s2".into(), s2);
    let params = json!({ "phase": "after", "on": "create", "type": TASK, "id": "s2",
        "op": { "op": "create", "types": { TASK: { "subject": "Step", "status": "open" } } } });
    k.hook("p1", "onTaskStep", &params).unwrap();
}

// ---------- deactivated accounts (kernel 0.13.0-beta.6) ----------

#[test]
fn a_deactivated_account_gets_no_tray_and_the_assignment_goes_through() {
    let k = hooked();
    person(&k, "e");
    deactivate(&k, "e");
    k.order_as("worker", &assign_op("t", "e")).unwrap();
    assert!(part(&k.obj("e"), TRAY).is_none());
    assert_eq!(k.refs("t", "assignees"), json!(["e"]));
    // created deactivated: no tray either
    let k = world();
    person(&k, "h");
    deactivate(&k, "h");
    let params = json!({ "phase": "after", "on": "create", "type": ACCOUNT, "id": "h" });
    assert_eq!(
        k.hook("admin", "trayForAccount", &params).unwrap(),
        json!({ "tray": "none" })
    );
}

#[test]
fn a_holder_deactivated_after_its_tray_keeps_it() {
    let k = hooked();
    person(&k, "e");
    k.order_as("worker", &assign_op("t", "e")).unwrap();
    assert!(part(&k.obj("e"), TRAY).is_some());
    deactivate(&k, "e");
    let params = json!({ "phase": "after", "on": "create", "type": ACCOUNT, "id": "e" });
    assert_eq!(
        k.hook("admin", "trayForAccount", &params).unwrap(),
        json!({ "tray": "exists" })
    );
}

#[test]
fn a_deactivated_or_drone_deputy_is_refused_and_passed_over() {
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    deactivate(&k, "e");
    put_absence(&k, "a1", &tray, "2026-11-27", "2026-11-27", Some("e"));
    let e = err(k.hook(
        "h",
        "onAbsence",
        &json!({ "phase": "after", "on": "create", "type": ABSENCE, "id": "a1" }),
    ));
    assert_eq!(
        (e["error_id"].clone(), e["params"]["reason"].clone()),
        (json!("tasks.deputy_invalid"), json!("deactivated"))
    );
    // a drone's account (an agent's account the kernel lists with its supertypes) is no deputy,
    // nor a host's controller account (an agent's account with a purpose)
    agent(&k, "n", None);
    drone(&k, "n");
    put_absence(&k, "a2", &tray, "2026-11-27", "2026-11-27", Some("n"));
    agent(&k, "m", Some("host"));
    put_absence(&k, "a3", &tray, "2026-11-27", "2026-11-27", Some("m"));
    for id in ["a2", "a3"] {
        let e = err(k.hook(
            "h",
            "onAbsence",
            &json!({ "phase": "after", "on": "create", "type": ABSENCE, "id": id }),
        ));
        assert_eq!(e["error_id"], "tasks.deputy_invalid", "{id}");
    }
    // the hourly run passes over both and does not fail
    let r = sync(&k);
    assert_eq!(r["seated"], 0);
    assert_eq!(r["failed"], json!([]));
    assert!(k.seated(&tray, SEAT_DEPUTY).is_empty());
}

#[test]
fn a_seated_deputy_deactivated_later_is_unseated_by_the_hourly_run() {
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "a1", &tray, "2026-11-27", "2026-11-27", Some("e"));
    sync(&k);
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e"]);
    deactivate(&k, "e");
    let r = sync(&k);
    assert_eq!(
        (r["unseated"].clone(), r["failed"].clone()),
        (json!(1), json!([]))
    );
    assert!(k.seated(&tray, SEAT_DEPUTY).is_empty());
}

#[test]
fn an_absence_placed_into_a_second_room_loses_its_deputy_in_the_hourly_run() {
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "a1", &tray, "2026-11-27", "2026-11-27", Some("e"));
    sync(&k);
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e"]);
    k.placements
        .borrow_mut()
        .get_mut("a1")
        .unwrap()
        .push((k.trays_of("g").0, String::new()));
    let r = sync(&k);
    assert_eq!(
        (
            r["trays"].clone(),
            r["unseated"].clone(),
            r["failed"].clone()
        ),
        (json!(2), json!(1), json!([]))
    );
    assert!(k.seated(&tray, SEAT_DEPUTY).is_empty());
}

#[test]
fn the_holder_deletes_its_own_absence_and_the_deputy_does_not() {
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "a1", &tray, "2026-11-27", "2026-11-27", Some("e"));
    sync(&k);
    assert!(k.who("h").may("a1", "delete").unwrap());
    assert!(!k.who("e").may("a1", "delete").unwrap());
}

#[test]
fn an_agents_account_with_a_label_as_purpose_stands_in() {
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    agent(&k, "e", Some("Posteingang"));
    put_absence(&k, "a1", &tray, "2026-11-27", "2026-11-27", Some("e"));
    assert_eq!(sync(&k)["seated"], 1);
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e"]);
}

// ---------- kernel 0.13.0-beta.7: invited agents, passed-over deputies, protected objects ----------

#[test]
fn an_invited_agent_deletes_no_absence() {
    let k = absent_world();
    delegated(&k, "n");
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "later", &tray, "2026-12-01", "2026-12-05", Some("e"));
    put_absence(&k, "now", &tray, "2026-11-27", "2026-11-28", Some("e"));
    sync(&k);
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e"]);
    // a future and a running absence alike: refused up front, not by the kernel's seat check
    for id in ["later", "now"] {
        let params = json!({ "phase": "after", "on": "delete", "type": ABSENCE, "id": id });
        assert_eq!(
            err_id(k.hook("n", "onAbsence", &params)),
            "tasks.deputy_by_agent",
            "{id}"
        );
    }
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e"]);
    // the holder still deletes its own absence
    let params = json!({ "phase": "after", "on": "delete", "type": ABSENCE, "id": "later" });
    assert!(k.hook("h", "onAbsence", &params).is_ok());
}

#[test]
fn sync_deputies_names_the_deputies_it_passes_over() {
    let k = absent_world();
    delegated(&k, "n");
    deactivate(&k, "m");
    let (tray, _) = k.trays_of("h");
    for (id, deputy) in [
        ("a1", "gone"),
        ("a2", "g"),
        ("a3", "h"),
        ("a4", "n"),
        ("a5", "m"),
        ("a6", "t"),
        ("a7", "e"),
    ] {
        put_absence(&k, id, &tray, "2026-11-27", "2026-11-27", Some(deputy));
    }
    let r = sync(&k);
    assert_eq!(r["seated"], 1);
    assert_eq!(k.seated(&tray, SEAT_DEPUTY), ["e"]);
    let named = |absence: &str, deputy: &str, reason: &str| json!({ "room": tray, "absence": absence, "deputy": deputy, "reason": reason });
    assert_eq!(
        r["passedOver"],
        json!([
            named("a1", "gone", "unknown"),
            named("a2", "g", "group"),
            named("a3", "h", "holder"),
            named("a4", "n", "delegated"),
            named("a5", "m", "deactivated"),
            named("a6", "t", "not_account"),
        ])
    );
    assert!(r.get("passedOverCount").is_none());
    // nothing passed over: an empty list
    let k = absent_world();
    assert_eq!(sync(&k)["passedOver"], json!([]));
    // capped like the other lists
    let k = absent_world();
    let (tray, _) = k.trays_of("h");
    for i in 0..REPORT_MAX + 10 {
        put_absence(
            &k,
            &format!("b{i:03}"),
            &tray,
            "2026-11-27",
            "2026-11-27",
            Some("gone"),
        );
    }
    let r = sync(&k);
    assert_eq!(r["passedOver"].as_array().unwrap().len(), REPORT_MAX);
    assert_eq!(r["passedOverCount"], REPORT_MAX + 10);
}

#[test]
fn the_end_check_does_not_tell_a_person_why_a_deputy_it_cannot_read_is_refused() {
    let mut k = absent_world();
    k.hidden.entry("h").or_default().insert("e".to_string());
    let (tray, _) = k.trays_of("h");
    put_absence(&k, "a", &tray, "2026-11-27", "2026-11-30", Some("e"));
    // switched off after the write (inside an explicit transaction, say): the end of the order
    // refuses it without naming why
    deactivate(&k, "e");
    let e = err(check_absence_entry(&k, "a", "h"));
    assert_eq!(
        (e["error_id"].clone(), e["params"]["reason"].clone()),
        (json!("tasks.deputy_invalid"), json!("unknown"))
    );
    // naming itself is told as such
    put_absence(&k, "s", &tray, "2026-11-27", "2026-11-30", Some("h"));
    assert_eq!(
        err(check_absence_entry(&k, "s", "h"))["params"]["reason"],
        "holder"
    );
}

#[test]
fn escalation_skips_a_protected_task_without_a_transaction() {
    let k = three_overdue();
    k.protected
        .borrow_mut()
        .insert("b".into(), "archive".into());
    let r = run_escalate(&k);
    assert_eq!(
        r,
        json!({ "escalated": ["a", "c"],
            "skipped": [{ "id": "b", "reason": "protected", "room": "archive" }],
            "failed": [], "stopped": null })
    );
    assert_eq!(escalation(&k, "b"), Value::Null);
    assert_eq!(k.txs.borrow().len(), 2);
    // once the protection is lifted, the next run escalates it
    k.protected.borrow_mut().clear();
    assert_eq!(run_escalate(&k)["escalated"], json!(["b"]));
}

#[test]
fn a_tree_with_a_protected_task_is_not_frozen() {
    let k = Kernel::with(vec![
        done_task("a", LONG_AGO, None),
        done_task("a1", LONG_AGO, Some("a")),
        done_task("b", LONG_AGO, None),
        done_task("c", LONG_AGO, None),
    ]);
    k.protected.borrow_mut().extend([
        ("a1".into(), "archive".into()),
        ("b".into(), "vault".into()),
    ]);
    let r = run_freeze(&k);
    assert_eq!(r["frozen"], json!(["c"]));
    assert_eq!(
        sorted(&r["skipped"]),
        sorted(&json!([
            { "id": "a", "reason": "protected", "task": "a1", "room": "archive" },
            { "id": "b", "reason": "protected", "room": "vault" },
        ]))
    );
    assert_eq!(r["failed"], json!([]));
    assert!(!is_frozen_in(&k, "a") && !is_frozen_in(&k, "b"));
    k.protected.borrow_mut().clear();
    assert_eq!(sorted(&run_freeze(&k)["frozen"]), json!(["a", "b"]));
}

#[test]
fn a_protected_template_holds_its_series_without_failing() {
    let k = started();
    k.who("worker")
        .order(&json!([{ "op": "update", "id": "t1", "types": { TASK: { "status": "done" } } }]))
        .unwrap();
    k.protected
        .borrow_mut()
        .insert("t1".into(), "archive".into());
    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(
        r,
        json!({ "series": "t1", "changed": false, "next": null, "pending": true,
            "reason": "protected", "room": "archive" })
    );
    assert!(k.occurrences("t1").is_empty());
    assert_eq!(k.generators_of("t1").len(), 1);
    k.protected.borrow_mut().clear();
    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(r["changed"], true, "{r}");
    assert_eq!(k.occurrences("t1").len(), 1);
}

#[test]
fn marking_open_tasks_passes_over_a_protected_task_and_reports_it() {
    let k = Kernel::with(vec![
        legacy(task_view("a", json!({ "subject": "s", "status": "open" }))),
        legacy(task_view("b", json!({ "subject": "s", "status": "open" }))),
    ]);
    k.protected
        .borrow_mut()
        .insert("a".into(), "archive".into());
    // as the kernel runs it: a refused attach would fail the whole section
    let r = k
        .hook(SYSTEM, "markOpenTasks", &upgrade_from("0.7.0-alpha.12"))
        .unwrap();
    assert_eq!(r["marked"], json!(["b"]));
    assert_eq!(r["protected"], json!([{ "id": "a", "room": "archive" }]));
    assert_eq!(r["failed"], json!([]));
    assert_eq!(
        r["report"],
        json!({ "marked": 1, "failed": 0, "frozen": 0,
            "protected": [{ "id": "a", "room": "archive" }] })
    );
    assert!(part(&k.obj("a"), OPEN).is_none());
    assert!(part(&k.obj("b"), OPEN).is_some());
}

#[test]
fn the_report_of_a_hook_in_sections_carries_the_totals() {
    let objects: Vec<Value> = (0..30)
        .map(|i| {
            legacy(task_view(
                &format!("t{i:03}"),
                json!({ "subject": "s", "status": "open" }),
            ))
        })
        .collect();
    let k = Kernel::with(objects);
    k.protected.borrow_mut().extend([
        ("t005".into(), "archive".into()),
        ("t025".into(), "archive".into()),
    ]);
    let answers = run_sections(&k, "markOpenTasks", &upgrade_from("0.7.0-alpha.12"));
    assert!(answers.len() >= 3, "{answers:?}");
    for a in &answers[..answers.len() - 1] {
        assert!(a.get("report").is_none(), "{a}");
        assert!(a["state"]["report"].is_object(), "{a}");
    }
    let report = &answers.last().unwrap()["report"];
    assert_eq!(report["marked"], 28);
    assert_eq!(
        report["protected"],
        json!([{ "id": "t005", "room": "archive" }, { "id": "t025", "room": "archive" }])
    );
    assert!(report.get("protectedCount").is_none());
}

#[test]
fn unlinking_role_series_passes_over_a_protected_task_also_in_the_open_order() {
    for refuse_tx in [false, true] {
        // a link at `occurrences` is written at the occurrence: a protected template loses it
        let mut k = role_series_stock(3);
        k.refuse_tx_hooks = refuse_tx;
        k.protected
            .borrow_mut()
            .insert("r001".into(), "archive".into());
        let a = k
            .hook(SYSTEM, "unlinkRoleSeries", &upgrade_from("0.7.0-alpha.9"))
            .unwrap();
        assert!(a.get("more").is_none(), "{a}");
        assert_eq!(a["unlinked"].as_array().unwrap().len(), 3, "{a}");
        assert!(a.get("protected").is_none(), "{a}");
        assert_eq!(still_linked(&k), 0);
        // a protected occurrence keeps its link, and the template its end
        let mut k = role_series_stock(3);
        k.refuse_tx_hooks = refuse_tx;
        {
            let mut objects = k.objects.borrow_mut();
            objects.get_mut("r001").unwrap()["references"]["occurrences"] = json!(["o1"]);
            let mut o = task_view("o1", json!({ "subject": "s", "status": "open" }));
            o["references"] = json!({ "series": ["r001"] });
            objects.insert("o1".into(), o);
        }
        k.protected
            .borrow_mut()
            .insert("o1".into(), "archive".into());
        let a = k
            .hook(SYSTEM, "unlinkRoleSeries", &upgrade_from("0.7.0-alpha.9"))
            .unwrap();
        assert!(a.get("more").is_none(), "{a}");
        assert_eq!(
            a["unlinked"],
            json!([{ "id": "r000", "ends": ["occurrences"] }, { "id": "r002", "ends": ["occurrences"] }]),
            "{refuse_tx}"
        );
        assert_eq!(
            a["protected"],
            json!([{ "id": "r001", "end": "occurrences", "task": "o1", "room": "archive" }])
        );
        assert_eq!(a["report"]["unlinked"], 2);
        assert_eq!(still_linked(&k), 1);
    }
}

#[test]
fn a_protected_task_keeps_the_links_written_at_it_and_loses_the_others() {
    // `series` is written at the task, `occurrences` at the other task
    let r = attached(
        "r",
        "backup:Run",
        json!({ "subject": "s", "status": "open", "role": "backup:operator" }),
        json!({ "occurrences": ["x"], "series": ["y"] }),
    );
    let k = Kernel::with(vec![r]);
    k.protected
        .borrow_mut()
        .insert("r".into(), "archive".into());
    let a = k
        .hook(SYSTEM, "unlinkRoleSeries", &upgrade_from("0.7.0-alpha.9"))
        .unwrap();
    assert_eq!(
        a["unlinked"],
        json!([{ "id": "r", "ends": ["occurrences"] }]),
        "{a}"
    );
    assert_eq!(
        a["protected"],
        json!([{ "id": "r", "end": "series", "room": "archive" }])
    );
    assert_eq!(k.obj("r")["references"]["series"], json!(["y"]));
    assert_eq!(still_linked(&k), 0);
    // the kernel (as the mock) refuses the unlink at the datum end, not at the lookup end
    let h = k.handle(SYSTEM, declared("unlinkRoleSeries"));
    let e = h
        .order(&json!([{ "op": "unlink", "id": "r", "end": "series" }]))
        .unwrap_err();
    assert!(e.contains("room.protected"), "{e}");
}

#[test]
fn the_upgrade_migration_passes_over_a_protected_task_and_reports_it_once() {
    let k = escalated_stock(3);
    k.protected
        .borrow_mut()
        .insert("e001".into(), "archive".into());
    let answers = run_sections(&k, "migrateEscalations", &upgrade_from("0.7.0"));
    let last = answers.last().unwrap();
    assert!(last.get("more").is_none(), "{last}");
    assert_eq!(
        answers[1]["migration"]["protected"],
        json!([{ "id": "e001", "room": "archive" }])
    );
    assert_eq!(last["report"]["migrated"], 2);
    assert_eq!(
        last["report"]["protected"],
        json!([{ "id": "e001", "room": "archive" }])
    );
    assert_eq!(legacy_count(&k), 1);
    // the hourly run converts it once the protection is lifted
    k.protected.borrow_mut().clear();
    assert_eq!(run_escalate(&k)["migration"]["migrated"], 1);
    assert_eq!(legacy_count(&k), 0);
}

#[test]
fn setting_up_trays_passes_over_a_protected_holder_and_the_repair_catches_up() {
    let k = holders_with_one_task(3);
    k.protected
        .borrow_mut()
        .insert("p01".into(), "archive".into());
    let r = k
        .hook(
            SYSTEM,
            "setUpTrays",
            &json!({ "on": "activate", "module": "tasks", "version": "0.6.0" }),
        )
        .unwrap();
    assert!(r.get("more").is_none(), "{r}");
    assert_eq!(
        r["protected"],
        json!([{ "holder": "p01", "room": "archive" }])
    );
    assert_eq!(r["report"]["trays"], 2);
    assert_eq!(
        r["report"]["protected"],
        json!([{ "holder": "p01", "room": "archive" }])
    );
    assert!(part(&k.obj("p01"), TRAY).is_none());
    // an assignment meanwhile goes through without a tray
    let link = json!({ "phase": "after", "on": "link", "type": TASK, "id": "t01",
        "end": "assignees", "other": "p01" });
    assert_eq!(
        k.hook("worker", "ensureTray", &link).unwrap(),
        json!({ "tray": "none" })
    );
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["created"], 0);
    assert_eq!(
        r["protected"],
        json!([{ "holder": "p01", "room": "archive" }])
    );
    k.protected.borrow_mut().clear();
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["created"], 1);
    assert!(part(&k.obj("p01"), TRAY).is_some());
}

#[test]
fn the_repair_marks_open_tasks_and_unlinks_role_series_the_hooks_passed_over() {
    let k = role_series_stock(2);
    k.objects.borrow_mut().extend([
        (
            "a".to_string(),
            legacy(task_view("a", json!({ "subject": "s", "status": "open" }))),
        ),
        (
            "p".to_string(),
            legacy(task_view("p", json!({ "subject": "s", "status": "open" }))),
        ),
        (
            "d".to_string(),
            legacy(task_view("d", json!({ "subject": "s", "status": "done" }))),
        ),
    ]);
    k.objects.borrow_mut().get_mut("r001").unwrap()["references"]["series"] = json!(["y"]);
    k.protected.borrow_mut().extend([
        ("p".into(), "archive".into()),
        ("r001".into(), "archive".into()),
    ]);
    let h = k.handle(SYSTEM, declared("repairTrays"));
    let r = k.atomic(|| Ok(repair_tasks(&h))).unwrap();
    // the protected r001 loses its link at `occurrences` (written at the occurrence), not `series`
    assert_eq!(
        r,
        json!({ "scanned": 4, "marked": 1, "unlinked": 2, "truncated": false, "failed": [],
            "window": 0, "windows": 1,
            "protected": [{ "id": "p", "room": "archive" },
                { "id": "r001", "end": "series", "room": "archive" }] })
    );
    assert!(part(&k.obj("a"), OPEN).is_some());
    assert!(part(&k.obj("d"), OPEN).is_none());
    assert_eq!(still_linked(&k), 0);
    assert_eq!(k.obj("r001")["references"]["series"], json!(["y"]));
    // each task in a transaction of its own; again: nothing to do
    assert_eq!(k.txs_in("committed"), 3);
    let r = k.atomic(|| Ok(repair_tasks(&h))).unwrap();
    assert_eq!(
        (r["marked"].clone(), r["unlinked"].clone()),
        (json!(0), json!(0))
    );
    // lifted: done the next day
    k.protected.borrow_mut().clear();
    let r = k.atomic(|| Ok(repair_tasks(&h))).unwrap();
    assert_eq!(
        (r["marked"].clone(), r["unlinked"].clone()),
        (json!(1), json!(1))
    );
    assert!(
        k.obj("r001")["references"]["series"]
            .as_array()
            .is_none_or(|a| a.is_empty())
    );
}

#[test]
fn the_repair_of_tasks_keeps_to_its_limits_and_runs_in_the_daily_schedule() {
    let objects: Vec<Value> = (0..REPAIR_TASK_WRITES + 5)
        .map(|i| {
            legacy(task_view(
                &format!("t{i:03}"),
                json!({ "subject": "s", "status": "open" }),
            ))
        })
        .collect();
    let k = Kernel::with(objects);
    let h = k.handle(SYSTEM, declared("repairTrays"));
    let r = k.atomic(|| Ok(repair_tasks(&h))).unwrap();
    assert_eq!(r["marked"], REPAIR_TASK_WRITES);
    assert_eq!(r["truncated"], true);
    // the daily schedule answers the pass as `tasks`
    let k = holders_with_one_task(2);
    {
        let mut objects = k.objects.borrow_mut();
        let t = objects.get_mut("t00").unwrap();
        *t = legacy(t.clone());
    }
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["tasks"]["marked"], 1, "{r}");
    assert!(part(&k.obj("t00"), OPEN).is_some());
}

#[test]
fn the_owner_completing_the_occurrence_of_a_protected_template_gets_pending() {
    let k = started();
    complete(&k.who("owner"), &json!({ "id": "t1" })).unwrap();
    // creating the next one would write `current` at the template
    k.protected
        .borrow_mut()
        .insert("t1".into(), "archive".into());
    let r = complete(&k.who("owner"), &json!({ "id": "new-1" })).unwrap();
    assert_eq!(r["changed"], true, "{r}");
    assert_eq!(r["pending"], true, "{r}");
    assert_eq!(r["reason"], "protected", "{r}");
    assert_eq!(r["room"], "archive", "{r}");
    assert_eq!(k.occurrences("t1"), vec!["new-1"]);
    assert_eq!(k.refs("t1", "current"), json!(["new-1"]));
    // the generator goes on once the protection is lifted
    k.protected.borrow_mut().clear();
    let r = advance(&k.who("owner"), &json!({ "series": "t1" })).unwrap();
    assert_eq!(r["changed"], true, "{r}");
    assert_eq!(k.occurrences("t1").len(), 2);
}

#[test]
fn escalation_moves_its_start_on_past_protected_tasks() {
    let n = 200;
    let tasks: Vec<Value> = (0..n)
        .map(|i| {
            task_view(
                &format!("t{i:03}"),
                json!({ "status": "open", "eligible": true }),
            )
        })
        .collect();
    let mut k = Kernel::with(tasks);
    // the first 150 are protected for good; each takes a read, and a run reads only 80
    for i in 0..150 {
        k.protected
            .borrow_mut()
            .insert(format!("t{i:03}"), "archive".into());
    }
    k.get_ms = 50;
    let midnight = midnight();
    let mut escalated = std::collections::HashSet::new();
    for h in 0..FREEZE_ROTATION {
        *k.today.borrow_mut() = Some(midnight + Duration::hours(h));
        let r = run_escalate(&k);
        for e in r["escalated"].as_array().unwrap() {
            escalated.insert(e.as_str().unwrap().to_string());
        }
    }
    assert_eq!(escalated.len(), 50, "{escalated:?}");
}

#[test]
fn the_repair_of_tasks_goes_through_a_large_stock_in_windows() {
    // ids spread over the id space, as the kernel's random ids are
    let n = 6 * REPAIR_SCAN_MAX / 2;
    let objects: Vec<Value> = (0..n)
        .map(|i| {
            let id = format!(
                "{:08x}-0000-4000-8000-000000000000",
                (i as u64 * 4_294_967_295 / n as u64) as u32 + 1
            );
            opened(task_view(&id, json!({ "subject": "s", "status": "open" })))
        })
        .collect();
    let k = Kernel::with(objects);
    let h = k.handle(SYSTEM, declared("repairTrays"));
    let midnight = midnight();
    let mut seen = 0;
    let mut windows = std::collections::HashSet::new();
    let r0 = k.atomic(|| Ok(repair_tasks(&h))).unwrap();
    let count = r0["windows"].as_u64().unwrap();
    assert!((6..=8).contains(&count), "{r0}");
    for d in 0..count as i64 {
        *k.today.borrow_mut() = Some(midnight + Duration::days(d));
        let r = k.atomic(|| Ok(repair_tasks(&h))).unwrap();
        assert_eq!(r["truncated"], false, "{r}");
        windows.insert(r["window"].as_u64().unwrap());
        seen += r["scanned"].as_u64().unwrap();
    }
    assert_eq!(windows.len() as u64, count);
    assert_eq!(seen as usize, n);
}

#[test]
fn a_refused_query_does_not_fail_the_repair() {
    let mut k = Kernel::with(vec![legacy(task_view(
        "a",
        json!({ "subject": "s", "status": "open" }),
    ))]);
    k.refuse_query = Some(TASK);
    let h = k.handle(SYSTEM, declared("repairTrays"));
    let r = k.atomic(|| Ok(repair_tasks(&h))).unwrap();
    assert_eq!(r["stopped"], "query", "{r}");
    assert_eq!(r["queryFailed"], "query.bad_filter", "{r}");
    assert_eq!(r["scanned"], 0);
}

#[test]
fn trays_in_a_protected_room_are_left_and_named() {
    // `tasks-trays` protected: the upgrade sets up nothing and does not fail
    let k = holders_with_one_task(2);
    let trays = ROOM_TRAYS.to_string();
    k.protected
        .borrow_mut()
        .insert(trays.clone(), trays.clone());
    let r = k
        .hook(
            SYSTEM,
            "setUpTrays",
            &json!({ "on": "activate", "module": "tasks", "version": "0.6.0" }),
        )
        .unwrap();
    assert!(r.get("more").is_none(), "{r}");
    assert_eq!(
        r["protectedRooms"],
        json!([{ "room": trays, "protectedBy": trays }])
    );
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["created"], 0, "{r}");
    assert_eq!(
        r["protectedRooms"],
        json!([{ "room": trays, "protectedBy": trays }])
    );
    let link = json!({ "phase": "after", "on": "link", "type": TASK, "id": "t00",
        "end": "assignees", "other": "p00" });
    assert_eq!(
        k.hook("worker", "ensureTray", &link).unwrap(),
        json!({ "tray": "none" })
    );
    k.protected.borrow_mut().clear();
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["created"], 2, "{r}");
    assert!(r.get("protectedRooms").is_none(), "{r}");
}

#[test]
fn sync_deputies_leaves_a_protected_tray_and_seats_the_others() {
    let k = absent_world();
    k.give_tray("e");
    let (tray_h, _) = k.trays_of("h");
    let (tray_e, _) = k.trays_of("e");
    put_absence(&k, "a1", &tray_h, "2026-11-27", "2026-11-27", Some("e"));
    put_absence(&k, "a2", &tray_e, "2026-11-27", "2026-11-27", Some("m"));
    k.protected
        .borrow_mut()
        .insert(tray_h.clone(), "archive".into());
    let r = sync(&k);
    assert_eq!(
        r["protectedRooms"],
        json!([{ "room": tray_h, "protectedBy": "archive" }]),
        "{r}"
    );
    assert!(k.seated(&tray_h, SEAT_DEPUTY).is_empty());
    assert_eq!(k.seated(&tray_e, SEAT_DEPUTY), ["m"]);
    // lifted: the next run seats the deputy there as well
    k.protected.borrow_mut().clear();
    let r = sync(&k);
    assert!(r.get("protectedRooms").is_none(), "{r}");
    assert_eq!(k.seated(&tray_h, SEAT_DEPUTY), ["e"]);
}

/// `n` legacy open tasks (no marker) with hex ids spread over the id space, in id order.
fn spread_legacy(n: usize) -> (Kernel, Vec<String>) {
    let ids: Vec<String> = (0..n)
        .map(|i| {
            format!(
                "{:08x}-0000-4000-8000-000000000000",
                (i as u64 * 4_294_967_295 / n as u64) as u32 + 1
            )
        })
        .collect();
    let objects = ids
        .iter()
        .map(|id| legacy(task_view(id, json!({ "subject": "s", "status": "open" }))))
        .collect();
    (Kernel::with(objects), ids)
}

#[test]
fn protected_tasks_at_the_start_of_a_window_hold_back_the_rest_for_some_days_only() {
    // more protected tasks at the start than a run reads one by one
    let (k, ids) = spread_legacy(300);
    for id in &ids[..REPAIR_TASK_READS + 20] {
        k.protected
            .borrow_mut()
            .insert(id.clone(), "archive".into());
    }
    let h = k.handle(SYSTEM, declared("repairTrays"));
    let midnight = midnight();
    for d in 0..REPAIR_STARTS as i64 {
        *k.today.borrow_mut() = Some(midnight + Duration::days(d));
        let r = k.atomic(|| Ok(repair_tasks(&h))).unwrap();
        assert_eq!(r["windows"], 1, "{r}");
    }
    for id in &ids[REPAIR_TASK_READS + 20..] {
        assert!(part(&k.obj(id), OPEN).is_some(), "{id}");
    }
}

#[test]
fn a_protected_task_is_named_once_by_the_repair() {
    let q = legacy(attached(
        "q",
        "backup:Run",
        json!({ "subject": "s", "status": "open", "role": "backup:operator" }),
        json!({ "series": ["y"] }),
    ));
    let k = Kernel::with(vec![q]);
    k.protected
        .borrow_mut()
        .insert("q".into(), "archive".into());
    let h = k.handle(SYSTEM, declared("repairTrays"));
    let r = k.atomic(|| Ok(repair_tasks(&h))).unwrap();
    assert_eq!(
        r["protected"],
        json!([{ "id": "q", "end": "series", "room": "archive" }]),
        "{r}"
    );
    assert!(r.get("protectedCount").is_none());
}

#[test]
fn the_repair_gives_trays_to_person_accounts_without_open_tasks() {
    let k = world();
    k.add_holder("pa", false);
    person(&k, "pa");
    k.add_holder("pb", false);
    person(&k, "pb");
    k.give_tray("pb");
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["created"], 1, "{r}");
    assert!(part(&k.obj("pa"), TRAY).is_some());
    assert!(r.get("accounts").is_none(), "{r}");
    assert_eq!(
        k.request(SYSTEM, "repairTrays", &json!({})).unwrap()["created"],
        0
    );
}

#[test]
fn a_slow_listing_of_escalation_candidates_leaves_time_for_the_work() {
    let tasks: Vec<Value> = (0..300)
        .map(|i| {
            task_view(
                &format!("t{i:03}"),
                json!({ "status": "open", "eligible": true }),
            )
        })
        .collect();
    let mut k = Kernel::with(tasks);
    // a page takes a second: the pass lists two pages in its slice and escalates them; listing
    // the third as well would leave nothing of the 4 s for the work
    k.query_ms = 1_000;
    let r = run_escalate(&k);
    assert_eq!(r["escalated"].as_array().unwrap().len(), 200, "{r}");
}

#[test]
fn the_pass_over_person_accounts_stops_at_its_time() {
    let mut k = world();
    for i in 0..300 {
        let id = format!("pa{i:03}");
        k.add_holder(&id, false);
        person(&k, &id);
    }
    // each page of accounts takes a second: the pass stops before the rest of the call needs it
    k.query_ms = 1_000;
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert_eq!(r["accounts"]["truncated"], true, "{r}");
    assert!(r["created"].as_u64().unwrap() < 300, "{r}");
    // without the slow queries one run gives them all (within its budget) or goes on the next day
    k.query_ms = 0;
    let r = k.request(SYSTEM, "repairTrays", &json!({})).unwrap();
    assert!(r["created"].as_u64().unwrap() > 0, "{r}");
}
