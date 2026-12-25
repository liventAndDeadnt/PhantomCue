<div align="center">
  <img src="assets/icon.png" alt="PhantomCue" width="116" />

  <h2>PhantomCue</h2>

  <p>
    An ultra-lightweight, zero-leak native Windows stealth teleprompter written in<br />
    pure Rust (<code>Win32</code>, <code>Direct2D</code>, <code>DirectWrite</code>, <code>DWM</code>).
  </p>
</div>

Read long presentation scripts clearly on your physical display while staying completely invisible to OBS Studio, Zoom, Microsoft Teams, Discord, and screenshot tools, without shipping a heavy web or OpenGL runtime.

## Why PhantomCue?

- **Tiny Standalone Binary (`~500 KB`)**: Compiles into a single portable `.exe` with only 16 Cargo crate dependencies (`windows` and `windows-sys`) and zero external DLL or runtime requirements.
- **Minimal Memory Footprint (`~8 to 10 MB` RAM)**: Renders directly through a software-rasterized `Direct2D` + `DirectWrite` surface presented via `UpdateLayeredWindow`, avoiding the 40 to 100+ MB overhead of GPU OpenGL drivers, font atlases, or Chromium WebViews.
- **True `0.0%` Idle CPU**: Blocks in the Windows kernel (`GetMessageW`) whenever paused. Global hotkeys, System Tray actions, and external file changes wake the window purely through OS events with zero polling timers.
- **Zero-Frame Capture Leak**: Applies and verifies `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` via `GetWindowDisplayAffinity` while the window is still hidden, ensuring not even a single startup frame flashes in OBS or screen sharing.
- **Distraction-Free Canvas**: Dedicates over 95% of the window to your script with a minimal centered floating dock, progressive-disclosure Settings popover, right-edge scrubbable scrollbar, and automatic toolbar hiding during playback.

## Features

- **Verified Screen-Capture Exclusion**: Hides the window from Desktop Duplication, Windows Graphics Capture, OBS Display/Window Capture, video conferencing screen shares, and Snipping Tool. Shows a red `EXPOSED` warning if Windows fails to enforce exclusion.
- **Ghost Click-Through Mode (`Ctrl+Shift+G`)**: Applies `WS_EX_TRANSPARENT` so mouse clicks pass straight through the teleprompter to slides, browsers, or meeting controls underneath.
- **Taskbar & Alt+Tab Stealth**: Uses `WS_EX_TOOLWINDOW` paired with a native System Tray menu so PhantomCue stays out of your taskbar and window switcher during live screen shares.
- **Video-Like Playback & Seeking**: Smooth VSync-paced scrolling (`DwmFlush`), intuitive `0.5` to `10` speed slider, `-5s` / `+5s` quick skip, right-edge scrollbar scrubbing, elapsed/total duration readout, estimated WPM, 4 scroll directions (`Up`, `Down`, `Left`, `Right`), text alignment (`Left`, `Center`), and eye-line reading guide.
- **Native DirectWrite Script Editor**: Built-in multiline editor supporting mouse drag selection, Unicode input, clipboard (`Ctrl+C`, `Ctrl+X`, `Ctrl+V`), persistent `Undo` / `Redo` (`Ctrl+Z`, `Ctrl+Y`, `Ctrl+Shift+Z`) preserved across mode switches, native `.txt` / `.md` file loading (`GetOpenFileNameW`), and live external file auto-reload.
- **Per-Monitor High-DPI V2**: Scales text, vector icons, and hit targets cleanly across 100%, 125%, 150%, and 200% displays.

## Shortcuts

### Global Shortcuts (active while other apps hold focus)

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+Shift+Space` | Play / Pause |
| `Ctrl+Shift+Up` / `Down` | Increase / decrease scroll speed |
| `Ctrl+Shift+Left` / `Right` | Skip `-5s` / `+5s` |
| `Ctrl+Shift+R` | Restart from beginning |
| `Ctrl+Shift+G` | Toggle Ghost click-through mode |
| `Ctrl+Shift+H` | Hide / Show window |

### Local Controls (when PhantomCue is focused)

| Input | Action |
| :--- | :--- |
| `Space` or Double-click canvas | Play / Pause |
| `Up` / `Down` | Increase / decrease scroll speed |
| `Left` / `Right` | Skip `-5s` / `+5s` |
| `R` | Restart from beginning |
| Mouse Wheel over canvas | Manual scroll nudge |
| Drag right scrollbar | Scrub directly to any script position |
| Double-click top bar | Maximize / Restore |
| `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` (Editor) | Undo / Redo |
| `Esc` | Close Settings popover or exit Editor |

## Project Structure

```text
PhantomCue/
├── assets/
│   ├── icon.png             # Transparent logo for docs
│   ├── icon.ico             # Multi-size Windows executable & tray icon
│   └── logo_32.rgba         # Raw 32x32 RGBA header badge (4 KB, no PNG decoder)
├── src/
│   ├── main.rs              # Win32 window bootstrap, WM_NCHITTEST, & DwmFlush VSync loop
│   ├── app.rs               # Re-entrancy-safe app state, input routing, & deferred WinCmds
│   ├── core/
│   │   ├── config.rs        # Lightweight INI config & separate script persistence
│   │   ├── history.rs       # Persistent Undo/Redo stack with typing coalescing
│   │   ├── player.rs        # Deterministic playback, seek, skip, timecode, & WPM math
│   │   └── watcher.rs       # Event-driven Win32 external file change watcher
│   ├── platform/
│   │   ├── clipboard.rs     # Native Win32 UTF-16 clipboard access
│   │   ├── dialog.rs        # Native GetOpenFileNameW file picker
│   │   ├── service.rs       # Dedicated Win32 message thread for global hotkeys & tray
│   │   └── stealth.rs       # WDA_EXCLUDEFROMCAPTURE verification, click-through, & snap
│   └── ui/
│       ├── d2d.rs           # Direct2D DCRenderTarget, DIBSection, & DirectWrite cache
│       ├── editor.rs        # DirectWrite multiline text editor & UTF-8/UTF-16 mapping
│       └── layout.rs        # Canvas, floating dock, Settings popover, & unified hit-testing
├── install.ps1              # User-local installer (Start Menu + Desktop shortcuts)
└── uninstall.ps1            # Clean uninstaller with optional -PurgeData flag
```

## Download & Build

### Prebuilt Binary (Recommended)

Download `phantomcue.exe` directly from [GitHub Releases](https://github.com/liventAndDeadnt/PhantomCue/releases) and run it. No installation or external runtime is required.

### Build from Source

Requires a Rust toolchain on Windows 10 (version 2004 / build 19041+) or Windows 11:

```powershell
cargo test
cargo build --release
```

The standalone release binary is generated at `target\release\phantomcue.exe`.

### Local Installation (Start Menu & Desktop)

```powershell
.\install.ps1          # Installs release binary (builds automatically if missing)
.\install.ps1 -Build   # Rebuilds release binary and updates the installed copy
.\install.ps1 -NoDesktop -AddToPath
```

### Uninstall

```powershell
.\uninstall.ps1             # Removes app & shortcuts (prompts before deleting saved data)
.\uninstall.ps1 -PurgeData  # Removes app, shortcuts, and %APPDATA%\PhantomCue immediately
.\uninstall.ps1 -KeepData   # Removes app & shortcuts while keeping saved script & settings
```

Configuration and script data are stored in `%APPDATA%\PhantomCue\` (`config.ini` and `script.txt`).

## License

[MIT](LICENSE)
