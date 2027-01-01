# ADR 0004: User-Supplied Assets and Install Location

Date: 2026-02-09, wording revised 2027-01-01
Status: Accepted

## Context
Everything the client draws and plays is in the archives of a Silkroad installation. The player
already has one.

## Decision
The client reads the game's files from that installation and brings none of its own. It works when
placed inside the Silkroad folder, and the folder can be set.

## Consequences
The player needs an installation of v1.188. Running the client needs a local configuration with the
path of the PK2 files and their key.
