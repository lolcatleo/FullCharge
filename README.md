# Fullcharge

Keep your Windows or Linux laptop running at plugged-in performance on battery.
Created by lolcat.

![Performance and Restore side by side](docs/expanded.png)

![The Liquid Glass theme with the Restore tab](docs/liquid-glass.png)

*Preview images use example data.*

## Download

Get it from [Releases](https://github.com/lolcatleo/FullCharge/releases).

| System | File |
| --- | --- |
| Windows 10 or 11, 64-bit | `Fullcharge.exe` |
| Ubuntu 22.04, Debian 12, Mint 21 or newer | `fullcharge_*_amd64.deb` |
| Other 64-bit Linux with glibc 2.35 or newer and systemd | `fullcharge-*-linux-x86_64.tar.gz` |

On Windows the app is not signed, so Windows may warn about an unknown publisher.
On Linux, unpack the `.tar.gz` and run `./fullcharge`, or `sudo ./install.sh` to add
it to the app menu. It needs polkit (`pkexec`) to ask for the admin password.

## Before you use it

- The battery drains faster, the laptop runs hotter, and heavy use wears the
  battery out sooner. A weak battery can cut out, so save your work.
- It changes power settings, and the registry on Windows. It backs up your settings first.
- Keep the app open while you use it. Closing it restores your settings.

## Settings

- **Turn off at:** the battery level, from 10% to 100%, at which full performance
  turns off and all settings are restored. At 100% it turns off as soon as you unplug.
- **Liquid Glass:** see-through tabs, buttons and boards. Off at first.

They are kept in `HKLM\SOFTWARE\lolcat\Fullcharge` on Windows and in
`~/.config/fullcharge/settings` on Linux.

The Settings tab also has a **speed check**. Run it on the charger and on battery. If
battery is much slower even with full performance on, the laptop limits itself.

## What it changes on Windows

- Searches the PC for every power setting it has, the laptop maker's own included, and
  gives battery the plugged-in values. It leaves sleep, lid, display and low battery
  settings alone. That list is `LEFT_ALONE` in `src/windows_plan.rs`.
- Sets about 30 power values that cause stutter to their fastest setting, many of them
  hidden: no parked CPU cores, no slow start, USB, Wi-Fi and disks stay awake. The list
  is `TARGETS` in `src/windows_plan.rs`.
- Uses the Best performance power mode on battery.
- Stops battery saver from starting by itself.
- NVIDIA driver: lifts the Battery Boost frame limit, turns quiet mode off and prefers
  maximum performance. Games pick this up when they start.
- Raises the screen to its highest refresh rate, if it is the only screen.
- Tells Windows to use the fast graphics chip for games it knows, unless you already
  picked one for a game.
- Registry values, changed directly:

| Value | Set to |
| --- | --- |
| `HKLM\SYSTEM\CurrentControlSet\Control\Power\PowerThrottling\PowerThrottlingOff` | 1 |
| `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile\SystemResponsiveness` | 10 |
| `...\SystemProfile\Tasks\Games\Priority` | 6 |
| `...\SystemProfile\Tasks\Games\Scheduling Category` | High |
| `HKCU\Software\Microsoft\GameBar\AutoGameModeEnabled` | 1 |
| `HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR\HistoricalCaptureEnabled` | 0 |
| `HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR\AppCaptureEnabled` | 0 |
| `HKCU\System\GameConfigStore\GameDVR_Enabled` | 0 |
| `HKCU\Software\Microsoft\DirectX\UserGpuPreferences\<game>` | GpuPreference=2 |
| `HKLM\SYSTEM\CurrentControlSet\Control\Power\CoalescingTimerInterval` | deleted if present |
| `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power\CoalescingTimerInterval` | deleted if present |

Some of these only affect programs started afterwards.

It never touches the Intel thermal service (`esifsvc`) or the processor drivers
(`intelppm`, `Processor`). They keep the laptop from overheating.

## What it changes on Linux

Linux has one set of power values instead of one per power source, so Fullcharge
sets the fast ones and keeps yours for later. It skips whatever your laptop lacks.

| Setting | Set to |
| --- | --- |
| Power profile (power-profiles-daemon or TuneD) | performance |
| Firmware profile, `/sys/firmware/acpi/platform_profile` | the fastest on offer |
| Intel `no_turbo` and `max_perf_pct`, CPU `boost` | 0, 100 and 1 |
| CPU top speed, `scaling_max_freq` | the CPU's own maximum |
| CPU energy preference and governor | performance |
| PCI Express power saving (ASPM) | performance |
| `vm.laptop_mode` | 0 |
| AMD graphics speed, if forced to low | auto |

If TLP or a similar tool changes these when you plug in or unplug, Fullcharge sets
them again. It treats the tool's values as the originals to go back to.

The window runs as your normal user. A small helper runs as root, accepts only "turn
on" and "turn off", and restores your settings when the window goes away.

## Backups and log

On Windows:


- The old values are saved first, in `HKLM\SOFTWARE\lolcat\Fullcharge`. The Restore
  tab uses this copy because only administrators can change it.
- `%TEMP%\Fullcharge` gets a readable `original-registry-*.reg` and a `log-*.txt`.
  Windows may clean this folder up, so copy files you want to keep.

On Linux:

- The old values are saved first, in `/var/lib/fullcharge/backup`, which only root can
  change.
- `/tmp/fullcharge-<user id>` gets a readable `original-settings-*.sh` and a
  `log-*.txt`. Most systems empty this folder on a restart.

## When it puts everything back

- You press Turn off, press Restore original settings, or close the window (minimizing keeps it on).
- The battery drops to the level you chose while unplugged. It starts out at 10%.
- You shut down, restart or sign out.
- After a crash or power cut: on Windows, the next time you open the app. On Linux, a
  restart resets most of it, and Restore brings back the rest.

## Limits

Some laptops lower CPU or GPU power in firmware when unplugged. No app can lift that.
On Windows, Fullcharge says so when it can see the laptop holding its CPU back.

## Build

    cargo test --lib   # safety logic
    cargo build --release                                  # Linux
    cargo build --release --target x86_64-pc-windows-gnu   # Windows

Building for Windows on Linux needs the `gcc-mingw-w64-x86-64` package.
`packaging/linux/package.sh target/release/Fullcharge out` makes the Linux packages.

## Design

Colors, fonts, icons and motion live in `src/theme.rs`, the glass in `src/glass.rs`,
the window in `src/ui.rs`.
The look follows Apple's Human Interface Guidelines. The font is Inter, under the SIL Open Font License
(see `assets/fonts`).

Window: point at the tab in the title bar to see all tabs. Drag the bar to move the window. Double-click it, or use the green cat, to
show two pages side by side. Ctrl+1, Ctrl+2 and Ctrl+3 switch tabs.
