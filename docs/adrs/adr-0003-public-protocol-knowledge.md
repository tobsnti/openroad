# ADR 0003: Networking based on public protocol knowledge

Date: 2026-02-09, wording revised 2027-01-01
Status: Accepted

## Context
The client talks to servers in the Silkroad protocol. Public materials describe its packets and
its handshake.

## Decision
Build the networking on this public knowledge and on community work, aligned with v1.188. The
design aims at compatibility and correctness.

## Consequences
The client speaks the protocol as it is known for v1.188. Another version, or a server that
changes the protocol, may need updates here.
