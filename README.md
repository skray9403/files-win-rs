# files-win-rs

Zero-overhead native Rust file manager for Windows 11 built directly on **Win32 + DWM + Direct2D + DirectWrite + ConPTY**—single standalone `.exe` (no GTK/Qt/WebView2 DLLs), GNOME 48+ Adwaita Dark aesthetics, Dolphin power-user drawers, and macOS-compact density.

## Architecture Highlights
- **Single-pass `FindFirstFileExW` (`FIND_FIRST_EX_LARGE_FETCH`)**: fetches name, size, attributes, and timestamps in one batched kernel call.
- **Virtualized Direct2D + DirectWrite Canvas**: only renders the visible slice of rows/tiles—flat RAM even on 20,000+ file folders, with **Auto-List-Mode (`>300` items)**.
- **Embedded ConPTY Inline Terminal (`F4`)**: spawns `pwsh.exe` / `powershell.exe` / `cmd.exe` via `CreatePseudoConsole` + `vt100`, captures `Tab`, and syncs `cd` bidirectionally via OSC-7.
- **Built-in Windows OS APIs**: hardware-accelerated CNG `BCryptHash` SHA-256 (`F9`), `SHFileOperationW` Recycle Bin, `ShellExecuteW`, and native Win32 compact right-click popup menus.

## Build on Windows or GitHub Actions

Push to GitHub—`.github/workflows/build.yml` automatically builds `files-win-rs.exe` on `windows-latest` and uploads it as a build artifact (and attaches it to Releases on `v*` tags).

To build locally on Windows 11 (MSVC toolchain):
```powershell
cargo build --release
.\target\release\files-win-rs.exe
```

## Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `F3` | Toggle 50/50 Dual Split View |
| `F4` | Toggle Embedded ConPTY Inline Terminal (`Tab` captured, `Esc` returns focus) |
| `F9` / `Ctrl+Shift+P` | Toggle Preview & Info Panel (text snippet + CNG SHA-256) |
| `Ctrl+Shift+I` | Bottom Quick-Filter Bar (`Esc` to clear & close) |
| `Ctrl+L` | Edit Location Bar |
| `Ctrl+T` / `Ctrl+W` | New Tab / Close Tab |
| `Ctrl+H` | Toggle Hidden Files |
| `Ctrl+Z` | Undo last move / copy / duplicate / symlink |
| `Ctrl+Shift+D` | Duplicate selected item |
| `Shift+Delete` | Delete Permanently (with confirmation) |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` / `Ctrl+Scroll` | Grid Icon Zoom (32–128 px) |
| `Ctrl+1` / `Ctrl+2` / `Ctrl+3` | Sort by Name / Size / Modified |
| `Alt+Left` / `Alt+Right` / `Alt+Up` | Back / Forward / Parent Folder |
