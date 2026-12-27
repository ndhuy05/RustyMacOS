<h1 align="center">RustyMacOS</h1>

<p align="center">
  A shell for Windows 11 that looks and works like macOS, written in Rust.<br>
  It takes the place of the taskbar while it runs, and gives the taskbar back when it ends.<br>
  <b>One 2 MB file. About 55 MB of memory.</b>
</p>

<p align="center">
  <a href="https://github.com/ndhuy05/RustyMacOS/actions/workflows/ci.yml"><img src="https://github.com/ndhuy05/RustyMacOS/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
</p>

<p align="center">
  <a href="#light-on-memory">Light on memory</a> ·
  <a href="#what-you-get">What you get</a> ·
  <a href="#keys">Keys</a> ·
  <a href="#build-and-run">Build and run</a> ·
  <a href="#if-something-goes-wrong">If something goes wrong</a> ·
  <a href="#limits">Limits</a>
</p>

<p align="center">
  <img src="docs/pictures/tour.webp" width="100%" alt="The pointer runs along the Dock, looks at a window preview, searches in Spotlight, then opens Apps, Mission Control and Control Center.">
</p>

## Liquid Glass

The Dock, menus and panels bend what is really behind them, as it moves. The glass stays clear: you can
still make out what is behind it, and its colours never get stronger.

<p align="center">
  <img src="docs/pictures/glass.webp" width="100%" alt="Photos scroll behind the Dock, and its glass bends them while the icons grow under the pointer.">
</p>

A slider in Control Center makes the glass clearer still, or almost solid.

<p align="center">
  <img src="docs/pictures/slider.webp" width="100%" alt="The Liquid Glass slider is dragged to clear and then to solid, and the Dock and Control Center follow.">
</p>

## Light on memory

One small program draws all of this through the compositor that Windows already has. There is no
browser engine inside.

<table align="center">
  <tr>
    <td align="center" valign="top" width="33%"><h3>2 MB</h3>the whole program, in one file</td>
    <td align="center" valign="top" width="33%"><h3>55 MB</h3>of memory after a start, on two screens with Liquid Glass on</td>
    <td align="center" valign="top" width="33%"><h3>122 MB</h3>of memory with the icons of some 130 apps loaded</td>
  </tr>
</table>

<sub>Measured on Windows 11 in December 2026, as Task Manager counts memory. In use it went up to 145 MB and
came down again. Liquid Glass also takes about 175 MB of graphics memory on two screens and 4 to 7% of
one processor core.</sub>

## What you get

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/pictures/dock-dark.webp">
        <img src="docs/pictures/dock-light.webp" alt="The Dock with a live preview of a window above its icon">
      </picture>
      <p><b>Dock</b> on every screen. Icons grow under the pointer, and pointing at an open app shows
      live previews of its windows. Drag icons to reorder them, or pull one out to remove it. A click
      on the app in front hides it.</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/pictures/spotlight-dark.webp">
        <img src="docs/pictures/spotlight-light.webp" alt="Spotlight with results for the word photo">
      </picture>
      <p><b>Spotlight</b> finds apps, files and settings pages. It also calculates and searches the web.</p>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/pictures/apps-dark.webp">
        <img src="docs/pictures/apps-light.webp" alt="Apps, a glass panel with rows of icons under a search field">
      </picture>
      <p><b>Apps</b> shows every app you have in one panel. Scroll through them, or type to search.</p>
    </td>
    <td valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/pictures/mission-control-dark.webp">
        <img src="docs/pictures/mission-control-light.webp" alt="Mission Control with three windows side by side">
      </picture>
      <p><b>Mission Control</b> spreads out all open windows, so you can pick one.</p>
    </td>
  </tr>
  <tr>
    <td valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/pictures/control-center-dark.webp">
        <img src="docs/pictures/control-center-light.webp" alt="Control Center made of glass tiles: Wi-Fi, Bluetooth, the music that plays, round buttons and three sliders">
      </picture>
      <p><b>Control Center</b> has Wi-Fi, Bluetooth, dark mode, brightness, volume, how clear the glass is
      and what is playing.
      It also hides the Dock and leads to Mission Control, nearby sharing, casting and Focus.</p>
    </td>
    <td valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/pictures/notifications-dark.webp">
        <img src="docs/pictures/notifications-light.webp" alt="Notification Center with three notifications above the date and a calendar">
      </picture>
      <p><b>Notification Center</b> lists your notifications above the date and a calendar.</p>
    </td>
  </tr>
</table>

There is also:

- A **menu bar** on every screen: the menu of the front app, tray icons, battery, Wi-Fi, clock.
- An **app switcher** on Alt+Tab.
- **Right-click menus** on the Dock, icons that bounce while an app starts, and optional auto-hide.
- **Light and dark**, following Windows.

Menus and buttons use the names Windows uses, such as **Recycle Bin** and **Sign out**.

<sub>The pictures show the shell with sample windows, files and notifications.</sub>

## Keys

| Key | What it does |
|---|---|
| <kbd>Win</kbd> | Spotlight |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | Next app |
| <kbd>Alt</kbd>+<kbd>`</kbd> | Next window of the same app |
| <kbd>Win</kbd>+<kbd>Tab</kbd> | Mission Control |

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
  to Apps, is therefore missing from shared screens and recordings. Win+Shift+S and Print Screen
  do get it, because the glass then stands still for three seconds. That needs the keyboard, so it does
  not work while a program that runs as administrator is in front. Other screenshot tools do not get it.
- It also keeps the graphics card busy, even when transparency effects are off in Windows. Set
  `live_glass = false` in `config.toml` and restart to have glass that only blurs, without either cost.
- On a very low screen Control Center has no room for the Liquid Glass slider. Set `glass` in `config.toml`
  instead, from `0.0` for clear to `1.0` for solid, and restart.
- Pop-up notifications still come from Windows. Notification Center only lists them.

## Credits

The idea of a compositor-drawn shell comes from [Smooth](https://github.com/fursonek/smooth). The
crates in `vendor/` are its `smooth-motion`, `smooth-shapes` and `smooth-compose` at commit
`be7aef921b10`, used under MIT or Apache-2.0 and changed slightly. The rest of Smooth is GPL and
none of it is used here.

The typeface is [Inter](https://rsms.me/inter/), under the SIL Open Font License.

This project is not connected to Apple. macOS, Dock, Finder, Launchpad and Spotlight are names of
Apple Inc. The Windows logo belongs to Microsoft.
