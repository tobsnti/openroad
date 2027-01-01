# ADR 0005: Launcher GUI Framework (Iced)

Date: 2026-02-09, wording revised 2027-01-01
Status: Accepted

## Context
The project needs a cross-platform GUI launcher with a highly customized, image-driven skin (PK2 assets). The UI must not rely on HTML/WebView rendering, and it should stay a small program of its own.

## Decision
Use `iced` as the Rust GUI framework for the launcher UI.

## Consequences
We can ship a native, cross-platform UI without a web runtime. Building a pixel-exact skin requires more manual layout and styling in Rust than a declarative DSL such as Slint.
