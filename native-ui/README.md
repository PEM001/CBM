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

## Localization

- The initial language follows the operating-system locale. Persian (`fa`) and English (`en`) are built in; unsupported locales fall back to English.
- Users can choose Automatic, English, or Persian from Settings. The preference is stored in `%APPDATA%\CaesiumBulkManager\settings.ini` and applies after restart.
- Built-in dictionaries are plain JSON files: `native-ui/locales/en.json` and `native-ui/locales/fa.json`.
- Additional languages can be supplied without editing Rust or Slint source: create `%APPDATA%\CaesiumBulkManager\locales\<language-code>.json`, copy the English JSON dictionary, keep its keys unchanged, and translate the values. Missing keys inherit English. For example, a `de.json` file is automatically detected when Windows reports a German locale and also appears as a selectable language in Settings.
- The current UI switches text alignment for Persian. Full mirrored RTL layout and Persian shaping still need visual validation on Windows; English remains the fallback if Persian rendering proves unreliable.
