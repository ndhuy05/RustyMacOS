# RustyMacOS

A shell for Windows 11 that looks and works like macOS. It takes the place of the taskbar while it
runs, and gives the taskbar back when it ends.

## What you get

- **Menu bar** on every screen: the menu of the front app, tray icons, battery, Wi-Fi, clock.
- **Dock** on every screen: magnification, bouncing icons, drag to reorder, pull out to remove,
  right-click menus, optional auto-hide. A click on the app in front hides it.
  Pointing at an open app shows live previews of its windows.
- **Spotlight**: apps, files, settings pages, a calculator and web search.
- **Launchpad**, **Mission Control** and an app switcher.
- **Control Center**: Wi-Fi, Bluetooth, dark mode, brightness, volume and what is playing.
- **Notification Center** with a calendar.
- **Liquid Glass**: the Dock, menus and panels bend what is really behind them, as it moves.

Menus and buttons use the names Windows uses, such as **Recycle Bin** and **Sign out**.

| Key | What it does |
|---|---|
| Win | Spotlight |
| Alt+Tab | Next app |
| Alt+` | Next window of the same app |
| Win+Tab | Mission Control |

## Build and run

You need Windows 11 and [Rust](https://rustup.rs) with the MSVC build tools.

```sh
cargo build --release
target\release\rustymacos.exe --try      # beside the taskbar, takes no keys
target\release\rustymacos.exe            # in place of the taskbar
target\release\rustymacos.exe --install  # copy it to your user folder, with a Start menu entry
```

To start it with Windows, choose **Start with Windows** in the menu under the Windows logo.

From Linux or WSL, build with [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) on the `PATH`:

```sh
cargo build --release --target x86_64-pc-windows-gnullvm
```

`cargo test -p rusty-core` runs the tests on any system.

## If something goes wrong

A second process watches the shell. If the shell crashes or is killed, it brings the taskbar back
within a few seconds. If both are killed, run `rustymacos.exe --restore`.

- `--quit` ends the running copy.
- `--uninstall` removes the program and its entries. Your settings stay.
- Settings are in `%LOCALAPPDATA%\RustyMacOS\config.toml`, and the last crash is in `crash.txt` beside it.

## Limits

- Title bars keep the Windows buttons on the right. Changing them would mean loading code into
  every program.
- The menus of an app are the same for every app. They send the usual shortcuts, because Windows
  programs do not share their own menus.
- While a program that runs as administrator is in front, Windows hides the keyboard from the shell,
  so Win and Alt+Tab do what they always did. Nothing scrolls next to an open Control Center then.
- On a touch screen, a tap outside Control Center may not close it.
- Liquid Glass films the screen without our own windows. Everything the shell draws, from the menu bar
  to Launchpad, is therefore missing from shared screens and recordings. Win+Shift+S and Print Screen
  do get it, because the glass then stands still for three seconds. That needs the keyboard, so it does
  not work while a program that runs as administrator is in front. Other screenshot tools do not get it.
- It also keeps the graphics card busy, even when transparency effects are off in Windows. Set
  `live_glass = false` in `config.toml` and restart to have glass that only blurs, without either cost.
- Pop-up notifications still come from Windows. Notification Center only lists them.

## Credits

The idea of a compositor-drawn shell comes from [Smooth](https://github.com/fursonek/smooth). The
crates in `vendor/` are its `smooth-motion`, `smooth-shapes` and `smooth-compose` at commit
`be7aef921b10`, used under MIT or Apache-2.0 and changed slightly. The rest of Smooth is GPL and
none of it is used here.

The typeface is [Inter](https://rsms.me/inter/), under the SIL Open Font License.

This project is not connected to Apple. macOS, Dock, Finder, Launchpad and Spotlight are names of
Apple Inc. The Windows logo belongs to Microsoft.
