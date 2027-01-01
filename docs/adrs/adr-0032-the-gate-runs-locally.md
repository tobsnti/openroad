# ADR 0032: The gate runs on the developer's machine

Date: 2027-01-01
Status: Accepted

This ADR writes down how the repository works; it decides nothing new.

## Context

Before a change goes to `main`, somebody has to know that it broke nothing. Many projects leave
this to a service that builds and tests each push. This repository has had none since its first
commit, and nobody wrote down why. These reasons hold for it today:

- Much of what shows that a change is right needs what a service does not have: the player's game
  files, a running server, eyes and ears. A green mark without them says less than it seems to.
- The machine of who makes the change has the files, and it has built the workspace already. A
  service begins from nothing or has to keep that state somewhere.

## Decision

1. **`make ci` is the gate.** It is one command, the same for everybody, and it needs nothing but
   the repository. It is green before a pull request opens.
2. **No workflow runs on a push or on a pull request.** Those that build for another system or make
   a release are started by hand ([`CONTRIBUTING.md`](../../CONTRIBUTING.md#the-gate)).
3. **The checks are commands of Cargo and programs in `scripts/` and `xtask/`,** and not settings
   of a service. Who has the repository has the whole gate.
4. **`make gate small` is the short form** for each commit: types and rules, without the tests
   ([`gate.py`](../../scripts/gate.py)).
5. **The text of a pull request quotes the output.** What needs game files or a server is quoted
   too, with the data that it ran on ([the way of a change](../architecture/09-process.md)).

## Consequences

- The reviewer has the word of who made the change, and can run the same command.
- The gate runs on one system. What differs on another shows in a build by hand, or when somebody
  works there.
- Two changes can each be green and break `main` together. So who merges runs the gate once more on
  all of them together.
- A check that takes long or needs something special does not belong in `make ci`, for then people
  would stop running it.

## Alternatives

- **A service for each push.** It would be a witness that does not depend on who made the change.
  Nothing here stands in its way: it would run `make ci`.
- **A hook of Git that runs the gate before each push.** The gate takes minutes. Who is in a hurry
  turns the hook off, and nobody sees that.
