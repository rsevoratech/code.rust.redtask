# Red Task

A taskbar replacement for Windows 10, written in Rust.

Red Task is a changed copy of [Smooth](https://github.com/fursonek/smooth) by fursonek and contributors (version 0.4.1, commit 7815378,
changed in December 2026), under the same [GPL 3.0 licence](LICENSE). What is different:

- It runs on Windows 10: fonts, icons and glass that exist there, and next to no processor time while idle.
- The bar has a speaker of its own that mutes and shows the volume; a slider comes out when you point at it.
- The apps on the bar have tiles of one shape, like on a Mac: dark ones in the dark theme, light ones in the light theme.
- The tabs of Edge are in Alt+Tab, after the windows, and in the preview of its icon. Those that Edge has put to sleep are left out of Alt+Tab until their name is typed.
- Spotify gets an island while it has a song: cover, title, and the keys to pause and skip. *Settings → Bar → Always show Spotify* keeps it there.
- The Bluetooth panel connects and disconnects headphones and speakers with a click, and shows their battery.
- The Wi-Fi panel does the same for networks: a click joins or leaves one, the list says what is happening and why something did not work, and nothing in it
  jumps about. WPA3 works too; networks with a user name are set up in the Windows settings.
- It does not update itself.

It has been tried on one computer: Windows 10 build 19045, two screens at 100 % and 125 %. The program is `RedTask.exe`, and its data is in
`%LOCALAPPDATA%\Red Task`. The pictures, the film and most of the text below come from Smooth.

<p align="center"><img src="docs/images/banner.webp" width="100%" alt="The bar over three wallpapers: its glass takes their colours while the pill shows music, a message and the volume"></p>
<h1 align="center">Red Task</h1>
<p align="center">A shell for Windows 10 and 11: a floating bar of glass islands, and one pill that grows into whatever you need.</p>

![Dark theme: quick settings, home panel and Start above the bar](docs/images/dark.jpg)

Red Task takes the place of the taskbar, the Start menu, Alt+Tab and the quick settings. It is one native program
written in Rust, drawn by the compositor that Windows itself uses. No browser engine, no background service, no account.

> **State: 0.4, early.** It runs, and it is careful with your taskbar, but it has been used on very few computers so
> far. `RedTask --try` starts it next to the normal taskbar and changes nothing.

## What it does

**The bar** has one island per thing: apps, date and weather, care of the computer, memory, processor, disks, network, AI plan
limits, GitHub activity, screen time, wallpaper. Drag islands and apps to reorder them. Icons grow under the pointer, windows show live
previews that can be dragged to where the window should go, a program that wants you turns amber. It appears on every
screen, at the bottom or at the top, and always in the middle, whatever is on it. It can hide by itself, always or only
while a window reaches it: touch the edge of the screen and it comes out from under the pointer, spreading to both
sides.

**An island at the top** of the screen has the time and what is playing. Point at it for the song, brightness and volume. It makes way for windows that reach
it and comes back when you touch the middle of the upper edge. Over a full-screen video or browser both it and the bar come out when the pointer rests
at their edge for a moment; games are left alone. Settings → Bar has a switch for it.

**Notifications come once.** Red Task shows them, so it switches off the pop-ups of Windows, app by app, and puts everything back as it was when it ends, even after
a crash. Alarms keep theirs, because their buttons are on them. Settings → Notifications has a switch for it.

**It answers to the touch.** Icons give way when pressed and hop when they open something, until its window is there. Buttons
light up from the point of the click, islands rise to meet the pointer. There is a calm style without the bounces, and
three speeds.

**The pill** in the middle shows what matters now: the music with a live sound wave, a running timer, the next event, a
notification, a volume change, a microphone or camera in use, a login code to copy. Click it and it becomes the home panel:

- player with seeking, timer and focus mode;
- stash: the last things you copied, and files you dropped on the pill, ready to be dragged out again into any program;
- to-do list, notifications, calendar. “Dentist at 3 pm tomorrow” is enough to add an event.

**What you copied** opens with <kbd>Win</kbd>+<kbd>V</kbd>: texts, links, colours, files, and pictures you can actually see.
Type to search, arrows to choose, and <kbd>Enter</kbd> puts it right where you were typing. What you use often can be kept for good.

**A screenshot** flies into the pill and waits there for a few seconds. Drag it straight into a chat or a folder, or point at it for a
closer look and draw on it. If you do nothing, it goes away by itself, and is in the list if you need it later.

![The clipboard list and a screenshot in the pill](docs/images/clipboard.jpg)

**The heart** on the bar is green while the computer is well, and shows a number when something needs you: memory or a drive that is
nearly full, old temporary files, large films that would fit on a slower drive. Click it to deal with them. The pill says it too, once
for each. Browser profiles that automated tests left in the temp folder and development servers nobody uses are shown the same way, and nothing is
deleted or stopped before you say so. *Settings → Care* has a switch that lets it do these two by itself, and one for the whole thing. The panel
lists everything that was done.

**Start and search** open with the Windows key: apps, Steam games, settings, files, sums, a few words with a meaning
of their own (`timer 10`, `yt lo-fi`, `gh rust`), and the web. A right click on an app pins it, runs it as administrator, shows where
its file is, or uninstalls it.

**Alt+Tab** shows live windows. Type to filter, press a number to jump, Delete to close.

**AI plan limits** of all your accounts are one small mark on the bar, a ring for each that empties as the plan is used,
quiet until little is left. A click shows how much of every limit is left, when it starts over, and whether it will last at
this pace. The numbers come from what other programs keep on your computer: [T3 Code](https://github.com/pingdotgg/t3code)
(every account you use in it), Claude Code, Codex, or [any file or address of your own](#limits-from-anywhere).

**Agents.** If you let several of them work in T3 Code, the pill can tell you when one is done, has a question or needs your
permission, and a click opens that thread. Off until you switch it on under *Notifications*.

**Quick settings** hold Wi-Fi, Bluetooth, sound output, a volume for every app, brightness (external monitors too), power
mode, colour picker, night light, and the icons other programs keep in the notification area.

![Light theme: weather, home panel and Start](docs/images/light.jpg)

**A wallpaper that moves**, if you want one: a silent video on the main screen, chosen in Settings → Appearance → Wallpaper. It rests
while windows cover it, while the computer is locked and on battery. Your own wallpaper is never changed, so it is there again when the video is off.

Colours follow the wallpaper. There is a dark and a light theme, English and Polish, keyboard control everywhere, names
and values for screen readers, and no movement when Windows is told to show no animations.

| Keys | |
|---|---|
| <kbd>Win</kbd> | Start and search |
| <kbd>Win</kbd>+<kbd>1</kbd>…<kbd>9</kbd> | that app on the bar; with <kbd>Shift</kbd> a new window |
| <kbd>Win</kbd>+<kbd>A</kbd> | quick settings |
| <kbd>Win</kbd>+<kbd>B</kbd> | focus the first notification-area icon in quick settings. Use the arrows to choose one and <kbd>Shift</kbd>+<kbd>F10</kbd> or the Menu key to open its menu |
| <kbd>Win</kbd>+<kbd>V</kbd> | what you copied; <kbd>Ctrl</kbd>+<kbd>Enter</kbd> copies it without pasting, <kbd>Ctrl</kbd>+<kbd>P</kbd> keeps it, <kbd>Ctrl</kbd>+<kbd>Tab</kbd> shows only pictures, texts or files |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | windows |
| middle click on an app | new window |
| drag a window's preview | move the window there, also to another screen; <kbd>Esc</kbd> puts it back |
| right click | menu; <kbd>Shift</kbd>+right click on a notification-area icon ends its program |

Each of these can be handed back to Windows in the settings.

To show the bar on the main monitor alone, turn off *Settings → Bar → On every screen*.

## Your taskbar always comes back

Replacing a part of the system is only acceptable if it can never leave you without one.

- What the taskbar was like is written down **before** it is hidden.
- A second, tiny process waits for the first. When Red Task quits, crashes or is killed, even together with its process tree, that one
  puts the taskbar back. After a crash it also starts Red Task again, unless it had been running for less than a minute.
- No system file is touched, nothing is injected into other programs, no administrator rights are needed.
- If all else fails: `RedTask --restore`.

## Getting it

There is no download of Red Task yet; build it as described below. (The original is at [Smooth](https://github.com/fursonek/smooth/releases/latest).) It is one file:

```
RedTask.exe --try       beside the Windows taskbar, no keys taken
RedTask.exe             the real thing
RedTask.exe --install   copies it to your programs, with a shortcut
```

The file is not signed, so Windows may warn about it the first time. To build it yourself, get [Rust](https://rustup.rs) and the
Visual Studio C++ build tools, and run `cargo build --release`; the program is then in `target\release`.

`--quit` ends it, and `--uninstall` (or *Installed apps* in Windows) removes it. Settings, to-dos and the rest live in
`%LOCALAPPDATA%\Red Task`; `config.toml` can be edited by hand.

Needs Windows 10 or 11 on x64. Red Task has run on Windows 10 build 19045, with `--try` and in place of the taskbar; Smooth, which it
comes from, on Windows 11 build 26300. On Windows 10 the glass is made of the wallpaper, and the fonts are Segoe UI and Segoe MDL2 Assets.

**Updates** are off. The code for them is there, but it looks at the releases of Smooth, and one of those would take the support for
Windows 10 away. For a new version, build it and run `RedTask.exe --install` again: it takes the place of the one before.

## What it costs

Measured by the authors of Smooth: release build, Ryzen 7 9800X3D, Radeon RX 7900 XTX, Windows 11 build 26300, December 2026:

| | |
|---|---|
| Program file | 3.1 MB, nothing beside it |
| From starting it to seeing the bar | 120–150 ms |
| Private memory, one 1080p screen | 25 MB; 36 MB after Start has shown its apps |
| Private memory, three screens | 37 MB |
| Processor while nothing is touched | 0.4–0.9 % of one core (of sixteen), with the memory, processor and disk islands on |
| The guard process | under 1 MB |

The interface sleeps between events, and the compositor moves things at the refresh rate of each screen without it. Processor
time at rest comes from reading the load for the islands every two seconds, and from the sound wave while music plays.

## Privacy

There is no telemetry and no account. It does not look for new versions either. These talk to the network, and only once you switch them on:

| | |
|---|---|
| Weather | what you type to find your town, then its coordinates, to [Open-Meteo](https://open-meteo.com) |
| GitHub activity | your public contributions page, once you enter a user name |
| Calendars | the `.ics` addresses you add |
| AI plan limits | the `https://` addresses you add, if any |

Login codes are found by looking at notifications on your computer, and stay there. The clipboard list stays
on your computer too. Windows encrypts it for your account, so another account, or somebody with a copy of the file, cannot read it; a program you run
yourself still could. Copied pictures are ordinary files next to it, because other programs open them when you drag or paste them. The list can be
switched off, and leaves out what password managers mark as private. AI plan limits come from files T3 Code and Codex keep on your computer and from the
status line of Claude Code, which you can connect in the settings; Red Task never signs in anywhere for them. The pictures of
people in notifications come from the list of notifications Windows keeps.

## Limits from anywhere

*Settings → AI limits → Something else* takes the path of a JSON file or an `https://` address. Whatever can write this
can put a limit on the bar:

```json
{
  "name": "Budget",
  "windows": [{ "label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200 }]
}
```

`used` is a percentage unless there is an `of`. `resets_at` is a date or Unix seconds, `minutes` is how long the limit runs; both
may be left out. For several accounts, give a list of these, or `{"accounts": [...]}`. The file is read again every few minutes.

## Known limits

- Virtual desktops and Win+Tab stay with Windows.
- Night light and casting have no public interface, so those tiles open the page Windows has for them.
- While a program that runs as administrator is in front, Windows keeps its keys from normal programs, so the Windows key and
  Alt+Tab behave as usual there.
- Some parts have only been tested with made-up data, because the computer they were written on does not have the hardware:
  battery, laptop brightness, joining a Wi-Fi network.
- Not tried at all: touch screens, input method editors, games in exclusive full screen, ARM64.

## The code

| | |
|---|---|
| [`crates/motion`](crates/motion) | springs that can be interrupted at any moment |
| [`crates/shapes`](crates/shapes) | colours, palettes from a wallpaper, rectangles |
| [`crates/compose`](crates/compose) | glass, shadows, text and springs on the Windows compositor |
| [`crates/core`](crates/core) | everything decided without asking Windows; fully unit-tested |
| [`crates/platform`](crates/platform) | windows, sound, media, notifications, network, taskbar |
| [`crates/shell`](crates/shell) | the program |

[docs/DESIGN.md](docs/DESIGN.md) explains how it works and why. [CONTRIBUTING.md](CONTRIBUTING.md) says how to change it.
The film and the banner above are code too: see [`film`](film).

## Licence

The program is free software under the [GNU GPL, version 3](LICENSE). `motion`, `shapes` and `compose` can be used in anything, under
MIT or Apache 2.0. Weather data by [Open-Meteo](https://open-meteo.com), CC BY 4.0.

Red Task is an independent project, not affiliated with or endorsed by Microsoft. Windows is a trademark of Microsoft.
