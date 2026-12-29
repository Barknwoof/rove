# Agent execution policy

## General

* Read PROJECT_STATUS.md and MODULE_OWNERSHIP.md before starting.
* Follow ARCHITECTURE.md.
* Do not independently redesign the architecture.
* Do not modify modules owned by another agent without approval.
* Keep changes focused and incremental.

## Context efficiency

* Do not repeatedly inspect unrelated files.
* Do not reproduce large sections of documentation in responses.
* Read only relevant source files.
* Use existing abstractions.
* Avoid unnecessary dependencies.
* Record findings in project documentation.

## Parallel work

* Work only within assigned module boundaries.
* Communicate required interface changes before implementing them.
* Do not concurrently edit shared configuration or workspace files.
* Do not duplicate another agent's implementation.

## Quality

* Run relevant tests before reporting completion.
* Never claim tests passed without executing them.
* Never use placeholder implementations for completed features.
* Report unresolved issues honestly.

## Completion report

Provide:

1. Summary.
2. Files changed.
3. Tests executed.
4. Results.
5. Outstanding issues.
6. Dependencies or interfaces required from other agents.
