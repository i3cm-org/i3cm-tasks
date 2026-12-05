# i3cm-tasks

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
- `ops/` — module code: `logic/` (plain Rust, tested on the host) and `component/`
  (the component for the kernel's WIT world `i3cm:module`, `ops/wit/module.wit`, a copy of the
  kernel's file)

## Profiles

- `tasks:reader` reads tasks and deadlines.
- `tasks:worker` also writes, creates, places, removes and deletes them, and so assigns them.
- `tasks:assignee` reads and writes the tasks the account is assigned to (`assignees`), and may
  hand them on to others.
- `tasks:escalation` reads the tasks the account is an escalation target of (`escalateTo`).
- `tasks:system` is only for the module's own account, which escalates: what the worker may,
  and read on `base:Carrier`.

Assigning reads the carrier at the other end, so workers also need `base:reader` (or another
profile with read on `base:Carrier`).

## Views

- `mine` — my tasks: open tasks assigned to me or one of my groups, by status
- `due` — due and overdue: open tasks with a due date, by day
- `upcoming` — open tasks due within the next seven days, by day
- `overdue` — open tasks whose due date has passed, by day
- `deadlines` — the deadline book: open deadlines, by month of the due date
- `deadlineReminders` — open deadlines whose advance reminder date has come, by that day
- `resubmissions` — open tasks put aside until a date (`deferredTo`), by that day
- `followUps` — waiting tasks with a follow-up date (`followUpAt`), by that day
- `projects` — top-level tasks with subtasks, by status
- `escalated` — open tasks that were escalated, by day of escalation
- `escalatedToMe` — open tasks that name me or one of my groups as escalation target, by due day

"Open" means any status but `done`.

## Calendar

The page "Calendar" (button in the header of the UI, address `#p=tasks`) shows the dates of tasks
as a month (whole weeks) or a week, Monday to Sunday, in the browser's time zone:

- due dates; a due date of a task with a deadline facet is a deadline, marked by its direction
  (against us, for us);
- advance reminders of deadlines (`reminderAt`);
- appointments (`plannedAt`), resubmissions (`deferredTo`) and follow-ups (`followUpAt`).

Each kind can be hidden; tasks that are done are hidden unless "Show done tasks" is ticked. An entry
shows its time of day (unless that is midnight) and opens its task. The calendar reads through the
public API with the caller's token (per date attribute and range a list request
`GET /v1/types/{type}/objects?attr=…&from=…&to=…&limit=1000`, continued with `after`; then the
tasks with `POST /v1/objects/batch`, 200 at a time), so it shows what the caller may read, like the
views. Due dates and deadlines are read together (`due`); reminders come from `tasks:Deadline`.
It reads at most 5,000 dates per date attribute and range and says so when there are more.

`<tasks-calendar view="week">` starts with the week; the month is the default.

## Operations

### Completing a task

There are two ways to complete a task:

- the operation `complete`: `POST /v1/modules/tasks/ops/complete` with `{ "id": "<task>" }`, or
  the "Done" button in every task snippet;
- setting `status` to `done` in any other way (form, view, `PATCH`).

`complete` takes only `id`; other parameters fail with `tasks.bad_params`. A completed task gets
`doneAt`. A task that is already done stays unchanged. Setting a done task back to another status
clears `doneAt`. A task created with status `done` gets no `doneAt` and no next occurrence; set
`doneAt` yourself, or create it open and complete it.

`complete` answers `{ "id", "changed" }` (`changed` is `false` for a task that was already done).
For a task that was completed, `next` is added: the id of the next occurrence of its series, with
its `due`, or `null`, then with `"pending": true`, `"seriesEnded": true` or
`"seriesNeedsAdoption": true` and `series` (the template) where that applies (see below).

### Series

A series is a task with a rule in `recurrence`: its template. The occurrences point to it with
`series`, and the template points to the latest one with `current`. The rule stays on the
template; occurrences carry none.

- **Starting:** setting `recurrence` on a task gives the series a generator of the module, named
  `series:<template>`, in the identity of whoever set the rule (the owner of the series), who must
  be allowed to create tasks there without a condition (`tasks.series_needs_create`) and must not
  be a drone account (`tasks.series_needs_person`). Every rule written is checked at the end of
  the order; one this module cannot run (or a blank one) refuses the order
  (`tasks.unsupported_rrule`). A rule on an occurrence starts nothing.
- **The next occurrence** is created once the current one is done:
  - at once, when the owner completes it, may create tasks without a condition and the task has
    no deadline (whether a new task may carry a deadline cannot be asked before it exists);
  - otherwise by the generator, which looks every hour, with the owner's rights, so that it
    carries over what the owner sees. `complete` then answers `"pending": true`.
- **Ending:** emptying `recurrence` or deleting the template removes the generator. `UNTIL` and
  `COUNT` end the series too: the last task is completed without a next one
  (`"seriesEnded": true`).
- **Adopting:** `POST /v1/modules/tasks/ops/adoptSeries` with `{ "id": "<template>" }` replaces
  the generator by one in the caller's identity; it needs write on the template
  (`tasks.adopt_needs_write`) and the right to create tasks (`tasks.series_needs_create`); a task
  that is no template fails with `tasks.not_a_template`. It answers `series`, `generator`,
  `replaced` (was there a generator before) and `current`. An occurrence already done is followed
  up at once (`next`, `due`), one with a deadline by the generator. A series without a generator
  (one started before generators existed) answers `"seriesNeedsAdoption": true` on completion of
  any of its tasks and goes on once someone adopts it.

The next occurrence:

- gets the first date of the rule after the day of the completed task's `due`, at the same time
  of day, or after now if there is no `due`;
- is open and keeps `subject` and `description`; `plannedAt`, `deferredTo` and a deadline's
  `reminderAt` move by the same distance as `due` (they are dropped if there is no `due`); other
  attributes are not carried over;
- carries a `tasks:Deadline` facet over with `direction`, `effect` and `basis`;
- is created in the room of the completed task;
- is linked to the same assignees, related objects, parent and escalation targets, as far as its
  creator can see them;
- is created exactly once: the completed task gets `advancedAt`, and the order fails with
  `version.changed` if the template or the task changed meanwhile (the next run tries again).

Supported rules:

- `FREQ=DAILY|WEEKLY|MONTHLY|YEARLY`, `INTERVAL`, `BYDAY` (with ordinals such as `1MO` and `-1FR`
  for `MONTHLY`), `BYMONTHDAY` (negative values count from the end of the month), `UNTIL` and
  `COUNT`; `BYDAY` and `BYMONTHDAY` together must both match; `YEARLY` takes neither;
- `UNTIL` is `YYYYMMDD` (the whole day) or `YYYYMMDDTHHMMSSZ`;
- `COUNT` counts the template and its occurrences;
- a leading `RRULE:` and `WKST=MO` are accepted; any other part is refused;
- dates that do not exist are skipped, as in RFC 5545, and times are UTC.

### Errors

Errors of the module carry `error_id`, `description`, `hint`, `params` and an HTTP `status`.

| `error_id` | Status | When |
|---|---|---|
| `tasks.bad_params` | 400 | a required parameter is missing, or `complete` got more than `id` |
| `tasks.not_a_task` | 404 | the object is not a task |
| `tasks.unsupported_rrule` | 422 | the rule has parts the module does not support (`params`: `part`, `reason`) |
| `tasks.series_needs_create` | 422 | starting or adopting a series without the right to create tasks |
| `tasks.series_needs_person` | 422 | a drone account set the rule or adopts the series |
| `tasks.not_a_template` | 422 | `adoptSeries` on a task without a rule, or on an occurrence |
| `tasks.adopt_needs_write` | 404 | `adoptSeries` without write on the template |
| `tasks.unknown_operation` | 404 | no operation of that name |
| `tasks.internal` | 400 | the kernel answered without an id |

Errors of the kernel (such as `version.changed`) are passed on unchanged.

### Escalation

Every hour, `escalate` runs as the module's account `tasks:system` and escalates open tasks with an empty
`escalatedAt`:

- tasks with a deadline against us whose `reminderAt` has come (without a reminder date: whose
  `due` has passed);
- overdue tasks without a deadline.

Deadlines for us are not escalated.

An escalated task gets `escalatedAt`, and the targets of `escalateTo` are added to its assignees,
so it shows under "my tasks" (a task without targets is only marked). The view "Escalated" lists
open escalated tasks. A task is escalated once; emptying `escalatedAt` arms it again. One run
handles at most 200 tasks, and the rest follow in the next run.

## License

Apache-2.0, see [LICENSE](LICENSE).

## Checking

Types, views, texts, templates and browser code, from a checkout of the i3cm base
(`i3cm-org/i3cm-base`, below `$KERNEL`; `npm ci` in `tools/typecat` once):

```sh
cd $KERNEL && node tools/typecat/typecat.mjs check types --module /path/to/i3cm-tasks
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
