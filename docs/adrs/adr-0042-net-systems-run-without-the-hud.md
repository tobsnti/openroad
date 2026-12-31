# ADR 0042: The network systems run without the HUD

Date: 2026-09-15 (first in this repository), written down 2026-12-31
Status: Accepted

This ADR writes down what the client does; it decides nothing new.

## Context

`make netcheck` logs in and joins the world with no window and no graphics card
([`netcheck.rs`](../../client/src/netcheck.rs)). It checks the network code against a
real server and builds only `MinimalPlugins` and `NetworkCorePlugin`. No resource of the
HUD exists there.

Bevy does not skip a system whose resource is missing. The check of its parameters fails,
and in this run that ends the process, before the login if the system runs from the start.

## Decision

1. **A system under [`client/src/plugins/net/`](../../client/src/plugins/net) works
   without any resource of the HUD.**
2. **If it wants to tell the player something**, it takes the resource as
   `Option<Res<..>>` or `Option<ResMut<..>>` and does without it, or it writes a message
   and a system of the HUD shows it.
3. **The headless run uses the same net core as the game**, not a copy.

## Consequences

- The network code can be checked without a graphics card, and the run dumps every
  packet it receives.
- State that comes from packets, such as the party or the friends, lies in the net core
  and not in its window.
- The compiler does not check the rule. Tests build an app without the HUD:
  `the_friend_systems_run_without_a_hud`, `the_ack_systems_run_without_a_hud` and
  `a_dropped_agent_connection_is_reported_without_the_hud`. The smoke
  `NETCHECK=1 cargo run -p client` finds the rest.

## Alternatives

- **Registering the HUD's resources in the headless run**: it brings state of windows
  into a run that has none, and the next access to the HUD fails again.
