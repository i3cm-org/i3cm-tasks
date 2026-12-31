# Types

Source: `i3cm/types/tasks.ts`; named filters in `i3cm/module.ts`. Notation as in the kernel's
[type notation](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/types.md): `?`
marks an optional attribute, `Ref<T, "end">` names the opposite end at `T`, `[]` means 0..n.
Other modules import the types from `@i3cm/tasks` (`i3cm/index.ts`).

## `tasks:Task`

One type for to-dos and tasks. Projects, checklists and series are structure, not types of their
own:

- a **project** is a task with subtasks (`parent` / `subtasks`);
- a **checklist** is an ordered list of subtasks (`@ordered` on `parent`);
- a **series** is a task with a `recurrence` rule (its template) that produces occurrences.

"Overdue" is not a status; it is derived from `due` and the current time (views `overdue`, `due`;
escalation). A task due on a day without a time carries the day in `dueDate` instead; it is
overdue from the next day on, counted in the tenant's time zone (`today()`).

**Closed tasks.** A task ends `done` (completed) or `cancelled` (ended without a result; since
0.7.0-alpha.3). Both close it: it leaves every view of open tasks and the calendar (unless asked
for), is not escalated, gets `doneAt`, and a series goes on with its next occurrence in both
cases. Setting a closed task back to `open`, `in_progress` or `waiting` opens it again and clears
`doneAt`.

**Frozen after 30 days** (since 0.8.0-alpha.3). The hourly schedule `freezeClosed` freezes every
whole tree of tasks (a top task with all its subtasks) once all of it has been closed for 30 days:
counted from `doneAt`, for a task created closed from its creation. From then on the tree can no
longer be reopened or changed; open a new task instead. Left alone: the template and the current
occurrence of a running series (until the series ends), tasks with a `role`, tasks on objects of
another module. A reference from a frozen task (`series`, `current`) holds nothing back from being
deleted; `concerns`, `assignees`, `escalateTo` and `editor` hold nothing back in any case
([weak ends](#reference-ends)). See
[operations](operations.md#freezeclosed).

**Deleting another module's object** (since 0.9.0-alpha.1): the right to delete at the object's room
decides, under the kernel's rule of transition; the module only refuses a delete that would take an
open task the deleter cannot see (`tasks.open_task_hidden`,
[operations](operations.md#ontaskdelete-object-hook)).

**Deleting a template** (since 0.8.0-alpha.3) dissolves its series: `onTaskDelete` unlinks
`series` at every occurrence the deleter may write, in the same order; the occurrences stay as
single tasks ([operations](operations.md#ontaskdelete-object-hook)).

**Cloning** (since 0.8.0-alpha.4, kernel 0.13.0-beta.1 with the feature `clone`). The kernel's
`{"op": "clone", "id": "<task>", "ref": "c", "room": "<room>"}` makes a new task like the source,
with its subtasks at every level cloned along and hanging at the clone. A clone is new work:

- the module opens it and every cloned subtask: a status other than `open` (`in_progress`,
  `waiting`, `done`, `cancelled`) is set to `open`, which also clears `waitingFor`, and the clone
  gets the marker `tasks:Open`;
- not taken over (`@noClone`): `doneAt`, `advancedAt`, `escalatedAt`, the ends `series` and
  `current`, the deadline `tasks:Deadline` (since 0.8.0-alpha.6), the record `tasks:Escalation`,
  the marker `tasks:Open` (attached anew) and trays. A clone carries no deadline: set it again on
  the copy where the copy has one of its own; a weighted deadline belongs to one matter and must not
  stand twice in the deadline book;
- taken over: everything else, among it `subject`, `description`, the dates (`due`, `dueDate`,
  `deferredTo`, `followUpAt`, `plannedAt`; a clone of an overdue task is overdue at once), `origin`,
  `recurrence`, `role`, `assignees`, `escalateTo`, `editor` and `concerns`; the kernel leaves out links to objects the caller cannot read, so a clone
  starts without the assignees and escalation targets its caller cannot see
  ([operations](operations.md#ontaskstep-object-hook));
- a clone of an occurrence is a single task; a clone of a template is the template of a series of
  its own (its rule comes along, its occurrences do not), run by whoever cloned it; a cloned
  template of a series of deadlines runs without deadlines until `tasks:Deadline` is attached to it
  again.

**Search and mixed lists** (since 0.8.0-alpha.5). `tasks:Task` has a default view, so tasks count
in the kernel's search (`GET /v1/search`) and show in its mixed lists with an icon, the subject
as the name and the status as the description:

- full text (`@searchable`): `subject` with weight A (it is the display name as well),
  `description` with C, `waitingFor` with D;
- icon `i3cm/ui/icons/task.svg`, by status `task-waiting.svg`, `task-done.svg` and
  `task-cancelled.svg` (`open` and `in_progress` keep the plain icon);
- views to open a task in: `mine`, `open`, `projects` and `roles`, each only where the view
  would show the task;
- `@iconWeight(0)`, the lowest weight: a task attached to another module's object shows after
  that object's own entry whenever the object's type names a weight above 0 (the kernel's types weigh 100
  to 600); a host type without a weight weighs 0 too, and then the type names decide.
- A closed task (`done`, `cancelled`) offers no view in its entry, unless it is a top-level task
  with subtasks (`projects` shows those in any status); otherwise it opens by its link.

The facets of a task (`tasks:Deadline`, `tasks:Open`, `tasks:Escalation`) and `tasks:Tray` have
no default view: the facets show as part of their task, the tray not at all.

A task attached to another module's object is not cloned with that object: `tasks:Task` carries
`@noClone`, and the kernel leaves the type out when the object also carries a type of another
module without that marker. Every facet that requires `tasks:Task` (`tasks:Deadline`,
`tasks:Open`, `tasks:Escalation`) carries `@noClone` as well, so it goes out with the task; before
0.8.0-alpha.6 the deadline stayed and the clone of such an object failed with 409
`integrity.violated` (`tasks:Deadline requires tasks:Task`). A module that brings a facet of its
own on `tasks:Task` gives it `@noClone` too, or such clones fail the same way. A clone of a subtask hangs at the same parent. Cloning needs the right to create every type taken
over in the target room. The module needs no hook of its own: the kernel runs the create hooks
with `clonedFrom` ([operations](operations.md#ontaskstep-object-hook)).

**Due on a day** (since 0.7.0-alpha.3; without a mirror in `due` since 0.7.0-alpha.4). A task is
due either at a time (`due`) or on a day without a time (`dueDate`, `"2026-12-24"`), never both:
`checkTasks` refuses an order that leaves a task with both (422 `tasks.due_and_due_date`). To turn one into the
other, write the new attribute and `null` for the old one in the same order; the order may pass
through both in between. A task due on a day is
overdue from the next day on in the tenant's time zone. The next occurrence of a series of a task
due on a day is due on a day too (the day, in UTC, of the date the rule gives; the rule counts
from noon UTC of the former day).

The views by due day (`due`, `upcoming`, `overdue`, `escalatedToMe`) and the deadline book group by
`due`; until the kernel can group by either of two attributes, tasks due on a day stand there under
"—" (no value). The filters of the views and escalation, and the calendar, handle both.

**For other modules.**

- List open tasks with the named filter `@tasks:open`, not with `status != 'done'`: `cancelled` is
  closed too, and the filter follows if a closed status is added.
- Read both dates: a task due on a day has no `due`. Overdue is
  `dueDate < today() or due < now()` (a comparison with an absent value is false); due within
  seven days is `(dueDate >= today() and dueDate <= today() + 7 days) or (due >= now() and due <
  today() + 8 days)`.
- Writing `due` on a task due on a day is refused unless the order also clears `dueDate`; a module
  that copies or moves tasks writes whichever of the two the task carries.
- `due.exists()`, and sorting or grouping by `due`, miss tasks due on a day. The answers of
  `complete` and `advance` name `dueDate` instead of `due` for them.
- A module that wrote both under 0.7.0-alpha.3 (`due` at noon UTC of `dueDate`) is refused (422)
  when it writes a date again; write `due: null` along with `dueDate`.

### Attributes

| Attribute | Type | Meaning |
|---|---|---|
| `subject` | `string`, `@indexed` | Subject; also the display name (`tasks-Task-name = { $subject }`) |
| `description?` | `Text<"MD" \| "HTML">` | Description |
| `status` | `Enum<"open" \| "in_progress" \| "waiting" \| "done" \| "cancelled">`, `@indexed` | Status. `done` and `cancelled` close the task (see Closed tasks above); "open" in views means neither of them |
| `due?` | `DateTime`, `@indexed` | When a task is due at a time; for a task with a deadline facet it is the deadline. Not set together with `dueDate` |
| `dueDate?` | `LocalDate`, `@indexed` | The day a task is due on, for a task due on a day without a time (since 0.7.0-alpha.3); for a task with a deadline facet it is the deadline. Not set together with `due` |
| `deferredTo?` | `DateTime`, `@indexed` | Resubmission: the task is put aside until then |
| `followUpAt?` | `DateTime`, `@indexed` | When to follow up on a task that waits for someone else |
| `plannedAt?` | `DateTime`, `@indexed` | Appointment for doing the task |
| `doneAt?` | `DateTime`, `@noClone` | Set when the task is closed (`done` or `cancelled`), cleared when it is opened again. A task created closed gets none; a clone none either |
| `waitingFor?` | `string` | Whom or what the task waits for while its status is `waiting`; cleared when the task waits no more. Writing a new value while the resulting status is not `waiting` is refused (`tasks.waiting_for_needs_waiting`): write `status: "waiting"` in the same step (an empty or blank text counts as `null`) |
| `origin?` | `string` | Where the task came from (a mail, a meeting, a module) |
| `role?` | `string`, `@indexed` | Responsible role of a task another module attaches to an object of its process: a profile name `<ns>:<name>` of that module (since 0.7.0-alpha.1; see [Tasks from other modules](#tasks-from-other-modules)) |
| `recurrence?` | `Recurrence` | RFC 5545 rule of a series, only on its template; only the [supported subset](operations.md#supported-rules) is accepted |
| `advancedAt?` | `DateTime`, `@indexed`, `@noClone` | On an occurrence: when the next occurrence was created after it, or the series ended with it. Guards against creating the next one twice |
| `escalatedAt?` | `DateTime`, `@indexed`, `@noClone` | When a version before 0.8.0-alpha.2 escalated the task. Since then an escalation is recorded in [`tasks:Escalation`](#tasksescalation); the schedule `escalate` turns the value into that facet and clears it ([operations](operations.md#escalate)). A frozen task keeps it for good. Either form counts as escalated. It can only be cleared (`tasks.escalated_at_reserved`) |

`doneAt` and `advancedAt` are written by the module's code; they are ordinary attributes and can be
written by anyone with write on the task. `escalatedAt` is no longer written by the module.

### Reference ends

| End at `Task` | Target | Opposite end at target | Cardinality here | Meaning |
|---|---|---|---|---|
| `assignees` | `base:Carrier` | `assignedTasks` | 0..n | Who is responsible: persons, groups, agent accounts. Drives the view `mine` and the profile `tasks:assignee`. `@weak` |
| `editor` | `base:Person` | `taskEdits` | 0..1 | The person working on the task. `@weak` |
| `parent` | `tasks:Task` | `subtasks` | 0..1 | The task this one is a subtask of. `@partOf`: subtasks follow their parent (same room, deleted with it). `@ordered`: the order of `subtasks` is kept (checklists) |
| `series` | `tasks:Task` | `occurrences` | 0..1 | On an occurrence: the template of its series. `@noClone`: a clone of an occurrence is a single task |
| `current` | `tasks:Task` | `currentOf` | 0..1 | On a template: its latest occurrence (empty while the template is the only one). `@noClone`: a clone of a template starts a series of its own |
| `concerns` | any object (`AnyObject`) | `relatedTasks` | 0..n | Objects the task is about (a document, a customer, a mail). `@weak` |
| `escalateTo` | `base:Carrier` | `escalationTasks` | 0..n | Who is added to `assignees` when the task is escalated; drives `escalatedToMe` and the profile `tasks:escalation`. `@weak` |

**Weak ends** (since 0.8.0-alpha.7, kernel feature `weak-references`). `assignees`, `escalateTo`,
`concerns` and `editor` are marked `@weak`: a task never keeps an account, a group, a person or the
object it concerns from being deleted. Whoever may delete the target deletes it; the kernel ends the
link in the same order (in a list only the link to the deleted target) and gives the task a new
version, without the deleter's right to write it. This also holds for what ends with the target:
deleting a room ends a group that ends with it, and the task's link to that group. A write lock
someone else holds on the task refuses the delete (`lock.held`) until it ends. A frozen task keeps
its link, which protects nothing. No link or unlink hook runs for such an end, and the module does
not react to it: a task that loses its last assignee stays open and unassigned (it still shows in
`open` and is escalated as before); `tasks.no_responsible` is asked only when a task is attached to
an existing object. The other ends are not weak: `parent` is a part's link to its whole (`@partOf`);
`series` is dissolved by the module when its template is deleted, only where the deleter may write
the occurrence ([operations](operations.md#ontaskdelete-object-hook)); `current` names where a
running series stands, so the template keeps its current occurrence from being deleted until the
next occurrence follows or someone who may write the template unlinks `current` there (a frozen
template protects nothing).

`parent` does not carry `@inheritsRights`: rights on a project do not reach its subtasks.

### Series in the data

| Object | `recurrence` | `series` | `current` | `occurrences` |
|---|---|---|---|---|
| Template | the rule | empty | latest occurrence, or empty | all occurrences |
| Occurrence | empty (a rule set here starts nothing) | the template | empty | empty |

The template is itself the first task of the series; `COUNT` counts it.

## Tasks from other modules

Since 0.7.0-alpha.1. A module whose process needs a person (a decision, a release, or work its
drones gave up on) does not create a task object of its own. It attaches `tasks:Task` to the object
that is still unfinished. There is one state: the module's own attributes say what is open; the
task part says who should act and carries the message.

### What the module writes

- `subject`: the message, one line the module keeps up to date (for example "Channel failing since
  2026-12-18; 3 deliveries refused");
- `status: "open"`;
- `role`: the name of one of its own profiles that stands for the responsible role of the process,
  `<ns>:<name>` with the namespace in lower case letters, digits and `-` and the name in letters,
  digits, `_` and `-` (for example `mail:processOwner`); a blank role counts as none;
- optionally `description`, `due`, `assignees` and `escalateTo`.

Attaching, with an assignee in the same order, and taking the task off again:

```json
[{"op": "attach", "id": "<object>", "type": "tasks:Task",
  "values": {"subject": "Channel failing since 2026-12-18", "status": "open", "role": "dms:channelOwner"}},
 {"op": "link", "reference": "tasks:Task.assignees", "from": "<object>", "to": "<account or group>"}]
```

```json
[{"op": "unlink", "id": "<object>", "end": "assignees"},
 {"op": "detach", "id": "<object>", "type": "tasks:Task"}]
```

Before detaching a task with people in `assignees`, unlink all its ends (`assignees`,
`escalateTo`, `concerns`, `editor`, and any other end the task holds) in the same order, before
the `detach`: the kernel refuses to detach a type whose ends are still linked
(`reference.type_lost`). Detaching `tasks:Task` also detaches the marker `tasks:Open` and the
record `tasks:Escalation` (as the account of `tasks`, so the module needs no rights on them).

**Deleting an object that carries a task.** The kernel asks `delete` on every type of an object it
deletes, the marker included. Either detach `tasks:Task` first (in the same order, before the
`delete`; the marker goes with it), or give the module's account `delete` on `tasks:Open` too. From
0.8.0-alpha.3 to 0.8 the hook `onTaskDelete` also asked that the deleter may delete one of your
module's types on the object; since 0.9.0-alpha.1 the right to delete at the object's room decides,
as the kernel rules it (see [operations](operations.md)).

### Rights

The task part grants nothing; rights come only from profiles.

- The module lists `tasks` in `requires`; then its profiles may name `tasks:Task`.
- Its own account needs `read`, `create` (to attach), `write` and `delete` (to detach) on
  `tasks:Task` in the rooms where its objects lie.
- The profile that stands for the role gives `read` and `write` on `tasks:Task`, and what the module
  wants to show of its own types, in those rooms. The tenant decides who holds it. Writing only the
  task part needs `write` on `tasks:Task`, not on the module's type.
- Attaching, updating and detaching the task need no rights on the marker `tasks:Open`: the
  module `tasks` attaches and detaches it itself. Deleting the whole object needs `delete` on it
  (or detach the task first, above). A profile that should let its holder write the whole object
  (every type it carries) adds `read` and `write` on `tasks:Open`.
- Where the account of `tasks` cannot read the object (a room it holds no profile in, a hidden
  object), the marker is not kept: see [operations](operations.md#ontaskstep-object-hook).
- Since 0.9.0-alpha.1 assigning gives access: the kernel places the object into the trays of its
  assignees (read and write) and escalation targets (read), see [README](../../README.md). Holders of `tasks:reader` and
  `tasks:worker`, which act from the root room, read or write the task part of attached tasks too.

```ts
export const module = { name: "dms", requires: ["base", "tasks"], version: "…" };
export const profiles: ProfileDef[] = [
  // the responsible role of the process
  { name: "channelOwner", rights: [
    { sign: "+", art: ["read", "write"], types: ["tasks:Task", "dms:Channel"], room: "dms" } ] },
  // the module's own account: attaches, updates and detaches the task
  { name: "system", rights: [
    { sign: "+", art: ["read", "create", "write", "delete"], types: ["tasks:Task"], room: "dms" } ] },
];
export const carriers: CarrierDef[] = [ { name: "system", profiles: ["system"] } ];
```

### Where the task shows

Since 0.7.0-alpha.2 the views `open` (every task that is not closed) and `roles` (open tasks with a
role, grouped by role) show an attached task to everyone who may read it, so whoever holds the
role finds it there through the module's profile. Besides, `mine` shows it when the person is among
the `assignees`, and the views by date when `due` or `deferredTo` is set (`followUps` shows only
tasks that are `waiting`). `mine` does not yet include the tasks of the roles a person holds; that
needs a filter by the profiles a person holds, planned together with the kernel. Do not add the
holders of the role as assignees to make up for it.

### What `tasks` checks, and what is left to the module

Checked by `onTaskStep` after each step and by `checkTasks` at the end of each order
([operations](operations.md#ontaskstep-object-hook)):

- on an object that carries another module's type, only whoever may write the whole object (a
  module's operation in its user's identity, for instance) or the carrier of one of those modules
  (from kernel 0.13.0-beta.2 also the drone accounts the kernel made for its drone forms) attaches or detaches `tasks:Task` (`tasks.part_reserved`,
  since 0.7.0-alpha.12); on an object that carries types of `dms` and `tpl`, the carrier of either
  module may. A person's own task about such an object is a `tasks:Task` object of its own that
  refers to it with `concerns`;
- attaching to an existing object without a role and without an assignee is refused
  (`tasks.no_responsible`); objects created together with the task are not checked for this;
- a role that is not a profile name is refused on every write; when the order writes the role, it
  must also be a profile of a module whose type the object carries, as the writer sees the object
  (`tasks.role_invalid`); whether the profile exists is not checked;
- on an object that carries another module's type, only that module's carrier writes `role`, and
  only a role of its own module (`tasks.role_reserved`, since 0.7.0-alpha.6): the holder of the
  role works on the task but does not hand it on;
- a task with a role is not closed (`done`, `cancelled`) by anyone (`tasks.status_reserved`, since
  0.7.0-alpha.8): it ends when the module detaches it;
- a task with a role has no `recurrence`, no `parent`, no subtasks, and no link of a series
  (`series`, occurrences, `current`, `currentOf`; `tasks.role_not_allowed`), checked on the end
  state of the order;
- no subtask is hung under the task of an object that carries another module's type, with or
  without a role (`tasks.subtask_not_allowed`, since 0.8.0-alpha.1): the task is the module's, and
  subtasks would keep it from detaching it.

Conventions the module keeps, not enforced:

- It ends the task by detaching it once nothing is open on its own attributes, and does not set
  `done` or `cancelled`. Anyone with `write` on the task part can still set either; the module then
  either detaches the task or sets it back to `open` with a new message.
- A role cleared or an assignee unlinked later is not checked again. A `parent` linked later is
  (since 0.7.0-alpha.5): the hooks also run when either end of `parent` is linked, so a task
  with a role cannot be hung under a task, nor get subtasks, by any module or person; nor can the
  task part of any object that carries another module's type be hung under a task
  (`tasks.part_not_allowed`).
- A frozen object cannot get a type: attach the task to the object in which the module keeps the
  state of its processing instead.

## `tasks:Open`

Since 0.8.0-alpha.1. A marker facet (`@requires(Task)`, `@noFreeze`, `@movesWithHost`) without
attributes. The module keeps it on every task that is open (`open`, `in_progress`, `waiting`) or
has a `role`, and takes it off when the task is closed or `tasks:Task` is detached; it writes it as
its own account within the order that changes the task. `@noFreeze` holds the object open: the
kernel refuses to freeze it, or a whole it is part of, with `object.no_freeze` (409, `params`:
`type`, `id`, `whole`) while an open task is in it. A closed task of one's own, with all its
subtasks closed, freezes as before.

Nobody else attaches it: profiles give `read` (`tasks:reader`), `write` and `delete`
(`tasks:worker`, so that whoever may write or delete a task may still write or delete the whole
object: the kernel asks `delete` on every type of an object it deletes); only the module's account
has `create`. `checkTasks` refuses an order that leaves it out of step with the task
(`tasks.open_marker`). Tasks of earlier versions get it from the lifecycle hook `markOpenTasks`
when the module is upgraded ([operations](operations.md#markopentasks-lifecycle-hook)).

## `tasks:Escalation`

Since 0.8.0-alpha.2. A facet (`@requires(Task)`, `@movesWithHost`) that records the escalation of a
task. The schedule `escalate` attaches it, as the module's account, when it escalates the task and
adds the targets to `assignees` ([operations](operations.md#escalate)).

| Attribute | Type | Meaning |
|---|---|---|
| `escalationAt` | `DateTime`, required, `@indexed` | When the task was escalated |
| `escalationTargets?` | `string[]` | The IDs of the task's `escalateTo` targets at that time, as text |
| `escalationReason` | `Enum<"overdue" \| "reminder">`, required | `overdue`: the task was past its due date or day; `reminder`: the reminder date of a deadline against us came first |

- **Escalated once.** A task that carries it (or an `escalatedAt` of an earlier version) is no
  candidate of `escalate`. Detaching it arms the escalation again: the next run escalates the task
  anew if it is still overdue.
- **No references.** `escalationTargets` names the targets by ID as text, so the record holds nobody back
  from being deleted, and the reference `escalateTo` of the task is weak and holds nobody back
  either ([weak ends](#reference-ends)): deleting a target ends that link, while the record keeps
  its ID.
- **Rights.** Profiles give `read` (`tasks:reader`, and the tray profiles), `write` and `delete`
  (`tasks:worker`, so that whoever may write or delete a task may still write or delete the whole
  object — `may(id, "write")` asks every type of the object, as `adoptSeries` does —
  and may detach the record to arm the escalation again); only the module's account has `create`.
  An update of the record by anyone else is refused (`tasks.escalation_reserved`), even one that
  sends it back unchanged: a client that writes whole objects back leaves `tasks:Escalation` out.
- **With the task.** It goes when `tasks:Task` is detached, and with the object when it is
  deleted. It does not hold its object open: a closed, escalated task freezes as any other.
- **Copies.** A clone starts without the record (`@noClone`): the copy is not escalated.
- **Filters, not nodes.** Its attributes are filtered by name on `tasks:Task`
  (`escalationAt.exists()`); the prefix `escalation` keeps them apart from attributes of other
  modules' facets on tasks. They are not known on `tasks:Deadline`, and a node path of a view
  cannot name them (paths start with a name of the node's type, its supertypes or its host).

## `tasks:Tray`

A facet (`@requires(base:Carrier)`) on an account or group: the two rooms the module keeps for that
holder under `tasks-trays` ([0016](../decisions/0016-trays-as-room-kinds-with-seats.md),
[operations](operations.md#trays-since-090-alpha1)). Only the module's account writes it.

| Attribute or end | Type | Meaning |
|---|---|---|
| `traySince` | `DateTime`, required, indexed | when the module set the trays up |
| `taskRoom` | `Ref<base:Room>`, required; reverse end `taskRoomOf` (0..1) | the task tray: a room of the kind `tasks:tray` and a folder; the kernel places the holder's assigned tasks in it |
| `watchRoom` | `Ref<base:Room>`, required; reverse end `watchRoomOf` (0..1) | the watch room, of the kind `tasks:watch`; tasks the holder is an escalation target of |

The room kinds (`roomKinds` in `module.ts`) declare the seats:

| Kind | Served by | Seat | Profiles | Filled by |
|---|---|---|---|---|
| `tray` | `tasks:Tray.taskRoom`, folder | `holder` | `tasks:assignee`, `tasks:absenceOwner` | the module |
| | | `deputy` | `tasks:deputy` | the module, while an absence runs |
| `watch` | `tasks:Tray.watchRoom` | `holder` | `tasks:escalation` | the module |

## `tasks:Absence`

An object of its own (`@noFreeze`, `@noClone`) in its holder's task tray: a time a person is away.

| Attribute | Type | Meaning |
|---|---|---|
| `from` | `LocalDate`, required, indexed | first day away, whole day in the tenant's time zone |
| `until` | `LocalDate`, required, indexed | last day away, included |
| `deputy` | `string`, optional | the ID of another person's or agent's account (not a group, not a drone's, not delegated, not deactivated) that reads the tray while the absence runs |

Who writes it: the holder (`tasks:absenceOwner` on the seat), or an office with `tasks:absenceOffice`
at `tasks-trays`. The rules are checked at the end of the order
([operations](operations.md#absences-since-090-alpha1)). The module deletes absences that ended more
than 30 days ago.

## `tasks:Deadline`

A weighted deadline: a facet (`@requires(Task)`) attached to a task, not an object of its own.
The date is the task's `due`; the facet adds the direction, an advance reminder and what happens
when the deadline passes.
It carries `@noClone` (since 0.8.0-alpha.6): a clone carries no deadline, neither the clone of the
task nor that of an object the task hangs at. Set it again on the copy where needed.

| Attribute | Type | Meaning |
|---|---|---|
| `direction` | `Enum<"against_us" \| "for_us">`, `@indexed` | Whether the deadline runs against us (we must act) or for us (the other side must) |
| `reminderAt?` | `DateTime`, `@indexed` | Advance reminder date (pre-deadline) |
| `effect?` | `Text<"MD">` | What happens when the deadline passes, e.g. loss of a right |
| `basis?` | `string` | Legal or contractual basis |

Attach it with an `attach` operation on an existing task, or create a task with both types in one
`create`. A deadline against us is escalated from its reminder date; a deadline for us is never
escalated ([operations](operations.md#escalate)).

## Enums

| Enum | Values (English display text) |
|---|---|
| `tasks:Task.status` | `open` (Open), `in_progress` (In progress), `waiting` (Waiting), `done` (Done), `cancelled` (Cancelled) |
| `tasks:Deadline.direction` | `against_us` (Against us), `for_us` (For us) |
| `tasks:Escalation.escalationReason` | `overdue` (Overdue), `reminder` (Reminder date) |

## Named filters

| Filter | Type | Condition | Used by |
|---|---|---|---|
| `@open` (`@tasks:open`) | `tasks:Task` | `status != 'done' and status != 'cancelled'` | Lists of tasks that are not closed; the view `open` has the same condition |
| `@seriesRoot` (`@tasks:seriesRoot` in other modules) | `tasks:Task` | `recurrence.exists()` | The filter hooks `onSeriesStart` (enter) and `onSeriesEnd` (leave). Matches occurrences with a stray rule too; the code ignores those |

## Display texts

`i18n/en.ftl` and `de.ftl` hold `tasks-Task-name`, `tasks-Task-description`,
`tasks-Deadline-name`, `tasks-Deadline-description` and one text per enum value
(`tasks-Task-status-<value>`, `tasks-Deadline-direction-<value>`). Labels of views and the
calendar are described in [ui.md](ui.md#texts).
