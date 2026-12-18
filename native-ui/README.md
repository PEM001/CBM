# Caesium Bulk Manager — Native UI

This is the first native desktop UI migration slice.

- Rust + Slint desktop window; no Electron, Chromium, browser, or network dependency in this crate.
- Fluent widget style is explicitly selected at build and runtime.
- Persian UI shell with dashboard and application settings.
- Native Windows folder picker and recursive scan running off the UI thread.
- Direct integration with the existing Rust engine crate and its SQLite database; the database is stored under the current user's AppData folder.
- Whole-application scale setting: 75%, 85%, 90%, 100% (default), 110%, 125%, 150%, 175%, 200%.
- Scale is persisted under the current user's application-data directory and applied through `SLINT_SCALE_FACTOR` on restart.

Build from this directory with `cargo check` or `cargo build --release`.

This is not yet a full replacement for the existing Electron interface. Folder selection, engine process control, live statistics, history/recovery, and the remaining production workflows must be migrated and validated before Electron can be retired. The existing engine and Electron application remain intact during this migration.
