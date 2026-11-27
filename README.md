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

## Operations

`complete` — `POST /v1/modules/tasks/ops/complete` with

```json
{ "id": "<task>", "assignees": ["<carrier>"], "concerns": ["<object>"], "parent": "<task>", "series": "<template task>" }
```

Marks the task `done` and sets `doneAt`. A task that is already done stays unchanged.
If the task has a `recurrence` rule, the next occurrence is created:

- it gets the first date of the rule after the completed task's `due`, or after now
  if there is no `due`;
- it keeps `subject`, `description` and `recurrence`;
- `plannedAt`, `deferredTo` and a deadline's `reminderAt` move by the same distance;
- a `tasks:Deadline` facet is carried over with `direction`, `effect` and `basis`;
- it is linked to the given assignees, related objects and parent;
- `series` points to the given template, or to the completed task.

All parameters except `id` are optional. References are passed because module code
cannot read reference ends yet. Every given ID must be readable by the caller,
otherwise the call fails with `tasks.unreadable_ref` before anything is written. All
reads and writes run with the caller's rights.

Supported rules: `FREQ=DAILY|WEEKLY|MONTHLY|YEARLY`, `INTERVAL`, `BYDAY` (with
ordinals such as `1MO` and `-1FR` for `MONTHLY`), `BYMONTHDAY` (negative values count
from the end of the month), and `UNTIL`. `COUNT` is accepted but not enforced. Other
parts fail with `tasks.unsupported_rrule`. Dates that do not exist are skipped, as in
RFC 5545. Times are UTC.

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
