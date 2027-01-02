# Changelog

Notable changes per version of the `tasks` module, newest first. i3cm is not stable before 1.0;
read the entry of every version you skip.

## Unreleased

**Added**

- The task calendar page shows the module's views below the calendar, in one view tree with the
  detail beside it (the frame's `<base-aspect-tree>`): My tasks, Due and overdue, Upcoming,
  Overdue, Deadline book, Deadline reminders, Resubmissions, Follow-ups, then Escalated,
  Escalated to me, Open, Roles and Projects, as tabs (`switch="tabs"`); a frame without tabs
  shows its view selector instead. The views stay in the navigation tree as well.

**Changed**

- The calendar keeps its range and state when an entry is selected in the view tree: it draws anew
  only when the frame gives a new api, language or texts, not for a new `context`. Its entries still
  open their object.

## 0.9.0-alpha.3 (2027-01-02) — kernel 0.13.0-beta.7; protected tasks hold no upgrade back

Needs kernel 0.13.0-beta.7 or later, with the feature `object-protected-by` in addition to those of
0.9.0-alpha.2. The component binds the same kernel interface as before (unchanged since
0.13.0-beta.6) and now also calls its `room-protection`. From kernel 0.13.0-beta.7 on an object that lies only in protected rooms is
write-protected also where a placement rule put it into a tray: it takes no write, no attached type
(the marker `tasks:Open`, the record `tasks:Escalation`, `tasks:Tray`), no freeze of a whole above
it, and the kernel names the protecting room as `protectedBy`.

**Added**

- **Lifecycle hooks pass over write-protected tasks.** `unlinkRoleSeries`, `markOpenTasks`,
  `setUpTrays` (holders) and `migrateEscalations` read a task before they write it and leave a
  write-protected one out, named in `protected` (`[{id, room}]`, holders `[{holder, room}]`, at
  most 50 with `protectedCount`). Before, a protected task failed the section of `markOpenTasks`
  (and of `unlinkRoleSeries` in the open order) and left the module held in the tenant
  (`module.upgrade_pending`) until the protection was lifted.
- **Hook reports** (kernel feature `hook-report`). The last answer of each of these hooks carries
  `report`, its totals over all sections (carried in `state.report`) with the ids it passed over;
  the kernel logs it and shows it in the sync report.
- **`repairTrays` catches up on tasks** (answered as `tasks: {scanned, marked, unlinked, window,
  windows, truncated, protected, failed, stopped?, queryFailed?}`): it sets a missing `tasks:Open`
  on open tasks and tasks with a role and unlinks series links of tasks with a role, as the hooks
  do, one transaction per task. It runs first with a budget of its own and fails no run (a refused
  query is `stopped: "query"`). Each day it reads one window of the id space of about 2,500 query
  hits (at most 5,000 hits, 200 tasks read one by one and 20 written, 2.5 s), so a window normally
  comes every ⌈hits / 2,500⌉ days; each visit starts further on in the window, so tasks that make
  no progress delay the rest but do not hold it back for good. A task still protected is named and waits. A write-protected
  holder gets no tray and is named in `protected`.
- **Protected trays and `tasks-trays`.** `syncDeputies` leaves a write-protected tray whose seats
  would change as it is and names it in `protectedRooms` (`[{room, protectedBy}]`) instead of
  failing for the tenant. While `tasks-trays` is protected, `setUpTrays` sets up nothing and ends
  at once, `ensureTray` and `trayForAccount` answer `none`, and `repairTrays` sets up, takes down
  and cleans up no tray; a protected tray room is not deleted. Both name the room in
  `protectedRooms`.
- **`syncDeputies` names the deputies it passes over:** `passedOver: [{room, absence, deputy,
  reason}]` (`reason` one of `holder`, `unknown`, `group`, `not_account`, `delegated`,
  `deactivated`), every hour while the absence runs; at most 50, `passedOverCount` when there are
  more. Before, they were passed over silently.

**Changed**

- `escalate` skips a write-protected task without opening a transaction for it: `skipped` with
  `reason: "protected"` and `room`, tried again each hour until the protection is lifted. The
  conversion of the old escalation form names such tasks in `migration.protected`.
- `freezeClosed` skips a tree whose top task or any task read in it is write-protected
  (`reason: "protected"`, `room`, and `task` when it is not the top task).
- `advance` waits for a write-protected template or current occurrence: a success with
  `pending: true`, `reason: "protected"` and `room`, so the generator does not count a failed run.
  Completing the current occurrence as the owner of the generator and `adoptSeries` answer the
  same instead of failing the order with `room.protected`.
- `unlinkRoleSeries` and the task pass of `repairTrays` end a series link where it is written:
  `series` and `current` at the task, a link at `occurrences` or `currentOf` at the other task. A
  write-protected task keeps `series` and `current` and loses its other links; a link written at a
  write-protected other task stays (`protected: [{id, end, task, room}]`).
- `escalate` lists its candidates first (for at most 1.5 s of each pass, so that a slow listing
  leaves time for the work) and, for more than 50, begins at a point that moves on each hour, so
  that write-protected tasks at the start of the list do not hold back the rest.
- Assigning a task to a write-protected account or group goes through without a tray (`ensureTray`
  answers `none`); the daily `repairTrays` gives the trays once the protection is lifted.
- The module declares `object-protected-by` among its kernel features.

**Fixed**

- **`repairTrays` gives trays to person accounts without open tasks.** Before, an account that
  was active again, or one `setUpTrays` passed over, got its tray only while it held open tasks or
  at its first assignment, and could not record an absence until then. The pass reads at most
  5,000 accounts and nothing after 4.5 s of the call (`accounts.truncated`; the next day goes on).
  The run cleans up only on a day it gave no tray.
- **An invited agent deletes no absence.** The holder's profile gave an agent a person invited
  `delete` on absences: deleting a future absence went through, deleting a running one failed with
  the kernel's `grant.reserved`. Both are now refused up front with `tasks.deputy_by_agent`, as
  writing one already was.
- **The end-of-order check of an absence tells the writer no more than it reads.** `checkTasks`
  reads as the module's account; a refused deputy is now `reason: "unknown"` to the writer unless
  it named itself (`holder`). The detailed reason still comes from `onAbsence`, which reads as the
  writer. Before, a writer could learn `deactivated`, `group` or `delegated` of an account it does
  not read, for example when the deputy was switched off inside an explicit transaction.

**Docs**

- Operations: skip reasons `protected` of `escalate`, `freezeClosed` and `advance`; `protected`
  and `report` of the lifecycle hooks (new section "Hook reports"); the task pass of
  `repairTrays`; `passedOver` of `syncDeputies`; `tasks.deputy_by_agent` for deletes; the reasons
  the end check tells.
- Operator README: new section "Protected rooms". Tenant admin: agents delete no absences,
  `passedOver`.

**Known gaps:**

- The module's named filters that feed its automatic work (the candidates of `freezeClosed` and
  `escalate`, the templates of running series) are not marked as open work yet: the kernel offers
  that marking only in a later version. Until then the schedules pass over protected tasks as
  described above.
- A protected tray keeps its deputies until the protection is lifted: a deputy who should go stays
  seated meanwhile.
- The task pass of `repairTrays` comes to each window normally every ⌈hits / 2,500⌉ days (hits:
  open tasks and tasks with a role; every fourth day for 10,000); a window with more work than one
  run does (200 reads, 20 writes) is finished over several visits. A changed estimate of the hits
  can shift the windows between days.
- `escalate` lists the first 5,000 candidates by id per pass; with more than 5,000 tasks held back
  for good (write-protected) the candidates beyond them are not reached.
- A protection set between the module's check and its write is refused by the kernel
  (`room.protected`): completing a task as the owner of its generator then fails as a whole.
- The report of a lifecycle hook names each protected task once among its 50 entries; beyond
  them `protectedCount` may count a task again that a later section met.
- Changing an absence whose deputy was deactivated meanwhile is refused (`tasks.deputy_invalid`);
  name another deputy, or delete the absence.
- An absence moved out of its tray by an administrator keeps its deputy seated until another
  absence in that tray is written or reconciled.
- A holder deletes any absence that lies in its tray, also one an office recorded or an
  administrator placed there in addition.

## 0.9.0-alpha.2 (2026-12-31) — kernel 0.13.0-beta.6; deactivated accounts

Needs kernel 0.13.0-beta.6 or later (same features as 0.9.0-alpha.1). The component binds the
kernel interface of 0.13.0-beta.6 (adds `room-protection`, not used yet).

- **Deactivated accounts.** From kernel 0.13.0-beta.6 on a deactivated account takes no seat it does
  not hold yet. The module reads `deactivated` on the account and:
  - gives a deactivated account no tray (as an invited agent): assigning a task to it goes through
    instead of failing in the kernel; once the account is active again it gets its tray from the
    daily `repairTrays` (while it holds open tasks) or at its next assignment. An account deactivated after it got its tray keeps it;
  - refuses a deactivated deputy with `tasks.deputy_invalid` (`reason: deactivated`) when an absence
    is written. A deputy switched off between that check and the seat is refused by the kernel in
    the same order, and the writer gets the kernel's `seat.holder_invalid`;
  - passes over a deactivated deputy in `syncDeputies` and unseats one seated before.
- **Deputies are persons' or agents' accounts.** A drone's account (`base:DroneAccount`) and a
  host's controller account (an agent's account with `purpose: "host"`) are refused as a deputy
  (`tasks.deputy_invalid`, `reason: unknown` to the writer) and passed over hourly. Before, a host's
  controller account as deputy made the kernel refuse its seat (`grant.reserved`) and abort every
  `syncDeputies` run of the tenant.
- **`syncDeputies` no longer stops at an ambiguous tray.** A room shown as the task room of more
  than one holder is named in `failed`; the other trays are reconciled.
- **Holders delete their own absences.** The profile `tasks:absenceOwner` (seat `holder` of the
  task tray) gives `delete` on `tasks:Absence` too; before, a person could only end an absence by
  changing its dates. Deleting a running absence unseats its deputy at once (`onAbsence`).
- **An absence placed into a second room** no longer keeps its deputy seated: `syncDeputies` now
  reconciles every tray an absence lies in.
- **Docs.** Fixed four places that contradicted each other: deleting objects with a task (types,
  operations), access of assignees (types, tenant admin), copies and the escalation record (types,
  type declaration), what the module's account does (operator README, module declaration).

**Known gaps:**

- A protected room (kernel 0.13.0-beta.6) takes no seat changes: a protected tray whose deputy
  should go makes `syncDeputies` fail for the tenant until the protection is lifted. Do not
  protect trays or `tasks-trays`.
- A person account that is active again gets its tray from the daily `repairTrays` only while it
  holds open tasks; otherwise at its first assignment. Until then it records no absence.
- Changing an absence whose deputy was deactivated meanwhile is refused (`tasks.deputy_invalid`);
  name another deputy, or delete the absence.
- An absence moved out of its tray by an administrator keeps its deputy seated until another
  absence in that tray is written or reconciled.
- A holder deletes any absence that lies in its tray, also one an office recorded or an
  administrator placed there in addition.
- Inside an explicit transaction, a writer that cannot read the deputy's account may learn the
  reason `deactivated` when the account is switched off during that transaction.

## 0.9.0-alpha.1 (2026-12-29) — trays: assigning gives access again; absences with a deputy

Needs kernel 0.13.0-beta.5 or later with the features `clone`, `blockers`, `weak-references`,
`room-kinds`, `seats` and `folders`; an older kernel refuses the install
([0016](docs/decisions/0016-trays-as-room-kinds-with-seats.md)). The component binds the kernel
interface with `seat-holders`, `seats-of` and `may-caller`.

**Known gaps:**

- `tasks:worker` and `tasks:system` are meant to hold rights on the room alone (`delete`, `freeze`
  without `types`). The kernel still requires `types` in every right, so until it reads rights on
  the room alone these rights name every type (`types: ["*"]`).
- The kernel writes no rooms, seats, assignments or memberships inside an explicit transaction
  (`tx.unsupported`). An order run in an explicit transaction that gives a holder its first tray (a
  first assignment of a group or an agent, a new person account) fails with `tasks.tray_failed`;
  run such an order outside a transaction. The same holds for writing or deleting an absence that
  seats or unseats a deputy at once (`tx.unsupported` from `onAbsence`). The module's schedules seat
  and delete rooms only in their open order.
- An invited agent's account lies where the module's account does not read it. Such an agent gets
  no tray, and any account the module's account cannot read counts as an invited agent when it
  writes an absence.

- **Trays.** The module declares the room kinds `tray` and `watch` and the placement rules `tray`
  and `watch`. Every holder of tasks gets two rooms under `tasks-trays`: a task tray (also a folder)
  and a watch room, recorded in `tasks:Tray`, with the holder seated on the seat `holder` of both.
  The kernel places a task into the tray of each assignee and the watch room of each escalation
  target. An assignee reads and writes its tasks again, an escalation target reads them.
- Trays are set up for a person account when it is created (`trayForAccount`), for any other holder
  at its first link as an assignee or escalation target (`ensureTray`), and on activate and upgrade
  for every person account and every holder of an open task (`setUpTrays`, in sections, ends at once
  from 0.9.0-alpha.1). An account an agent acts for on behalf of a person gets no tray. A holder too
  big for one order (more than about 540 tasks to place) or one the module's account cannot read is
  left out of the upgrade and named in its answer (`oversized`, `failed`) instead of failing it: a
  failed upgrade would lock the module in the tenant. Such a holder has no tray and does not reach
  its tasks through one until it gets one: the next assignment tries again in the assigning order,
  which may be refused for the same size (`tasks.tray_failed`); `repairTrays` names it under
  `oversized` every day. Known gap, to be closed with a tray set up in steps.
- **Profiles.** `tasks:assignee` and `tasks:escalation` name no room any more: they act at the room
  of their seat. New profiles `tasks:absenceOwner`, `tasks:deputy`, `tasks:absenceOffice` and
  `tasks:absenceReader`. `tasks:worker` deletes on the room `tasks` only, no longer in
  `tasks-trays`. The module's account creates rooms and folders, places, seats and deletes in
  `tasks-trays`, deletes and freezes on the rooms `tasks` and `tasks-trays`, and reads the account
  types, groups, delegations and absences everywhere.
- **Behaviour change:** deleting an object of another module with its task is no longer refused by
  the module (the error `tasks.delete_reserved` is gone); the right to delete at the room decides.
  A task hidden from the deleter still blocks (`tasks.open_task_hidden`).
- **Absences.** New type `tasks:Absence` (`from`, `until`, whole days inclusive; optional `deputy`,
  an account's ID), lying in its holder's task tray. While it runs, the deputy sits on the seat
  `deputy` of that tray and reads it. Synced when an absence is written (`onAbsence`) and every hour
  (`syncDeputies`). An absence counts only as an object of its own, lying in exactly one room, the
  task tray. The order is refused with `tasks.deputy_invalid` (the holder itself, a group, a
  delegated account, or no account the module's account knows; the reason names only what the
  writer reads itself, so a person names a deputy whose account it does not read), `tasks.deputy_by_agent` (written by an
  agent acting for a person, or by any account the module's account cannot read; such an agent
  writes no absence at all), `tasks.absence_misplaced` (not alone in a person's task tray) or
  `tasks.absence_dates` (`until` before `from`). The daily repair deletes absences that ended more
  than 30 days ago.
- The daily repair (`repairTrays`) also deletes the rooms of holders that are gone together with the
  absences left in them; the seat groups and their assignments end with the rooms. It is refused
  for any identity but the module's account with `tasks.module_account_only` (422).
- **Hardening: ends that hold at most one object.** Kernels before 0.13.0-beta.5 checked the
  cardinality of a reference end only at the end of an order; the kernel this version needs checks
  it at the link, so no hook sees two objects there. As a second line, the module no longer reads
  the first of several objects at such an end as the one: it refuses with the new error
  `tasks.end_ambiguous` (409, `params`: `id`, `end`). This covers the template and
  current occurrence of a series (`complete`, `advance`, `adoptSeries`, `onTaskStep`,
  `freezeClosed`), the parent of a task (`onTaskStep`, `checkTasks`), the series of an occurrence
  when its template is deleted (`onTaskDelete`, which otherwise never stands in the way of the
  delete) and the holder of a task tray (`onAbsence`, `checkTasks`, `syncDeputies`,
  `repairTrays`). No exploitable path was found in earlier versions; see
  [operations](docs/developer/operations.md#ends-that-hold-at-most-one-object).
- **Fix: subtasks created under another module's task at once.** A task created as a part of a whole
  in the create itself (`create` with `sameWholeAs`, or a clone of a subtask) is linked to its parent
  without a link hook, so the check that a task at another module's object takes no subtasks did not
  run. The create hook now checks the parent too (`tasks.subtask_not_allowed`).
- **Hardening: subtasks deleted with their parent.** The kernel deletes the parts of a whole with
  it and runs no `delete` hook for them; a part lies in the rooms of its whole, where the whole's
  rights reach it. Two module checks now cover that:
  - A new `before` hook on links at `parent` and `subtasks` refuses hanging an existing task under a
    parent that the identity may delete while it may not delete the task itself, with the new error
    `tasks.part_not_deletable` (422, `params`: `id`, `parent`). New tasks (`create` with
    `sameWholeAs`, clones, a link naming the task by its local name in the order that creates it)
    are not checked; an id in any spelling the kernel reads (capitals, without hyphens, braced,
    `urn:uuid:`) counts as the id. The kernel already asks `place` in every room of the parent where the task
    does not lie yet, so the module's own profiles (workers do not place) never reached this; it
    closes the path for identities that hold `place` and `delete` at a room from elsewhere (another
    module's profile, an administrator's assignment).
  - Deleting an object whose task the deleter cannot see is refused with
    `tasks.open_task_hidden` also when an open subtask at any level below it is hidden from the
    deleter (before, only the object's own task counted); see
    [operations](docs/developer/operations.md#ontaskdelete-object-hook).
  **Behaviour change:** an identity that may delete the parent but not the existing task can no
  longer hang the task under that parent; it asks someone who may delete the task, or uses a
  parent it may not delete either.

## 0.8.0-alpha.8 (2026-12-26) — the work page has an icon

Needs kernel 0.13.0-beta.2 or later with the features `clone`, `blockers` and `weak-references`,
as 0.8.0-alpha.7.

- The module declares its page (`pages` in `module.ts`): the work page `main`, the task calendar,
  titled by `tasks-page-main` ("Task calendar", "Aufgabenkalender"), with the new icon
  `ui/icons/tasks.svg` (a checklist, plain vector in `currentColor`). `GET /v1/ui/pages` now gives
  the page its `icon`, and the frame shows it before the page's title. Before, the page was the module's
  undeclared tool page and carried no icon, which the kernel requires of `work` pages from 0.13.
- The page body is unchanged: the template without `data-name` in `ui/tasks.html` is the page
  `main`.
- **Behaviour change:** who sees the page. As a declared page without `requires`, the kernel lists it for everyone who
  sees the module (an active module, and the caller is a guardian, holds one of its profiles, reads
  `tasks:Task` or `tasks:Deadline`, the entry types of its views, or reads one of its rooms). Before, the undeclared tool
  page was listed for every signed-in account, drones included; an account without any access to
  tasks no longer sees an empty calendar.
- Test: the work page has an existing icon the kernel's allowlist accepts, its template and its
  title in both languages.

## 0.8.0-alpha.7 (2026-12-26) — references of tasks no longer block deleting people and objects

Needs kernel 0.13.0-beta.2 or later with the features `clone`, `blockers` and `weak-references`
(`kernelFeatures: ["clone", "blockers", "weak-references"]`). On an older kernel the mark would be
ignored and the references would protect their targets again; such a kernel refuses the install
(`module.kernel_too_old`, `module.kernel_feature_missing`).

- `@weak` on the ends `assignees`, `escalateTo`, `concerns` and `editor` of `tasks:Task`. Since
  kernel 0.13.0-beta.1 every reference protected its target: an open task kept its assignees, its
  escalation targets, its editor and every document, mail or customer it concerns from being
  deleted (409 `object.referenced`), until someone unlinked them or the task was frozen. Now a
  delete of such a target ends the link in the same order, in a list only the link to the
  deleted target; the task gets a new version (kind `reference`), without the deleter's right to
  write it. This also holds for a group that ends with its room: deleting the room ends the
  task's link to the group. A write lock someone else holds on the task refuses such a delete
  (`lock.held`) until it ends. A frozen task keeps its link, which protects nothing, as before.
- No link or unlink hook runs when the kernel ends such a link, and the module needs none: it
  does not react to an end of `assignees`, `escalateTo`, `concerns` or `editor`. A task that loses
  its last assignee stays open, unassigned, with its marker `tasks:Open`; it still shows in "Open"
  and is escalated as before. `tasks.no_responsible` is asked only when a task is attached to an
  existing object, not when its last assignee goes later. The record `tasks:Escalation` keeps the
  IDs of the targets it escalated to, also of a deleted one.
- Not weak, on purpose: `parent` (a subtask is a part of its task; the kernel refuses `@weak` on
  `@partOf`), `series` (deleting a template dissolves its series in the deleter's identity, only
  at the occurrences the deleter may write, see `onTaskDelete`), `current` (the template's latest
  occurrence: the series would otherwise lose track of where it stands), and the room ends of the
  trays (required ends; the module keeps no trays yet).
- Docs: on the supported kernel, `ends` still answers in the order that deleted a template, so
  `onTaskDelete` finds the occurrences the deleter may read at the template's end `occurrences`
  and only the rest through `blockers`; deleting the only assignee in an order that attaches
  `tasks:Task` to an existing object is refused with `tasks.no_responsible`.
- Drone accounts the kernel makes for a module's drone form carry `base:Registered` with the key
  `<module>:drone:<form>` from kernel 0.13.0-beta.2 on. The module already counted such an account
  like that module's carrier (attaching and detaching `tasks:Task` on the module's objects,
  writing its roles, the delete guard); now the kernel delivers it. An account that only carries
  a login of that form, without the registration, counts as no carrier, as before.
- Module code: no change to hooks, operations or rights. The WIT is the kernel's of 0.13.0.

## 0.8.0-alpha.6 (2026-12-26) — a clone leaves a task's deadline out

Needs kernel 0.13.0-beta.1 or later with the features `clone` and `blockers`, as 0.8.0-alpha.5.

- Fix: cloning another module's object whose task carries a deadline failed with 409
  `integrity.violated` (`type.precondition`, `tasks:Deadline requires tasks:Task`). The kernel
  leaves `tasks:Task` out of such a clone (`@noClone` on the type) but kept the facet
  `tasks:Deadline`, which had no mark. `tasks:Deadline` now carries `@noClone`, as `tasks:Open` and
  `tasks:Escalation` do: every facet that requires `tasks:Task` goes out with it.
- Changed: a clone carries no deadline, also the clone of a task itself (the kernel always leaves a
  facet marked `@noClone` out). The copy keeps the due date and is a plain task; attach
  `tasks:Deadline` to it again where it has a deadline of its own. A weighted deadline belongs to one
  matter and must not stand twice in the deadline book. Before, a clone of a task took its deadline
  over; clones made before keep the deadline they took over. Values for `tasks:Deadline` in `types`
  of a clone are now refused (`clone.unknown_type`); attach the deadline in the same order instead.
  A cloned template of a series of deadlines runs without deadlines until one is attached again.
- No change to hooks, operations or rights; the module code is unchanged apart from its version.

## 0.8.0-alpha.5 (2026-12-26) — tasks show up in the search

Needs kernel 0.13.0-beta.1 or later with the features `clone` and `blockers`, as 0.8.0-alpha.4.

- `tasks:Task` has a default view (`@defaultView`). Before, the kernel's search left tasks out
  (a type without a default view does not count in it unless asked with `all=true`), so the
  header search of the UI did not find a task by its subject, for any caller. The view: icon
  `task.svg`, by status `task-waiting.svg`, `task-done.svg` and `task-cancelled.svg` (new in
  `i3cm/ui/icons/`); the subject as the name; the status as the description
  (`tasks-Task--view-description`, English and German); the views `mine`, `open`, `projects` and
  `roles` to open a task in.
- `@searchable`: `subject` (weight A), `description` (C), `waitingFor` (D).
- `@iconWeight(0)`, the lowest weight: a task attached to another module's object shows after
  that object's own entry whenever that type names a weight above 0; at equal weights the type names
  decide.
- A closed task offers no view in its entry, unless it is a top-level task with subtasks
  (`projects` shows those in any status); otherwise it opens by its link.
- The kernel rebuilds a tenant's search index after a module was upgraded; until it is done the
  search answers `rebuilding: true` and may miss tasks.
- Docs: a clone holds only what its caller can see. The kernel leaves out link targets the caller
  cannot read, so a clone made by someone who cannot read some of the source's assignees or
  escalation targets starts without them. Intended: the clone belongs to whoever cloned it, and it
  cannot copy whom its caller cannot see.
- No change to hooks, operations, rights or module code.

## 0.8.0-alpha.4 (2026-12-26) — a cloned task starts open, the upgrade converts old escalations in transactions where the kernel allows it

Needs kernel 0.13.0-beta.1 or later with the features `clone` and `blockers`
(`kernelFeatures: ["clone", "blockers"]`): the kernel's `clone` operation and the markers
`@noClone`, and references that protect their target, with `blockers` in module code.

- A clone of a task (`{"op": "clone", "id", "ref", "room"}`, with its subtasks at every level) is
  new work. The kernel runs the create hooks for each object of the clone with `clonedFrom`;
  `onTaskStep` then sets a status other than `open` back to `open` (which clears `waitingFor`)
  and attaches the marker `tasks:Open`. No new hook, operation or right.
- `@noClone` on the attributes `doneAt`, `advancedAt` and `escalatedAt` and on the ends `series`
  and `current` of `tasks:Task`: a clone of an occurrence is a single task, a clone of a template
  starts a series of its own (its rule comes along, its occurrences and its current one do not).
- `@noClone` on the facets `tasks:Escalation` (a copy is not escalated), `tasks:Open` (left out by
  the kernel anyway as `@noFreeze`; the module attaches it to the open clone) and `tasks:Tray`.
  `tasks:Deadline` comes along with its task.
- A clone takes the `role` of its source over without being held to who writes it
  (`tasks.role_reserved`), as long as the role is its source's (read as the module's account
  where the caller cannot read the source); a clone with another role is checked as any write of
  the role. It is still refused with `tasks.role_invalid` when the role's module
  did not come along (a type the caller cannot read).
- `@noClone` on `tasks:Task`: a task attached to another module's object is left out when that
  object is cloned (the kernel drops the type when the object carries a type of another module
  without `@noClone`). A task on its own, and a task tree, clones as described above.

The faster upgrade below needs a kernel that runs the module's own hooks in requests of
transactions the module opens in its lifecycle hooks; on a kernel that refuses them the upgrade
works as in 0.8.0-alpha.3.

- New lifecycle hook `migrateEscalations` (`activate`, `upgrade`, as `tasks:system`, after
  `unlinkRoleSeries` and `markOpenTasks`): converts tasks escalated by a version before
  0.8.0-alpha.2 (`escalatedAt`) into `tasks:Escalation` during the upgrade, as the hourly
  `escalate` does: in transactions of up to 300 tasks, each converted completely or not at all,
  within the kernel's sections of a lifecycle hook. Its first call writes nothing (and ends at once
  when nothing is to do); it stops after 12 calls or 2 minutes from its own first call, when a call converts nothing, and on
  any refusal, naming the reason in `deferred`; the hourly run converts what is left, as before.
  It never fails the upgrade. On a kernel that refuses the module's transactions while its
  lifecycle hooks run (`module.upgrade_pending`) it writes nothing and leaves all to the hourly run.
- Deleting an object with an open task is refused with `tasks.open_task_hidden` (422, `params`:
  `id`) when the deleter cannot see the task, so open work no longer disappears unseen with an
  object a module's account or another person deletes. A closed task goes with its object as before;
  whoever sees the task deletes it knowingly. Deleting a top task takes its subtasks along without
  this check (parts deleted with their whole run no hooks of their own).
- Deleting the template of a series works again on kernels where references protect their target
  (kernel 0.13.0-beta.1): such a kernel shows no ends of a deleted object, so the hook found no
  occurrences and the delete was refused with 409 `object.referenced`. The hook now finds them
  through the kernel's `blockers`, asked as the module's account, and unlinks `series` at those the
  deleter may write, in the deleter's identity, in orders of 100 until none is left (at most 500
  per delete, `UNLINK_MAX`, raised from 200, and none after 7 s of the call). On kernels that still
  show the ends it reads them first, as before. A template with more occurrences than one delete
  unlinks is refused as a whole (`object.referenced`, everything rolled back, deleting again gets
  no further): unlink `series` at the occurrences first, in orders of their own, or end the
  series' rule, then delete the template. `left` names only occurrences the deleter can read. A template whose occurrence the deleter may not
  write (or cannot read) stays undeletable until that occurrence is unlinked: unlink `series` at
  that occurrence first, or in the same order before the delete. The module's account does not
  unlink for the deleter. A frozen occurrence keeps its reference and holds nothing back.
- A task's rights alone no longer delete another module's object under the kernel's transition
  rule for deleting (kernel 0.13.0-beta.1), where `may(id, "delete")` follows from the right on one
  type the object has carried since its creation: a document created together with its task, or a
  task to which a document was attached later, went with `delete` on `tasks:Task`. For an object
  that carries another module's type (as the deleter or the module's account sees it), the guard
  no longer counts `may(id, "delete")`; it passes only an identity that may delete one of those
  types (`delete@<type>`) or that module's carrier, and refuses anyone else with
  `tasks.delete_reserved`. An object with only this module's and the kernel's types stays
  deletable by whoever the kernel lets delete it, frozen or not. A type the deleter cannot see is
  now also found where the object is not frozen and the deleter or the module's account may write
  every type it sees but not the whole object; not for a deleter who may write the whole object,
  and not from the module's account alone where the deleter sees a type the account cannot read
  (a task at a `base:Company`, deleted by an administrator, is no longer refused). Left to the kernel: a frozen object whose other
  module's type neither the deleter nor the module's account can see; it is protected by the
  kernel's rule and that module's own `delete` hook.
- Writing `waitingFor` while the task's resulting status is not `waiting` is refused with
  `tasks.waiting_for_needs_waiting` (422, `params`: `id`, `status`) instead of answering `updated`
  and dropping the value. Write `status: "waiting"` in the same step. Sending back the value the task
  has, `null`, or an empty or blank text passes as before.
- `unlinkRoleSeries` unlinks each task in a transaction of its own: a task the kernel refuses is
  named in `failed` and no longer holds the upgrade back. On a kernel that refuses such
  transactions in a lifecycle hook, or on which none opens, it unlinks in the order of the section
  as before (`mode: "order"`). A frozen task is counted in `frozen` and not written. The answer has
  `frozen` and `mode` beside `unlinked` and `failed`.
- The migration of the hourly run stops at once on `module.upgrade_pending` (`migration.refused`,
  the error id in `stopped`) instead of trying the section's tasks one by one.

Known limits:

- `tasks.open_task_hidden` asks the module's account whether the task is open: where it cannot
  read the object (an object hidden from it, one in a personal room) the check does not apply and
  the delete is left to the kernel's rights.
- An object to which the types of several other modules were attached after its creation passes
  the delete guard for an identity that may delete one of them (`delete@<type>`). As with a frozen
  object whose other type nobody here can see, the others are left to the kernel's rule and to
  those modules' own `delete` hooks.
- A task `unlinkRoleSeries` could not unlink (named in `failed`) keeps its links: the hook does
  not run again for this version. Unlink them by hand once the cause is gone.

## 0.8.0-alpha.3 (2026-12-25) — closed trees are frozen after 30 days, deleting a template dissolves its series

Needs kernel 0.13.0-alpha.2 or later, as 0.8.0-alpha.2.

- New hourly schedule `freezeClosed`, run as the module's account `tasks:system`: freezes every
  whole tree of tasks closed for at least 30 days, a top task (no `parent`, no `role`) whose
  subtasks at every level are all closed (done or cancelled) for as long. Closed counts from
  `doneAt` alone (not from the last change); a task created closed (without `doneAt`) counts from
  its creation. A subtask is never
  frozen on its own; a tree with one open or recently closed task waits as a whole. Left alone: the
  template and the current occurrence of a series that has not ended (also one whose template the
  module's account cannot read), tasks with a role, tasks on objects that carry another module's
  type (also one the module's account cannot see), frozen trees, trees of more than 200 tasks
  (`too_large`). Each tree is frozen in a transaction of its own (one order `freeze` of the top
  task; the kernel freezes its parts with it), so a refused tree holds back no other. The
  candidates come from the new named filter `freezeCandidates` (a query may follow the reference
  end `parent` only through a named filter alone). A run lists up to 5,000 candidates and starts
  at a point that moves on by a twenty-fourth of the list each hour, so trees held back for good
  do not take up every run. It begins no tree, and stops reading one, after 4 s of the call
  (`stopped: "deadline"`); the next run goes on. A tree costs about 130 ms on a real kernel, so a
  run freezes about 30 trees, some 700 a day. Answer `{frozen, skipped: [{id, reason, task?}], failed: [{id, error}],
  stopped}`, with `leftovers` and `queryFailed` when there is something to report. Like
  `escalate`, it refuses any identity but the module's account (`tasks.module_account_only`, 422).
- A frozen task cannot be reopened or changed any more; open a new one. A reference from a frozen
  task holds nothing back from being deleted.
- New object hook `onTaskDelete` (`hookOnly`, after `delete` of `tasks:Task`, in the identity of
  the order): when a template is deleted, the module unlinks its occurrences from the series where
  the deleter may write them; the kernel ends the remaining links with the template. The hook only
  unlinks what an occurrence still shows, looks at no more than 200 occurrences per delete (the
  rest counted in `more`), passes over whatever it cannot read and never refuses the delete itself
  (the kernel still refuses deleting a template as a whole while someone else holds a lock on one
  of its occurrences: 409 `lock.held`, `id` of the occurrence); the
  occurrences stay as single tasks, the generator goes with the template as before. On kernels
  where references protect their target (checked on the end state of the order, after the delete
  hooks), the unlinking frees the template; occurrences the deleter may not write keep holding it,
  and a dry run of the order shows the outcome with the hooks.
- Deleting an object that carries types of other modules (not `tasks`, not the kernel's `base`) is
  refused unless the caller may delete the object as a whole, holds the right to delete one of
  those types, or is the carrier of one of those modules (not the module's own account); a task's rights
  alone never delete another module's object. The hook `onTaskDelete` checks it in phase `before`
  (`tasks.delete_reserved`, 422, `params`: `id` and the modules the caller sees); a type the
  caller cannot see counts as another module's, and where the caller sees none of the modules
  (such as `base:Person` without the right to read it) the refusal says that a hidden type holds
  the delete back (`hidden: true`). The check rests on the right to delete, not to
  write, so frozen objects are judged like any other and a frozen task of the module's own is
  deleted by whoever may delete it. Objects whose types all belong to `tasks` are unaffected. The
  check refuses only deletes the kernel would refuse as well and says why; a part of a frozen whole
  is left to the kernel (`object.frozen`). Deleting a top task deletes the subtasks hanging under
  it with it, also old subtasks on another module's object (from before such subtasks were
  refused); parts deleted with a whole run no hooks of their own. `onTaskDelete` is marked
  `impersonates: ["system"]` to read the object and the caller's account also as the module's
  account; it writes only in the caller's identity.
- Profile `tasks:system`: new right `freeze` on `tasks:Task`, `tasks:Deadline` and
  `tasks:Escalation`, the types a closed task of the module's own carries (the kernel asks `freeze`
  on each explicit type of the object; the right on the top task covers its subtasks), only in the
  module's rooms `tasks` and `tasks-trays`. No profile of the module gives `freeze` to anyone else.
- Profile `tasks:worker`: `delete` on `tasks:Task`, `tasks:Deadline`, `tasks:Open` and
  `tasks:Escalation` moves from `root` to the module's rooms `tasks` and `tasks-trays`; `read`,
  `write` and `create` stay at `root`. Deleting or freezing a whole object may be decided by a
  right on one of its types at its room, so a right on the module's types at `root` must not reach
  every object a task hangs on. The module's account keeps `create` and `delete` on `tasks:Open`
  and `tasks:Escalation` at `root`: it attaches and detaches the marker and the record at tasks in
  any room. **Known gap** until the kernel has a right of its own for detaching a type: with these
  rights at `root`, wherever a right on one type decides deleting a whole object, the module's
  account reaches every open or escalated task in any room: the module's own plain tasks as well as
  another module's object (for which the delete guard stops it). The module's code never deletes
  such an object.
- Migration of `escalatedAt` (in `escalate`): one locked task no longer holds back its section. A
  temporary conflict (`lock.held`, `value.reserved`, `order.retry`, `tenant.busy`) refuses only its
  order; the task the kernel names is left out at once, named in `migration.failed`, and the rest of
  the order is written again in the same transaction (task by task when the kernel names no task),
  so the section goes on at its speed. No order is sent past the migration's window, retries
  included: the section then ends with what it wrote, and the rest follows in the next run. An order that aborts the section sends only its own 25 tasks
  one by one and writes the section again without the refused one; a refused end that names a task
  writes the section again without it. A refused task is not tried again in the same run. Before, a
  single locked task discarded its whole section in every run, the one-by-one fallback got only a
  few tasks through in its 1 s, often without reaching the locked task, and the migration crawled
  until the lock was gone.
- **Upgrade notes:**
  - **The first runs freeze the old stock.** From the first day after the upgrade, every tree that
    has been closed for 30 days is frozen, in pieces: as many trees as fit into 4 s per hourly run
    (about 30), the rest in the following hours (`stopped: "deadline"` in the run's answer). Reopening such a
    task is no longer possible afterwards. Before upgrading, reopen what must stay changeable, or
    plan to open new tasks instead.
  - What operators see: a new generator `schedule:freezeClosed` (hourly) as `tasks:system`; its run
    log lists `frozen` ids, `skipped` trees with a reason (`open`, `recent`, `running_series`,
    `role`, `foreign`, `too_large`, `not_freezable`, `gone`) and `failed` trees with the kernel's
    error. Skipped trees are read again in later runs (the start of the run moves on hourly, so they do
    not stop the others; beyond 5,000 candidates held back for good the run may still not reach
    the rest); a growing `skippedCount` with `running_series` means many series whose closed
    template waits for the series to end.
  - Other modules that freeze tasks themselves may go on doing so; a tree frozen by someone else is
    left alone.
  - **Workers delete tasks only in the module's rooms.** A task in another room (beside a document,
    in a project's room) is deleted, and its escalation record detached to arm it again, only by
    someone with a right to delete at that room. Give such a right where people must delete tasks
    there.
  - **Freezing skips trees outside the module's rooms:** the module's account holds `freeze` only in
    `tasks` and `tasks-trays`; a tree that lies only in other rooms is named in `skipped` with the
    reason `not_freezable` in every run and stays changeable.
  - Other modules: deleting your object that carries a task needs `delete` on one of your types on
    it (or your carrier); `delete` on `tasks:Task` alone is refused with `tasks.delete_reserved`.
  - Deleting a template: the module unlinks the occurrences from the series where the deleter may
    write them; the kernel ends the remaining links with the template. On kernels where references
    protect their target, occurrences the deleter may not write keep the template from being
    deleted; a dry run of the order names them.

## 0.8.0-alpha.2 — escalation as a record, one transaction per task (2026-12-25)

Needs kernel 0.13.0-alpha.2 or later with explicit transactions for module code (WIT
`i3cm:module@0.13.0`, feature `module-transactions`); 0.13.0-alpha.1 is not enough. `minKernel` is
now `"0.13.0-alpha.2"`: a `"0.13.0"` would be met by every 0.13.0 pre-release, alpha.1 included.
Kernels 0.12.2 to 0.13.0-alpha.1 do not read a pre-release in `minKernel` and refuse the package
with `module.bad_part`. The component is built against the WIT of kernel tag v0.13.0-alpha.3.

- The calendar page is titled "Task calendar" (German "Aufgabenkalender") through a translated title, so it is told apart from a calendar of appointments.
- New facet `tasks:Escalation` (`@requires(Task)`, `@movesWithHost`): `escalationAt` (when),
  `escalationTargets` (the IDs of `escalateTo` at that time, as text) and `escalationReason`
  (`overdue` or `reminder`; `reminder` only for a task with a deadline facet). The prefix keeps the
  names apart from other modules' facets on tasks. It replaces the attribute `escalatedAt`, which
  the module no longer writes. The targets are no references, so a record of an escalation never
  holds a person or a group back from being deleted. It goes with `tasks:Task`; detaching it arms
  the escalation again (before: emptying `escalatedAt`).
- **Security fix:** whether a task belongs to another module's object no longer depends on what
  the writer may read. An account that could not read the other module's type on the object saw
  no owner and could clear or change the task's `role` (`role: null` passed). Now new `before`
  hooks of `onTaskStep` on `update` and `detach`, on the state before the step, refuse a change
  of a role of another module (`tasks.role_reserved`) and detaching such a task
  (`tasks.part_reserved`) by anyone but that module's carrier. The checks of the role, of
  attaching and detaching the task and of subtasks and parents read the object's types also as
  the module's account, count a type the writer cannot see as another module's, and count a
  task with a role of another module as that module's: no subtasks under it, and a series whose
  parent is such a task gets its next occurrence without it (`parentLeft`). A role or an
  `escalatedAt` sent back with the value it has passes, so clients may send whole parts. A writer
  whose account cannot be read as the module's account counts as no carrier.
- **Security fix:** `onSeriesStart` and `onSeriesEnd` are marked `hookOnly`. Before, anyone who
  may call the module could run them with parameters of their own, for example to remove the
  generator of a series whose rule is still set. Requests, schedules and calls from module code now get
  `module.hook_only` (400).
- `escalate` runs only as the module's account: a request or a call by any other identity is
  refused with `tasks.module_account_only` (422) before anything is read. Before, it escalated what
  the caller could read and write. It is marked `impersonates: ["system"]` to tell that identity.
- Errors name only what the caller reads itself: `type` of `tasks.part_not_allowed` and
  `tasks.subtask_not_allowed` and `modules` of `tasks.part_reserved` leave out types only the
  module's account reads. Detaching `tasks:Task` so that the caller reads nothing of the object
  any more is refused with `tasks.part_reserved` (before: `object.not_found`), unless the caller
  may write the whole object.
- After `tasks:Task` is attached again, the run attributes it brought back are cleared in the
  identity of the step, no longer as the module's account.
- Only the module's account writes the record: an update of `tasks:Escalation` by anyone else is
  refused (`tasks.escalation_reserved`, 422), and so is setting `escalatedAt` to a value
  (`tasks.escalated_at_reserved`, 422; the value it has passes, also as another RFC 3339 text of
  the same instant, checked before the update); sending `tasks:Escalation` back unchanged is
  refused too, so clients that write whole objects back leave it out;
  detaching the record and clearing `escalatedAt` stay open.
- `escalate` escalates each task in a transaction of its own (begin, one order, end): a task the
  kernel refuses (a lock, a right, a rule) is named in `failed` and stays as it was; the others go
  on, and the run succeeds. The cost budget and the limit of 2,000 candidates are gone: the run
  begins no task after 4 s of its call (`stopped: "deadline"`), and the next run goes on with the
  rest. A run whose transactions cannot be opened stops with that error id in `stopped`. A query
  the kernel refuses ends only its own pass (`queryFailed`, `stopped: "query"`). Open
  transactions of the module's account older than 15 s are rolled back first (`leftovers`).
- The answer of `escalate` changes: `{escalated, skipped, failed, stopped}`, `skipped` and `failed`
  at most 50 entries each (`skippedCount`, `failedCount` beyond), with `queryFailed`, `migration`
  and `leftovers` when there is something to report; `truncated` and the reason `oversized` are
  gone.
- Migration of `escalatedAt`: after escalating, with the rest of the call, the schedule turns tasks
  escalated by earlier versions (not frozen) into the record, `escalationAt = escalatedAt`,
  `escalationTargets` their `escalateTo`, `escalationReason` `overdue` where the due date lies
  before `escalatedAt` or the task has no deadline, else `reminder`, and clears `escalatedAt`. It
  works in sections of one transaction each (up to 300 tasks, orders of 25, written for half of the
  time left until 9 s of the call, the other half for its end); a section the kernel refuses stays in the old form (`discarded`) and its tasks are
  tried one by one for at most 1 s, so one refused task holds back no other. Frozen tasks keep
  `escalatedAt` for good; an `escalatedAt` that is no time is skipped (`unreadable`).
- German labels: `plannedAt` reads "Geplant für" instead of "Termin" in every view.
- The view `escalated` shows both forms (`escalatedAt` or `tasks:Escalation`), without groups: a
  group by due day would leave out tasks due on a day. Nodes show `escalatedAt` only: a node path
  cannot name an attribute of an attachable facet.
- The component moves from WIT 0.7.0 to 0.13.0. `may` now passes no fallback room; on an object that
  is not a room, `may(…, "create@tasks:Task")` has the meaning of WIT 0.10.0: whether a create in
  the object's own rooms and under its whole would succeed.
- **Upgrade notes:**
  - Kernel: 0.13.0-alpha.2 or later; on 0.13.0-alpha.1 every run of `escalate` fails.
  - Callers of `onSeriesStart`, `onSeriesEnd` or `escalate` through
    `POST /v1/modules/tasks/ops/{op}` are refused now; set or clear the rule of a task instead, and
    leave escalating to the schedule.
  - Hooks: `onTaskStep` also runs in phase `before` on `update` and `detach` of `tasks:Task`; it
    only reads. Changing `role` of another module's task, or detaching it, now needs that module's
    carrier even where the writer does not see the module's type.
  - Profiles: `tasks:reader` reads `tasks:Escalation`; `tasks:worker` writes and deletes it (the
    kernel asks `delete` on every type of an object it deletes, and `may(id, "write")` asks write
    on every type, as `adoptSeries` does; detaching the record arms the escalation
    again); `tasks:assignee` reads and writes it and `tasks:escalation` reads it; the module's
    account also creates it.
  - Other modules: to delete an object that carries an escalated task, detach `tasks:Task` first in
    the same order (the record goes with it), or give the deleting account `delete` on
    `tasks:Escalation`.
  - Readers of `escalatedAt`: read `tasks:Escalation` (`escalationAt`) as well. Until the hourly
    schedule has converted a task, and for good on frozen tasks, the old attribute is the only
    record; filters on `tasks:Task` that mean "escalated" read `escalatedAt.exists() or
    escalationAt.exists()`.
  - Side effect of the migration: each converted task runs `onTaskStep` as an update by the
    module's account. A `doneAt` left on an open task and a `waitingFor` left on a task that waits
    no more are cleared then, by the module's account; the audit trail names it.
  - The migration runs in the schedule, not in the `upgrade` hook: while the lifecycle hooks of a
    new version run, the kernel refuses requests of the module's own transactions that run the
    module's hooks. The upgrade itself therefore writes nothing new; the lifecycle hooks
    `unlinkRoleSeries` and `markOpenTasks` keep working in the kernel's sections and end at once
    for an upgrade from 0.8.0-alpha.1.

## 0.8.0-alpha.1 — hooks for kernel 0.13: one step hook, one check at the end of the order (2026-12-24)

Needs kernel 0.13.0 or later (`minKernel: "0.13.0"`; the alpha 0.13.0-alpha.1 loads it).

- The object hook `onTaskStep` (phase `after`) replaces `onDone` and the `after` part of
  `checkRule`. It runs after every create and update of a task, every attach and detach of a type
  of its object, and every link at `parent` and `subtasks`. It checks what depends on the step
  (who writes the role, who attaches or detaches the task at another module's object, that a task
  with a role is not closed, nothing hung under it) and writes the step's consequences: `doneAt`
  and `waitingFor` in the identity of the step, the marker `tasks:Open` as the module's account,
  and the next occurrence of a series. `complete` now writes only `status`; the hook adds the rest
  in the same order. Whether a step closes a task is told by the marker (the state before the
  step): a task created closed, and a change from `done` to `cancelled` or back, are no closing.
- The transaction hook `checkTasks` (phase `transaction`, read-only, as the module's account)
  replaces the commit part of `checkRule`: the rules on the end state of an order (both dates, a
  rule that does not parse, a role with a series, parent or subtasks, someone responsible for an
  attached task), with the objects the kernel names in `changed`, in pages of 100. Both dates on a
  task are now refused only at the end of the order; an order may pass through both.
- New facet `tasks:Open` (`@requires(Task)`, `@noFreeze`, `@movesWithHost`, no attributes): the
  module keeps it on every open task and every task with a role, and takes it off when the task is
  closed or detached. While it is there the kernel does not freeze the object or a whole it belongs
  to (`object.no_freeze`). `checkTasks` refuses an order that leaves it out of step
  (`tasks.open_marker`, 422).
- New rule: no subtask under the task of an object that carries another module's type, with or
  without a role (`tasks.subtask_not_allowed`, 422, `params`: `id`, `type`, `subtask`). Attaching
  another module's type to the object of a task with subtasks is refused the same way, and to one
  without a role that hangs under a parent with `tasks.part_not_allowed`. A series whose occurrence
  an earlier version hung under such a task gets its next occurrence without that parent
  (`parentLeft` in the answer), so closing goes on working. Known limit: a type another module's rule brings
  along (imprinted or implied) runs no attach hook, so these checks do not see it.
- Detaching `tasks:Task` also detaches `tasks:Open` in the same order (and an escalation facet once
  a later version brings that type).
- New lifecycle hook `markOpenTasks` (`activate`, `upgrade`, as `tasks:system`, in sections):
  attaches the marker to open tasks and tasks with a role of earlier versions; frozen tasks are
  left out.
- A series never gets two occurrences from one closing: closing, opening and closing again, also
  within one order, creates one; from `done` to `cancelled` or back creates none. Whoever closes a
  task without the right to create the next occurrence closes it all the same; the generator
  creates the occurrence at its next run. A used-up rule (`COUNT`, `UNTIL`) only marks the closed
  occurrence and removes the generator.
- The commit hooks and the `before` hook on `delete` are gone; the workarounds for kernels before
  0.12.9 (checks repeated after each operation) are removed. `onSeriesStart` and `onSeriesEnd`
  are unchanged.
- **Upgrade notes:**
  - Profiles: `tasks:reader` reads `tasks:Open`; `tasks:worker` writes and deletes it (the kernel
    asks `delete` on every type of an object it deletes); `tasks:assignee` reads and writes it and
    `tasks:escalation` reads it, as they do tasks; the module's account also creates it.
  - Other modules: attaching, updating and detaching a task need no rights on the marker. To delete
    an object that carries an open task or one with a role, detach `tasks:Task` first in the same
    order, or give the deleting account `delete` on `tasks:Open`. A profile meant to write the
    whole object adds `read` and `write` on `tasks:Open`. Before detaching a task with assignees,
    unlink all of the task's ends in the same order (the kernel refuses to detach a type whose ends
    are still linked).
  - Open tasks of earlier versions get the marker from `markOpenTasks` during the upgrade; until
    it has run the kernel holds orders on tasks back (`module.upgrade_pending`).
  - Where the module's account cannot read a task (a room it holds no profile in, a hidden object)
    the marker is not kept, and `checkTasks` does not check the task.
  - Operators: the audit trail now names a second writer on many task orders: `tasks:system`
    writes the marker (and, after an attach, clears the old run), while `doneAt` and `waitingFor`
    are written by the account of the order. A transaction entry's `by` may name both.
  - `onDone` and `checkRule` no longer exist.

## 0.7.0-alpha.12 — the task of another module's object is that module's (2026-12-20)

- `checkRule` refuses attaching `tasks:Task` to an object that carries another module's type
  (neither `tasks` nor `base`), and detaching it there (new `before` hook on `delete`), unless the
  order's identity may write the whole object (every type it carries; a module's operation in its
  user's identity, for instance) or the order runs as the carrier of one of those modules (from
  kernel 0.12.9 also a drone of one): `tasks.part_reserved` (422, `params`: `id`, `modules`). Before, a holder of `tasks:worker` could
  put a task on a module's object before the module did, or take the module's task away. Deleting
  the whole object is not affected. A task of one's own about such an object is a task object of
  its own that refers to it with `concerns`.
- **Upgrade note:** a task part attached by someone else before stays; the carrier of one of the
  object's modules can detach it.

## 0.7.0-alpha.11 — the upgrade repairs tasks with a role linked into a series (2026-12-20)

- New lifecycle hook `unlinkRoleSeries` (`activate`, `upgrade`, as `tasks:system`): removes the
  links `series`, `occurrences`, `current` and `currentOf` of tasks with a role, which versions up to
  0.7.0-alpha.9 let someone write by hand and which 0.7.0-alpha.10 refuses on every change of such a
  task. It works in sections well within the kernel's time limit (at most 10 orders each), can run
  twice, and ends at once for an upgrade from 0.7.0-alpha.11 or later; a tenant on 0.7.0-alpha.10
  gets the scan too. A task it cannot read is reported in `failed` and left for an administrator.
  An unlinking the kernel refuses (such as `lock.held`) fails the section and holds the module's
  sync in that tenant until the cause is gone; the next sync goes on from there.

## 0.7.0-alpha.10 — a task with a role is no part of a series (2026-12-20)

- `checkRule` also runs at commit when a task is linked into a series (ends `series`,
  `occurrences`, `current` and `currentOf`) and refuses it for a task with a `role`:
  `tasks.role_not_allowed` with `with` naming the end. Before, only a rule, a parent or subtasks were refused, and
  another task could be linked to an attached task as its occurrence by hand.
- **Upgrade note:** a task with a role that was already linked this way is refused on every update
  until the link is removed, as with `parent` and subtasks. The upgrade to 0.7.0-alpha.10 does not
  remove it; 0.7.0-alpha.11 does, and an administrator can unlink it by hand (operator guide,
  "Upgrading to 0.7.0-alpha.10"). A module's own order
  that unlinks the end and detaches the task in one go is not affected: the check runs on the end
  state of the order.

## 0.7.0-alpha.9 — waitingFor follows the status (2026-12-20)

- `waitingFor` is cleared once a task is no longer `waiting` (`onDone`).
- From kernel 0.12.9 a drone account of a module's form (`base:Registered` key
  `<module>:drone:<form>`) writes that module's role like its carrier; nothing changes in the code,
  a test holds it. A drone does not close a task with a role either.
- Attaching again also clears `description` when the attach does not write it; the kernel accepts
  `null` for a text attribute. References never come back: the kernel refuses to detach a type whose
  ends are still linked.

## 0.7.0-alpha.8 — attaching again starts a fresh run; attached tasks are not closed (2026-12-20)

- Fix for kernels before 0.12.9: a `tasks:Task` detached and attached again brought back its old
  values (`doneAt`, `escalatedAt`, an old due date, `status: done`). After an attach `checkRule`
  now clears, as the carrier of `tasks`, every attribute of the task's run that the attach did not
  write, and opens a task brought back closed when the attach names no status. A role brought back
  is cleared only when the module's carrier attaches; references stay. Modules
  that want a value on the new run write it in the attach itself.
- New refusal `tasks.status_reserved` (422): a task with a `role` is not set to `done` or
  `cancelled`, by anyone, `complete` included. An attached task ends only when its module detaches
  it; people work on it and the module offers its own operation to accept a state. Tasks closed on
  earlier versions are not stuck: only writing `status` is checked.

## 0.7.0-alpha.7 — a module's carrier is recognised in the hook (2026-12-20)

- Fix: a carrier does not see `base:Registered` on its own account, so on alpha.6 every write of
  `role`, also by the module's own carrier, was refused with `tasks.role_reserved`. `checkRule` now
  reads the order's account as the carrier of `tasks` (`impersonates: ["system"]`); the profile
  `tasks:system` gets read on `base:Registered` at `root`. `checkRule` is now `hookOnly`: no request
  calls it, so the carrier's read serves only the hook.
- `tasks.role_reserved` answers 422 (module code cannot answer 403; on alpha.6 it arrived as 400).

## 0.7.0-alpha.6 — checks on what was written run after the operation (2026-12-20)

**Withdrawn: use 0.7.0-alpha.7.** On this version no module could set the role of its objects.

- Fix: on kernels before 0.12.9 commit hooks get no `op`, so `checkRule` at commit never saw what an
  order wrote. A task could carry both `due` and `dueDate`, a written role was not checked against
  the object's types, and `tasks.part_not_allowed` did not fire. `checkRule` now also runs as an
  `after` hook on `create`, `update` and the `parent` link and makes these checks there, on the
  state right after the operation. The end-state checks stay at commit.
- `due` and `dueDate` must be settled in the operation that writes one of them (`due: null` or
  `dueDate: null` in the same update).
- `tasks.no_responsible` (attach without role or assignee) is only enforced from kernel 0.12.9 on.
- New refusal `tasks.role_reserved` (422): on an object that carries another module's type, only
  that module's carrier writes `role` (also `null`), and only a role of its own module. The holder
  of a role may work on the task but no longer hand it on by changing the role. Any write of
  `role` counts, also of an unchanged value: send `role` only to change it.
- A role is checked against the object's types right after the operation that writes it: attach
  the module's type before or together with the role.
- Upgrade: tasks created on alpha.4 or alpha.5 may carry both dates; find them with
  `due.exists() and dueDate.exists()` and clear one (`due: null` for a task due on a day).

## 0.7.0-alpha.5 — checkRule on parent links (2026-12-20)

- `checkRule` also runs when a task is linked under a parent (hooks on `link` at the ends `parent`
  and `subtasks`). A task with a role can no longer be hung under a task, or get subtasks, by a
  later link; before, only creating and updating were checked. Modules that attach tasks need no
  check of their own for this.
- New refusal `tasks.part_not_allowed` (422): an order that creates, attaches or links a task under a
  parent on an object that carries another module's type, with or without a role. Hung under a
  task, the object would become a part of its whole (read and deleted with it). Orders that only
  update such an object, or link a subtask under it, pass; types of `base` do not count.

## 0.7.0-alpha.4 — tasks due on a day carry only dueDate (2026-12-20)

- Tasks due on a day carry only `dueDate`; `due` is no longer kept at noon UTC as a mirror, and the
  hook `onDue` is gone. A task carries `due` or `dueDate`, never both: `checkRule` refuses a task
  with both when an order writes `due` or `dueDate` (422 `tasks.due_and_due_date`); to change the kind, clear the old attribute in the same
  order. Filters of views and escalation read both; the calendar reads `dueDate` as a source of its
  own (and no longer reads dates beyond the shown range). The views by due day (`due`, `upcoming`,
  `overdue`, `escalatedToMe`) and the deadline book group tasks due on a day under "—" until the
  kernel can group by either of two attributes. The next occurrence of a task due on a day gets
  only `dueDate`.
- The answers of `complete` and `advance` name `dueDate` instead of `due` when the new occurrence is
  due on a day.
- `upcoming` takes timed tasks through the whole seventh day (`due < today() + 8 days`), as it does
  tasks due on a day.
- Upgrading from 0.7.0-alpha.3: a task written with it carries `dueDate` and `due` at noon UTC.
  `checkRule` refuses that only for orders that write `due` or `dueDate`, so completing, escalating
  and series go on; such a task counts as overdue from noon UTC of its day (by `due`), and the
  calendar shows it once, on its day. Find them with `due.exists() and dueDate.exists()` and repair
  them with `due: null`.

## 0.7.0-alpha.3 — status cancelled, tasks due on a day (2026-12-20)

- New status `cancelled` on `tasks:Task` ("Cancelled"): ends a task without a result. Like `done`
  it closes the task: it leaves the views of open tasks, the named filter `open` and the calendar
  (unless closed tasks are asked for), is not escalated, gets `doneAt`, and a series goes on with
  its next occurrence. Views and filters that used `status != 'done'` now also leave out
  `cancelled`; modules that list open tasks with their own filter should do the same.
- New attribute `dueDate` (`LocalDate`) on `tasks:Task` for a task due on a day without a time. The
  new hook `onDue` keeps `due` at noon UTC of that day; writing another `due` without `dueDate`,
  or a `due` not at noon UTC along with it, clears it. Such a task is overdue (views `overdue`, `upcoming`, escalation) from the next day on in
  the tenant's time zone, the calendar shows it on its day without a time, and the next occurrence
  of a series is due on a day too. The views show `dueDate` ("Due day").
- The calendar reads dates one day beyond the shown range and keeps the entries whose day is in it,
  so tasks due on a day are found in every zone; cancelled tasks shown on request look closed.
- No migration: existing tasks keep their status and `due`, and get no `dueDate`.
- Documentation: the operator guide and the README describe the upgrade from 0.5 and locks on
  overdue tasks as the kernel 0.12.1 and later handle them (runs of a module that is not loaded are
  skipped, conflicts count as no failure, nothing rests); the behaviour of the kernel 0.12.0 stays
  described as such.

## 0.7.0-alpha.2 — views for tasks by role, escalation without tray costs (2026-12-20)

- New views `open` (every task that is not done, by status) and `roles` (open tasks with a role, by
  role), and the named filter `open`. Whoever holds a role finds the tasks of that role there; `mine`
  does not include them yet. The task views show `role`.
- Escalation no longer counts placements in trays, which this version never makes: a task costs 1
  plus 1 per target it links. Before, a target with many tasks made every escalation to it costly,
  and one with about 600 tasks was never escalated to (`oversized`).

## 0.7.0-alpha.1 — tasks from other modules' processes (2026-12-20)

A pre-release for the modules that attach tasks to their objects. Everything 0.6.0 says about
access and installing still holds.

- New attribute `role` on `tasks:Task`: the responsible role, as the name of a profile of the module
  that attaches the task (`mail:processOwner`). See
  [Tasks from other modules](docs/developer/types.md#tasks-from-other-modules).
- `checkRule` also runs when `tasks:Task` is attached to an existing object and refuses
  `tasks.no_responsible` (no role, no assignee), `tasks.role_invalid` (the role is no profile name of
  a module whose type the object carries) and `tasks.role_not_allowed` (a task with a role as a
  series, a subtask or the parent of subtasks).
- The role gives no access by itself: the module's profile for the role does. No view lists tasks
  by role yet; they show in `mine` for assignees and in the views by date.

## 0.6.0 — interim version for the kernel 0.12 (2026-12-16)

0.6.0 loads on the kernel 0.12, which refuses rights with conditions. It is an interim version:
**assigning a task or naming an escalation target gives nobody access to it yet.** It is meant for
test instances and demonstrations, not for tenants whose people work on their tasks only through
`tasks:assignee` or `tasks:escalation`. The CI builds and checks it against kernel tag `v0.12.6`.

### Before you install

- List the profile assignments (`GET /v1/assignments`) and end every assignment of
  `tasks:assignee` or `tasks:escalation` that was made **at a room** rather than in the root room:
  under 0.6.0 such an assignment gives every task in that room and below it.
- Do not assign profiles at the module room `tasks` while 0.6.0 is installed (see series below).
- **Upgrading from 0.5 on a server with kernel 0.12.0:** install the signed 0.6.0 package explicitly
  (`i3cm-server module install tasks-0.6.0.tar.gz`) before, or right at, the first start on kernel
  0.12.0. The kernel image 0.12.0 does not bundle 0.6.0 (it brings an older `tasks`), and a 0.5 you
  installed by hand would be kept; either way the series would come to rest. If a server did run kernel 0.12.0 with tasks 0.5, the kernel left tasks out, and also
  every module that requires `tasks`. Meanwhile the schedule `schedule:escalate` (and the schedules
  of those modules) was deleted; installing 0.6.0 creates it anew, without its old run log. The
  generators of the series (and other generators that call those modules) failed every hour and,
  after three failed runs, came to rest. After installing 0.6.0, as tenant administrator in every
  tenant: list the generators (`GET /v1/generators`) and resume each resting one of `tasks` and of
  the modules that require it (`POST /v1/generators/{id}/resume`). Kernel 0.12.1 is to skip such
  runs instead of counting them as failures.

### Access and profiles

- No profile carries a condition, a minus right or `selfService` any more.
- `tasks:assignee` and `tasks:escalation` act only in the new module room `tasks-trays`, where this
  version places nothing. Accounts that hold only one of them lose access to their tasks;
  accounts with `tasks:reader` and `tasks:assignee` still read all tasks but no longer write the
  ones assigned to them.
- `tasks:worker` no longer places or removes tasks. There is no operation to move a task into
  another room or under another parent; a subtask is hung under its parent in the order that
  creates it, which needs write on the parent.
- On the kernel 0.12 the rights on a task reach its subtasks, also in rooms where the person has no
  rights (a limit of four levels is planned in the kernel).
- A tenant administrator can give access by hand: a room, the tasks placed in it, and
  `tasks:assignee` assigned at that room.
- New module room `tasks-trays`, created by the module sync also in tenants where the module is
  already active. The module declares its colour (`color`), which the current kernel ignores.

### Views

- New view "Escalated to me" (`escalatedToMe`): the tasks whose escalation targets include the
  account or one of its groups.

### Operations

- `onDone` is marked `hookOnly`: only its hook runs it; direct calls are refused with
  `module.hook_only`. Complete a task with `complete` or by setting `status` to `done`.
- No operation acts as the module's account, and none is a data source.

### Series: the room of the next occurrence

- The next occurrence is created in a room of the completed one that the acting identity reads
  and may create tasks in; otherwise in the module room `tasks`, if it may create a task beside
  the completed one; otherwise it stays pending (`"pending": true`). The module reads no rooms on
  its own account.
- `advance` answers the cases the module tells before writing with success, `"pending": true` and a
  `reason` (`no_room`, `parent_not_writable`), no longer with an error: the generator does not count
  them as failed runs, stays active and creates the successor at the first run after the rights
  fit. Only refusals the module cannot foresee stay errors; the kernel rests a generator after
  three failed runs in a row (resume it with `POST /v1/generators/{id}/resume`) and at once when
  its owner account is deactivated or deleted (then another account takes the series over with
  `adoptSeries`).
- Known gaps until the kernel can create an object in the same rooms and under the same parent as
  another: successors of identities that read no rooms (an ordinary worker) move to `tasks` and
  stay there in later versions; completing fails with `rights.denied` for someone who may create
  only in single rooms they do not read; an occurrence in several rooms gets a successor in one;
  a room the occurrence has only through its parent may be chosen; a parent task the identity
  cannot read is left out of the successor.
- A parent task the identity may read but not write leaves the successor pending
  (`"reason": "parent_not_writable"`). The parent is never dropped for that reason.

### Frozen tasks

- Escalation leaves frozen tasks out (`_frozen = false` in its filters): they are neither
  escalated nor named. A task frozen during a run is skipped with the reason `frozen`.
- Escalation counts a cost budget per run, looks at no more than 2,000 candidates and answers
  `{"escalated", "skipped", "truncated"}`. An error of a run names the task in `params.task`.
- Escalation asks only for write on `tasks:Task` (`write@tasks:Task`); on the kernel 0.12
  `may(id, "write")` asks for every type of the object: a task that also carries a type of another module (a project step, for example) is
  escalated without any right of `tasks:system` on that type. A task the module's account may not
  write is skipped with `not_writable`.
- On kernel 0.12.0 a run of `escalate` fails as a whole when someone holds a lock on an overdue
  task; after three such hours `schedule:escalate` rests until resumed. Kernel 0.12.1 is to count
  such conflicts no longer as failures.
- A series ends, with `"seriesEnded": true, "frozen": true`, when its template or the parent task of
  its current occurrence is frozen; a done occurrence that is not frozen gets `advancedAt`. A frozen
  completed occurrence still gets its successor, without the mark.
- Freezing a parent freezes the occurrence with it, so it can no longer be completed; the
  generator's next run ends the series. A parent frozen just while a successor is being created
  makes the kernel refuse the order with `object.frozen` and abort it, completing included; the
  next run of the generator ends the series.
- An open current occurrence that is frozen (template and parent not frozen) can never be
  completed: the series stands still while its generator runs without effect.

### For developers

- New reasons in pending answers: `"reason": "parent_not_writable"` (in `complete`, `onDone`,
  `adoptSeries` and `advance`) and `"reason": "no_room"` (in `advance`; the other three answer
  `"pending": true` without a reason for that case). No caller sees an error for them.
- The type `tasks:Tray` and the code for trays, migration and repair are in the repository but
  not declared or dispatched; they belong to the next version.
- `test/module.test.mjs` checks the module declaration; the CI runs it.

## 0.5.0

Tasks, deadlines as a facet, ten views, the calendar page, series from recurrence rules and
hourly escalation, built for the kernel 0.11 line.
