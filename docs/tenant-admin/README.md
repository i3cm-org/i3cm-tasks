# Tenant administration: the `tasks` module

This page covers setting up the `tasks` module in a tenant: the profiles it brings, how to give people
access, deadlines and escalation, series, and what users see. Groups, profile assignments, invitations,
the tenant's time zone and rights in general are described in the kernel's
[tenant administration guide](https://github.com/i3cm-org/i3cm-base/blob/main/docs/tenant-admin/) and its
page on [profiles and rights](https://github.com/i3cm-org/i3cm-base/blob/main/docs/tenant-admin/profiles-and-rights.md).
The types and their attributes are described in [../developer/types.md](../developer/types.md), the
operations in [../developer/operations.md](../developer/operations.md).

## The module in a tenant

`tasks` is a mandatory module: it is active from the tenant's creation and cannot be deactivated.
There is nothing to activate. It brings the rooms `tasks` and `tasks-trays` (both below the root room;
since 0.9.0-alpha.1 `tasks-trays` holds the trays, see [Trays and absences](#trays-and-absences)), its
profiles and its account `tasks:system`, which escalates overdue tasks and keeps the trays. `GET /v1/modules` shows it with
`mandatory: true`.

Nobody can work with tasks until you give them a profile of the module.

## Profiles

**Since 0.9.0-alpha.1 assigning a task gives access again**, through the trays the module keeps
([Trays and absences](#trays-and-absences)); it needs the kernel 0.13.0-beta.5 or later. Versions 0.6.0
to 0.8 were interim versions in which assigning a task or naming an escalation target gave nobody
access to it ([Interim version 0.6.0](#interim-version-060)).

**Tasks of other modules (since 0.7.0-alpha.1; views since 0.7.0-alpha.2).** A module can attach a task to one of its objects and name
a responsible role: one of its own profiles, such as `mail:processOwner`. Whoever holds that profile
is responsible for that module's tasks, and the profile, not `tasks`, gives them access; they find these tasks in the views
`open` and `roles` (by role), not yet in `mine` ([Where the task shows](../developer/types.md#where-the-task-shows)). Assign it like any
profile of that module; the module's documentation names it.

| Profile | Grants (0.9.0-alpha.1) | Give it to |
|---|---|---|
| `tasks:reader` | read on all tasks and deadlines in the tenant | people who must see all tasks without changing them (controlling, auditors) |
| `tasks:worker` | everything of `tasks:reader`, and write and create on all tasks and deadlines; delete only in the module room `tasks` (since 0.9.0-alpha.1 no longer in `tasks-trays`); no place or remove | people who create, assign and manage tasks for others (team leads, dispatchers, the office) |
| `tasks:assignee` | read and write on tasks and deadlines, at the room of its seat | nobody: the module seats each holder in its own tray |
| `tasks:absenceOwner` | read, create, write and delete absences, at the room of its seat (delete since 0.9.0-alpha.2) | nobody: comes with the seat in the own tray |
| `tasks:escalation` | read on tasks and deadlines, at the room of its seat | nobody: the module seats each holder in its own watch room |
| `tasks:deputy` | read on tasks, deadlines and absences, at the room of its seat | nobody: the module seats a deputy while an absence runs |
| `tasks:absenceOffice` | read, create and write absences | the office that records absences for others: assign it **at** the room `tasks-trays` (or at one person's tray) |
| `tasks:absenceReader` | read absences | people who plan with absences: assign it at `tasks-trays` |
| `tasks:system` | what `tasks:worker` may, read on accounts and groups (`base:Carrier`), and keeping the trays in `tasks-trays` | nobody: it belongs to the module's account |

No profile carries a condition. The rights of `reader` and `worker` apply from the root room down, so
they cover tasks in every room. The profiles of the seats and the absence profiles name no room: they
act at the room where they are given, by the seat or by your assignment. Assigned without a room, at
the root room, `tasks:absenceOffice` would reach every absence in the tenant; that is allowed but
rarely meant.

**Workers also need to read accounts and groups.** Assigning a task, or naming an escalation target,
links the task to an account or group, and linking needs read on the other end. Give workers
`base:reader` as well, or another profile with read on `base:Carrier`. Without it, assigning fails as
if the account did not exist.

**Workers no longer place or remove tasks.** They cannot put a task into further rooms, take it out of
one, or hang an existing task under a parent that lies in other rooms. A subtask is hung under its
parent in the order that creates it; that needs write on the parent. Moving tasks between rooms is left
to tenant administrators.

## Trays and absences

Since 0.9.0-alpha.1 the module keeps two rooms per holder of tasks in `tasks-trays`: a **task tray**
(of the kind `tasks:tray`, also a folder) and a **watch room** (of the kind `tasks:watch`). The kernel
places every task into the task tray of each assignee and the watch room of each escalation target, and
takes it out again when the link goes. Each room has seats; a seat gives fixed profiles to whoever sits
on it, at that room:

- seat `holder` of the task tray: `tasks:assignee` and `tasks:absenceOwner`;
- seat `deputy` of the task tray: `tasks:deputy`;
- seat `holder` of the watch room: `tasks:escalation`.

Only the module fills the seats. You do not assign `tasks:assignee` or `tasks:escalation` yourself any
more; an earlier assignment of them without a room gives nothing and may be ended.

**Who gets trays.** Every person account, when it is created and, for accounts that exist already,
when the module is upgraded to 0.9.0-alpha.1; any other account or group at its first assignment or
as an escalation target. An account an agent uses on behalf of a person (a delegated account) gets no
tray: it cannot sit on a seat, so assigning a task to it gives it no access. Anyone who may write a
task can give any account or group read and write on it and its subtasks by assigning it.

**Absences.** A person records an absence (`tasks:Absence`: first day `from`, last day `until`, both
whole days in the tenant's time zone, and optionally a `deputy`, the ID of another account)
in their own task tray. While it runs, the deputy sits on the seat `deputy` of that tray and reads the
tasks in it, without writing. The module seats and unseats at once when an absence is written and
checks every hour. The deputy must be another person's or agent's account: not the person
themselves, not a group, not a drone's account, not a host's controller account, not an account used by an agent on behalf of a
person, and not a deactivated account (since 0.9.0-alpha.2). A deputy deactivated during an absence
is unseated within the hour. A deactivated account gets no tray; once it is active again it gets
one from the daily repair (since 0.9.0-alpha.3 also without open tasks; before, only while it
held open tasks, otherwise at its first assignment), and only then can it record an absence. An agent acting for a person cannot record, change or delete an
absence (deleting since 0.9.0-alpha.3; before, it could delete one that had not begun yet).
A deputy that may not stand in is named every hour in the answer of `syncDeputies`
(`passedOver`, with the reason) while the absence runs. Absences that ended more than 30 days ago
are deleted by the module.

**Deleting.** `tasks:worker` deletes only in the room `tasks`. A task in another room (beside a
document, in a project's room) is deleted by someone with a right to delete at that room; since
0.9.0-alpha.1 such a right also deletes another module's object together with its task. The trays of
an account or group that is deleted are removed by the module's daily repair.

## Interim version 0.6.0

*Applies to the versions 0.6.0 to 0.8; superseded by [Trays and absences](#trays-and-absences).*

| Who | 0.5 | 0.6.0 | Next version (planned) |
|---|---|---|---|
| Account with `tasks:assignee`, without `reader` or `worker` | reads and writes the tasks assigned to it | **no access** through the profile | reads and writes what is assigned to it, with its subtasks |
| Account with `tasks:assignee` **and** `tasks:reader` | reads all tasks, writes those assigned to it | reads all, **writes none** | reads all, writes those assigned to it, with subtasks |
| Escalation target with `tasks:escalation`, without `reader` | reads what would be escalated to it | **no access** through the profile | reads it; writes it once escalated |
| Account with `tasks:reader` or `tasks:worker` | all tasks | unchanged, except that workers no longer place or remove | unchanged |

**What is lost until the next version:** accounts that hold only `tasks:assignee` no longer read or
write their tasks; accounts with `tasks:reader` and `tasks:assignee` no longer write their tasks (they
still read all); accounts that hold only `tasks:escalation` no longer read the tasks escalated to them;
workers no longer place or remove tasks.

**Two exceptions, where rights grow:**

1. **Old assignments at a room.** If you assigned `tasks:assignee` or `tasks:escalation` under 0.5 at a
   room X (`room` on the assignment) rather than in the root room, the right now acts at X without the
   condition: the holder reads and writes (with `tasks:escalation`: reads) **every** task in X and in
   the rooms below it, not only those assigned to it. The module cannot see or end such assignments.
   **Before installing 0.6.0**, list the assignments (`GET /v1/assignments`), look for these two
   profiles with a room, and end them.
2. **Rights pass to subtasks.** On the kernel 0.12 the rights on a task reach its subtasks, also those
   lying in rooms where the person has no rights. Whoever reaches a parent task through a room reaches
   its subtasks. The kernel brings this, not the package, but it applies from the first day. Today
   subtasks of every level are reached; a limit of four levels is planned in the kernel, not in place
   yet.

**Not enforced.** `tasks:worker` may create tasks in every room, also directly in `tasks-trays`. Such a
task is then read and written by everyone who holds `tasks:assignee` without a room, and read by
everyone who holds `tasks:escalation` without a room, whether the assignment comes from 0.5 or was made
later; and their rights pass on to its subtasks. The module's pages do not offer that room, and the
next occurrence of a series is never created there. Do not create tasks there.

**What keeps working:** assigning and naming escalation targets (as data on the task); the views "My
tasks" and "Escalated to me" (they show what the account may read anyway); escalation, which still marks
overdue tasks and adds their targets to the assignees, only no access follows from it; series, the
calendar and deadlines.

**Giving access by hand.** To let someone work on particular tasks in 0.6.0, a tenant administrator can
do by hand what the next version will do: create a room, place the tasks in it (`place`) and assign
`tasks:assignee` to the person at that room (`POST /v1/assignments` with `room`). Giving
`tasks:reader` or `tasks:worker` instead opens **all** tasks to them.

## Giving people access

Profiles are given to groups or accounts with `POST /v1/assignments` (it needs the right to grant
rights). A typical tenant in 0.6.0 (`tasks:assignee` and `tasks:escalation` give nothing in this
version; see [Interim version 0.6.0](#interim-version-060)):

```sh
# team leads create and assign tasks
curl -X POST -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
     -d '{"profile": "tasks:worker", "carrier": "<group of team leads>"}' $SERVER/v1/assignments
curl -X POST -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
     -d '{"profile": "base:reader", "carrier": "<group of team leads>"}' $SERVER/v1/assignments
```

Tasks can be assigned to accounts or to groups: a task assigned to a group shows under "My tasks" of
every member who may read it; in 0.6.0 assigning does not by itself give read or write. Agents get an agent account with the same profiles as a
person in their place, and a token (see the kernel's guide, "Tokens for agents").

## Deadlines and escalation

**Due dates and deadlines.** Every task may have a due date (`due`). A task becomes a **deadline** by
carrying the facet `tasks:Deadline` in addition: its date is still the task's `due`, and the facet adds
the direction (`against_us`: we must act in time; `for_us`: the other side must), an advance reminder
date (`reminderAt`), what happens when it passes (`effect`) and its legal or contractual basis (`basis`).
Deadlines appear in the deadline book and the calendar; a deadline is completed like any task.
A copy (the kernel's `clone`) carries no deadline (since 0.8.0-alpha.6), whether a task or an object a
task hangs at is copied: set the deadline again on the copy where it has one of its own, so the same
deadline does not stand twice in the deadline book. Before, copying an object of another module whose
task carried a deadline failed with `integrity.violated`.

**Escalation.** Once an hour the module's account escalates every open task whose `escalatedAt` is
empty and that is

- a deadline against us whose advance reminder date has come (without one: whose due date has passed),
- or a task without a deadline whose due date has passed.

Deadlines for us are never escalated. Escalating sets `escalatedAt` and adds the task's escalation
targets (`escalateTo`) to its assignees, so the task shows under their "My tasks"; a task without
targets is only marked. A task is escalated once; emptying `escalatedAt` arms it again. A frozen task
is never escalated and not reported, however overdue it is.

To set this up:

1. In 0.6.0 escalation targets see an escalated task only if they may read it anyway (for example with
   `tasks:reader` or `tasks:worker`, or by hand through a room, see above). From the next version on, a
   target reads the task in the view "Escalated to me" before the escalation already, and may work on it
   once it is escalated.
2. Let workers fill in `escalateTo` (and, for deadlines, `reminderAt`) when they create tasks. Groups are
   good targets: "the team leads of accounting" stays right when people change.
3. Set the tenant's time zone (`PUT /v1/tenant/time-zone`), so that "today" in the views is your
   calendar day.

An example order that creates a deadline against us with an advance reminder, assigns it and names an
escalation target (room: the module room `tasks`, its id from `GET /v1/rooms`):

```json
{"ops": [
  {"op": "create", "ref": "t", "room": "<tasks room id>", "types": {
    "tasks:Task": {"subject": "Appeal against the tax assessment", "status": "open", "due": "2027-01-15T23:59:00Z"},
    "tasks:Deadline": {"direction": "against_us", "reminderAt": "2027-01-08T08:00:00Z", "basis": "tax code"}}},
  {"op": "link", "reference": "tasks:Task.assignees", "from": "t", "to": "<account or group id>"},
  {"op": "link", "reference": "tasks:Task.escalateTo", "from": "t", "to": "<supervisor group id>"}
]}
```

## Series

A series is a task with a recurrence rule (`recurrence`, e.g. `FREQ=MONTHLY;BYMONTHDAY=-1`). The next
occurrence is created when the current one is done or cancelled, dated by the rule after the completed task's due
date. The supported rules are listed under [supported rules](../developer/operations.md#supported-rules).

- **Who may start a series.** Whoever sets the rule owns the series. They need the right to create
  tasks (in practice `tasks:worker`); an assignee cannot start one (`tasks.series_needs_create`). Drone accounts cannot own series (`tasks.series_needs_person`).
- **With whose rights it runs.** Each series has a generator of the module (`series:<template id>`) that
  runs hourly in the owner's identity, with the owner's rights at the time. Assignees complete
  occurrences as usual; the next one is created by the owner's generator.
- **When the owner leaves.** If the owner is deactivated or deleted, the generator rests at once;
  resuming it does not help. Let someone who may write the template and create tasks take the
  series over: `POST /v1/modules/tasks/ops/adoptSeries` with `{"id": "<template>"}`. Their generator
  replaces the old one, and an occurrence already closed is followed up. If the owner only lacks a
  right (no room for the successor, a parent they may not write), the generator does not rest: its
  runs answer `"pending": true` with the reason, and the series goes on once the right is there or
  someone who has it adopts the series.
- **When a generator fails.** A run the module cannot foresee failing (for example `rights.denied`
  for someone who may create only in single rooms) counts as a failure; after three in a row the
  kernel rests the generator and shows a notice under `GET /v1/generators/notices`. Remove the
  cause, then resume it with `POST /v1/generators/{id}/resume` (missed runs are not made up), or let
  someone adopt the series.
- **Ending a series.** Empty the rule on the template or delete the template; an `UNTIL` or `COUNT` in
  the rule ends it as well. Deleting the template unlinks the occurrences from the series where the
  deleting person may write them (since 0.8.0-alpha.3); they stay as single tasks. Since kernel
  0.13.0-beta.1 the kernel no longer ends the remaining links itself: an occurrence still pointing
  at the template keeps it from being deleted (`object.referenced`, naming the occurrence where the
  person may read it), and nothing of the delete stays. This happens where the person may not
  write an occurrence, and for a template with more than 500 occurrences. The way out: someone who
  may write the occurrences unlinks `series` there first, in orders of their own (or empties the
  rule to end the series), then deletes the template. Freezing the template, or the parent task of the current occurrence,
  ends it too: the generator is removed, and completing says `"frozen": true`
  ([frozen series](../developer/operations.md#frozen-series)).
- **Where the next occurrence goes (0.6.0).** In a room of the completed occurrence that the person
  (or the owner's generator) reads as a room and may create tasks in; otherwise in the module room
  `tasks`, if they may create tasks beside the completed occurrence; otherwise the next occurrence
  stays pending: the generator's runs answer `"pending": true, "reason": "no_room"` without failing,
  and the first run after the rights fit creates it. The module reads no rooms on its own account
  to decide. What this means for you:
  - People with `tasks:worker` in the root room read no rooms, so **their successors move to the
    room `tasks`**, and later versions keep them there. To put a series back, move its current
    occurrence into its room by hand.
  - **Do not assign profiles at the room `tasks`** while 0.6.0 is installed: such an assignment
    reaches every successor that moved there, also from rooms its holder does not reach otherwise.
  - Someone who may create tasks only in one room and below, completing an occurrence in a room
    below it, gets `rights.denied`: for the owner of the series completing fails, for others the next
    occurrence stays pending. Let someone with `tasks:worker` in the root
    room complete such occurrences, or assign the person at the room of the occurrence itself.
  - An occurrence in several rooms gets a successor in one of them.
  - A parent task the person may read but not write leaves the successor pending
    (`parent_not_writable`, in the answer of every run of the generator, which stays active); one
    they cannot read is left out of the
    successor. People with `tasks:reader` or `tasks:worker` read every task, so the second case
    does not affect them.

  All gaps: [the room of the next occurrence](../developer/operations.md#the-room-of-the-next-occurrence).

## What users see

- **Views** (in the navigation of the web interface; also through the API and the file system):
  "My tasks", "Due and overdue", "Due within 7 days", "Overdue", "Deadline book",
  "Deadline reminders", "Resubmissions", "Follow-ups", "Open", "By role", "Projects" (tasks with
  subtasks), "Escalated" and "Escalated to me". Every view shows only what the user may read; closed
  tasks (done or cancelled) are left out, except in Projects.
- **A "Done" button** on every task. Completing records when the task was done; setting the status back
  clears it. The status "Cancelled" ends a task without a result; it counts as closed like a done
  one, and a series goes on with its next occurrence.
- **Due on a day:** a task can be due on a day instead of at a time ("Due day"). It is overdue and
  escalated from the next day on, in the tenant's time zone (`PUT /v1/tenant/time-zone`; without
  one, the server's zone `I3CM_TIMEZONE`, else UTC). In "Due and overdue", "Due within 7 days", "Overdue",
  "Escalated to me" and the deadline book such tasks stand under "—" (no date) for now; the calendar
  shows them on their day.
- **The page "Task calendar"** (work page with its icon): due dates, deadlines with their direction, advance
  reminders, appointments, resubmissions and follow-ups by month or week, in the browser's time zone.
  It shows what the user may read, like the views. From 0.8.0-alpha.8 the page is listed only for
  accounts that see the module: a guardian, a holder of one of its profiles (also `tasks:assignee`
  or `tasks:escalation` alone), an account that reads `tasks:Task` or `tasks:Deadline`, or one that
  reads one of its rooms. An account without any access to tasks no longer sees an empty calendar.
- **The search in the header** (since 0.8.0-alpha.5) finds tasks by subject, description and whom
  they wait for, with an icon by status; a hit opens in "My tasks", "Open", "Projects" or "By
  role" where that view shows the task. It finds only tasks the user may read. After the upgrade
  the kernel rebuilds the tenant's search index in the background; until it is done tasks may be
  missing from the hits.
- **Subtasks** below every task: a project is a task with subtasks, a checklist is the ordered list of a
  task's subtasks. Subtasks live and are deleted with their task.
- **Deleting an object with an open task** (since 0.8.0-alpha.4) is refused with
  `tasks.open_task_hidden` when the person deleting cannot see the task, so open work does not
  disappear unseen. Ask whoever works on the object to close or detach the task first, or let
  someone who may see it delete the object. A closed task goes with its object.
- **Whom a task waits for** (`waitingFor`) is kept only while its status is "Waiting": writing it
  while the task does not wait is refused with `tasks.waiting_for_needs_waiting` (since
  0.8.0-alpha.4) instead of being dropped unseen. Set the status to "Waiting" in the same step.
- **Closed tasks freeze after 30 days** (since 0.8.0-alpha.3). Once a task and all its subtasks have
  been closed for 30 days, the module freezes them together, once a day: they can no longer be
  reopened or changed; open a new task instead. A project with one open or recently closed
  subtask waits as a whole; the template of a running series waits until the series ends.
- **Tasks never keep people or objects from being deleted** (since 0.8.0-alpha.7, kernel
  0.13.0-beta.2). Deleting a person, an account, a group, or a document, mail or customer a task is
  about is no longer refused because a task names it as assignee, escalation target, editor or in
  "Concerns": the delete takes it out of those tasks, which get a new version. You need no right on
  the tasks for that. A task whose last assignee is deleted stays open without one: look for such
  tasks in "Open" and assign someone. An escalation record keeps naming whom it escalated to.
  Series still hold together: an occurrence keeps its template, and a template its current
  occurrence, from being deleted (for the template see "Ending a series" above).

What the screens look like and how module authors extend them is in [../developer/ui.md](../developer/ui.md).

## Background

The design of the trays and the absences is recorded in the decisions
[0010](../decisions/0010-assignee-access-through-trays.md) and
[0016](../decisions/0016-trays-as-room-kinds-with-seats.md).
