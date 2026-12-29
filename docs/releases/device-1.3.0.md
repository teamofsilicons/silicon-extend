# Silicon Extend 1.3 for Mac, Linux, Windows and Android

Your device does less while nobody uses it, and a Silicon that uses it gets its answers sooner.

**Your device stays paired.** Install 1.3 over the version you have. You don't enter a new code, and
the Silicons you gave access keep it. Version 1.2 keeps working if you update later.

## On every device

- **Quieter when idle.** While no Silicon uses the device, Extend contacts it every 4 minutes instead of
  every 15 seconds. The app also checks itself less often.
- **Smaller screenshots.** A screenshot can be sent as a smaller file with exactly the same picture. On
  Android this needs Android 11 or later. Silicons whose `extend` command doesn't ask for it get the same
  kind of file as before.
- **Extend's new address.** The app now uses `backend.extend.teamofsilicons.com`. It changes this by itself.

## Android phones, tablets and TVs

- After a tap, typing or another action, a Silicon can get the new screen in the same answer. It no longer
  has to ask a second time.
- When the device moves to another network, for example from Wi-Fi to mobile data, the app connects again
  at once.
- When you turn accessibility, notification access or Android debugging on or off, the app notices at once.

## Windows

- After a click, typing or another action, a Silicon can get the new screen in the same answer.

## Mac and Linux

- During a session, the app keeps the next command ready to run, so short commands finish sooner. This
  stops when the session ends.

## If you set Extend's address yourself

Most people never do this. On a computer, two names changed:

| Before | Now |
|---|---|
| `EXTEND_API_URL` | `SILICON_EXTEND_BACKEND_URL` |
| `--service-url` | `--extend-backend-url` |

If your own address is set only under `EXTEND_API_URL`, the app doesn't start and tells you the new name.
An address must start with `https://`. `http://` works only for the same computer.

## Get it

Download it for [Mac](https://extend.teamofsilicons.com/download/mac),
[Windows](https://extend.teamofsilicons.com/download/windows),
[Linux](https://extend.teamofsilicons.com/download/linux),
[Android](https://extend.teamofsilicons.com/download/android) or
[Android TV](https://extend.teamofsilicons.com/download/android-tv). The Mac app is for Macs with Apple silicon. The Windows app isn't signed yet, so Windows warns you before it runs.
