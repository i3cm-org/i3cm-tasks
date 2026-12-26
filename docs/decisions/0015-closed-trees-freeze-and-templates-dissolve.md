# 0015 — Closed trees of tasks are frozen after 30 days; deleting a template dissolves its series

- Status: accepted
- Date: 2026-12-25

## Context

A closed task stayed changeable for ever: it could be reopened years later, and its references
(`concerns`, `assignees`, `escalateTo`, `editor`) kept pointing at documents, mails and people. The
kernel documents that deleting an object ends its references at both ends, and references from
frozen objects already hold nothing back. A coming kernel version is to let references protect
their target: an object could then be deleted only while nothing that is not frozen refers to it.
Under that rule closed tasks would hold back the deletion of everything they ever concerned, and
the occurrences of a series would hold back their template, whose deletion so far only removed the
generator. The kernel lets a module freeze objects through an
order (`freeze`, with the right `freeze` on each explicit type), refuses to freeze an object while a
type marked `@noFreeze` holds it or one of its parts open (the marker `tasks:Open`), and lets a
`delete` hook append the unlinking of the module's own references to the deleting order, with the
deleter's rights.

## Decision

1. An hourly schedule `freezeClosed`, run as the module's account, freezes every whole tree of tasks
   closed for at least 30 days: a top task without a role whose subtasks, at every level, are all
   closed (done or cancelled) for as long. Closed counts from `doneAt` (not from the last change),
   for a task created closed from its creation. A subtask is never frozen on its own. The
   candidates are queried through a named filter of the module (`freezeCandidates`): the kernel
   follows the reference end `parent` in a query only through a named filter alone.
2. Left alone: a tree that keeps a running series going (its template or its current occurrence,
   until the series ends), tasks with a role (a module detaches them; they are not closed), tasks on
   objects that carry another module's type (also one the module's account cannot see), and frozen
   trees. Others (an archive, a module that
   files records) may still freeze closed tasks earlier.
3. Each tree is frozen in a transaction of its own; the run stops before its deadline and the next
   run goes on, so the stock of an upgrade is frozen in pieces; its start moves on hour by hour
   (once round the list a day), so trees held back for good do not take up every run. A tree
   costs about 130 ms on a real kernel, so a run of 4 s freezes about 30 trees; running hourly
   rather than daily gives some 700 a day, so a tenant that closes up to that many top tasks a
   day keeps up. Only the module's account runs it;
   it holds `freeze` on the module's own task types, only in the module's rooms, and nothing else.
   Trees that lie only in other rooms are skipped.
4. Deleting the template of a series dissolves the series: when a template is deleted, the module
   unlinks its occurrences from the series where the deleter may write them (the hook
   `onTaskDelete`, in the deleting order); the kernel ends the remaining links with the template.
   The hook never stands in the way of the delete; the kernel refuses it as a whole while someone
   else holds a lock on an occurrence (`lock.held`). On kernels where references protect their
   target (checked at the end of the order, after the delete hooks), this frees the template;
   occurrences the deleter may not write keep holding it, and a dry run of the order names them.
   The occurrences stay as single tasks; the generator goes with the template.
   *(Refined in 0.8.0-alpha.4: kernels where references protect their target show no ends of a
   deleted object and leave its links standing. There the hook finds the occurrences through the
   kernel's `blockers`, asked as the module's account, and still unlinks only those the deleter
   may write, in the deleter's identity. A template whose occurrence the deleter may not write
   stays undeletable until `series` is unlinked at that occurrence.)*
   *(Refined in 0.8.0-alpha.7: from the minimum kernel 0.13.0-beta.2 on, `ends` also answers for
   an object the same order deleted, with its links as they are now, and strong `series` links
   stay. The hook so finds the occurrences the deleter may read at the template's end
   `occurrences`; `blockers` only finds the rest, those the deleter cannot read.)*
5. A task's rights alone never delete another module's object. Before an object that carries
   `tasks:Task` is deleted, `onTaskDelete` asks that the deleter may delete the object as a whole,
   or one of its types outside `tasks` and `base`, or is the carrier of a module whose type it
   carries; a type the deleter cannot see counts as another module's (the refusal then says that a
   hidden type holds the delete back, `hidden: true`, rather than naming no module). The check rests on the right
   to delete, not on `write`, so frozen objects are judged like any other. This holds also where
   the kernel lets a right on one type of an object delete the whole object. *(Refined in
   0.8.0-alpha.4: under the kernel's transition rule `may(id, "delete")` follows from one type the
   object has carried since its creation, so it no longer counts for an object that carries
   another module's type; only the right to delete one of those types or that module's carrier
   does. A frozen object whose other module's type neither the deleter nor the module's account
   can see is left to the kernel's rule and that module's own `delete` hook.)* For the same reason the workers' `delete` and the module account's
   `freeze` are given only in the module's rooms `tasks` and `tasks-trays`, not at `root`.
6. The record of an escalation names its targets as text, not as references, so it holds nobody back
   from being deleted ([0007](0007-escalation-model.md), since 0.8.0-alpha.2).

## Alternatives considered

- **Freeze each closed task on its own:** a frozen subtask under an open parent would make the
  parent's work uneditable in parts, and a frozen whole is the kernel's unit anyway.
- **Freeze on closing, without a delay:** no room left for corrections and reopening.
- **A daily run with a longer deadline:** a module call has a fixed time limit, and one long run
  holds the kernel's resources longer than many short ones.
- **A separate operation "dissolve a series":** the delete hook does it in the same order, with the
  same rights, and the kernel ends what is left.
- **The module's account unlinks the occurrences:** it would act beyond the deleter's rights.
- **Leaving the protection of other modules' objects to the kernel:** where a right on one type
  deletes the whole object, `delete` on tasks (which workers hold everywhere) would delete any
  object a task hangs on.

## Consequences

Closed tasks become read-only 30 days after closing; a task closed by mistake must be reopened in
that time, or a new task opened. A frozen task's references no longer hold their targets back from
being deleted. A tree with one open or recently closed task waits as a whole. A large stock is frozen
over several hourly runs; candidates that are skipped (a running series, an open subtask) are read
again in later runs, which operators see in the run's result. A template deleted along with its parent
task runs no hook of its own; the kernel ends its links. Deleting a top task deletes its subtasks
with it, also old subtasks on another module's object, without a check of their own. This record refines [0001](0001-one-task-type.md) (item 2), [0005](0005-series-advance-on-completion.md),
[0006](0006-series-run-as-their-owner.md) (item 1), [0010](0010-assignee-access-through-trays.md)
(b, e) and [0011](0011-escalation-and-series-under-rooms.md) (freezing).
