# ADR 0035: The server guards itself: nothing may hold it up for long

Date: 2027-01-02
Status: Accepted

## Context

One process serves everybody, and one thread steps the world (ADR 0015). What holds up that
thread holds up every player. Five things were open:

- A client could send as fast as its line allowed. Only the frames that waited for the world
  were counted (ADR 0020), and a quick world took them all.
- A ticket from the gateway was good for ever, even if its account was barred in the meantime.
- Nobody noticed a world that hung. Its clients waited for nothing.
- Whoever had a line for the log wrote it himself. A terminal that stands still, by Ctrl-S or by
  text marked in a Windows console, held up the world too.
- After a stop the world took every step it had missed, as fast as it could. For a Windows machine
  that slept eight hours that would be 864,000 steps.

## Decision

1. **Each class of packets has a budget, and whoever overdraws it is cut off.** The class of an
   opcode is in the table of `packets`: movement, action, chat or rare. 512 frames of a class may
   come at once. After that it is 512, 32, 2 and 4 a second. This is checked before a frame is
   decoded, at the gateway and at the agent.
2. **A ticket is good for 30 s**, for one login, under the name it was given for. When it is used,
   the world asks a second time whether the account is barred.
3. **A watchdog looks at the world every second.** After 10 looks without a step it says what the
   world is doing. After 60 it aborts the process. It counts looks and not time, so a machine that
   slept is no world that hangs.
4. **One thread writes the log.** 1,024 lines may wait for it. Beyond that lines are lost, and the
   log says how many.
5. **The world makes up for one second at most.** It never takes the steps it missed before that.

## What spoke against it

- A budget can hit a real player. In 10,178 recordings of the original client, our own client and
  our bots nobody owed more than 36 of the 512 frames.
- A slow login can miss the 30 s. The slowest one recorded took 7.7 s from the ticket to its use.
- The watchdog cannot tell a world that hangs from a step that takes a minute. For the players it
  is the same.
- What counts in steps, such as the effect of a skill, ends later by the time that was dropped.
- The log can lose a line that somebody needs. The report of a panic does not wait in that queue.

## Considered

- **Let a client wait that sends too much.** Its frames would pile up, and a player would see
  everything late without knowing why.
- **One budget for all packets**, as the original has it: 100 a minute, and only if the operator
  turns it on [F OpenVSRO, e404152d5]. A player who turns for four seconds would be cut off.
- **Bind the ticket to the address of the client**, as the original does, with 10 s
  [F OpenVSRO, e404152d5]. Behind some networks the two connections of a player come from
  different addresses.
- **Start the world again** and keep the process. Nobody knows what half a step left behind
  (ADR 0024).
- **End the process after 5 s**, as ADR 0015 had planned. The world itself may wait 5 s for its
  store.
- **Settings for these numbers.** Each has its reason next to it in the code, and an operator
  would have none for another.

## Consequences

- A new opcode needs a class, and the class has to allow how often its client sends it.
- An operator needs something that starts the server again when it has ended. The abort leaves the
  system the stacks of all threads.
- Where it is: [`budget.rs`](../../server/src/budget.rs), [`ticket.rs`](../../server/src/ticket.rs),
  [`watchdog.rs`](../../server/src/watchdog.rs), [`output.rs`](../../server/src/output.rs), and
  `MADE_UP` in [`runtime.rs`](../../server/src/runtime.rs). None needs another, except that the
  watchdog reports through the log.
- Check: `a_client_that_sends_without_end_is_cut_off_and_no_other`,
  `a_server_whose_world_hangs_says_so` and `a_world_that_stood_still_makes_up_for_one_second` in
  `server/tests/runtime.rs`; `a_ticket_runs_out`, `a_ticket_is_no_way_around_a_ban` and
  `nobody_waits_for_an_output_that_stands_still` next to the code.
