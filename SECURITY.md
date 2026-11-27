# Security policy

## Reporting a vulnerability

Use the repository’s private reporting form under **Security → Advisories → Report a vulnerability**. Include the affected version, the likely impact, and the minimum steps or synthetic fixture needed to reproduce it. Keep reports private and redact account details, file paths, replay metadata, and diagnostics before sending them. If the form is unavailable, ask maintainers to enable it in a public issue without including vulnerability details. [GitHub private reporting instructions](https://docs.github.com/en/code-security/how-tos/report-and-fix-vulnerabilities/report-privately)

Maintainers will use the private report to coordinate triage, fixes and disclosure. The latest released version receives security fixes.

## Local-first boundaries

- **WebView and IPC.** The production Content Security Policy restricts resource loading and network connections to the app’s local resources and Tauri endpoints. The main window’s Tauri capability permits core APIs, window controls and file dialogs. Custom Rust commands are a privileged boundary and should validate inputs and restrict filesystem access independently of the UI.
- **Files and SQLite.** Treat imported charts, replays, archives, databases and their paths as untrusted input. Resolve paths before containment checks and account for archive traversal and links. The asset protocol starts with an empty scope and grants individual chart backgrounds. Restore accepts snapshots within the app’s backup directory and checks SQLite integrity, foreign keys and schema compatibility.
- **Quaver integration.** The app reads the game’s files locally. Managed playlist changes and explicit configuration writes target Quaver files and use backups. Launching Quaver can check its loopback IPC service. A user action on a curated guide can open an allowlisted URL in the system browser.
- **Data on disk.** The app uses local SQLite and stores imported originals separately. OS account permissions protect local files, and anyone with access to those files can read them. Share sanitized reproductions instead of the app data directory.
