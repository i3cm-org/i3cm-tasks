import type { ProfileDef, RightDef, OperationDef, HookDef, ScheduleDef, CarrierDef, FilterDef, PageDef, RoomKindDef } from "@i3cm/lib";

/** Mandatory module: delivered with the base and active in every tenant from its creation. Needs a
 *  kernel with room kinds, seats and folders, one that refuses to seat deactivated accounts, and
 *  one that names the room protecting an object (`protectedBy`), so that the schedules and the
 *  lifecycle hooks pass over write-protected tasks (0.13.0-beta.7). */
export const module = { name: "tasks", requires: ["base"], mandatory: true, version: "0.9.0-alpha.3", minKernel: "0.13.0-beta.7",
  kernelFeatures: ["clone", "blockers", "weak-references", "room-kinds", "seats", "folders", "object-protected-by"] };
/** The work page `main`: the task calendar (template without `data-name` in `ui/tasks.html`), shown
 *  by the frame with its icon. Without `requires`: listed for everyone who sees the module. */
export const pages: PageDef[] = [
  { name: "main", level: "work", title: "Task calendar", titleKey: "tasks-page-main", icon: "tasks.svg" },
];
/** `tasks`: the module's room for tasks. `tasks-trays`: the parent of the trays, the rooms of the
 *  kinds `tasks:tray` and `tasks:watch` the module keeps per rights holder; not below `tasks`, so
 *  that rights given at `tasks` do not reach them. */
export const rooms: string[] = ["tasks", "tasks-trays"];
/** The module's colour: it starts at entry 1 of the colour set the modules share. */
export const color = { start: 1 };
/** A right as the kernel is to read it: `place`, `remove`, `delete` and `freeze` may leave out
 *  `types` and are then rights on the room alone, for every object in it. Not there yet: the
 *  library's `RightDef` and the kernel with room kinds and seats still require `types`, and that
 *  kernel refuses to load a module part with a right without them. Until it reads them, these rights
 *  name every type (`types: ["*"]`). */
type RoomRightDef = Omit<RightDef, "types"> & { types?: string[] };
/** A profile whose rights may be rights on the room alone (see `RoomRightDef`). */
type RoomProfileDef = Omit<ProfileDef, "rights"> & { rights: RoomRightDef[] };
/**
 * Profiles carry no conditions and no minus rights (the kernel refuses both). Rights at `root` cover
 * every room. Workers neither place nor remove tasks: rooms are not moved by hand. The marker
 * `tasks:Open` and the record `tasks:Escalation` are read and written (as part of writing the whole
 * object) by whoever works on tasks; only the module's account attaches them. `write` on the record
 * is there for `may(id, "write")`, which asks every type of the object; `onTaskStep` refuses an
 * update of the record by anyone but the module's account.
 *
 * Deleting is a right on the room alone: who may delete at a room deletes every object in it, also
 * another module's object that carries a task (limited only by `onTaskDelete`: an open task the
 * deleter cannot see holds its object back). Workers get it only at the module's room `tasks`,
 * never at `tasks-trays`: the trays hold whole objects of other modules with an assigned task. The
 * module's account gets `delete` and `freeze` on the room at `tasks` and `tasks-trays`; its code
 * deletes there only expired absences, empty trays and objects that carry nothing but an absence,
 * and freezes only whole closed trees of tasks. Detaching a type still needs `delete` on that
 * type: workers keep it on the module's types at `tasks`, the module's account on the marker and
 * the record at `root` (it attaches and detaches them at tasks in any room). `read`, `write` and
 * `create` stay at `root`.
 *
 * The profiles of the seats (`assignee`, `absenceOwner`, `escalation`, `deputy`) name no room: they
 * act at the room of the seat. They remain ordinary profiles that an administrator may also assign
 * at a room; who holds one that way has its rights but sits on no seat. `absenceOffice` and
 * `absenceReader` name no room either: assigned at `tasks-trays` they reach every tray, at one tray
 * only that one.
 */
export const profiles: RoomProfileDef[] = [
  { name: "reader", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "root" } ] },
  { name: "worker", includes: ["tasks:reader"], rights: [
    { sign: "+", art: ["write", "create"], types: ["tasks:Task", "tasks:Deadline"], room: "root" },
    { sign: "+", art: ["write"], types: ["tasks:Open", "tasks:Escalation"], room: "root" },
    { sign: "+", art: ["delete"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"], room: "tasks" },
    { sign: "+", art: ["delete"], types: ["*"], room: "tasks" } ] },
  /** Seat `holder` of a task tray: reads and writes the tasks assigned to the holder. */
  { name: "assignee", rights: [
    { sign: "+", art: ["read", "write"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"] } ] },
  /** Seat `holder` of a task tray: the holder's own absences, deleting them included (the deputy
   *  goes at once). */
  { name: "absenceOwner", rights: [
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["tasks:Absence"] } ] },
  /** Seat `holder` of a watch room: reads the tasks that may be escalated to the holder. */
  { name: "escalation", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation"] } ] },
  /** Seat `deputy` of a task tray, while an absence of the holder runs: reads the tray. */
  { name: "deputy", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Task", "tasks:Deadline", "tasks:Open", "tasks:Escalation", "tasks:Absence"] } ] },
  /** Office and administration: write the absences of others (assigned at `tasks-trays` or a tray). */
  { name: "absenceOffice", rights: [
    { sign: "+", art: ["read", "create", "write"], types: ["tasks:Absence"] } ] },
  /** Who may see the absences of others (assigned at `tasks-trays` or a tray). */
  { name: "absenceReader", rights: [
    { sign: "+", art: ["read"], types: ["tasks:Absence"] } ] },
  /** Only for the module's account: what the worker may, reading carriers to escalate to them,
   *  reading which module a carrier belongs to (`base:Registered`), so that only a module's carrier
   *  sets the role of its objects, attaching and detaching the marker `tasks:Open` and the record
   *  `tasks:Escalation`, attaching `tasks:Tray` to accounts and groups and linking its rooms,
   *  creating the rooms of the trays (a task tray is a folder as well) and seating their holders
   *  and deputies (`grant` on `base:GroupMembership`, within the rights of the seats' profiles,
   *  which it holds itself), placing objects of any type at `tasks-trays` for the placement rules,
   *  the absences in the trays, and deleting and freezing at the module's rooms (see above). */
  { name: "system", includes: ["tasks:worker"], rights: [
    { sign: "+", art: ["read"], types: ["base:Carrier", "base:Registered"], room: "root" },
    { sign: "+", art: ["read"], types: ["base:Account", "base:PersonAccount", "base:AgentAccount", "base:DroneAccount", "base:Group", "base:Delegation"], room: "root" },
    { sign: "+", art: ["create", "delete"], types: ["tasks:Open", "tasks:Escalation"], room: "root" },
    { sign: "+", art: ["read", "write", "create", "delete"], types: ["tasks:Tray"], room: "root" },
    { sign: "+", art: ["read"], types: ["tasks:Absence"], room: "root" },
    { sign: "+", art: ["read", "create"], types: ["base:Room", "base:Folder"], room: "tasks-trays" },
    { sign: "+", art: ["place"], types: ["*"], room: "tasks-trays" },
    { sign: "+", art: ["grant"], types: ["base:GroupMembership"], room: "tasks-trays" },
    { sign: "+", art: ["read", "create", "write"], types: ["tasks:Absence"], room: "tasks-trays" },
    { sign: "+", art: ["delete", "freeze"], types: ["*"], room: "tasks" },
    { sign: "+", art: ["delete", "freeze"], types: ["*"], room: "tasks-trays" } ] },
];
/**
 * The trays. `tray`: the room of the tasks assigned to a rights holder, a folder at once, with the
 * seats `holder` (the holder: reads and writes the tasks, writes its own absences) and `deputy` (the
 * deputies of its running absences: read only). `watch`: the room of the tasks that may be
 * escalated to the holder, read only for its seat `holder`. Only the module's account seats, from
 * its code; the administrator seats nobody here.
 */
export const roomKinds: RoomKindDef[] = [
  { name: "tray", title: { de: "Aufgabenfach", en: "Task tray" },
    serves: { type: "tasks:Tray", via: "taskRoom" }, folder: true,
    seats: [
      { name: "holder", title: { de: "Inhaber", en: "Holder" }, profiles: ["assignee", "absenceOwner"], fill: "operation" },
      { name: "deputy", title: { de: "Vertretung", en: "Deputy" }, profiles: ["deputy"], fill: "operation" } ] },
  { name: "watch", title: { de: "Beobachtung", en: "Watch" },
    serves: { type: "tasks:Tray", via: "watchRoom" },
    seats: [ { name: "holder", title: { de: "Inhaber", en: "Holder" }, profiles: ["escalation"], fill: "operation" } ] },
];
/** A placement rule as the kernel declares it (`docs/developer/modules.md`, "Placement rules");
 *  the library does not type it. */
interface PlacementDef { name: string; type: string; on: string; is?: string[]; action: "place" | "reparent"; target: string; room?: string; leave?: string; fallback?: string }
/**
 * The kernel places a task (the whole object it is attached to, with its subtasks as parts) into
 * the task tray of each assignee and the watch room of each escalation target, and takes the
 * placement back when the holder leaves `assignees` or `escalateTo`. A holder without a tray is
 * passed over; the kernel places its tasks once the tray's room is linked. The second step names an
 * end of the facet `tasks:Tray`, not of `base:Carrier` that `assignees` and `escalateTo` point at:
 * the module needs a kernel that resolves a step's second end on the facets of the type it reaches.
 */
export const placements: PlacementDef[] = [
  { name: "tray", type: "tasks:Task", on: "assignees", action: "place", target: "assignees.taskRoom", fallback: "@tasks" },
  { name: "watch", type: "tasks:Task", on: "escalateTo", action: "place", target: "escalateTo.watchRoom", fallback: "@tasks" },
];
/** The module's own account: escalates, freezes closed trees of tasks, keeps the trays and seats
 *  their holders and deputies. */
export const carriers: CarrierDef[] = [ { name: "system", profiles: ["system"] } ];
/** `seriesRoot`: templates of series, tasks with a recurrence rule (occurrences carry none). */
export const filters: Record<string, FilterDef> = {
  seriesRoot: { type: "tasks:Task", where: "recurrence.exists()" },
  /** Tasks that are not closed (neither done nor cancelled). */
  open: { type: "tasks:Task", where: "status != 'done' and status != 'cancelled'" },
  /** Candidates of `freezeClosed`: top tasks (no parent) without a role, closed at least 30 days
   *  ago (a task created closed counts from its creation), not frozen. A named filter, because a
   *  query may follow the reference end `parent` only through a named filter alone. */
  freezeCandidates: { type: "tasks:Task", where: "parent.empty() and role.empty() and (status = 'done' or status = 'cancelled') and (doneAt <= now() - 30 days or (doneAt.empty() and _createdAt <= now() - 30 days)) and _frozen = false" },
  /** Open tasks that name an assignee or an escalation target: whose holders the lifecycle hooks and
   *  the daily repair give a tray. A named filter, because a query may follow the reference ends
   *  only through a named filter alone. */
  held: { type: "tasks:Task", where: "status != 'done' and status != 'cancelled' and (assignees.exists() or escalateTo.exists())" },
};
/**
 * Code in ops/. `complete` marks a task done. The object hook `onTaskStep` runs after every step of
 * a task (create, update, attaching or detaching any type of its object, linking it under a parent
 * or a subtask under it): it checks what depends on the step (who sets the role, who attaches or
 * detaches the task at another module's object, that a task with a role is not closed, no subtasks
 * at another module's object) and writes the step's consequences: `doneAt`, `waitingFor`, the
 * marker `tasks:Open`, and the next occurrence of a series when its current one is closed (the
 * owner of the generator gets it at once, unless the task carries a deadline). For a clone (the
 * kernel runs the create hooks with `clonedFrom` for the clone and each cloned subtask) it opens
 * the copy: a closed or started task is set back to `open`. The transaction hook
 * `checkTasks` checks the rules on the end state of each order, reading only. A template entering
 * `@seriesRoot` gets a generator in the identity of whoever set the rule (`onSeriesStart`), which
 * runs `advance` hourly: it creates the next occurrence once the current one is closed (done or
 * cancelled). Leaving `@seriesRoot` removes the generator (`onSeriesEnd`). `adoptSeries` lets
 * someone take over a series. `escalate` escalates overdue tasks and deadlines against us whose
 * reminder date has come, each in a transaction of its own: it attaches `tasks:Escalation` and adds
 * `escalateTo` to the assignees. Before that it turns tasks an earlier version escalated
 * (`escalatedAt`) into the new form, in sections of one transaction each. `freezeClosed` freezes
 * every whole tree of tasks closed for 30 days, each in a transaction of its own. The trays: see
 * the operations below and `roomKinds`; the kernel's placement rules fill them. `onTaskDelete`
 * refuses deleting an object with an open task the deleter cannot see, and dissolves a series whose
 * template is deleted: it unlinks `series` at the occurrences, with the deleter's rights.
 */
export const operations: OperationDef[] = [
  { name: "complete" }, { name: "advance" }, { name: "adoptSeries" },
  { name: "onTaskStep", hookOnly: true, impersonates: ["system"] }, { name: "checkTasks", hookOnly: true },
  { name: "onSeriesStart", hookOnly: true }, { name: "onSeriesEnd", hookOnly: true },
  /** The schedule's operation: it refuses any identity but the module's account. It impersonates
   *  the account only to tell whether it already runs as it. */
  { name: "escalate", impersonates: ["system"] },
  /** The hourly schedule's operation: like `escalate`, it refuses any identity but the module's
   *  account and impersonates it only to tell whether it already runs as it. */
  { name: "freezeClosed", impersonates: ["system"] },
  /** Before a delete it reads the object and the deleter's account also as the module's account
   *  (whose types the object carries, whose carrier deletes); after a template is deleted it asks
   *  the kernel's `blockers` as the module's account to find the occurrences. It writes only in
   *  the deleter's identity. */
  { name: "onTaskDelete", hookOnly: true, impersonates: ["system"] },
  { name: "unlinkRoleSeries", hookOnly: true },
  { name: "markOpenTasks", hookOnly: true },
  { name: "migrateEscalations", hookOnly: true },
  /** After a link of `assignees` or `escalateTo`: gives the holder (a group, an agent, an account
   *  that has none yet) its trays as the module's account. */
  { name: "ensureTray", hookOnly: true, impersonates: ["system"] },
  /** After a person account is created (also attached to an existing person): its trays. */
  { name: "trayForAccount", hookOnly: true, impersonates: ["system"] },
  /** Lifecycle, as the carrier: trays for every person account and for the holders of open tasks. */
  { name: "setUpTrays", hookOnly: true },
  /** After an absence is created or updated (and, as far as it can still be read, deleted):
   *  seats the deputies of the running absences of its tray, as the module's account. */
  { name: "onAbsence", hookOnly: true, impersonates: ["system"] },
  /** The hourly schedule's operation: seats and unseats the deputies of every tray with an absence
   *  that has begun, one order per tray in the open order (seats cannot be written in a
   *  transaction); it refuses any identity but the module's account and impersonates it only to
   *  tell whether it already runs as it. */
  { name: "syncDeputies", impersonates: ["system"] },
  /** The daily schedule's operation, as the module's account: trays for holders that miss one,
   *  deletes absences 30 days after their end, and the trays of holders that no longer exist. It
   *  refuses any identity but the module's account and impersonates it only to tell whether it
   *  already runs as it. */
  { name: "repairTrays", impersonates: ["system"] },
];
/** `onTaskStep` runs after each step: `create` (also attaching `tasks:Task` and cloning a task, for
 *  which the kernel runs the create hooks), `update`, `attach` and `detach` of any type of a task's object (so also
 *  detaching `tasks:Task`, and the marker it writes itself, which finds nothing left to do), and
 *  links at `parent` and `subtasks`. `checkTasks` runs once at the end of every order that changes
 *  tasks, on the end state, as the module's account. */
export const hooks: HookDef[] = [
  { type: "tasks:Task", on: "create", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "update", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "attach", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "detach", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "link", end: "parent", phase: "after", op: "onTaskStep" },
  { type: "tasks:Task", on: "link", end: "subtasks", phase: "after", op: "onTaskStep" },
  /** Before an update and a detach, on the state before them: a role of another module is changed
   *  or cleared, and its task detached, only by that module's carrier, whatever types of the object
   *  the writer may read; `escalatedAt` is set only to the value it has. */
  { type: "tasks:Task", on: "update", phase: "before", op: "onTaskStep" },
  { type: "tasks:Task", on: "detach", phase: "before", op: "onTaskStep" },
  /** Before a link at `parent` and `subtasks`, on the state before it: an existing task is not hung
   *  under a parent the identity may delete while it may not delete the task itself (a part goes
   *  with its whole, without a delete hook of its own). */
  { type: "tasks:Task", on: "link", end: "parent", phase: "before", op: "onTaskStep" },
  { type: "tasks:Task", on: "link", end: "subtasks", phase: "before", op: "onTaskStep" },
  { type: "tasks:Task", phase: "transaction", on: ["create", "update", "attach", "detach", "link", "part"], op: "checkTasks" },
  /** Before deleting an object that carries a task: an open task the deleter cannot see holds its
   *  object back; otherwise who may delete at a room deletes the object as a whole. After a
   *  task is deleted, in the identity of the order: deleting a template unlinks `series` at the
   *  occurrences the deleter may write, so the series dissolves. */
  { type: "tasks:Task", on: "delete", phase: "before", op: "onTaskDelete" },
  { type: "tasks:Task", on: "delete", phase: "after", op: "onTaskDelete" },
  { filter: "@seriesRoot", on: "enter", op: "onSeriesStart" },
  { filter: "@seriesRoot", on: "leave", op: "onSeriesEnd" },
  /** Lifecycle, as the carrier: removes series links of tasks with a role that versions before
   *  0.7.0-alpha.10 let someone write (in sections; an upgrade from 0.7.0-alpha.11 on ends at once),
   *  one transaction of its own per task, or in the section's order on a kernel that refuses such
   *  transactions in a lifecycle hook. */
  { on: "activate", op: "unlinkRoleSeries" },
  { on: "upgrade", op: "unlinkRoleSeries" },
  /** Lifecycle, as the carrier: attaches the marker tasks:Open to open tasks and tasks with a role
   *  of versions before 0.8.0-alpha.1 (in sections; an upgrade from 0.8.0-alpha.1 on ends at once). */
  { on: "activate", op: "markOpenTasks" },
  { on: "upgrade", op: "markOpenTasks" },
  /** Lifecycle, as the carrier, in sections: trays for every person account and for the holders
   *  of open tasks (groups and agents included). The kernel then places the tasks itself. */
  { on: "activate", op: "setUpTrays" },
  { on: "upgrade", op: "setUpTrays" },
  /** Lifecycle, as the carrier, last: turns escalatedAt of earlier versions into tasks:Escalation in
   *  transactions of a few hundred tasks, within a time budget; what it leaves (also everything on a
   *  kernel that refuses the module's transactions in a lifecycle hook) the hourly escalate does. */
  { on: "activate", op: "migrateEscalations" },
  { on: "upgrade", op: "migrateEscalations" },
  /** A holder's trays: at its first link as an assignee or an escalation target (in the identity of
   *  the order; the operation acts as the module's account), and for every person account when it
   *  is created. A failure refuses the order, the link or the account with it. Linking a task
   *  room is what lets the kernel's placement rules put the holder's tasks into it. */
  { type: "tasks:Task", on: "link", end: "assignees", phase: "after", op: "ensureTray" },
  { type: "tasks:Task", on: "link", end: "escalateTo", phase: "after", op: "ensureTray" },
  { type: "base:PersonAccount", on: "create", phase: "after", op: "trayForAccount" },
  /** An absence written: the deputies of its tray follow at once. The data rules of absences
   *  (where they lie, who may be a deputy, no deputy set by an invited agent) are checked at the end
   *  of the order. */
  { type: "tasks:Absence", on: "create", phase: "after", op: "onAbsence" },
  { type: "tasks:Absence", on: "update", phase: "after", op: "onAbsence" },
  { type: "tasks:Absence", on: "delete", phase: "after", op: "onAbsence" },
  { type: "tasks:Absence", phase: "transaction", on: ["create", "update", "attach"], op: "checkTasks" },
];
/** Run as the module's account (`carriers`); `escalate` also turns `escalatedAt` of earlier
 *  versions into `tasks:Escalation`; `freezeClosed` freezes trees of tasks closed for 30 days;
 *  `syncDeputies` seats the deputies of running absences and unseats those of ended ones;
 *  `repairTrays` mends and cleans up the trays and deletes expired absences. */
export const schedules: ScheduleDef[] = [{ op: "escalate", rrule: "FREQ=HOURLY" }, { op: "freezeClosed", rrule: "FREQ=HOURLY" }, { op: "syncDeputies", rrule: "FREQ=HOURLY" }, { op: "repairTrays", rrule: "FREQ=DAILY" }];
