# tablecore

Pure Rust, `#![no_std] + alloc` UI- and runtime-agnostic headless data-table engine.

## Constraints

- `#![no_std]` with `extern crate alloc;`
- `#![forbid(unsafe_code)]`
- Zero UI, DOM, or runtime dependencies (`dioxus`, `web-sys`, `oxidase` are forbidden)

## Verification

- `cargo check --no-default-features`
- `cargo check`
- `cargo test --test all`
