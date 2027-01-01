# ADR 0033: Old ways shrink by a ratchet

Date: 2027-01-01
Status: Accepted

This ADR writes down how the repository works; it decides nothing new.

## Context

We find a better way to do something: one renderer for all windows, actions instead of keys, one
reader for all tables. Then many places still go the old way. To change them all at once makes a
change that nobody can review, and it breaks the work of everybody else. To leave them is no
better: who writes something new copies what stands next to it, and the old way grows.

## Decision

1. **Each old way is an entry in [`ratchets.toml`](../../scripts/ratchets.toml):** a pattern, the
   files where it counts, the limit, which is the count of today, and the goal.
2. **More than the limit is red, and fewer is red too,** until the same change lowers the limit
   ([`ratchets.py`](../../scripts/ratchets.py)). So a place that is gone cannot come back.
3. **A limit never goes up, and no entry goes away.** `ratchets.py --gegen <base>` compares the
   limits with those of another commit.
4. **Each pattern proves that it finds something.** Its entry has an example, and a test plants it
   in an empty tree and expects red ([`test_ratchets.py`](../../scripts/test_ratchets.py)).
5. **Zero is a ban,** and the entry stays.
6. **What no pattern can see has a check of its own with the same rule.** The exceptions of the
   crate levels ([`layers.toml`](../../xtask/layers.toml)) also only get fewer.

## Consequences

- The old places go one by one, each in a change that can be read. `ratchets.toml` says how many
  are left.
- Two changes that lower the same limit meet in one line. Who merges second counts again.
- A pattern knows text and not meaning. It can hit a comment, and who wants to get around it can.
  It helps those who want to keep the rule.
- A new way is finished only when the old one has its entry. Otherwise there are two ways for good.

## Alternatives

- **Change everything at once.** It is right for ten places, not for hundreds.
- **A warning of the compiler for the old function.** It warns at each old place, so a new one
  drowns among them. And a number in a window or a split at a tab is no function of ours.
- **A sentence in the rules, and the review looks for it.** A reviewer sees what is in the change
  and not that it is the hundredth of its kind. And a program does not get tired.
