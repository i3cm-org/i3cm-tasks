# i3cm-tasks

**Version 0.9.0-alpha.3 needs kernel 0.13.0-beta.7 or later, with the features `clone`, `blockers`, `weak-references`, `room-kinds`, `seats`, `folders` and `object-protected-by`.** Write-protected tasks and trays do not hold an upgrade back: the lifecycle hooks and the schedules pass over them, report them, and catch up once the protection is lifted ([Protected rooms](docs/operator/README.md#protected-rooms-090-alpha3)). Assigning a task gives access again: the module keeps two rooms per holder of tasks (the trays), the kernel places each task into the trays of its assignees and escalation targets, and absences seat a deputy
([Trays](docs/tenant-admin/README.md#trays-and-absences), [CHANGELOG](CHANGELOG.md)). Versions 0.6.0 to 0.8 gave no access through assigning
([Version 0.6.0](#version-060-what-it-did-not-do)). Tasks
that other modules attach to their objects, with a responsible role, came with 0.7.0
([Tasks from other modules](docs/developer/types.md#tasks-from-other-modules)). From 0.8.0-alpha.1
an open task keeps its object from being frozen ([Frozen tasks](#frozen-tasks)). From 0.8.0-alpha.4
a cloned task starts open, without the run of its source
([Cloning](docs/developer/types.md#taskstask)). From 0.8.0-alpha.5 tasks are found by subject,
description and whom they wait for in the kernel's search, with an icon by status
([Search](docs/developer/types.md#taskstask)). From 0.8.0-alpha.6 a clone carries no deadline;
set it again on the copy. From 0.8.0-alpha.7 a task no longer keeps its
assignees, escalation targets, editor or the objects it concerns from being deleted: the delete
ends the link ([Reference ends](docs/developer/types.md#reference-ends)). From 0.8.0-alpha.8 the
task calendar is a declared work page with an icon
([Icons](docs/developer/ui.md#icons)).

**i3cm brings agentic work to systems of record.** AI agents are fast, flexible and productive. Business software has to be traceable, true to its data and reliable. i3cm joins the two. Every change is a transaction and creates a new version, nothing is overwritten, and every state can be traced and restored. That makes it safe to let agents work directly on the data a business depends on. The same base scales from one person's knowledge store to replacing an ERP.

**Agents work the way they already do.** Today's agents are at home with Unix tools and file systems: `ls`, `cat`, `grep`, `find`, editors and pipes. i3cm meets them there instead of inventing a protocol of their own. The data appears as a file system, and Unix tools read and write it, with the same rights and the same versioning as the API. Agents need no adapter and no training on a new interface, so they work at full speed; our current tests confirm this.

**From notes to an application — if you want one.** Agents like to work in plain Markdown files: notes, decisions, task lists. In i3cm such a working folder is data from the first line — every file is an object with a type and a history — and it can stay that way: flexible, changed by agents and people as the work requires. When a way of working has proven itself, it can be turned into an application with rights, checks and a user interface, while the files remain the same objects. An existing wiki is brought in with one tool, and a mere pile of documents is first turned into such a wiki the way agents already do well.

**Quickstart.** One command starts i3cm on your machine: `podman run --rm -it -v $XDG_RUNTIME_DIR/podman/podman.sock:/run/podman.sock ghcr.io/i3cm-org/i3cm-start:<version> up single`. Details, Docker, macOS and Windows, and the start prompts for agents are in [i3cm-start](https://github.com/i3cm-org/i3cm-start) ([start prompts](https://github.com/i3cm-org/i3cm-start/tree/main/prompts)).

**Under heavy development.** i3cm is young and moves fast. Interfaces, data formats and module contracts are not stable yet, and by design they will change until 1.0. Pin exact versions and expect breaking changes.

**Built with agentic software engineering.** Agents write most of the code, tests and documentation. People set the direction, make the decisions and are responsible for the result. Agents built on other models than the one that wrote a change review it, and every design decision is recorded.

**Free as a base, open for business.** We believe that base software like this should be free: it opens up many possibilities and leaves users in control of their own systems. That is why i3cm is open source under Apache-2.0. We invite everyone to contribute general-purpose modules as open source too, and we also want specialised software on top of i3cm to be offered under commercial licenses. Apache-2.0 allows both, and its explicit patent grant protects everyone who uses or contributes to i3cm.

**Contributions welcome.** Ideas, questions, bug reports and code are all welcome. Topics where help is especially wanted are collected in the [Discussions](https://github.com/i3cm-org/i3cm-base/discussions). The [documentation](https://github.com/i3cm-org/i3cm-base/tree/main/docs) explains the concepts.

**This repository** is the `tasks` module of [i3cm](https://github.com/i3cm-org/i3cm-base). Modules bring the business functions, such as tasks, documents and mail. The kernel provides objects, versions, rights and the interfaces for people and agents.

Its namespace is `tasks:`. It ships with the i3cm base and is activated in every tenant,
so other modules may depend on it.

It provides one task type for to-dos and tasks alike, with responsibility, status
and subtasks; due dates on every task, and weighted deadlines as a facet of the same
task; views such as "my tasks", "due and overdue", the deadline book and
resubmissions; a calendar page; series from recurrence rules; and escalation of overdue
tasks.

This repository holds the declarative part of the module (types, views, texts), its
browser code (the calendar) and its code (`ops/`, a WebAssembly component).

## Version 0.6.0: what it did not do

*Applies to the versions 0.6.0 to 0.8; since 0.9.0-alpha.1 the trays give access again.*

The kernel 0.12 refuses rights with conditions, on which the access of assignees and escalation
targets rested. 0.6.0 drops the conditions but does not yet keep the rooms through which assigning a
task will give access ([decision 0012](docs/decisions/0012-interim-version-without-placement-rules.md)).

| Who | 0.5 | 0.6.0 | Next version (planned) |
|---|---|---|---|
| Account with `tasks:assignee`, without `reader` or `worker` | reads and writes the tasks assigned to it | **no access** through the profile | reads and writes what is assigned to it, with its subtasks |
| Account with `tasks:assignee` **and** `tasks:reader` | reads all tasks, writes those assigned to it | reads all, **writes none** | reads all, writes those assigned to it |
| Escalation target with `tasks:escalation`, without `reader` | reads what would be escalated to it | **no access** through the profile | reads it; writes it once escalated |
| Account with `tasks:reader` or `tasks:worker` | all tasks | unchanged, except that workers no longer place or remove tasks | unchanged |

**Two exceptions, where rights grow:**

1. An assignment of `tasks:assignee` or `tasks:escalation` made under 0.5 **at a room** (not in the
   root room) now gives every task in that room and below it, not only those assigned. **Before
   installing 0.6.0, list the assignments (`GET /v1/assignments`) and end such ones.**
2. On the kernel 0.12 the rights on a task reach its subtasks, also in rooms where the person has no
   rights.

**Upgrading from 0.5:** install the signed 0.6.0 package explicitly before, or right at, the first
start on a kernel of the 0.12 line; the kernel images up to 0.12.7 do not bundle it. Until then
tasks 0.5 is not loaded. On kernel 0.12.1 and later its runs are skipped and nothing rests; only on
kernel 0.12.0 did series generators (also those of modules that require `tasks`) come to rest
after three hours and need resuming after installing 0.6.0
([operator guide](docs/operator/README.md#upgrading-from-05-to-060)).

**Giving access by hand:** a tenant administrator creates a room, places the tasks in it and assigns
`tasks:assignee` to the person at that room (`POST /v1/assignments` with `room`). Giving
`tasks:reader` or `tasks:worker` instead opens all tasks.

**Subtasks** are hung under their parent in the order that creates them (a `link` of `parent`, which
needs write on the parent); there is no operation to move a task under another parent or into
another room.

Details for tenant administrators: [Interim version 0.6.0](docs/tenant-admin/README.md#interim-version-060).

## Layout

- `i3cm/module.ts` — module manifest
- `i3cm/types/` — types (`tasks:Task`, `tasks:Deadline`)
- `i3cm/index.ts` — re-exports the types, so other modules import them from `@i3cm/tasks`
- `i3cm/aspects/` — aspects (views)
- `i3cm/i18n/{de,en}.ftl` — texts
- `i3cm/ui/tasks.html` — UI templates and the calendar page
- `i3cm/ui/*.ts` — browser code: the calendar component `<tasks-calendar>` (`tasks.ts` is the
  entry, `calendar.ts` the component, `calendar-model.ts` its data without DOM)
- `test/ui/` — tests of the browser code (Node's test runner, no browser)
- `test/module.test.mjs` — checks of the module declaration read as text (no conditions in
  profiles, hook handlers marked `hookOnly`)
- `docs/` — documentation (start at [docs/README.md](docs/README.md))
- `ops/` — module code: `logic/` (plain Rust, tested on the host) and `component/`
  (the component for the kernel's WIT world `i3cm:module`, `ops/wit/module.wit`, a copy of the
  kernel's file)

## Documentation

| For | Start here |
|---|---|
| Everyone | [CHANGELOG.md](CHANGELOG.md): what changed per version; [docs/README.md](docs/README.md): where to start; [docs/architecture.md](docs/architecture.md): parts of the module and how they meet the kernel; [docs/decisions/](docs/decisions/README.md): why |
| Operators | [docs/operator/](docs/operator/README.md) |
| Tenant administrators | [docs/tenant-admin/](docs/tenant-admin/README.md) |
| Module developers and integrators | [docs/developer/types.md](docs/developer/types.md) (types, filters), [operations.md](docs/developer/operations.md) (operations, hooks, schedule, errors), [ui.md](docs/developer/ui.md) (views, templates, calendar, texts, UI tests) |

## In short

- **Trays** (since 0.9.0-alpha.1): two rooms per holder of tasks in `tasks-trays`, of the room
  kinds `tasks:tray` and `tasks:watch`; the kernel places assigned and watched tasks there, and the
  holder's seat gives `tasks:assignee` or `tasks:escalation` at that room. Absences
  (`tasks:Absence`) seat a deputy who reads the tray while they run.
- **Profiles** (no conditions): `tasks:reader` reads all tasks and deadlines;
  `tasks:worker` also writes and creates them and deletes them in the room `tasks`, but places or
  removes nothing; `tasks:assignee`, `tasks:absenceOwner`, `tasks:escalation` and `tasks:deputy`
  come with the seats of the trays; `tasks:absenceOffice` and `tasks:absenceReader` are assigned at
  `tasks-trays`; `tasks:system` is only for the module's own account. Workers also need read on
  `base:Carrier` (for example `base:reader`) to assign.
- **Views:** `mine`, `due`, `upcoming`, `overdue`, `deadlines`, `deadlineReminders`,
  `resubmissions`, `followUps`, `open`, `roles`, `projects`, `escalated`, `escalatedToMe`
  ([ui.md](docs/developer/ui.md#views)).
- **Calendar:** the page "Task calendar" (`#p=tasks`) shows due dates, deadlines, reminders,
  appointments, resubmissions and follow-ups as a month or week
  ([ui.md](docs/developer/ui.md#calendar)).
- **Completing:** `POST /v1/modules/tasks/ops/complete` with `{ "id": "<task>" }`, the "Done"
  button, or setting `status` to `done` in any other way; the task gets `doneAt`
  ([operations.md](docs/developer/operations.md#complete)). Setting `status` to `cancelled` ends a
  task without a result; it is closed like a done one (since 0.7.0-alpha.3).
- **Due on a day:** `dueDate` (`"2026-12-24"`) instead of `due` for a task due on a day without a
  time; a task carries one of them, never both. It is overdue from the next day on in the tenant's
  time zone ([types.md](docs/developer/types.md#taskstask); since 0.7.0-alpha.3, without `due`
  since 0.7.0-alpha.4).
- **Series:** a rule in `recurrence` (a subset of RFC 5545) makes a task the template of a series;
  the next occurrence follows once the current one is done or cancelled; `adoptSeries` hands a series to
  another owner ([operations.md](docs/developer/operations.md#series)). In 0.6.0 the next
  occurrence is created in a room of the completed one that the acting identity reads and may
  create in; otherwise in the module room `tasks` if it may create beside the completed one;
  otherwise it stays pending. **For an ordinary worker, who reads no rooms, successors therefore
  move to `tasks`, and they stay there in later versions;** do not assign profiles at the room
  `tasks` while 0.6.0 is installed. A parent task the actor may read but not write leaves the
  successor pending; one it cannot read is left out. All gaps are listed under
  [the room of the next occurrence](docs/developer/operations.md#the-room-of-the-next-occurrence).
- **Escalation:** every hour overdue tasks and deadlines against us whose reminder date has come
  get the record `tasks:Escalation`, and their `escalateTo` targets become assignees
  ([operations.md](docs/developer/operations.md#escalate)). Each task is escalated in a
  transaction of its own: a lock another account holds on one task leaves that task for the next
  run and holds back no other. From 0.8.0-alpha.2 the run also turns the `escalatedAt` of earlier
  versions into the record; frozen tasks keep `escalatedAt`, and both forms count as escalated.

## Frozen tasks

An object frozen in the kernel cannot be changed any more. From 0.8.0-alpha.1 (kernel 0.13) an
open task cannot be frozen at all: the module keeps the marker `tasks:Open` on every open task and
every task with a role, and the kernel refuses to freeze an object, or a whole it is part of, while
it carries one (`object.no_freeze`, 409). Close the task, or let its module detach it, first. From
0.8.0-alpha.3 the module freezes closed work itself: the hourly schedule `freezeClosed` freezes every
whole tree of tasks closed for 30 days, never a subtask on its own and never the template or
current occurrence of a running series ([operations](docs/developer/operations.md#freezeclosed)). Where
the module's account cannot read a task (a room it holds no profile in, a hidden object) the
marker is not kept ([operations](docs/developer/operations.md#ontaskstep-object-hook)). The module
works around tasks frozen before, instead of failing on them:

- **Escalation leaves frozen tasks out.** A frozen overdue task or deadline is never escalated, and
  it is not named in the result of a run, so it would not show up there every hour. Only a task
  frozen between the query and the order of a run appears under `skipped` with the reason `frozen`.
- **A series ends when its template, or the parent task of its current occurrence, is frozen.** The
  generator is removed and the answer says `"seriesEnded": true, "frozen": true`, in the run of
  the generator and, for a frozen template, when the owner completes. A closed (done or cancelled) occurrence that is not
  frozen gets `advancedAt`. Freezing the parent freezes the occurrence with it, so that occurrence
  can no longer be completed; the generator's next hourly run ends the series.
- **A frozen completed occurrence** still gets its successor; it is only not marked `advancedAt`.
- **A frozen open occurrence** (template and parent not frozen) can never be completed: the series
  stands still, and its generator runs without effect until the rule is emptied or the template
  frozen.
- **Completing by someone other than the owner** under a frozen template answers `"pending": true`;
  the owner's generator ends the series at its next run.
- **When the next occurrence stays pending** (`"pending": true`): the owner may not create it, there
  is no room for it, or the parent task may be read but not written. The answer names
  `"reason": "parent_not_writable"` for the parent; for the missing room only `advance` adds
  `"reason": "no_room"`, while `complete`, `onTaskStep` and `adoptSeries` answer `"pending": true`
  alone. `advance` answers these cases with success, so the generator
  stays active and creates the successor at its first run after the rights fit. Only refusals the
  module cannot foresee are errors. The kernel rests a generator after three failed runs in a row,
  until a tenant administrator resumes it (`POST /v1/generators/{id}/resume`; missed runs are not
  made up), and at once when its owner account is deactivated or deleted (then another account takes
  the series over with `adoptSeries`; resuming does not help).
- **Known gap until the kernel can create an object under the same parent as another:** if the
  acting identity cannot read the parent task of an occurrence, the module does not see it; the
  successor is created without that parent, and a frozen parent of that kind does not end the
  series.

Details: [frozen series](docs/developer/operations.md#frozen-series) and
[`escalate`](docs/developer/operations.md#escalate).

## License

Apache-2.0, see [LICENSE](LICENSE).

## Checking

Types, views, texts, templates and browser code, from a checkout of the i3cm base
(`i3cm-org/i3cm-base`, below `$KERNEL`; `npm ci` in `tools/typecat` once):

```sh
cd $KERNEL && node tools/typecat/typecat.mjs check types --module /path/to/i3cm-tasks
```

Module declaration, from this repository, with Node.js 22:

```sh
node --test test/module.test.mjs
```

Browser code, from this repository, with Node.js 22 (`I3CM_FRAME_UI` points to the frame's `ui/`
directory of the base; without it the component tests are skipped):

```sh
I3CM_FRAME_UI=$KERNEL/ui TZ=Europe/Berlin \
  node --experimental-strip-types --import ./test/ui/frame-hook.mjs --test test/ui/*.test.mjs
```

Code and package (Rust with the target `wasm32-wasip2`; the package is signed with
`--key keys/signing.pem` or `I3CM_SIGNING_KEY`):

```sh
cd ops && cargo test -p tasks-logic
RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$PWD=/src" \
  cargo build --release --target wasm32-wasip2 -p tasks-ops
strings target/wasm32-wasip2/release/tasks_ops.wasm | grep -c /home   # expect 0
cd ..
node $KERNEL/tools/typecat/pack.mjs $KERNEL/types . \
     --wasm ops/target/wasm32-wasip2/release/tasks_ops.wasm --version <version> --out dist
```
