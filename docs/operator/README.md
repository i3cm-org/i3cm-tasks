# Operator guide: the `tasks` module

This page covers what an operator of an i3cm instance needs to know about the `tasks` module. Everything
that applies to every module (installing packages, trusted keys, module sync across several containers,
backups) is described once in the kernel's
[operator guide](https://github.com/i3cm-org/i3cm-base/blob/main/docs/operator/) and only referred to
here. Setting the module up inside a tenant is described in [../tenant-admin/](../tenant-admin/README.md);
how the module is built is in [../architecture.md](../architecture.md).

| Topic | Section |
|---|---|
| package, versions, kernel version | [Package and versions](#package-and-versions) |
| installing a newer version, upgrades | [Installing and upgrading](#installing-and-upgrading) |
| the module's own account | [The module's account](#the-modules-account-taskssystem) |
| what runs on its own, and its load | [Schedules and generators](#schedules-and-generators) |
| settings | [Configuration](#configuration) |
| errors and notices | [What an operator sees](#what-an-operator-sees) |
| backups | [Backups](#backups) |
| the interim version 0.6.0 | [Interim version 0.6.0](#interim-version-060) |
| upgrading from 0.5 | [Upgrading from 0.5 to 0.6.0](#upgrading-from-05-to-060) |
| upgrading to 0.7.0-alpha.10 | [Tasks with a role linked into a series](#upgrading-to-070-alpha10-tasks-with-a-role-linked-into-a-series) |
| checking 0.6.0 on a test instance | [Testing on a server](#testing-on-a-server) |
| upgrading to 0.9.0-alpha.1: trays and absences | [Trays](#trays-090-alpha1) |
| protected rooms, hook reports (0.9.0-alpha.3) | [Protected rooms](#protected-rooms-090-alpha3) |

## Package and versions

- **Mandatory module.** `tasks` is delivered with the kernel image and is active in every tenant from
  the tenant's creation (`init-tenant`); tenants cannot deactivate it, and other modules may depend on
  it. An operator normally installs nothing for it.
- **Package.** A release is a package `tasks-<version>.tar.gz` with its signature `tasks-<version>.tar.gz.sig`.
  It holds the catalog part (types, views, profiles), the texts, the UI template and browser code, and
  the module code as a WebAssembly component (`module.wasm`). Packages are built from a tag
  `v<x.y.z>` and signed in the release pipeline with the key of i3cm-org, which every instance trusts
  without configuration. A package built by hand loads only when it is signed with a key the instance trusts, or on a
  development instance.
- **Kernel version.** The module requires the module `base` (the kernel). The released 0.5.0 is built
  and checked against the kernel 0.11 line. 0.6.0 is made for the kernel 0.12: the CI builds it and
  checks its catalog against the kernel tag `v0.12.6`; that it loads and runs on a server is
  verified by a server test on a test instance, not by the CI. The kernel images up to 0.12.7
  bundle an older `tasks` that does not fit them; install the signed 0.6.0 package explicitly
  ([Upgrading from 0.5 to 0.6.0](#upgrading-from-05-to-060)).
- **Versions.** The latest release is 0.6.0 (2026-12-16), an interim version for the kernel 0.12;
  the pre-releases 0.7.0-alpha.1 to 0.7.0-alpha.12 add tasks other modules attach, the status
  `cancelled` and tasks due on a day. 0.6.0 loads on
  the kernel 0.12, but assigning a task gives no access in it
  ([Interim version 0.6.0](#interim-version-060)). i3cm is not stable before 1.0: pin exact versions
  of the kernel and of the module, and read the release notes before an upgrade.

## Installing and upgrading

**The bundled version.** At start the server copies the mandatory modules from the image into the
modules directory when they are missing or came from an older image. A new kernel image brings the
`tasks` it bundles without any step of yours; check which version that is. The kernel images up to
0.12.7 bundle an older `tasks` than 0.6.0, so install 0.6.0 yourself (below).

**A newer version than the bundled one.** Install the signed package like any module (details in the
kernel's [tenants-and-modules.md](https://github.com/i3cm-org/i3cm-base/blob/main/docs/operator/tenants-and-modules.md#installing-modules)):

```sh
i3cm-server module install tasks-<version>.tar.gz          # reads tasks-<version>.tar.gz.sig
i3cm-server module install tasks@<version> --registry <url or file>
```

The package is in force after the next start of the main containers. Note that a version you installed
yourself is kept on later starts: from then on a new kernel image no longer updates `tasks` for you, so
install the matching `tasks` release with every kernel upgrade. To roll back, install the earlier
package again.

**What an upgrade changes in the tenants.** After the start the kernel's module sync brings every
tenant to the installed version: the module's profiles get the rights of the new version, a missing
module room or carrier is created, and the carrier keeps its profile. From 0.7.0-alpha.11 the module
declares lifecycle hooks (`activate`, `upgrade`): they remove series links of tasks with a role
that earlier versions let someone write by hand
([Tasks with a role linked into a series](#upgrading-to-070-alpha10-tasks-with-a-role-linked-into-a-series)),
in sections, and end at once when the tenant ran 0.7.0-alpha.11 or later before. Apart from that an
upgrade migrates no data, and all tasks, deadlines and series stay as they are. The series generators of existing series (see below) keep running, except
after tasks 0.5 ran on the kernel 0.12.0: see [Upgrading from 0.5 to 0.6.0](#upgrading-from-05-to-060).

## Interim version 0.6.0

0.6.0 makes the module loadable on the kernel 0.12, which refuses rights with conditions. Its profiles
`tasks:assignee` and `tasks:escalation` no longer carry conditions and act only in the new module room
`tasks-trays`, where this version places nothing; `tasks:worker` no longer places or removes tasks. The
module sync creates `tasks-trays` also in tenants where the module is already active.

- **What users lose until the next version:** accounts that hold only `tasks:assignee` or only
  `tasks:escalation` no longer reach their tasks; accounts with `tasks:reader` and `tasks:assignee` no
  longer write the tasks assigned to them.
- **Where rights grow:** assignments of `tasks:assignee` or `tasks:escalation` made at a room (not in
  the root room) now give every task in that room and below it; and rights on a task reach its subtasks.
  Before installing 0.6.0, have the tenant administrators end such assignments
  ([details](../tenant-admin/README.md#interim-version-060)).
- **Where it fits:** test instances. It is not suitable for tenants in which people work on their
  tasks with `tasks:assignee` alone.
- It declares no lifecycle hooks: installing it migrates no data.

## Upgrading to 0.7.0-alpha.10: tasks with a role linked into a series

From 0.7.0-alpha.10 a task with a `role` (a task another module attached to its object) is no part
of a series. Up to 0.7.0-alpha.9 someone could still link such a task by hand with a series, at
one of the ends `series`, `occurrences`, `current` or `currentOf`. After the upgrade, every
change to such a task is refused with `tasks.role_not_allowed` (`params.with` names the end), the
status included, until the link is gone. The module that attached the task can still detach it
when the cause is gone, in an order that also removes the link.

0.7.0-alpha.10 does not remove these links itself. From 0.7.0-alpha.11 the module's `upgrade`
hook does (as `tasks:system`, in sections), so install 0.7.0-alpha.11 rather than 0.7.0-alpha.10.
The sync's answer names the tasks it repaired (`unlinked`) and those it could not read
(`failed`). If the kernel refuses an unlinking, most likely `lock.held` because someone holds a
lock on the task, the whole section fails and the module's sync in that tenant stays undone
(`module.upgrade_pending`) until the lock has expired; the next sync goes on where it stopped.
To repair a task by hand, on 0.7.0-alpha.10 or one named in `failed`, a tenant administrator
removes the link in an order, one operation per end the error names:

```json
[{ "op": "unlink", "id": "<task>", "end": "occurrences" }]
```

The task the link pointed to stays as it is (an occurrence loses its `series`). Links like these
only came from writing the reference by hand; the module itself never links a task with a role
into a series.

## Upgrading from 0.5 to 0.6.0

Install the signed 0.6.0 package explicitly, before or right at the first start on a kernel of the
0.12 line (`i3cm-server module install tasks-0.6.0.tar.gz`, in force after the next start). The kernel
images up to 0.12.7 do not bundle 0.6.0, and a 0.5 you installed by hand would be kept. tasks 0.5
does not load on the kernel 0.12 (`module.conditions_unsupported` for the profile
`tasks:assignee`); the kernel leaves it out, and every module that requires `tasks`, until 0.6.0 is
installed.

**Kernel 0.12.1 and later:** while tasks is left out, its runs are logged as `skipped` and count as
no failure. `schedule:escalate` and the series generators are kept and stay active; nothing rests
and nothing is deleted. A server test on 0.12.6 showed this for the schedule and the series
generators of `tasks`; for modules that require `tasks` the kernel's release notes say the same. Nothing is escalated and no occurrence is created
meanwhile. After installing 0.6.0 the next run of `schedule:escalate` escalates what became overdue,
and completing a current occurrence creates its successor again. Nothing to resume.

**Kernel 0.12.0 only:** there, the kernel deleted `schedule:escalate` (and the schedules of the
modules that require `tasks`); installing 0.6.0 creates it anew and active, without its earlier run
log. The series generators (and other generators that call those modules) failed every hour and
came to rest after three failed runs. After installing 0.6.0, as tenant administrator in every
tenant: list the generators (`GET /v1/generators`) and resume each resting one of `tasks` and of the
modules that require it (`POST /v1/generators/{id}/resume`). Better: do not run tasks 0.5 on the
kernel 0.12.0 at all.

## Testing on a server

0.6.0 is checked by the CI only against the catalog of the kernel tag `v0.12.6`; whether it loads
and behaves is shown on a test instance running a kernel of the 0.12 line it is made for.
Install the signed package explicitly, once in a new tenant and once over a tenant that ran 0.5,
then check:

- **Loading:** the module loads without `module.conditions_unsupported`; the room `tasks-trays`
  exists in both tenants; the tenant records version 0.6.0; `complete`, `advance` and `escalate`
  run. Calling `setParent` is refused as an unknown operation.
- **Access:** an account with only `tasks:assignee` (assigned without a room) does not read a task
  assigned to it, and "My tasks" is empty; an account with `tasks:reader` and `tasks:assignee`
  reads the task but cannot write it; a worker reads and writes it; nobody reads or writes more
  than under 0.5. A worker's `place`, `remove` or `move` on a task is refused.
- **Exceptions:** an assignment of `tasks:assignee` at a room X made under 0.5 gives every task in
  X (also unassigned ones) until it is ended, then none. A task created directly in `tasks-trays`
  is reached by every holder of `tasks:assignee` without a room.
- **By hand:** a room X with a task placed in it and `tasks:assignee` assigned at X lets the account
  read and write that task and no task outside X.
- **Subtasks:** a worker who writes a parent creates a subtask under it in one order; with only read
  on the parent the order fails; hanging an existing task under a parent in other rooms needs
  `place` there and fails for a worker.
- **Series:** a successor is created in the room of the completed occurrence for someone who reads
  that room, and in `tasks` for an ordinary worker who reads no rooms; an occurrence in two rooms
  gets one successor (in the room the actor reads and may create in); without any right to create,
  completing leaves it pending and every run of `advance` succeeds with `"pending": true, "reason":
  "no_room"` while the generator stays active, and creates the successor once the right is given;
  a task created in
  `tasks-trays` gets its successor in `tasks`, never in `tasks-trays`; someone who may create only
  in a room and below fails to complete an occurrence in a room below it (`rights.denied`); a
  readable but unwritable parent leaves the successor pending with `parent_not_writable`, an
  unreadable one is left out; a parent whose foreign part the actor may not write, but whose task
  part it may, still takes the successor.
- **Escalation:** overdue tasks are escalated; one the carrier may not write is skipped with the
  reason; a frozen one is neither escalated nor named; an unforeseen refusal ends the run with the
  error and `params.task`; a run of 100 overdue tasks stays within the kernel's 10 s.
- **Frozen series:** a frozen template or a frozen parent ends the series with `seriesEnded` and
  `frozen` and removes the generator; a frozen closed occurrence gets its successor once, without
  `advancedAt`.
- **Frozen open occurrence:** an open current occurrence that is frozen (template and parent not
  frozen) cannot be completed; its generator runs without effect. Under a frozen template, someone
  other than the owner who completes gets `"pending": true`, and the generator's next run ends the
  series. Freezing a parent freezes the occurrence with it. A parent frozen while the owner
  completes makes completing fail once with `object.frozen`; the next run of `advance` ends the
  series.
- **Resting and resuming:** five runs of a series without a room for the successor succeed with
  `pending` and keep the generator active; once the right is given, the next run creates the
  successor. Three runs refused by the kernel (an owner who may create only in a room above the
  occurrence's) rest the generator, and no fourth run happens until it is resumed. A lock held by
  another account on an overdue task does not rest `schedule:escalate` on kernel 0.12.5 and later:
  the run writes nothing, and a later pass runs it again; once the lock is released, the task is
  escalated. (On kernel 0.12.0 three such runs rested it until resumed.) A resting series generator is replaced by an active one when someone who may write the
  template and create tasks adopts the series.
- **Upgrade from 0.5:** on a kernel of 0.12.1 or later with tasks 0.5 kept, `GET /v1/modules`
  shows tasks not loaded (`module.conditions_unsupported`), and the runs of `schedule:escalate` and
  of the series generators are `skipped` without failures. After installing 0.6.0, the next run of
  `schedule:escalate` escalates the overdue tasks of before, and an occurrence of 0.5 can be
  completed and gets its successor. Generators of modules that require `tasks` should show the same
  (not part of the server test on 0.12.6).

## The module's account: `tasks:system`

The module brings one carrier (agent account), `tasks:system`, created in every tenant. It holds the
profile `tasks:system`: everything `tasks:worker` may on tasks and deadlines, and read on `base:Carrier`.
It runs the schedules (`escalate`, `freezeClosed`, `syncDeputies`, `repairTrays`) and the hooks that
set up the trays and seat their holders and deputies. It never acts as a guardian and grants no
rights beyond the seats of the trays.

- Do not deactivate it: the escalation, the freezing, the deputies and the repair of the trays stop
  (their generators rest) until it is active again.
- Do not delete it: purging refuses carriers of modules (`purge.carrier_in_use`).
- It needs no token. Nobody signs in as it.

Series are **not** written by this account: each series runs in the identity of the person who started
it (see below), so it carries over only what that person may see.

## Schedules and generators

The kernel runs both kinds below as generators, per tenant, exactly once per occurrence even with
several main containers. Each run is an order of module code with the kernel's limit of 10 s.

| Generator | Runs as | Rule | What a run does |
|---|---|---|---|
| `schedule:escalate` | `tasks:system` | hourly | escalates open overdue tasks and due deadlines against us |
| `schedule:freezeClosed` | `tasks:system` | hourly | freezes trees of tasks closed for 30 days, one transaction per tree (since 0.8.0-alpha.3) |
| `series:<template id>`, one per series | the owner of the series | hourly | creates the next occurrence once the current one is closed (done or cancelled) |

**Load of `escalate`.** Two paged queries per tenant and hour (100 hits per page) on indexed attributes
(`due`, `dueDate`, `reminderAt`, `status`, `escalatedAt`); then, per task found, one read. A run
writes up to a cost budget of 400 (a task costs 1 plus 1 per target it links) and looks at no more
than 2,000 candidates; the rest follow in the next run
([operations.md](../developer/operations.md#escalate)). A task is escalated once, so the work per
run is the number of tasks that became overdue since the last run, not the number of open tasks.

**Load of `freezeClosed`.** One paged query per tenant and hour (500 hits per page, up to 5,000
candidates) for closed top tasks, through the named filter `@tasks:freezeCandidates`; per candidate, one `may` call and one read per task of its tree (at
most 200), and one transaction for each tree it freezes. It begins no tree, and stops reading one,
after 4 s of the call; the next hour goes on, starting a twenty-fourth of the list further on. A
tree costs about 130 ms, so a run freezes about 30 trees, some 700 a day. After an upgrade to
0.8.0-alpha.3 the first runs work off the stock of trees closed for more than 30 days in such
pieces. Trees it skips (an open or recently closed subtask, a running series) are read again in
later runs and named in the
run's answer ([operations.md](../developer/operations.md#freezeclosed)).

**Load of the series generators.** One generator per series template, so their number grows with the
number of series in a tenant. A run reads the template and its current occurrence and writes nothing
unless that occurrence is closed; most runs are such reads. Usually the next occurrence is created at
once when the owner completes a task, and the generator finds nothing to do. Module generators do not
count against `I3CM_GENERATORS_PER_TENANT`. Ending a series (emptying the rule or deleting the template)
removes its generator.

**Load of the calendar page.** The calendar runs in the browser and reads through the public API with
the user's token: per shown month or week, one list request per date attribute (at most 1,000 dates per
page, at most five pages), then the tasks in batches of 200. It writes nothing.

## Configuration

The module has no settings of its own. Kernel settings that matter for it
([configuration.md](https://github.com/i3cm-org/i3cm-base/blob/main/docs/operator/configuration.md)):

- **Time zone.** Views such as "due within 7 days" use `today()`, the calendar day in the tenant's time
  zone (set by the tenant administrator; otherwise `I3CM_TIMEZONE`, otherwise UTC). The module code
  computes series dates in UTC; the calendar shows dates in the browser's time zone.

## What an operator sees

**Errors of the module** carry an `error_id` beginning with `tasks.`, a description, a hint naming the
next step, parameters and an HTTP status. They are answered to the caller of an operation (or of the
order a hook of the module runs in) and are listed under
[errors](../developer/operations.md#errors). Kernel errors, such as `version.changed`, are passed on unchanged.

**Failed generator runs** are logged with the generator (`GET /v1/generators/{id}`: the last runs with
result and error). For module generators the kernel keeps a notice for the tenant administrators
(`GET /v1/generators/notices`); after three failures in a row the generator rests until it is resumed
(`POST /v1/generators/{id}/resume`). Typical causes:

- `version.changed` in a series run: the template or task changed during the run. On kernel 0.12.0
  it counted as a failure; from 0.12.1 such a conflict counts as none, and from 0.12.5 the kernel
  runs the occurrence again while it is still due, otherwise the next run picks it up.
- A series generator rests at once because its owner was deactivated or deleted: resuming does not
  help. Someone with the right to write the template takes the series over with the operation
  `adoptSeries`, which replaces the generator by an active one in their identity (see
  [../tenant-admin/](../tenant-admin/README.md#series)).
- A series run that cannot create the successor for a foreseeable reason (0.6.0: no room the owner
  may use, or a parent task the owner may not write) is **no failure**: it answers `"pending":
  true` with `"reason": "no_room"` or `"parent_not_writable"`, the generator stays active, and the
  first run after the rights fit creates the successor. Remedy: give the owner the right, or let
  someone who has it adopt the series (see
  [the room of the next occurrence](../developer/operations.md#the-room-of-the-next-occurrence)).
- A series run refused by the kernel in a way the module cannot foresee (for example
  `rights.denied` for an owner who may create only in single rooms) fails; after three failures in
  a row the generator rests. Remove the cause, then resume it, or let someone adopt the series.
- `schedule:escalate` rests: check that `tasks:system` is active, then resume it. On kernel 0.12.0 a
  run failed as a whole while someone held a lock on an overdue task, so a lock held for three
  hours rested the escalation of the whole tenant until it was resumed. From kernel 0.12.1 such
  conflicts count as no failure; from 0.12.5 the kernel runs the occurrence again while it is still
  due, otherwise the next hourly run escalates the task.

The module writes no log lines of its own. Answers of runs (for example the ids a run of `escalate`
escalated) appear in the generator's run log.

## Backups

The module keeps no state outside the kernel. Tasks, deadlines, their versions and the series
generators live in the kernel's database; the package lives in the modules directory. A complete backup
of the instance as described in the kernel's
[tokens-backup-fuse.md](https://github.com/i3cm-org/i3cm-base/blob/main/docs/operator/tokens-backup-fuse.md#backups)
covers the module. After a restore, missed hourly runs are not made up; the next run of `escalate` and
of each series generator catches up on what is due.

## Protected rooms (0.9.0-alpha.3)

0.9.0-alpha.3 needs the kernel 0.13.0-beta.7 or later with the feature `object-protected-by`: the
kernel names the protected room that keeps an object from being written (`protectedBy`). Tasks
and holders in rooms someone protected do not hold an upgrade of the module back and do not fail
a schedule; the module passes over them, names them and catches up once the protection is lifted.
What is still refused is listed at the end of this section.

- **Lifecycle hooks.** `unlinkRoleSeries`, `markOpenTasks`, `setUpTrays` and `migrateEscalations`
  read each task (or holder) before they write it and pass over a write-protected one, instead of
  failing their section and leaving the module held in the tenant (`module.upgrade_pending`). The
  last answer of each hook carries a `report` (kernel feature `hook-report`) with its totals and
  the ids it passed over, with the protecting room (`protected: [{id, room}]`, holders as
  `{holder, room}`, series links as `{id, end, task?, room}`; at most 50, `protectedCount` when
  there were more, which may count a task twice). The kernel logs it at `info` (`lifecycle hook
  report`) and shows it in the sync report under `modules`. A series link is written at one end
  only: a protected task keeps its own `series` and `current` but loses the links at
  `occurrences` and `currentOf`, which are written at the other task.
- **Catching up.** What the hooks passed over is done once the protection is lifted, without a new
  version: the daily `repairTrays` sets the marker `tasks:Open` on open tasks and tasks with a
  role and unlinks series links of tasks with a role (its answer reports them under `tasks`), and
  gives a holder its trays; the hourly `escalate` converts escalations of the old form. The task
  part runs first with a budget of its own and reads one window of about 2,500 open tasks and
  tasks with a role a day (at most 200 read one by one and 20 written): a window normally comes
  every ⌈tasks / 2,500⌉ days, every day for up to 2,500. A window with more work than one run does
  is finished over several visits; each visit starts further on in it, so protected tasks delay
  the others but do not hold them back for good. Person accounts without a tray get theirs from
  the same run, also without open tasks.
- **Schedules.** `escalate` names a write-protected task in `skipped` with the reason `protected`
  and the room, without opening a transaction for it, and moves its start on each hour so that
  such tasks do not hold back the others; `freezeClosed` skips a tree with a write-protected task
  (`protected`); a series whose template or current occurrence is write-protected waits
  (`advance`, `complete` and `adoptSeries` answer `pending` with the reason `protected`), and its
  generator does not count a failed run.
- **Trays.** A write-protected tray keeps its deputies as they are: `syncDeputies` names it in
  `protectedRooms` and goes on with the other trays. While `tasks-trays` itself is protected no
  tray is set up or taken down: `setUpTrays` ends at once naming it, assignments go through
  without a tray (`ensureTray` answers `{tray: "none"}`), and `repairTrays` names it in
  `protectedRooms` and catches up once it is lifted.
- **Still refused.** What a user or agent writes themselves on a protected object is refused by
  the kernel as always (`room.protected`), for example completing a write-protected task. A
  protection set between the module's check and its write is refused with `room.protected`: an
  order that completes a task then fails as a whole; a schedule names the task in `failed` and
  tries again at its next run.

## Trays (0.9.0-alpha.1)

0.9.0-alpha.1 needs the kernel 0.13.0-beta.5 or later with the features
`room-kinds`, `seats` and `folders`; an older kernel refuses the install. It builds the trays
([0010](../decisions/0010-assignee-access-through-trays.md),
[0016](../decisions/0016-trays-as-room-kinds-with-seats.md)):

- Two rooms per holder of tasks in `tasks-trays`, of the room kinds `tasks:tray` and `tasks:watch`;
  the module seats the holder in them, and the kernel's placement rules place the tasks. Assigning a
  task gives access again.
- **Upgrade.** The lifecycle hook `setUpTrays` creates the trays of every person account and of every
  holder of an open task, in sections. The kernel then recomputes the placements of existing tasks in
  the background, in batches; until it has finished, the new access does not yet reach every existing
  task. A holder too big for one order (more than about 540 tasks to place) or one the module's account
  cannot read is left out and named in the hook's answer (`oversized`, `failed`) rather than failing
  the upgrade. It has no tray until one is set up: its next assignment tries again and may be refused
  for the same size, and `repairTrays` names it under `oversized` every day. An upgrade from
  0.9.0-alpha.1 or later does nothing here.
- **New schedules:** `syncDeputies` hourly (seats and unseats the deputies of running absences, one
  order per tray) and `repairTrays` daily (removes the rooms of accounts and groups that no
  longer exist, with the absences left in them, and absences that ended more than 30 days ago).
- Orders in an explicit transaction cannot give a holder its first tray: the kernel writes no rooms
  and seats in a transaction (`tx.unsupported`, seen as `tasks.tray_failed`).
- Deleting another module's object with its task is no longer refused by the module
  (`tasks.delete_reserved` is gone); the right to delete at the room decides.
- Still planned: the next occurrence of a series created by the kernel in the same ordinary rooms and
  under the same parent ([0013](../decisions/0013-next-occurrence-in-the-same-rooms.md)), and a view
  of series waiting for a successor.
