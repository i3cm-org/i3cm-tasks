# i3cm-tasks

The tasks module of i3cm, namespace `tasks:`. It ships with the i3cm base and is
activated in every tenant, so other modules may depend on it.

It provides one task type for to-dos and tasks alike, with responsibility, status
and subtasks; due dates on every task, and weighted deadlines as a facet of the same
task; and views such as "my tasks", "due and overdue", the deadline book and
resubmissions.

This repository holds the declarative part of the module (types, views, texts) and
its code (`ops/`, a WebAssembly component).

## Layout

- `i3cm/module.ts` — module manifest
- `i3cm/types/` — types
- `i3cm/aspects/` — aspects
- `i3cm/i18n/{de,en}.ftl` — texts
- `i3cm/ui/<namespace>.html` — UI templates
- `ops/` — module code: `logic/` (plain Rust, tested on the host) and `component/`
  (the component for the kernel's WIT world `i3cm:module`, `ops/wit/module.wit`)

## Profiles

- `tasks:reader` reads tasks and deadlines.
- `tasks:worker` also writes, creates, places and deletes them, and so assigns them.
- `tasks:assignee` reads and writes the tasks the account is assigned to (`assignees`), and may
  hand them on to others.
- `tasks:escalation` reads the tasks the account is an escalation target of (`escalateTo`).
- `tasks:system` is only for the module's own account, which escalates.

Assigning reads the carrier at the other end, so workers also need `base:reader` (or another
profile with read on `base:Carrier`).

## Operations

### Completing a task

There are two ways to complete a task:

- the operation `complete`: `POST /v1/modules/tasks/ops/complete` with `{ "id": "<task>" }`, or
  the "Done" button in every task snippet;
- setting `status` to `done` in any other way (form, view, `PATCH`).

`complete` takes only `id`; other parameters fail with `tasks.bad_params`. A completed task gets
`doneAt`. A task that is already done stays unchanged. Setting a done task back to another status
clears `doneAt`.

### Series

A series is a task with a rule in `recurrence`: its template. The occurrences point to it with
`series`, and the template points to the latest one with `current`. The rule stays on the
template; occurrences carry none.

- **Starting:** setting `recurrence` on a task gives the series a generator of the module, named
  `series:<template>`, in the identity of whoever set the rule (the owner of the series), who must
  be allowed to create tasks there (`tasks.series_needs_create`). Every rule written is checked at
  the end of the order; one this module cannot run (or a blank one) refuses the order
  (`tasks.unsupported_rrule`).
- **The next occurrence** is created once the current one is done:
  - at once, when the owner completes it and may create tasks (and, for a task with a deadline,
    deadlines in its room, which needs read on the room, e.g. `base:reader`) without a condition;
  - otherwise by the generator, which looks every hour, with the owner's rights, so that it
    carries over what the owner sees. `complete` then answers `"pending": true`.
- **Ending:** emptying `recurrence` or deleting the template removes the generator. `UNTIL` and
  `COUNT` end the series too.
- **Adopting:** `POST /v1/modules/tasks/ops/adoptSeries` with `{ "id": "<template>" }` replaces
  the generator by one in the caller's identity; it needs write on the template and the right to
  create tasks. An occurrence already done is followed up at once. A series without a generator
  (one started before generators existed) answers `"seriesNeedsAdoption": true` on completion of
  any of its tasks and goes on once someone adopts it.

The next occurrence:

- gets the first date of the rule after the completed task's `due`, or after now if there is no
  `due`;
- keeps `subject` and `description`; `plannedAt`, `deferredTo` and a deadline's `reminderAt` move
  by the same distance;
- carries a `tasks:Deadline` facet over with `direction`, `effect` and `basis`;
- is created in the room of the completed task;
- is linked to the same assignees, related objects, parent and escalation targets, as far as its
  creator can see them;
- is created exactly once: the completed task gets `advancedAt`, and the order fails with
  `version.changed` if the template or the task changed meanwhile (the next run tries again).

Supported rules:

- `FREQ=DAILY|WEEKLY|MONTHLY|YEARLY`, `INTERVAL`, `BYDAY` (with ordinals such as `1MO` and `-1FR`
  for `MONTHLY`), `BYMONTHDAY` (negative values count from the end of the month), `UNTIL` and
  `COUNT`;
- `COUNT` counts the template and its occurrences;
- dates that do not exist are skipped, as in RFC 5545, and times are UTC.

### Errors

Errors of the module carry `error_id`, `description`, `hint`, `params` and an HTTP `status`.

### Escalation

Every hour, `escalate` runs as the module's account `tasks:system` and escalates open tasks with an empty
`escalatedAt`:

- tasks with a deadline against us whose `reminderAt` has come (without a reminder date: whose
  `due` has passed);
- overdue tasks without a deadline.

Deadlines for us are not escalated.

An escalated task gets `escalatedAt`, and the targets of `escalateTo` are added to its assignees,
so it shows under "my tasks". The view "Escalated" lists open escalated tasks. A task is escalated
once; emptying `escalatedAt` arms it again. One run handles at most 200 tasks, and the rest follow
in the next run.

## License

Apache-2.0, see [LICENSE](LICENSE).

## Checking

From a checkout of the i3cm base (`i3cm-org/i3cm-base`):

```sh
node tools/typecat/typecat.mjs check types --module /path/to/i3cm-tasks
```

Code and package:

```sh
cd ops && cargo test -p tasks-logic
RUSTFLAGS="--remap-path-prefix=$HOME=/build --remap-path-prefix=$PWD=/src" \
  cargo build --release --target wasm32-wasip2 -p tasks-ops
strings target/wasm32-wasip2/release/tasks_ops.wasm | grep -c /home   # expect 0
cd ..
node $KERNEL/tools/typecat/pack.mjs $KERNEL/types . \
     --wasm ops/target/wasm32-wasip2/release/tasks_ops.wasm --version <version> --out dist
```
