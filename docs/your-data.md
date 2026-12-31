# Your data

Settings, the library and history are kept in `polarity.json` in the app's data folder:
`%APPDATA%\app.getpolar.desktop` on Windows, `~/Library/Application Support/app.getpolar.desktop` on macOS,
`~/.local/share/app.getpolar.desktop` on Linux. API keys, add-on links and your sign-in are kept in the system's
keychain (Keychain on macOS, Credential Manager on Windows, the Secret Service such as GNOME Keyring or KWallet on
Linux), under `app.getpolar.desktop`. Where there is none (phones for now, a Linux desktop without a Secret Service)
they stay in a file in that folder: on Linux and macOS only your user account can read it, and Windows keeps app data
per user, but it isn't encrypted, so other programs running as you can read your keys.

Signed in, your API keys and add-on URLs sync between your devices and are stored readable on the server, protected by your
sign-in. Set a passphrase in Settings → Account and they travel encrypted instead; each device asks for the passphrase once.

What the project's own services keep, and why: [PRIVACY.md](../PRIVACY.md). The terms of using them: [TERMS.md](../TERMS.md).

## Torrent streams

When one of your own add-ons returns a torrent stream, the desktop and Android apps play it with a built-in engine, after a
one-time notice. While it plays, Polarity downloads the file from other people who share it, and they can see your IP
address. You're responsible for what you play.

The desktop app uploads nothing. On Android, the parts it has are uploaded to the others while it plays, up to a limit you
can change, and nothing is shared after playback unless you turn that on. These streams wait for Wi-Fi there unless "Play
torrent streams on mobile data" is on. iPhone and iPad don't play them.

## Logs

When something goes wrong, `polarity.log` says what (`polar.log` on Android): `%LOCALAPPDATA%\app.getpolar.desktop\logs` on Windows,
`~/Library/Logs/app.getpolar.desktop` on macOS, `~/.local/share/app.getpolar.desktop/logs` on Linux. It
names hosts and reasons, never keys, links or what you watch, and stays under about 2 MB. Settings → About shows it too.
