# 0006 — Each series runs as a generator in the identity of its owner

- Status: accepted
- Date: 2026-11-29

## Context

The next occurrence links to the same assignees and related objects as the completed one, which may be
objects of other modules. Whoever writes it must be able to read them. A module account with broad read
rights would carry over objects the person who set up the series could not see, and the person
completing a task (often an assignee) may not be allowed to create tasks at all.

## Decision

1. Whoever sets the rule owns the series. Setting it creates one generator of the module per series
   (`series:<template id>`), running an operation of the module hourly in the owner's identity, with the
   owner's rights at the time of each run. Emptying the rule or deleting the template removes it.
   *(Refined in [0015](0015-closed-trees-freeze-and-templates-dissolve.md): deleting the template also
   unlinks `series` at the occurrences the deleter may write, in the deleting order; the kernel
   ends the remaining links with the template. On kernels where references protect their target
   the remaining links stay and keep the template from being deleted.)*
2. Starting a series needs the right to create a task beside the template (asked of the kernel as
   `may(<template>, "create@tasks:Task")`); drone accounts cannot own one.
3. When the owner completes a task without a deadline and may create tasks, the next occurrence is
   created at once. Otherwise the generator creates it at its next run, and `complete` answers that it is
   pending. A task with a deadline always goes through the generator, because whether a new task may
   carry a deadline cannot be asked before it exists.
4. A series is taken over only through the operation `adoptSeries`, which needs write on the template and
   the right to create tasks, and replaces the generator by one in the caller's identity.
5. Series from before generators existed are not continued silently: completing one of their tasks
   answers that the series needs adoption.
6. The module's own account no longer writes occurrences; it only escalates. *(Since 0.8.0-alpha.3 it
   also freezes closed trees of tasks, [0015](0015-closed-trees-freeze-and-templates-dissolve.md).)*

## Alternatives considered

- **The module's account writes occurrences:** it would need read on everything a task can point to,
  and would copy what the owner cannot see.
- **The generator only, no immediate path:** the next occurrence would appear up to an hour late even for
  the owner.
- **Taking over a series by setting its rule again:** an ordinary write would silently change whose
  rights a series runs with.
- **Keeping older series running under the module's account:** a second path with broader rights, kept
  alive indefinitely.

## Consequences

A series never sees more than its owner. A deactivated or deleted owner stops the series: its
generator rests with a notice for tenant administrators until someone adopts it. An owner who lacks
the right to create the next occurrence leaves it pending; the generator stays active and continues
once the right is there (from version 0.6.0; see the operations guide). Each series costs one generator and one light read per hour.
