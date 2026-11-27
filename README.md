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
- `tasks:worker` also writes, creates, places and deletes them, and assigns them (`grant`).
- `tasks:assignee` reads and writes the tasks the account is assigned to (`assignees`).
- `tasks:escalation` reads the tasks the account is an escalation target of (`escalateTo`).
- `tasks:system` is only for the module's own account.

Assigning reads the carrier at the other end, so workers also need `base:reader` (or another
profile with read on `base:Carrier`).

`assignees` and `escalateTo` are rights-relevant: linking or unlinking them needs `grant` on the
task. An assignee therefore cannot assign others or themselves to further tasks.

## Operations

### Completing a task

There are two ways to complete a task:

- the operation `complete`: `POST /v1/modules/tasks/ops/complete`, or the "Done" button in
  every task snippet;
- setting `status` to `done` in any other way (form, view, `PATCH`).

```json
{ "id": "<task>", "concerns": ["<object>"], "parent": "<task>", "series": "<template task>" }
```

`complete` needs only `id`. The other parameters replace the reference end of the same name.
Without them, the task's own references are used. `assignees` and `escalateTo` decide who may
access a task, so they are always taken over from the task; passing them fails with
`tasks.bad_params`.

When a task is completed:

- it gets `doneAt`. A task that is already done stays unchanged. Setting a done task back to
  another status clears `doneAt`.
- if it belongs to a series, the next occurrence is created exactly once:
  - the rule comes from the task's `recurrence`, or else from its template (`series`);
  - the occurrence gets the first date of the rule after the completed task's `due`, or after now
    if there is no `due`;
  - it keeps `subject`, `description` and `recurrence`;
  - `plannedAt`, `deferredTo` and a deadline's `reminderAt` move by the same distance;
  - a `tasks:Deadline` facet is carried over with `direction`, `effect` and `basis`;
  - it is linked to the same assignees, related objects, parent and escalation targets;
  - `series` points to the template.

Rights:

- references are read with the caller's rights, and each ID passed as a parameter must be
  readable by the caller (`tasks.unreadable_ref`);
- the occurrence is written by the module's account `tasks:system`, so assignees can complete
  series tasks without the right to create tasks;
- that account has the profile `tasks:system`: the rights of `tasks:worker`, `grant` on tasks
  and deadlines, and reading carriers;
- related objects (`concerns`) that this account cannot read are not carried over. They are
  listed in the result as `skippedConcerns`.

Supported rules:

- `FREQ=DAILY|WEEKLY|MONTHLY|YEARLY`, `INTERVAL`, `BYDAY` (with ordinals such as `1MO` and `-1FR`
  for `MONTHLY`), `BYMONTHDAY` (negative values count from the end of the month), `UNTIL` and
  `COUNT`;
- `COUNT` counts the template and its occurrences;
- other parts fail with `tasks.unsupported_rrule` in `complete`; setting `status` completes the
  task without creating an occurrence;
- dates that do not exist are skipped, as in RFC 5545, and times are UTC.

### Escalation

Every hour, `escalate` runs as `tasks:system` and escalates open tasks with an empty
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
cargo build --release --target wasm32-wasip2 -p tasks-ops
node $KERNEL/tools/typecat/pack.mjs $KERNEL/types . \
     --wasm ops/target/wasm32-wasip2/release/tasks_ops.wasm --version <version> --out dist
```
