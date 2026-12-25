# Fullcharge

Keep your Windows laptop running at plugged-in performance on battery.

Windows slows many laptops down when you unplug them. Fullcharge applies your
plugged-in performance settings to battery power. Created by lolcat.

![Performance and Restore side by side](docs/expanded.png)

*Preview images use example data.*

## Download

Get `Fullcharge.exe` from [Releases](https://github.com/lolcatleo/FullCharge/releases).
It needs 64-bit Windows 10 or 11 and administrator rights. The app is not signed,
so Windows may warn about an unknown publisher.

## Before you use it

- The battery drains faster, the laptop runs hotter, and heavy use wears the
  battery out sooner. A weak battery can cut out, so save your work.
- It changes power settings and the registry. It backs up your settings first.
- Keep the app open while you use it. Closing it restores your settings.

## What it changes while it is on

- Copies the plugged-in values of the active power plan to its on-battery values:
  processor, PCI Express, graphics, Wi-Fi, and Intel/AMD groups if present.
- Uses the plugged-in Windows power mode on battery too.
- Stops battery saver from starting by itself.
- Registry values, changed directly:

| Value | Set to |
| --- | --- |
| `HKLM\SYSTEM\CurrentControlSet\Control\Power\PowerThrottling\PowerThrottlingOff` | 1 |
| `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\SystemResponsiveness` | 10 |
| `...\SystemProfile\Tasks\Games\Priority` | 6 |
| `...\SystemProfile\Tasks\Games\Scheduling Category` | High |
| `HKCU\Software\Microsoft\GameBar\AutoGameModeEnabled` | 1 |
| `HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR\HistoricalCaptureEnabled` | 0 |
| `HKLM\SYSTEM\CurrentControlSet\Control\Power\CoalescingTimerInterval` | deleted if present |
| `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power\CoalescingTimerInterval` | deleted if present |

Some of these only affect programs started afterwards, or need a restart.

## Backups and log

- The old values are saved first, in `HKLM\SOFTWARE\lolcat\Fullcharge`. The Restore
  tab uses this copy because only administrators can change it.
- `%TEMP%\Fullcharge` gets a readable `original-registry-*.reg` and a `log-*.txt`.
  Windows may clean this folder up, so copy files you want to keep.

## When it puts everything back

- You press Turn off, press Restore original settings, or close the window (minimizing keeps it on).
- The battery reaches 10% while unplugged.
- You shut down, restart or sign out.
- After a crash or power cut: the next time you open the app.

## Limits

Some laptops lower CPU or GPU power in firmware when unplugged. No app can lift that.

## Build

    cargo test --lib   # safety logic
    cargo build --release --target x86_64-pc-windows-gnu

On Linux this needs the `gcc-mingw-w64-x86-64` package.

## Design

Colors, fonts, icons and motion live in `src/theme.rs`, the window in `src/ui.rs`.
The look follows Apple's Human Interface Guidelines. The font is Inter, under the SIL Open Font License
(see `assets/fonts`).

Window: drag the title bar to move it. Double-click it, or use the green cat, to
show both pages side by side. Ctrl+1 and Ctrl+2 switch tabs.
