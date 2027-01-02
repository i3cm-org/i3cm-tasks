# Architecture

The module has two parts: a **declarative part** in `i3cm/` that the kernel reads (types, views,
profiles, texts, templates, browser code) and **module code** in `ops/`, a WebAssembly component
the kernel runs for operations, hooks and schedules. Both are packed into one signed package
(`tasks-<version>.tar.gz`). How modules work in general is in the kernel's
[architecture](https://github.com/i3cm-org/i3cm-base/blob/main/docs/architecture.md) and
[module guide](https://github.com/i3cm-org/i3cm-base/blob/main/docs/developer/modules.md).

```mermaid
flowchart TB
  subgraph Decl["i3cm/ (read by the kernel)"]
    M["module.ts<br/>profiles, carrier, filter,<br/>operations, hooks, schedule"]
    T["types/tasks.ts<br/>Task, Deadline"]
    A["aspects/tasks.ts<br/>13 views"]
    I["i18n/de.ftl, en.ftl"]
    U["ui/tasks.html + ui/*.ts<br/>templates, calendar page"]
  end
  subgraph Ops["ops/ (WebAssembly component)"]
    C["component/<br/>WIT world i3cm:module"]
    L["logic/<br/>operations, recurrence rules"]
  end
  K["Kernel<br/>orders, rights, hooks,<br/>generators, scheduler"]
  B["Browser frame"]
  M --> K
  T --> K
  A --> K
  I --> K
  U --> B
  B -->|public API| K
  K -->|run op, params| C
  C --> L
  C -->|connection: get, query, ends,<br/>order, generator, may| K
```

## Declarative part (`i3cm/`)

| File | Content |
|---|---|
| `module.ts` | Name `tasks`, `requires: ["base"]`, `mandatory: true`, `version: "0.9.0-alpha.1"`, `minKernel: "0.13.0-beta.5"`, `kernelFeatures: ["clone", "blockers", "weak-references", "room-kinds", "seats", "folders"]`; the rooms `tasks` and `tasks-trays`; the room kinds `tray` and `watch` (`roomKinds`) and the placement rules `tray` and `watch` (`placements`); the work page `main` (`pages`: the task calendar, with the icon `tasks.svg`); the module colour (`color`, starting at entry 1 of the colour set the modules share; declared for the kernel to come, the current kernel ignores it); nine profiles; the carrier `system`; the named filters `seriesRoot`, `open`, `freezeCandidates` and `held`; nineteen operations (`onTaskStep`, `checkTasks`, `unlinkRoleSeries`, `markOpenTasks`, `migrateEscalations`, `ensureTray`, `trayForAccount`, `setUpTrays` and `onAbsence` among those for hooks only), twenty-eight hooks (eight of them lifecycle hooks), four schedules |
| `types/tasks.ts` | `tasks:Task`, the facets `tasks:Deadline` and `tasks:Open` (the marker of open tasks), `tasks:Tray`, and the type `tasks:Absence` ([types](developer/types.md)) |
| `index.ts` | Re-exports the types, so other modules import them from `@i3cm/tasks` |
| `aspects/tasks.ts` | Thirteen views ([ui](developer/ui.md#views)) |
| `i18n/{de,en}.ftl` | Display texts of types, enum values, view labels and the calendar |
| `ui/tasks.html` | Snippet templates per view and type, and the page `tasks` (calendar, and below it the module's views in a `<base-aspect-tree>` with the detail pane) |
| `ui/icons/` | Icon of the work page `main`: `tasks.svg`; icons of the default view of `tasks:Task`: `task.svg`, `task-waiting.svg`, `task-done.svg`, `task-cancelled.svg` |
| `ui/tasks.ts`, `calendar.ts`, `calendar-model.ts` | Browser code: the component `<tasks-calendar>` |

## Module code (`ops/`)

A Cargo workspace with two crates:

| Crate | Path | Role |
|---|---|---|
| `tasks-logic` | `ops/logic` | All behaviour, written against a small `Host` trait (`get`, `query`, `ends`, `order`, `generator`, `may`, `may_create`, `me`, `now`). Plain Rust, tested on the host without the kernel (`src/tests.rs` with a fake host). `src/rrule.rs` is the recurrence rule subset. |
| `tasks-ops` | `ops/component` | The component (`cdylib`, target `wasm32-wasip2`) for the WIT world `i3cm:module`: implements `Host` on the kernel's `connection` and dispatches `run(op, params)` by name to `tasks-logic`. |

`ops/wit/module.wit` is a copy of the kernel's WIT file (`i3cm:module@0.7.0`, kernel tag v0.11.3).
The component binds `impersonate`, `call`, `may` and `room-children` for the planned trays; the
operations declared today use none of them, nor `content`, `text` or uploads.

## How the module meets the kernel

| Mechanism | Declared in `module.ts` | What it does |
|---|---|---|
| Operations | `complete`, `adoptSeries` (for callers); `advance` (for the series generators); `escalate` (for the schedule); `onTaskStep` and `checkTasks` (`hookOnly`; `onTaskStep` writes the task's consequences and reads the order's account as the carrier), `onSeriesStart`, `onSeriesEnd` (for the hooks) | Run in the caller's identity as one order: `POST /v1/modules/tasks/ops/{op}`; `onTaskStep` and `checkTasks` only through their hooks |
| Hooks | `onTaskStep` after every create, update, attach and detach of a task's object and every link at `parent` and `subtasks`; `checkTasks` once at the end of every order that changes tasks (phase `transaction`, read-only); `onSeriesStart` / `onSeriesEnd` when a task enters or leaves `@seriesRoot`; `unlinkRoleSeries`, `markOpenTasks` and `migrateEscalations` (last) at `activate` and `upgrade` | Run in the identity of the order that triggered them; `checkTasks` and the lifecycle hooks as the carrier `tasks:system` |
| Schedule | `escalate`, `freezeClosed` and `syncDeputies` hourly, `repairTrays` daily | Runs per tenant as the module's carrier `tasks:system` |
| Generators | none declared; created at run time by `onSeriesStart` and `adoptSeries`, one per series, named `series:<template id>` | Run `advance` hourly in the identity of the series owner |
| Named filter | `seriesRoot`: `recurrence.exists()` on `tasks:Task` | Drives the filter hooks |
| Profiles | `reader`, `worker`, `assignee`, `absenceOwner`, `escalation`, `deputy`, `absenceOffice`, `absenceReader`, `system` | `reader`, `worker`, `absenceOffice` and `absenceReader` assigned by tenant administrators; the others by the seats of the trays (`system` only to the carrier) |
| Carrier | `system` with profile `tasks:system` | The account the schedule runs as |
| Rooms | `tasks`, `tasks-trays` | The module's rooms under `root`; tasks may lie in any room. `tasks-trays` holds two rooms per holder of tasks (the trays) |
| Room kinds and placement rules | `tray`, `watch` | The kernel places a task into the trays of its assignees and escalation targets; the module seats each holder in its own trays ([0016](decisions/0016-trays-as-room-kinds-with-seats.md)) |

Every read and write of the module code is checked against the rights of the identity it runs
in; the module has no back door. Details per operation: [operations](developer/operations.md).

### Profiles

No profile carries a condition or a minus right; the kernel 0.12 refuses a package with either.

| Profile | Rights |
|---|---|
| `tasks:reader` | read `tasks:Task`, `tasks:Deadline` in `root` |
| `tasks:worker` | includes `reader`; write, create on both types in `root`; delete on the module's types and on the room alone only in `tasks`; no place or remove |
| `tasks:assignee` | read and write the task types, at the room of its seat (no room named) |
| `tasks:absenceOwner` | read, create and write `tasks:Absence`, at the room of its seat |
| `tasks:escalation` | read the task types, at the room of its seat |
| `tasks:deputy` | read the task types and `tasks:Absence`, at the room of its seat |
| `tasks:absenceOffice` | read, create and write `tasks:Absence`, at the room where it is assigned |
| `tasks:absenceReader` | read `tasks:Absence`, at the room where it is assigned |
| `tasks:system` | includes `worker`; read `base:Carrier`, `base:Registered`, the account types, `base:Group`, `base:Delegation` and `tasks:Absence` in `root` (to tell delegated accounts and to check absences wherever they lie); create and delete `tasks:Open` and `tasks:Escalation`, and keep `tasks:Tray`, in `root`; create rooms and folders, place, seat (`grant` on `base:GroupMembership`) and write absences in `tasks-trays`; delete and freeze on the rooms `tasks` and `tasks-trays` |

Since 0.9.0-alpha.1 assigning a task gives access through the trays
([0016](decisions/0016-trays-as-room-kinds-with-seats.md)).
Assigning reads the carrier at the other end, so workers also need read on `base:Carrier` (for
example `base:reader`). Who may start a series: anyone who may create tasks (in practice `worker`),
see [operations](developer/operations.md#series).

## Data flow of the main cases

**Create and assign.** A plain order (`POST /v1/objects` or `/v1/orders`) creates a `tasks:Task`
and links `assignees` (carriers: persons, groups, agent accounts). No module code is needed for
this except the hooks: `onTaskStep` attaches the marker `tasks:Open`, and `checkTasks` accepts the order
when the task has no unusable rule, no role and not both `due` and `dueDate`. The
assignee sees the task in the view `mine` if it may read it; in this version assigning gives no
access by itself. A subtask is created and hung under its parent in one order (`create` and a
`link` of `parent`), which needs write on the parent.

**Complete or cancel.** Either `complete {id}` (button "Done" in every snippet) or any write that
sets `status` to `done` or `cancelled`. Both write `status`; the
hook `onTaskStep` adds `doneAt`, takes the marker `tasks:Open` off and looks at the series the task
belongs to, in the same order. Opening a closed task again clears `doneAt` (also `onTaskStep`).

**Due on a day.** A task carries `due` (a time) or `dueDate` (a day), never both (`checkTasks`, at the end of each
order).
Views, the calendar and escalation read both: a task due on a day is overdue from the next day on
and shown without a time; the views by due day group it under "—" until the kernel can group by
either of two attributes.

**Series, next occurrence.**

1. A rule is written into `recurrence`; at the end of the order `checkTasks` refuses rules the module cannot run.
2. The task enters `@seriesRoot`; `onSeriesStart` creates a generator `series:<id>` in the
   identity of the order (the series owner), rule `FREQ=HOURLY`, target `tasks:advance`.
3. When the current occurrence is closed (done or cancelled), the next one is created by the owner's `complete` or
   status change at once (if the task carries no deadline), otherwise by the generator's next
   `advance` run, with the owner's rights.
4. One order creates the occurrence, links `series`, copies assignees, concerns, parent and
   escalation targets, moves the template's `current` to it and stamps `advancedAt` on the closed
   task; it carries `expectVersions`, so it happens once.
5. Emptying the rule or deleting the template leaves `@seriesRoot`; `onSeriesEnd` removes the
   generator. `UNTIL` and `COUNT` end the series the same way.
6. Deleting the template dissolves the series: `onTaskDelete` unlinks `series` at the occurrences
   the deleter may write, in the same order; they stay as single tasks.

**Escalation.** Every hour `escalate` runs as `tasks:system`. It finds open, not yet escalated
deadlines against us whose reminder date has come (or, without one, whose due date has passed)
and overdue tasks without a deadline facet. Each is escalated in a transaction of its own: it gets
the record `tasks:Escalation` (when, to whom, why), and its `escalateTo` carriers are added to
`assignees`, so the task shows in their `mine` view. A task the kernel refuses stays as it is; the
others go on. The run begins no task after 4 s of its 10 s; the rest follows in the next run.
After that, with the rest of the call, the run turns the `escalatedAt` of earlier versions into
the record, in sections of one transaction each.

**Freezing.** Every hour `freezeClosed` runs as `tasks:system` and freezes each whole tree of tasks
closed for 30 days (a top task with all its subtasks), one transaction per tree, never a subtask on
its own and never the template or current occurrence of a running series, a task with a role, or a
task on another module's object. The run begins no tree after 4 s; the next hour goes on.

**Deadlines.** A deadline is not an object of its own: `tasks:Deadline` is attached to a task
(`@requires(Task)`). Its date is the task's `due`. The views `deadlines` and `deadlineReminders`
list it, the calendar marks it by direction, escalation treats it by direction, and a series
carries it over to the next occurrence.

## Limits

| Limit | Value | Source |
|---|---|---|
| Escalation per run | no task begun after 4 s of the call (the rest in the next run) | `ESCALATE_UNTIL_MS` in `ops/logic/src/lib.rs` |
| Freezing per run | no tree begun after 4 s of the call; trees of more than 200 tasks are skipped; up to 5,000 candidates per hourly run, the start moving on each hour | `FREEZE_UNTIL_MS`, `FREEZE_TREE_MAX` in `ops/logic/src/lib.rs` |
| Migration of `escalatedAt` per section | 300 tasks in one transaction, orders of 25, written for half of the time left until 9 s of the call; tasks of a refused section one by one for at most 1 s | `MIGRATE_SECTION`, `MIGRATE_BATCH`, `MIGRATE_DONE_MS`, `MIGRATE_ALONE_MS` |
| Delay of a pending next occurrence | up to one hour (generator rule `FREQ=HOURLY`) | `GENERATOR_RULE` |
| Search for the next date of a rule | 1,000 periods; none found ends the series | `Rule::next_after` |
| Dates per attribute and range in the calendar | 5,000 (5 pages of 1,000) | `PAGE`, `MAX_PAGES` in `calendar-model.ts` |
| Recurrence rules | a subset of RFC 5545, computed in UTC | [operations](developer/operations.md#supported-rules) |

Rights are rights of the identity: a next occurrence carries over only the references its creator
can see, and escalation reads carriers with the carrier's `base:Carrier` read right.

## Kernel 0.12: the interim version 0.6.0 (until 0.8)

Kernel 0.12 refuses rights with conditions and introduces rooms with placements. 0.6.0 loads there
([0012](decisions/0012-interim-version-without-placement-rules.md)):

- Profiles carry no conditions; `tasks:assignee` and `tasks:escalation` act only in the module room
  `tasks-trays`, where nothing is placed, so assigning a task gives no access yet.
- `tasks:worker` has no `place` or `remove`. There is no operation to move tasks between rooms. A
  subtask is hung under its parent when it is created (a reference set in the create order, which
  needs write on the parent); re-hanging a task under another parent later is not offered.
- On the kernel 0.12 all kinds of rights on a task (read, write, delete, freeze, derive, history)
  pass to its subtasks; a limit of four levels is planned in the kernel, not in place yet.
- The next occurrence of a series goes to a room of the completed one that the acting identity reads
  and may create in, otherwise to the module room `tasks`, otherwise it stays pending; a parent task
  the identity may read but not write leaves it pending. The module reads nothing on its own account
  for this. The gaps of this rule are listed under
  [the room of the next occurrence](developer/operations.md#the-room-of-the-next-occurrence).
- Escalation writes one transaction per task and stops before the deadline of its call; it reports
  what it skipped (`skipped`), what the kernel refused (`failed`) and why it stopped (`stopped`).
  Its filters leave frozen tasks out (`_frozen = false`), so they are neither escalated nor named.
- A series ends, and says so (`"frozen": true`), when its template or the parent task of its current
  occurrence is frozen; a frozen completed occurrence gets its successor without `advancedAt`.
- Up to 0.8 the code for trays, migration and repair and the type `tasks:Tray` were in the
  repository without any operation or hook of them declared; since 0.9.0-alpha.1 they run.

## Trays (since 0.9.0-alpha.1)

Decided in [0010](decisions/0010-assignee-access-through-trays.md),
[0011](decisions/0011-escalation-and-series-under-rooms.md),
[0013](decisions/0013-next-occurrence-in-the-same-rooms.md) and
[0016](decisions/0016-trays-as-room-kinds-with-seats.md); built on the kernel's room kinds and seats:

- Each rights holder gets, on first assignment, two rooms of its own in the module room
  `tasks-trays` (a tray for assigned tasks and one for watched tasks), recorded in the attached type
  `tasks:Tray`, and placement rules put each task into the trays of its assignees and escalation
  targets. Anyone who may write a task can grant read and write on it and its subtasks by assigning
  it, but only rights they hold themselves. The module seats the holder in its rooms; it neither
  places tasks nor assigns profiles. A person account gets its trays when it is created.
- Operations: setting up trays (hooks on linking `assignees` and `escalateTo` and on creating a
  person account), a lifecycle hook that sets up the trays of every person account and every holder
  of an open task, and a daily repair schedule. Absences (`tasks:Absence`) seat a deputy in the
  holder's task tray while they run. After the
  upgrade hooks the kernel recomputes the placements in the background, in batches; in normal
  operation an order that would move too many placements is reported as oversized.
- Escalation and series keep the handling of frozen tasks and the cost budget of 0.6.0; the budget
  then also counts the placements an escalation causes in the trays of its targets. The template
  stays the first real task of the series.
- The next occurrence is created by the kernel "in the same rooms" and "under the same parent" as the
  completed one, checked with the rights of the acting identity, without the module reading or naming
  rooms or the parent; if the completed one lies in no ordinary room any more, in `tasks`. Where that
  is refused, completing and `advance` leave it pending with the reason; the generator stays active.
- Deleting an account or group that holds trays ends its tray links; the daily repair removes tray
  rooms left empty.

Types, views and the calendar stay as described here.

### Full-text search through the kernel

The module has no search of its own: views filter on attributes, the calendar reads by date.
Since 0.8.0-alpha.5 tasks are found through the kernel's full-text search, with rights checked per
hit: `tasks:Task` has a default view (without one a type does not count in the search) and marks
`subject`, `description` and `waitingFor` `@searchable`
([types](developer/types.md#taskstask)). The module plans no index or search endpoint of its own.
