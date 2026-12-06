# 0004 — Completing works on every path, through an operation and a hook

- Status: accepted
- Date: 2026-11-27

## Context

Tasks are completed by people in forms and views, by agents through the API and the file system, and
by a "Done" button. Completion must record when it happened and drive series, whichever way the status
was set.

## Decision

1. The operation `complete` takes only the task's id, sets `status` to `done` and `doneAt`, and answers
   the next occurrence of a series where there is one. It is idempotent: a task already done stays
   unchanged.
2. A hook after every update of a task does the same when the status was set to `done` in any other way,
   and clears `doneAt` when a done task is set back to another status.
3. No hook refuses setting `done` directly.
4. A task created as `done` gets no `doneAt` and starts nothing.

## Alternatives considered

- **Completion only through the operation:** a status set in a form or by an agent would leave
  `doneAt` empty and series stuck.
- **A hook that refuses a direct status change:** it would break the writable views and every generic
  client.
- **Passing assignees or other references as parameters of `complete`:** dropped; references are read
  from the task, and changing them is an ordinary write on the next occurrence.

## Consequences

Completion behaves the same in every client. Reopening and completing again starts the next occurrence
of a series again; whoever does not want that changes the rule first.
