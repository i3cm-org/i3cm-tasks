# 0015 — Closed trees of tasks are frozen after 30 days; deleting a template dissolves its series

- Status: accepted
- Date: 2026-12-25

## Context

A closed task stayed changeable for ever: it could be reopened years later, and its references
(`concerns`, `assignees`, `escalateTo`, `editor`) kept pointing at documents, mails and people. The
kernel moves to a rule under which an object can be deleted only while nothing refers to it;
references from frozen objects do not count, and before a delete the kernel's dry run names the
references that are left. Under that rule closed tasks would hold back the deletion of everything
they ever concerned, and the occurrences of a series would hold back their template, whose
deletion so far only removed the generator. The kernel lets a module freeze objects through an
order (`freeze`, with the right `freeze` on each explicit type), refuses to freeze an object while a
type marked `@noFreeze` holds it or one of its parts open (the marker `tasks:Open`), and lets a
`delete` hook append the unlinking of the module's own references to the deleting order, with the
deleter's rights.

## Decision

1. A daily schedule `freezeClosed`, run as the module's account, freezes every whole tree of tasks
   closed for at least 30 days: a top task without a role whose subtasks, at every level, are all
   closed (done or cancelled) for as long. Closed counts from `doneAt`, for a task created closed
   from its creation. A subtask is never frozen on its own.
2. Left alone: a tree that keeps a running series going (its template or its current occurrence,
   until the series ends), tasks with a role (a module detaches them; they are not closed), tasks on
   objects that carry another module's type, and frozen trees. Others (an archive, a module that
   files records) may still freeze closed tasks earlier.
3. Each tree is frozen in a transaction of its own; the run stops before its deadline and the next
   run goes on, so the stock of an upgrade is frozen in pieces. Only the module's account runs it;
   it holds `freeze` on the module's own task types, only in the module's rooms, and nothing else.
   Trees that lie only in other rooms are skipped.
4. Deleting the template of a series dissolves the series: the hook `onTaskDelete` appends to the
   deleting order the unlinking of `series` at every occurrence the deleter may write. Occurrences
   the deleter may not write keep holding the template, and the kernel's dry run names them. The
   occurrences stay as single tasks; the generator goes with the template.
5. A task's rights alone never delete another module's object. Before an object that carries
   `tasks:Task` is deleted, `onTaskDelete` asks that the deleter may delete one of the object's
   types outside `tasks` (or is the carrier of a module whose type it carries); a type the deleter
   cannot see counts as another module's. This holds also where the kernel lets a right on one type
   of an object delete the whole object. For the same reason the workers' `delete` and the module account's
   `freeze` are given only in the module's rooms `tasks` and `tasks-trays`, not at `root`.
6. The record of an escalation names its targets as text, not as references, so it holds nobody back
   from being deleted ([0007](0007-escalation-model.md), since 0.8.0-alpha.2).

## Alternatives considered

- **Freeze each closed task on its own:** a frozen subtask under an open parent would make the
  parent's work uneditable in parts, and a frozen whole is the kernel's unit anyway.
- **Freeze on closing, without a delay:** no room left for corrections and reopening.
- **A separate operation "dissolve a series":** the delete hook does it in the same order, with the
  same rights, and the dry run already names what is left.
- **The module's account unlinks the occurrences:** it would act beyond the deleter's rights.
- **Leaving the protection of other modules' objects to the kernel:** where a right on one type
  deletes the whole object, `delete` on tasks (which workers hold everywhere) would delete any
  object a task hangs on.

## Consequences

Closed tasks become read-only 30 days after closing; a task closed by mistake must be reopened in
that time, or a new task opened. A frozen task's references no longer hold their targets back from
being deleted. A tree with one open or recently closed task waits as a whole. A large stock is frozen
over several daily runs; candidates that are skipped (a running series, an open subtask) are read
again each day, which operators see in the run's result. A template deleted along with its parent
task runs no hook of its own, so its occurrences keep their reference; delete such a template on its
own first. This record refines [0001](0001-one-task-type.md) (item 2), [0005](0005-series-advance-on-completion.md),
[0006](0006-series-run-as-their-owner.md) (item 1), [0010](0010-assignee-access-through-trays.md)
(b, e) and [0011](0011-escalation-and-series-under-rooms.md) (freezing).
