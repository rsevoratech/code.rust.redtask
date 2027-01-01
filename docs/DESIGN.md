# How Red Task works

Red Task is a changed copy of [Smooth](https://github.com/fursonek/smooth), and most of what is described here was thought out there. The crates and
the variables for testing still have its name.

This is the map: what the parts are, which rules hold them together, and the reasons that cannot be read from the code.

## Rules

1. **The taskbar can always be brought back.** Everything that touches it is written so that the program may die on the next line.
2. **Nothing runs when nothing happens.** The program sleeps in `GetMessageW`. There are no frames, no polling for things that can
   announce themselves, and what must be polled (processor load, for example) is polled only while it is on screen.
3. **What moves is moved by the compositor.** The program says where things should end up; Windows' own compositor gets them
   there, on its own thread and at the refresh rate of each screen. A busy program does not make a movement stutter.
4. **What can be decided without Windows is decided in `core`** and has tests.
5. **No guest code in other programs.** No injection, no hooks inside other processes, no changed system files.

## Crates

```
motion   springs; no dependencies            ┐
shapes   colours, palettes, rectangles       ├ MIT or Apache-2.0, usable on their own
compose  glass, text, small moving parts     ┘
core     settings, dates, search, parsers, which button belongs to which window
platform windows, keys, sound, media, network, notifications, taskbar, tray
shell    state, views, input, and the loop that ties them together
```

`compose` knows nothing about the shell, `platform` draws nothing, and `core` has no Windows in it.

## One screen

Each monitor has a pair of windows covering all of it:

- the **showing** window has no redirection bitmap, holds the tree of visuals and lets every click through;
- the **input** window is invisible and has a region cut to the islands and panels, so clicks elsewhere reach whatever is below.

One pair per screen, however many islands there are, is what makes a pill able to grow into a panel without any window being
resized. Neither window ever takes part in Alt+Tab, Win+Tab or “show desktop”.

Above the painted content come live window pictures from the window manager (`compose/thumbs.rs`).

## Glass

A `Glass` is a backdrop, a tint, a rim, a shadow and content. All of them are tied by expressions to **five numbers in one property
set**: x, y, width, height, corner radius. The springs run on those numbers. The parts cannot drift apart while the shape
changes, because none of them has a size of its own.

Three backdrops: *live* (blurred windows behind, from the host backdrop brush), *wallpaper* (a blurred picture painted once, the
cheapest that still looks like glass) and *solid* (also used when Windows is told to show no transparency).

There are two shadows. The *near* one is small and over before the edge of the screen and the next island, so it is never cut off and does not add up
in the gaps. The *far* one is wide and soft, and comes with the height of the glass: an island has none of it, a panel all. A dark line of one pixel around the
glass keeps it apart from a light wallpaper.

The live backdrop shows what is behind the *window*, never the glass below in the same window. So a menu, which opens over panels, has a second
blur between backdrop and tint that takes care of those (`Glass::over`).

## A wallpaper that moves

A video (`film.rs`) plays in a window between the wallpaper and the icons, a child of the `WorkerW` that Explorer makes when asked. The wallpaper
itself is never set: when the window goes, the picture is there again. Media Foundation decodes on the graphics chip.

It has a process of its own, `RedTask --film`, which tells the bar in single words what it is doing. The bar holds the other end of its input. When
that closes, because the video was turned off or the bar has ended in any way, the process ends too, so the program file is free for an update.

Twice a second it looks at whether anybody can see the desktop. It pauses when windows cover nearly all of the main screen, when the display is off,
on the lock screen and on battery, and after two minutes of that it lets go of the video and its memory. The colours of the bar still come from the picture.

A video that is added is first made cheap to play by another process (`--film-make`): at most Full HD, 24 pictures a second, a minute at most, no sound,
and an end that melts into the beginning. The original stays as it is; the result lies in the data folder under `films`.

## Movement

`motion` describes springs by angular frequency and damping, and keeps an exact model of each one that runs. When a movement is
interrupted, the model supplies the position and the velocity at that moment and the next spring starts from there. This avoids asking
the compositor, whose answer would be a frame old.

Measured, because the documentation says otherwise: what the Windows spring animation calls `Period` is `1/ω`, not the time of one
oscillation.

Three things move on layers of their own, so that they never have to know about each other:

- An island sits in a *carrier* (`compose/play.rs`) that takes it over the edge of the screen and back. All islands set out from the pointer: the delay grows
  with the distance to it, and what is close starts smaller and is damped less, so it swings further. That is why the bar looks fullest where the
  pointer is. A carrier that is called back halfway turns around where it is.
- An app icon is two visuals. The outer one glides along the bar and grows under the pointer, by an expression; the inner one is squashed by a click
  and hops.
- The highlight of a button is squeezed, and a round light clipped to the button spreads from the click. It is thrown away afterwards.

To put a moving value somewhere *at once*, start an animation of a millisecond (`glass::put`). Stopping the old one and setting the value looks right
and is wrong now and then: the compositor skips a value it believes to be there already, and does not know where an animation has left it.
For the same reason a spring from a value to the same value is not started at all.

If Windows is set to show no animations, values jump and only short fades remain.

## Painting

A view is a function `fn(&mut Ui)`. It draws itself and, in the same pass, records what it is made of: clickable spots with their action and
accessible name, and things that must move (progress, wave, caret, running text). The record is then used for hit
testing, keyboard focus, hover frames and screen readers. There is no tree of widgets that could disagree with the picture.

Everything that changes has a topic (a bit). A message sets bits, and a surface repaints if it cares about one of them. Long lists are
painted in strips, only near what is visible.

Direct2D draws into composition surfaces. The device is WARP, Windows' software rasteriser: the pictures are small and
rarely change, and on the computer this was written on the driver of a hardware device alone took the program from 31 to 110 MB. The blur, the springs and the blending are done by
the compositor on the graphics card either way. The device can be lost at any time, so everything on it can be rebuilt.

Icons are taken straight from the files they are in. The usual way, `IShellItemImageFactory`, leaves every icon it has touched in a list of the shell's, at
256×256 and for as long as the process lives, which made 48 MB for some 230 apps.

On the bar every app has a tile of the same shape (`ui.rs`, `face`). An icon that is a tile already is cut to it. If its logo would touch the edge, it is made
smaller and the rest gets the colour of the tile. Any other icon lies on a dark or a light tile, after the theme, or on the opposite one if it could not be
seen there. The theme is part of what a sprite compares, so icons are painted anew when it changes.

## The loop

```
wait → window procedures write events into a queue → events and messages from
threads change the state and set topics → repaint what cares → publish names
for screen readers → wait
```

A window procedure only writes down what happened. Nothing re-enters the program halfway through a change, which is what makes one
mutable `App` possible without locks.

Four things learned the hard way:

- wait in `GetMessageW` with a timer, not in `MsgWaitForMultipleObjects`: the compositor sends out changes from inside `GetMessageW`;
- `GetMessageW` handles *sent* messages without returning, so an event written down there is followed by a posted one;
- the dispatcher queue controller must live as long as its thread;
- do not touch the compositor in a tick that changes nothing, because every touch makes it draw a frame.

Slow work (files, network, icons, sound, media) lives on other threads and answers with messages.

## Keys

The low-level keyboard hook has a thread to itself and only runs a small state machine (`platform/keys.rs`, tested key by key). If the hook did
not return within the time Windows allows, it would be removed without notice, so nothing else may happen there. The machine also compares
its idea of the held keys with the real one, since key releases disappear behind the lock screen and administrator prompts. And a release always
goes where its press went: if Windows saw Ctrl go down and not come up, it would stay down for every program.

## Handing on the keyboard

Start needs the keyboard, so its window is the one in front when something is launched from it. Windows lets a program we start take over from there,
but takes that right back at the next key, and the release of Enter is one. A browser that is running already never had it. The new window would then
lie on top without the keyboard. So whoever starts something says so (`App::expect`), and the first window that is new, or that flashes because it may
not come forward, is brought to the front by us. If the keyboard has moved on in the meantime, nothing happens. If no window comes, the keyboard
goes back to where it was before Start.

## What was copied

`core/stash.rs` keeps the list, `shell/clips.rs` does everything with it. Pictures are saved the way they were copied, each in a folder
of its own, so that the file can have a name that says something wherever it is dragged to. The folder is named after the
picture, so the same one is never there twice. There is room for 60 pictures and 150 other things; what is kept for good does not count.

The list itself is `stash.dat`, encrypted with `CryptProtectData`. That keeps out other accounts and whoever gets hold of a copy of the disk, not
programs of the same user. If Windows cannot encrypt it, it is not written, and tried again half a minute later. A plain `stash.json` of an older
version is taken over and deleted, once the new file has been read back. The pictures stay plain files, because other programs open them.

Pasting is a short wait rather than an action. The thing goes on the clipboard, the window from before gets the keyboard back, and Ctrl+V is only
pressed once that window has had it for a moment and *every key is up*. An Enter still held down would repeat in the other window, and in a chat that
sends the message. If the window does not come, or runs as administrator, it stays with copying, and the pill says so.

A picture counts as a screenshot if it comes from a program that takes them, or right after the keys for one. It then flies from
the pointer to its place in the pill. While the editor of the Snipping Tool is in front, each stroke copies the picture again;
only the last version is worth keeping, so it replaces the one before.

Windows runs a drag in a loop of its own until the button is let go. That loop has a thread for itself (`shell/take.rs`), which borrows the state of the
mouse from ours, or the bar would stand still for as long. Only copying is offered, so no program can take the file out of the list.
The picture on the pointer is ours: Windows draws one only over programs that ask for it, and none on the way there. It leans back from the way it
goes, and a screenshot that nobody took flies back into the pill.

## Taskbar

1. `hide` writes the current state of the taskbar to `taskbar.txt`, then sets it to hide itself and hides its windows. While the file
   exists there is something to put back.
2. The guard process waits for the main one to end, for whatever reason, and puts it back. It is started by an intermediate process that ends at once,
   so it does not belong to the process tree of the main one and “End process tree” does not reach it.
   If Explorer is down at that moment, the guard keeps trying for ten minutes.
3. If both die, the next start (or `RedTask --restore`) finds the file.
4. If Explorer restarts, it broadcasts `TaskbarCreated`. The new taskbar is hidden again.

Whoever asks Explorer for something waits for its answer. That is what the thread `taskbar` is for: the interface only ever leaves a
request there and goes on, even if Explorer never answers. On the way out it waits two seconds, and leaves the rest to the guard.

The bar reserves its strip as an ordinary app bar, so maximised windows end above it. A bar that hides by itself reserves nothing.
A second copy of the program (`--strip`, gone at once) says where the strip is: Windows hands the rectangle over in shared memory, but only
between two processes, and the first `Shell_TrayWnd` it finds is our own.

## Hiding

What a screen shows of the bar is one of four things (`Side` in `shell/overlay.rs`): all of it, only the pill, only a panel in the middle
of the screen, or nothing. A pure function decides, from whether the bar is unwanted there (a full-screen window, the setting, a window that
reaches it), whether the pointer called it back, whether something of it is open, and whether the pill has something to say.

- The islands are one row in the middle of the screen. A pill that comes out alone takes the middle itself, and slides to its place in the row
  if the rest of the bar follows.
- With nothing to show, the window is hidden too, so the system can hand the screen to a video or a game directly.
- The input window keeps a thread of two pixels along the edge. Touching it lights up the place at once, and 30 ms later the bar comes out
  from there. It leaves once the pointer is 80 units away.
- Over what is full screen the thread is one pixel, nothing lights up, and the pointer has to rest there for 350 ms: a video has buttons down there.
  The same goes for the island at the top. Games have the edges to themselves, without a thread, because in many of them the pointer wanders
  about unseen while the mouse turns the view.
- The space between an island and the edge belongs to the island. The pointer that called the bar is right there, so it already points at something,
  and the edge is easy to hit.
- To notice windows that come close, Red Task listens to the end of every move, and to changes of place only from the thread of the window in
  front: listened to globally, they are reported for everything that moves, the pointer included. A look every two seconds catches the rest.

### The island at the top

With `bar.notch` there is one more island, `Island::Top`, which is never in the row: `layout::islands` hangs it at the top, and the bar does not know of it.
`Overlay::notch` says whether it is out, apart from `Side`, which is about the bar alone. Windows at the top send the one away, windows at the bottom the other.
It never says anything by itself: messages come in the pill, once.

- Its glass is docked (`Glass::dock`): plain colour, a rounded rectangle that goes on above the screen, so its upper corners are never seen, and a small curve on
  either side. It comes and goes without swinging, or a gap would open at the edge.
- Only a short line of one pixel in the middle of the edge calls it, after 160 ms: windows have their tabs up there.
- Pointed at, it turns into `What::Hub`, which goes away with the pointer; clicked, the same one stays.

## Moving windows

A preview dragged out of the bar becomes a card of its own (`Overlay::haul`). It follows the pointer without a spring, on every
screen it touches, so between two screens each shows its part. The outline is where the window will go; no outline means that
letting go changes nothing: over the bar, over the place the preview came from, or on the same screen for a maximised window.

`wins::landing` works that out from the window as it is now, and `wins::move_to` does it. An ordinary window keeps its size,
corrected for the scale of the other screen, and its invisible edges do not count. A maximised one has to be restored first:
Windows keeps it on its screen otherwise. Everything is posted, never sent, so a program that hangs cannot take the bar with it.

The live picture is moved, not registered again, or it would blink with every step of the mouse.

## Notification-area icons

Programs send their icons to the window of class `Shell_TrayWnd`. Red Task has one of the same name in front of Explorer's, reads each request, and
passes it on unchanged, so Explorer stays up to date and takes over without a gap when Red Task ends. The layout of those requests is
not documented by Microsoft; the notes of the [ManagedShell](https://github.com/cairoshell/ManagedShell) project (Apache-2.0) were the source.
The parser accepts any bytes without panicking.

## Limits and faces

Plan limits are read, never asked for. `core/usage.rs` turns each source into the same accounts: the files T3 Code refreshes in
`~/.t3/caches` (only the limits; the rest of those files is left alone), the sessions Codex writes down, what Claude Code hands to its status
line, and files or addresses in a format of our own. The same account from two sources is one account, with the newer numbers. An
account T3 Code has not refreshed for a day longer than the others is a leftover and is not shown. Numbers, bars and rings say what is left, unless the settings ask for what is used.

The agents of T3 Code come from its database, `userdata/statev2.sqlite`. It is opened read-only and only for the length of one query (3 ms on a
database of 1.2 GB), because T3 Code replaces the file when it tidies up, and only after its write-ahead log has changed. The query asks for
titles and states, never for messages. `core/agents.rs` decides what they mean, by the rules T3 Code applies itself. A database this does not
understand is the same as none.

Windows gives other programs the words of a notification but not its picture. That is in the original text, which Windows keeps in
`wpndatabase.db`; it is opened read-only, with the SQLite that comes with Windows, and only when there is a new notification. If that ever stops working, the icon of the app
is shown instead.

## Wi-Fi

`platform/net.rs` asks Windows to join or leave a network and then waits for its notification; after a while without one it looks for itself. A second
request for the same network is dropped, because Windows would cancel the first and start over. The list is sorted by name, with the saved networks first,
so that no row moves under the pointer. A new password is on trial until it has worked; otherwise what was saved before is put back.

## Bluetooth

Windows has no call to connect a paired device. What has sound has a driver for it, though, and that takes two requests, `KSPROPERTY_ONESHOT_RECONNECT`
and `KSPROPERTY_ONESHOT_DISCONNECT`. `platform/bluetooth.rs` finds the drivers behind the inputs and outputs of a device and asks each of them; music
and calls have one of their own. The answer comes at once and says nothing about whether it worked, so the list is looked at again for some ten seconds.
What counts is the sound and not the radio link, which stays up for a while after the sound has gone. Keyboards, mice and phones are only
listed: they connect by themselves.

## Care

`core/care.rs` decides, `platform/care.rs` looks and does. This is the one thing that polls without being on screen: every ten minutes, a look
at memory, drives, processes and connections that takes a fraction of a second. Once a day it goes through the temp folder and the personal folders, on a thread in
Windows' background mode, so everything else on the disk goes first. Without the heart on the bar neither happens, nor during a game.

**By itself** it does two things, and only if the switch is on. It is off at first: then both are asked about, with the largest things to be deleted by name. Leave is asked for again before each single deed, so turning the switch off also stops what is under way.

- It deletes browser profiles in the temp folder. A profile is known by what is in it, never by its name, and only if nothing in it was created or
  changed for three days. If a part of it could not be read, or time ran out, it counts as used. Before deleting, the folder is renamed:
  Windows refuses that while a file in it is open. If the work is cut short, the new name says that the rest can go. `.tmp` files directly in the temp
  folder go after a week. Links are never followed. If the variable for the temp folder names anything not called `Temp` or `Tmp`, nothing is done.
- It stops development servers after eight hours. A server is a Node.js, Deno, Bun, Python or Ruby process that listens, and whose command line runs one of
  a dozen known tools out of the `node_modules` of a project: the script itself has to belong to that package, not one of its arguments. “Unused” means that no look saw a connection or more than a trace of work; time asleep does
  not count, and one page left open in a browser is a connection. Only helpers it started itself go with it: an editor or a
  browser it has opened belongs to the user. The process is recognised by its number and the moment it started, since Windows gives numbers out again.

There is no freeing of memory. Programs that do that only push it into the page file, from where it has to be fetched again.

**Everything else is asked**, because nobody but the user knows what it is worth. Command lines can hold passwords, so they are read and
dropped on the spot. Old temporary files of unknown origin are only shown in their folder, never opened.

Large files are moved when the user says so, and only kinds that no program misses. The original is held open the whole time so that nobody can change
it, the copy is flushed and compared byte by byte with the cache of Windows switched off, and only then is the original deleted, through the same
handle. Nothing is ever overwritten. The mark that a file came from the internet goes with it, or Windows would stop warning about it; if the other
drive cannot keep that, the file stays. So do encrypted files, which would be readable for everybody there, programs, and single parts of an archive. Only
subtitles and checksums go along with their file. The copy may be read by the same people as the original, and drives that cannot tell people apart are not
offered. Folders that a program has registered with Windows as being in step with a cloud are left out, and those named like one, because moving something away would delete it on every
other computer. Each move is written down in `care-move.txt` for as long as it takes. If the computer is switched off meanwhile, the next start deletes the half copy, or, should the
original be gone already, gives the compared copy its name.

## Uninstalling

Windows has a list of apps and a list of uninstallers, and nothing that ties one to the other. `core/removal.rs` does, by the name without its
version, the program the entry shows as its icon, and the folder. A folder that holds several entries proves nothing, and two entries that fit equally
well are none. Then, and for everything without an entry, the menu leads to *Installed apps* in the settings of Windows.

Packages are removed by Windows directly, games by Steam, and the rest by their own uninstaller. Quite a few of those ask nothing, so Red Task does, and
names what the entry says: “Git”, not the “Git Bash” that was clicked. As uninstallers copy themselves elsewhere and end at once, the end of the
process means nothing. An app counts as gone when its entry is, and only then do its pins go.

## Updating

Off in Red Task (`UPDATES` in `core/release.rs`), because it looks at the releases of Smooth, and one of those would replace the support for Windows 10.
What follows is how it works there, and here once `REPO` and `FILE` in that file name releases of our own.

`shell/update.rs` does it, `core/release.rs` reads what GitHub says. The program looks 40 seconds after it starts and every six hours, and tells about each
version once. It never installs anything by itself.

A release counts if it is neither a draft nor a preview, its number is higher, and it has the file `FILE` in that repository with a
SHA-256 sum. The sum is the one GitHub works out for every uploaded file, and nothing is run before it matches. It guards against a broken download, not
against somebody who can publish releases here; that would take a signature.

A running program cannot be overwritten, but it can be renamed. So:

1. The download goes next to the program as `RedTask.new.exe`, and has to answer `--version` with `Red Task x.y.z`, the version it was announced as.
   A file for another processor, or one that a virus scanner took away, fails here, while nothing has changed yet.
2. The program is renamed to `RedTask.old.exe`, the new one to `RedTask.exe`.
3. `RedTask.old.exe --handover` waits for the running copy to end, starts the new one and watches it for 20 seconds. If it ends badly or has no
   windows by then, the names are changed back, the old version starts, and says what happened.
4. The new copy deletes `RedTask.old.exe` once that is over.

So two things have to stay as they are, because older versions rely on them: the name of the file in a release, and the answer to `--version`.

GitHub answers “not found” for a repository that is not public. In that case the program asks `gh`, GitHub's own command line tool, if it is installed;
it signs in by itself, and the program never sees a token.

## Files

In `%LOCALAPPDATA%\Red Task` (or the folder in `SMOOTH_HOME`):

| | |
|---|---|
| `config.toml` | settings; a wrong value falls back alone, an unreadable file is kept as `config.broken.toml` |
| `todos.json`, `events.json`, `screen.json` | your data |
| `stash.dat` | the texts, files and codes that were copied, encrypted by Windows for this user on this computer |
| `stash` | the pictures that were copied |
| `taskbar.txt` | there only while the taskbar is hidden |
| `care.json` | what Care did in the last thirty days, what was put off, and what the pill has mentioned |
| `timer.json` | there only during an update: the timer that was running |
| `update.json` | which version ran last, and which one you have been told about |
| `claude.json` | the last plan limits Claude Code reported |
| `banners.json` | there only while Red Task alone shows notifications: what Windows was set to for each app before, so that it can be put back |
| `crash.txt` | the last panic, if there was one; it is not sent anywhere |

Every file is written next to the old one and then swapped in, so a power cut leaves either the old or the new version.

## Trying things

- `RedTask --try` starts beside the taskbar and takes no keys.
- `RedTask --render <view> out.png [light] [pl] [scale=1.5] [wall=picture.jpg]` paints one view with made-up data and no window: `bar`, `home`,
  `month`, `notes`, `start`, `search`, `clips`, `clips-pictures`, `shot`, `quick`, `wifi`, `sound`, `weather`, `switcher`, `settings-look`, `widget-ai`, `widget-care`, `care-well`, `care-ask`, `care-moving`, `pill-care`, `pill-timer`, `update`, `updating`…
- `RedTask --render layers <folder> <view>…` takes views apart: the content without the glass, icons on their own, and `layers.json` with where it all goes.
  Views can have a value there, such as `pill-volume:0.4` or `search:timer 10`. Pictures and the film are put together from these.
- `SMOOTH_HOME` is the data folder. Two copies with different folders can run at once.
- `SMOOTH_SCREEN=1` uses that monitor only, counted from 0; `1,2` uses both. `SMOOTH_TEST=1` is for automatic checks: the program takes neither the focus nor the clipboard, and Care only looks. With `SMOOTH_TEST=act` it also deletes, stops and moves when its buttons are pressed: only for a temp folder and a home of its own.
- `cargo run -p smooth-platform --example probe -- <part>` prints what the platform layer sees.

## Left out on purpose

- An assistant to chat with: not before 1.0. It needs keys, a renderer for answers, and a good reason to be in a shell.
- Updates that install themselves: a shell should not restart in the middle of something.
- Replacing Win+Tab and virtual desktops: Windows has no public interface for them.
