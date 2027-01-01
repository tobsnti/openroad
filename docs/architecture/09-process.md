# The way of a change

From an idea to `main`, and what comes after. The rules are in
[`CONTRIBUTING.md`](../../CONTRIBUTING.md) and, in short, in [`AGENTS.md`](../../AGENTS.md). This
page puts them in the order in which you meet them and says why they are there.

## The picture

```mermaid
flowchart TB
    idea["an idea or a fault"]
    idea -- "large, or a new way<br/>to build things" --> issue["an issue first:<br/>agree on the scope"]
    idea -- "small" --> work["a branch from main,<br/>the smallest change that is right"]
    issue --> work
    work --> small["make gate small<br/>for each commit"]
    small -- "more to do" --> work
    small -- "done" --> big["make ci, and what shows<br/>that it is right"]
    big -- "red" --> work
    big -- "green" --> pr["a pull request,<br/>somebody reads it"]
    pr -- "questions" --> work
    pr -- "good" --> main["main"]
    main --> news["CHANGELOG and README<br/>say what is new"]
    main -. "it was wrong" .-> revert["revert, with the reason"]
```

## Before the first line

1. **Find the place.** The [way in](README.md#the-way-in) leads to the page of the part, and most
   pages have a table that says what goes where.
2. **Look at what the original does.** Your own files of the game and recorded packets come first,
   sources from outside after them. What you take from there gets
   [its mark](07-quality.md#how-sure-is-a-fact).
3. **Is it large? Open an issue**, so that scope and direction are clear before the work. There are
   forms for a bug, for a feature and for something unknown in the original.
4. **Is it a new way to build things?** Then a [decision record](#a-decision-has-a-record) comes
   with it.

## One branch, one thing

- **Start from `main`**, not from another open branch. Who reads yours would have to read both, and
  if the other one does not come in, yours cannot either.
- **One thing for each branch.** A revert then takes out this thing and nothing else. A repair of a
  reader and a change of the look are two things, also when you found them together
  ([ADR 0010](../adrs/adr-0010-revert-rationale.md)).
- **Small enough to be read at one go.** As a guide: no more than 400 changed lines in ten files. A
  longer one says in a sentence why it is longer.
- **A commit names the part first**, then what it does: `server: …`, `client: …`, `docs: …`.
- **`make gate small` before each commit.** It checks the types and the rules, without the tests.
- **Some things stay on your machine:** files, pictures and films of the game, recordings and
  passwords ([the list](../../AGENTS.md#what-must-not-enter-the-repository)).

## What shows that it is right

`make ci` has to be green for every change. It shows that no rule and no test broke. It does not
show that your change is right. What shows that depends on the change:

| You changed | Show this too |
|---|---|
| a packet, the login, the network layer | `make netcheck` against your own server: no `unhandled opcode`, no `failed to deserialize packet` |
| what is stored | `make gate db`: the store in memory and the one on PostgreSQL still do the same |
| a table, or what reads a file of the game | the tests with your files, and the [data stamp](06-data.md#which-data-was-it) |
| a window, a picture, a sound, a movement | where you looked at it in the game, and what you saw |
| a number or a rule of the original | where it comes from, with its mark |
| how fast something is, or how much it holds | the same measurement before and after |
| a dependency | why nothing that is there can do it |
| only pages | that their links, names and paths exist; `make addresses` reads pages too |

[Quality](07-quality.md) has the commands and what each of them needs.

## The pull request

Who reads it has five questions. The
[template](../../.github/PULL_REQUEST_TEMPLATE.md) has a place for each answer.

| Question | Where the answer goes |
|---|---|
| What does it do, and why? | *Summary* |
| What shows that it is right? | *Evidence* |
| Did the checks run, and with which data? | *Gate and data*: the output itself |
| What is not as in the original, on purpose? | one line in *Summary* ([ADR 0009](../adrs/adr-0009-clone-not-replica.md)) |
| How does it go back? | *Summary*, if a revert is not enough ([below](#taking-it-back)) |

Quote the output. "All green" is a claim, and nobody can check it. `make gate small` and
`make gate full` print the last lines of each step once more at their end, so that you can copy
them.

If the change makes a page wrong, the page changes in the same pull request.

## Several branches together

Several small branches can be ready at the same time. Each is read by itself. Who merges can then
put them, one after the other, into one branch for all of them and run the gate there.

```mermaid
flowchart LR
    a["branch A"] --> all
    b["branch B"] --> all
    c["branch C"] --> all["one branch<br/>for all"]
    all --> gate{"the gate,<br/>once"}
    gate -- "green" --> main["main"]
    gate -- "red" --> out["repair it, or leave<br/>that branch out"]
    out --> all
```

Two branches can each be green and be red together, for example when one uses what the other takes
away. And the gate takes long, so it runs once for all and not once for each. A branch that is left
out waits for the next time and does not hold up the others.

## After the merge

- **Does a player notice it?** Then `CHANGELOG.md` gets an entry at its top, and in the `README.md`
  "What works today" and "Not there yet" are put right. The entry says what one can do now, not how
  it is built. It names the number of the pull request, so it can come as a small one behind it.
- **The version number is not yours to change.** Only the workflow `release.yml` does that. Somebody
  starts it by hand; it builds the client for the three systems and sets the tag last
  ([README](../../README.md#releases)).

## Taking it back

- **Revert the merge and say why, in one sentence:** it has a fault, it does not look right, it only
  shared a commit with something else, or it is a precaution. Open the issue again that it had
  closed. Without the reason, the next one has to find out everything a second time
  ([ADR 0010](../adrs/adr-0010-revert-rationale.md)).
- **What is stored does not go back by itself.** The server applies each step of its migrations to
  a database once and compares it at every start. If a step with that number says something else
  now, the server does not start (`migrate` in `server/src/pg_store.rs`). So take back the code
  and leave the step in. If the table has to go, a new step at the end does it.
- **Where tastes differ, a switch is better than a revert.** `style` in `config.yaml` chooses
  between our look and that of the original
  ([ADR 0046](../adrs/adr-0046-style-keys-for-deviations.md)), and `OPENROAD_ORIGINAL` sets single
  rules of the server back to the original's (`server/data/original_fehler.toml`).

## A decision has a record

An architecture decision record (ADR) says what was chosen, why, and what it costs. Write one when
others have to follow the choice, when there was a good alternative, or when it is hard to take
back: the packets, what is stored, how the crates and the features use each other.

- It is a file in [`docs/adrs/`](../adrs/) with the next free number, a date and a status. It has
  the parts Context, Decision, Consequences and Alternatives.
- It comes with the change that needs it, so that one reads both together.
- Its status is *Proposed* while it is open or not yet built, and then *Accepted*.
- An accepted one is not written anew. What changes later is added to it as an amendment with a
  date. [ADR 0012](../adrs/adr-0012-graphics-presets-and-view-range.md) has two.

A small repair needs no record. A comment beside the code is enough.
